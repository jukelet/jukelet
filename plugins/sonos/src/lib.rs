//! The Sonos output plugin: Sonos speakers, and the IKEA Symfonisk speakers built on them, on the local network
//! (F-OUT-1, ADR 0029).
//!
//! [`Sonos`] finds the speakers, hands them Jukelet's requests and tells the host what they do. It works with the
//! speakers on threads of its own, so that a call from the host never waits for the network: the program calls
//! [`Sonos::poll`] regularly on the node's thread, and that is when what the speakers did reaches the host.
//!
//! A speaker is named by its room, as a word (see [`device_id`]). It plays HTTP streams with the scheme `http`: a
//! live one as a radio station, any other as a track.

pub mod http;
pub mod speaker;
pub mod ssdp;
pub mod topology;
pub mod worker;
pub mod xml;

use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device, Output, PlayRequest};
use jukelet_plugin_api::types::{Encoding, Error, PlayableForm};
use speaker::Description;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use worker::{Command, Found, Network, Report, Searcher, Worker};

/// How often the plugin looks for speakers that came or went.
pub const SEARCH: Duration = Duration::from_secs(60);

/// The containers and codecs a speaker plays (ADR 0029).
pub const CONTAINERS: [&str; 7] = ["adts", "flac", "hls", "mp3", "mp4", "ogg", "wav"];
pub const CODECS: [&str; 6] = ["aac", "alac", "flac", "mp3", "pcm", "vorbis"];

/// The device identifier of a speaker: its room as a word, lower case, letters without their diacritics and
/// anything else a hyphen; the UDN as a word if the room's name gives none.
pub fn device_id(description: &Description) -> String {
    let word = |text: &str| {
        let mut word = String::new();
        // Marks written after a letter, as a name in decomposed form has them, are left out with the letter kept.
        let letters = (text.chars())
            .flat_map(char::to_lowercase)
            .filter(|character| !('\u{300}'..='\u{36f}').contains(character));
        for character in letters {
            let plain = match character {
                'a'..='z' | '0'..='9' => Some(character),
                'æ' => {
                    word.push('a');
                    Some('e')
                }
                'œ' => {
                    word.push('o');
                    Some('e')
                }
                'đ' | 'ð' => Some('d'),
                'ı' => Some('i'),
                'à'..='å' | 'ā' | 'ă' | 'ą' => Some('a'),
                'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => Some('c'),
                'ď' => Some('d'),
                'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => Some('e'),
                'ĝ' | 'ğ' | 'ġ' | 'ģ' => Some('g'),
                'ĥ' | 'ħ' => Some('h'),
                'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => Some('i'),
                'ĵ' => Some('j'),
                'ķ' => Some('k'),
                'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => Some('l'),
                'ñ' | 'ń' | 'ņ' | 'ň' => Some('n'),
                'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => Some('o'),
                'ŕ' | 'ŗ' | 'ř' => Some('r'),
                'ß' | 'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => Some('s'),
                'ţ' | 'ť' | 'ŧ' | 'ț' => Some('t'),
                'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => Some('u'),
                'ŵ' => Some('w'),
                'ý' | 'ÿ' | 'ŷ' => Some('y'),
                'ź' | 'ż' | 'ž' => Some('z'),
                _ => None,
            };
            match plain {
                Some(letter) => word.push(letter),
                None if !word.is_empty() && !word.ends_with('-') => word.push('-'),
                None => {}
            }
        }
        word.trim_end_matches('-').to_owned()
    };
    let room = word(&description.room);
    if room.is_empty() {
        word(&description.udn)
    } else {
        room
    }
}

/// An address of the setting `hosts`, as the plugin takes it: an IPv4 address or a host name, without a port, as a
/// speaker serves on port 1400 only.
pub fn check_host(text: &str) -> Result<(), String> {
    let name = !text.is_empty()
        && (text.chars())
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '.' | '-'));
    match name {
        true => Ok(()),
        false => Err(format!(
            "'{text}' is not an IPv4 address or a host name without a port; a speaker is always at port {}",
            speaker::PORT
        )),
    }
}

/// What every speaker accepts.
fn accepted() -> AcceptedForms {
    let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect();
    AcceptedForms {
        services: Vec::new(),
        http_schemes: vec!["http".into()],
        local_files: false,
        containers: words(&CONTAINERS),
        codecs: words(&CODECS),
    }
}

fn plays(encoding: &Encoding) -> bool {
    let listed = |word: &Option<String>, list: &[&str]| {
        word.as_deref().is_none_or(|word| list.contains(&word))
    };
    listed(&encoding.container, &CONTAINERS) && listed(&encoding.codec, &CODECS)
}

/// How the plugin's work gets done: on threads of its own, or, in tests, when the plugin is polled.
trait Runner {
    fn send(&mut self, command: Command, now: Instant);
    fn take(&mut self, now: Instant) -> Vec<Report>;
}

enum Message {
    Command(Command),
    Found(Vec<Found>, Vec<String>),
}

/// One thread looks for speakers, once in [`SEARCH`]; another sends the commands and asks the speakers that play.
struct Threads {
    messages: Sender<Message>,
    reports: Receiver<Report>,
    /// Dropped with the plugin, which ends the search at once.
    _stop: Sender<()>,
}

impl Threads {
    fn start(network: Arc<dyn Network>, hosts: Vec<String>) -> Self {
        let (messages, inbox) = mpsc::channel();
        let (outbox, reports) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let found = messages.clone();
        let searcher = network.clone();
        std::thread::spawn(move || {
            let mut searching = Searcher::new(hosts);
            loop {
                let (speakers, log) = searching.search(&*searcher);
                if found.send(Message::Found(speakers, log)).is_err() {
                    return;
                }
                match stopped.recv_timeout(SEARCH) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
            }
        });
        std::thread::spawn(move || {
            let mut worker = Worker::new(network);
            loop {
                let now = Instant::now();
                let wait = (worker.next())
                    .map_or(worker::ASK, |next| next.saturating_duration_since(now))
                    .min(worker::ASK);
                match inbox.recv_timeout(wait) {
                    Ok(Message::Command(command)) => worker.handle(command, Instant::now()),
                    Ok(Message::Found(speakers, log)) => {
                        for line in log {
                            if outbox.send(Report::Log(line)).is_err() {
                                return;
                            }
                        }
                        worker.found(speakers);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                worker.ask(Instant::now());
                for report in worker.take_reports() {
                    if outbox.send(report).is_err() {
                        return;
                    }
                }
            }
        });
        Self {
            messages,
            reports,
            _stop: stop,
        }
    }
}

impl Runner for Threads {
    fn send(&mut self, command: Command, _: Instant) {
        // The thread ends only with the plugin.
        let _ = self.messages.send(Message::Command(command));
    }

    fn take(&mut self, _: Instant) -> Vec<Report> {
        self.reports.try_iter().collect()
    }
}

/// The work done when the plugin is polled, at the time the test names.
struct Inline {
    network: Arc<dyn Network>,
    searcher: Searcher,
    worker: Worker,
    next_search: Option<Instant>,
}

impl Runner for Inline {
    fn send(&mut self, command: Command, now: Instant) {
        self.worker.handle(command, now);
    }

    fn take(&mut self, now: Instant) -> Vec<Report> {
        let mut reports = Vec::new();
        if self.next_search.is_none_or(|next| next <= now) {
            self.next_search = Some(now + SEARCH);
            let (speakers, log) = self.searcher.search(&*self.network);
            reports.extend(log.into_iter().map(Report::Log));
            self.worker.found(speakers);
        }
        self.worker.ask(now);
        reports.extend(self.worker.take_reports());
        reports
    }
}

/// The Sonos speakers of the local network, as one output plugin.
pub struct Sonos {
    runner: Box<dyn Runner>,
    host: Box<dyn HostEvents>,
    speakers: Vec<Found>,
    log: Vec<String>,
}

impl Sonos {
    /// The plugin on the local network. `hosts` are addresses of speakers to try besides those that answer a
    /// search, for networks that filter multicast.
    pub fn new(hosts: Vec<String>, host: Box<dyn HostEvents>) -> Self {
        Self::with(Box::new(Threads::start(Arc::new(worker::Lan), hosts)), host)
    }

    /// The plugin on a network of the caller's, worked on only when it is polled: for tests.
    pub fn on(network: Arc<dyn Network>, hosts: Vec<String>, host: Box<dyn HostEvents>) -> Self {
        let worker = Worker::new(network.clone());
        let runner = Inline {
            network,
            searcher: Searcher::new(hosts),
            worker,
            next_search: None,
        };
        Self::with(Box::new(runner), host)
    }

    fn with(runner: Box<dyn Runner>, host: Box<dyn HostEvents>) -> Self {
        Self {
            runner,
            host,
            speakers: Vec::new(),
            log: Vec::new(),
        }
    }

    /// Hands the host what the speakers did since the last call.
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// As [`poll`](Self::poll), at a time the caller names; it matters only for a plugin made with
    /// [`on`](Self::on).
    pub fn poll_at(&mut self, now: Instant) {
        for report in self.runner.take(now) {
            match report {
                Report::Speakers(speakers) => {
                    let before: Vec<String> = self
                        .speakers
                        .iter()
                        .map(|found| device_id(&found.description))
                        .collect();
                    let after: Vec<String> = speakers
                        .iter()
                        .map(|found| device_id(&found.description))
                        .collect();
                    for gone in before.iter().filter(|id| !after.contains(id)) {
                        self.log.push(format!("the Sonos speaker '{gone}' is gone"));
                    }
                    for came in after.iter().filter(|id| !before.contains(id)) {
                        self.log.push(format!("found the Sonos speaker '{came}'"));
                    }
                    self.speakers = speakers;
                    self.host.devices_changed();
                }
                Report::Transport {
                    device,
                    play,
                    state,
                } => self.host.transport_changed(device, play, state),
                Report::Position {
                    device,
                    play,
                    position,
                } => self.host.position_changed(device, play, position),
                Report::Log(line) => self.log.push(line),
            }
        }
    }

    /// What happened that is worth a line in the program's log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    fn known(&self, device: &str) -> Result<(), Error> {
        match self
            .speakers
            .iter()
            .any(|found| device_id(&found.description) == device)
        {
            true => Ok(()),
            false => Err(Error::DeviceGone),
        }
    }
}

impl Output for Sonos {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        let device = |found: &Found| Device {
            id: device_id(&found.description),
            name: found.description.room.clone(),
            accepts: accepted(),
            volume: false,
        };
        Ok(self.speakers.iter().map(device).collect())
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.known(&device)?;
        let PlayableForm::HttpStream(stream) = &request.form else {
            return Err(Error::NotSupported);
        };
        if !stream.url.starts_with("http://") || !plays(&stream.encoding) {
            return Err(Error::NotSupported);
        }
        let command = Command::Play {
            device,
            play: request.play,
            uri: speaker::uri_for(&stream.url, stream.live),
            metadata: speaker::didl(&request.title, stream.live),
        };
        self.runner.send(command, Instant::now());
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        self.runner.send(Command::Stop { device }, Instant::now());
        Ok(())
    }

    /// The volume comes with row C8 of the plan for 0.1; until then a speaker declares none.
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.known(&device)?;
        Err(Error::NotSupported)
    }

    fn set_volume(&mut self, device: String, _: u8) -> Result<(), Error> {
        self.known(&device)?;
        Err(Error::NotSupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(room: &str) -> Description {
        Description {
            udn: "RINCON_000E58A0B1C201400".into(),
            room: room.into(),
            model: "SYMFONISK Bookshelf".into(),
        }
    }

    #[test]
    fn a_speaker_is_named_by_its_room() {
        assert_eq!(device_id(&named("Salon")), "salon");
        assert_eq!(device_id(&named("Pokój Mii")), "pokoj-mii");
        assert_eq!(device_id(&named("  Łazienka (góra) ")), "lazienka-gora");
        assert!(check_host("192.168.1.20").is_ok() && check_host("salon.lan").is_ok());
        for wrong in ["192.168.1.20:1400", "fe80::1", "", "http://salon"] {
            assert!(check_host(wrong).is_err(), "{wrong}");
        }
        assert_eq!(
            device_id(&named("Poko\u{301}j Mii")),
            "pokoj-mii",
            "decomposed"
        );
        assert_eq!(device_id(&named("Kæreste İda")), "kaereste-ida");
        assert_eq!(device_id(&named("Dormitorul Ştefan")), "dormitorul-stefan");
        assert_eq!(device_id(&named("Gyerekszoba Ő")), "gyerekszoba-o");
        assert_eq!(device_id(&named("Źródło Żółwia")), "zrodlo-zolwia");
        assert_eq!(device_id(&named("寝室")), "rincon-000e58a0b1c201400");
    }
}
