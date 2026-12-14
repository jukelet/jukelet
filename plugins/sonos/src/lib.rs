//! The Sonos output plugin: Sonos speakers, and the IKEA Symfonisk speakers built on them, on the local network
//! (F-OUT-1, ADR 0029).
//!
//! [`Sonos`] finds the speakers, hands them Jukelet's requests and tells the host what they do. It works with the
//! speakers on threads of its own, so that a call from the host never waits for the network: the program calls
//! [`Sonos::poll`] regularly, on the thread it calls the plugin on, and that is when what the speakers did reaches
//! the host.
//!
//! A speaker is named by its room, as a word (see [`device_id`]). It plays HTTP streams with the scheme `http`: a
//! live one as a radio station, any other as a track. It plays an item of the Spotify service with its own client
//! of the service: the item is put into the speaker's queue in the speaker's form and the queue is played once, in
//! its order, which replaces what the queue held and the play mode the household had set (shuffle, repeat). The
//! account is the one the speaker holds at the service, whoever listens (D88), so the account a request names
//! (contract 0.14) is ignored; the plugin asks the service nothing. A
//! speaker whose household has not added the service refuses the item, and the request ends; a household without
//! the service says so with [`Sonos::without_spotify`], and then no speaker says that it plays such items.

pub mod events;
pub mod http;
mod logged;
pub mod settings;
pub mod speaker;
pub mod ssdp;
pub mod topology;
pub mod worker;
pub mod xml;

pub use settings::{SETTINGS_SCHEMA, SettingsDocument};

use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::naming::device_word;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Device, Output, PlayRequest, Transport,
};
use jukelet_plugin_api::types::{Encoding, Error, PlayableForm};
use speaker::Description;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use worker::{Command, Found, Handed, Network, Report, Searcher, Worker};

/// How often the plugin looks for speakers that came or went.
pub const SEARCH: Duration = Duration::from_secs(60);

/// The containers and codecs a speaker plays (ADR 0029).
pub const CONTAINERS: [&str; 7] = ["adts", "flac", "hls", "mp3", "mp4", "ogg", "wav"];
pub const CODECS: [&str; 6] = ["aac", "alac", "flac", "mp3", "pcm", "vorbis"];

/// The device identifier of a speaker: its room as a word, lower case, letters without their diacritics and
/// anything else a hyphen; the UDN as a word if the room's name gives none.
pub fn device_id(description: &Description) -> String {
    let room = device_word(&description.room);
    if room.is_empty() {
        device_word(&description.udn)
    } else {
        room
    }
}

/// The speakers of the network, found as the plugin finds them, each with its device identifier and its
/// description: for a program that shows a household its speakers before it has an instance of the plugin. It
/// subscribes to no speaker's events and sends none a command: it searches, reads each speaker's description and asks
/// one speaker for the groups, so that a room with several speakers is one. The error says why the search failed
/// where it found none.
pub fn look(network: &dyn worker::Network) -> Result<Vec<(String, Description)>, String> {
    let (found, log) = Searcher::new(Vec::new()).search(network);
    if found.is_empty()
        && let Some(failed) = log.into_iter().next()
    {
        return Err(failed);
    }
    Ok((found.into_iter())
        .map(|speaker| (device_id(&speaker.description), speaker.description))
        .collect())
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

/// What every speaker accepts. A speaker does not say whether its household has added the Spotify service, so the
/// speakers are taken to play the service's items unless the settings say that the household has none (`spotify`);
/// one that cannot refuses the item when it is handed over. A speaker plays the service's items with the account its
/// household added to it, whatever account a request names, so it says that it plays them with an account of
/// its own (contract 0.15).
fn accepted(spotify: bool) -> AcceptedForms {
    let words = |list: &[&str]| list.iter().map(|word| String::from(*word)).collect();
    let services: Vec<String> = match spotify {
        true => vec![speaker::SPOTIFY.into()],
        false => Vec::new(),
    };
    AcceptedForms {
        own_accounts: services.clone(),
        services,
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
    fn send(&mut self, message: Message, now: Instant);
    fn take(&mut self, now: Instant) -> Vec<Report>;
}

/// What reaches the worker.
pub enum Message {
    Command(Command),
    Found(Vec<Found>, Vec<String>),
    /// An event a speaker sent.
    Notified(events::Notified),
    /// The plugin ends.
    End,
}

/// Three threads: one looks for speakers, once in [`SEARCH`] and whenever the groups change; one takes the
/// speakers' events; one sends the commands and asks the speakers that play.
struct Threads {
    messages: Sender<Message>,
    reports: Receiver<Report>,
    /// Wakes the search; with `ended` set it ends the threads.
    wake: Sender<()>,
    ended: Arc<AtomicBool>,
    /// The thread that works, which ends the subscriptions when it ends.
    working: Option<std::thread::JoinHandle<()>>,
}

/// How often the thread that takes events looks whether the plugin has ended.
const LISTEN: Duration = Duration::from_millis(100);

/// How many connections the listener reads at once.
const RECEIVING_AT_ONCE: usize = 8;

/// How long the end of the plugin waits for its speakers to be told that it ends.
const ENDING: Duration = Duration::from_secs(3);

impl Threads {
    fn start(network: Arc<dyn Network>, hosts: Vec<String>, detailed: Arc<AtomicBool>) -> Self {
        let (messages, inbox) = mpsc::channel();
        let (outbox, reports) = mpsc::channel();
        let (wake, woken) = mpsc::channel::<()>();
        let ended = Arc::new(AtomicBool::new(false));
        let found = messages.clone();
        let searcher = network.clone();
        let searching_ended = ended.clone();
        std::thread::spawn(move || {
            let mut searching = Searcher::new(hosts);
            loop {
                let (speakers, log) = searching.search(&*searcher);
                if found.send(Message::Found(speakers, log)).is_err() {
                    return;
                }
                // Woken early when the groups changed, or when the plugin ends; one search answers every wake
                // that came meanwhile.
                let _ = woken.recv_timeout(SEARCH);
                while woken.try_recv().is_ok() {}
                if searching_ended.load(Ordering::Relaxed) {
                    return;
                }
            }
        });
        // Without a listener the speakers are only asked; the log says so.
        let listener = events::listen().and_then(|listener| {
            let port = listener
                .local_addr()
                .map_err(|error| error.to_string())?
                .port();
            listener
                .set_nonblocking(true)
                .map_err(|error| error.to_string())?;
            Ok((listener, port))
        });
        let port = match listener {
            Ok((listener, port)) => {
                let notified = messages.clone();
                let listening_ended = ended.clone();
                let receiving = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                std::thread::spawn(move || {
                    while !listening_ended.load(Ordering::Relaxed) {
                        match listener.accept() {
                            // Each connection is read on a thread of its own, so that one that is slow does not hold
                            // the others; past a few at once, more are closed unread.
                            Ok((stream, from)) => {
                                if receiving.load(Ordering::Relaxed) >= RECEIVING_AT_ONCE {
                                    continue;
                                }
                                receiving.fetch_add(1, Ordering::Relaxed);
                                let notified = notified.clone();
                                let receiving = receiving.clone();
                                std::thread::spawn(move || {
                                    let _ = stream.set_nonblocking(false);
                                    if let Some(event) = events::receive(stream, from) {
                                        let _ = notified.send(Message::Notified(event));
                                    }
                                    receiving.fetch_sub(1, Ordering::Relaxed);
                                });
                            }
                            Err(_) => std::thread::sleep(LISTEN),
                        }
                    }
                });
                Some(port)
            }
            Err(reason) => {
                let _ = outbox.send(Report::Log(format!(
                    "{reason}; the speakers are asked instead"
                )));
                None
            }
        };
        let waker = wake.clone();
        let working_ended = ended.clone();
        let working = std::thread::spawn(move || {
            let mut worker = Worker::logging(network, port, detailed);
            'work: while !working_ended.load(Ordering::Relaxed) {
                let now = Instant::now();
                let wait = (worker.next())
                    .map_or(worker::ASK, |next| next.saturating_duration_since(now))
                    .min(worker::ASK);
                match inbox.recv_timeout(wait) {
                    Ok(message) => deliver(&mut worker, message, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                let now = Instant::now();
                worker.ask(now);
                worker.tend(now);
                if worker.take_regrouped() {
                    let _ = waker.send(());
                }
                for report in worker.take_reports() {
                    if outbox.send(report).is_err() {
                        break 'work;
                    }
                }
            }
            worker.unsubscribe_all();
        });
        Self {
            messages,
            reports,
            wake,
            ended,
            working: Some(working),
        }
    }
}

/// The plugin ends: its threads are told, and the one that works is given a moment to end the subscriptions, so that
/// no speaker goes on sending events to a closed port.
impl Drop for Threads {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
        let _ = self.wake.send(());
        let _ = self.messages.send(Message::End);
        let until = Instant::now() + ENDING;
        if let Some(working) = self.working.take() {
            while !working.is_finished() && Instant::now() < until {
                std::thread::sleep(LISTEN);
            }
            if working.is_finished() {
                let _ = working.join();
            }
        }
    }
}

/// Hands the worker what reached it.
fn deliver(worker: &mut Worker, message: Message, now: Instant) {
    match message {
        Message::Command(command) => worker.handle(command, now),
        Message::Found(speakers, log) => {
            worker.log(log);
            worker.found(speakers);
        }
        Message::Notified(event) => worker.notified(event, now),
        // The loop that works looks at the end of the plugin itself.
        Message::End => {}
    }
}

impl Runner for Threads {
    fn send(&mut self, message: Message, _: Instant) {
        // The threads end only with the plugin.
        let _ = self.messages.send(message);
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
    /// The time the test named at the last poll: what the plugin is asked between two polls is done then, so that
    /// a test's time and the clock are not mixed.
    polled: Option<Instant>,
}

impl Runner for Inline {
    fn send(&mut self, message: Message, now: Instant) {
        let now = self.polled.map_or(now, |polled| polled.max(now));
        deliver(&mut self.worker, message, now);
    }

    fn take(&mut self, now: Instant) -> Vec<Report> {
        self.polled = Some(now);
        if self.worker.take_regrouped() || self.next_search.is_none_or(|next| next <= now) {
            self.next_search = Some(now + SEARCH);
            let (speakers, log) = self.searcher.search(&*self.network);
            self.worker.log(log);
            self.worker.found(speakers);
        }
        self.worker.ask(now);
        self.worker.tend(now);
        self.worker.take_reports()
    }
}

/// The Sonos speakers of the local network, as one output plugin.
pub struct Sonos {
    runner: Box<dyn Runner>,
    host: Box<dyn HostEvents>,
    speakers: Vec<Found>,
    /// The volume each speaker last said.
    volumes: BTreeMap<String, u8>,
    /// Whether each speaker last made a request of Jukelet's, or what someone else plays, audible as playing or as
    /// paused; a speaker that transitions in between keeps what it was, as the core does.
    audible: BTreeMap<String, Transport>,
    /// The speakers told to play, pause or go on whose worker has not yet taken the command. What it says meanwhile
    /// of what someone else plays there was learnt before the command, and is passed over: once a request starts it
    /// would show the other's playback again after the request's end, and after a pause it would not answer it
    /// (contract 0.12). That it is over is said all the same. Counted, as a later command may be sent before the
    /// worker took an earlier one.
    waiting: BTreeMap<String, usize>,
    /// The speakers the host called for: its outputs, of which alone what someone else plays is watched.
    named: BTreeSet<String>,
    log: Vec<String>,
    /// Whether the log has the lines of its detailed level: each command sent to a speaker and each change seen
    /// when asking one (NF-OBS-2).
    detailed: Arc<AtomicBool>,
    /// Whether the household's speakers play items of the Spotify service.
    spotify: bool,
}

impl Sonos {
    /// The plugin on the local network. `hosts` are addresses of speakers to try besides those that answer a
    /// search, for networks that filter multicast.
    pub fn new(hosts: Vec<String>, host: Box<dyn HostEvents>) -> Self {
        let detailed = Arc::new(AtomicBool::new(false));
        let threads = Threads::start(Arc::new(worker::Lan), hosts, detailed.clone());
        Self::with_detail(Box::new(threads), host, detailed)
    }

    /// The plugin on a network of the caller's, worked on only when it is polled: for tests. Events reach it through
    /// [`deliver`](Self::deliver), as if a listener at `listener` had taken them.
    pub fn on(
        network: Arc<dyn Network>,
        hosts: Vec<String>,
        listener: Option<u16>,
        host: Box<dyn HostEvents>,
    ) -> Self {
        let detailed = Arc::new(AtomicBool::new(false));
        let worker = Worker::logging(network.clone(), listener, detailed.clone());
        let runner = Inline {
            network,
            searcher: Searcher::new(hosts),
            worker,
            next_search: None,
            polled: None,
        };
        Self::with_detail(Box::new(runner), host, detailed)
    }

    /// Hands the plugin an event, as its listener does.
    pub fn deliver(&mut self, event: events::Notified) {
        self.runner.send(Message::Notified(event), Instant::now());
    }

    #[cfg(test)]
    fn with(runner: Box<dyn Runner>, host: Box<dyn HostEvents>) -> Self {
        Self::with_detail(runner, host, Arc::default())
    }

    /// As [`with`](Self::with), with the switch of the detailed level that the runner's worker reads.
    fn with_detail(
        runner: Box<dyn Runner>,
        host: Box<dyn HostEvents>,
        detailed: Arc<AtomicBool>,
    ) -> Self {
        Self {
            runner,
            volumes: BTreeMap::new(),
            audible: BTreeMap::new(),
            waiting: BTreeMap::new(),
            named: BTreeSet::new(),
            host,
            speakers: Vec::new(),
            log: Vec::new(),
            detailed,
            spotify: true,
        }
    }

    /// The plugin for a household whose speakers have no Spotify service: no speaker says that it plays the
    /// service's items, and none is handed one.
    #[must_use]
    pub fn without_spotify(mut self) -> Self {
        self.spotify = false;
        self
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
                } => {
                    match state {
                        Transport::Playing | Transport::Paused => {
                            self.audible.insert(device.clone(), state);
                        }
                        Transport::Stopped => {
                            self.audible.remove(&device);
                        }
                        Transport::Transitioning => {}
                    }
                    self.host.transport_changed(device, play, state);
                }
                Report::Position {
                    device,
                    play,
                    position,
                } => self.host.position_changed(device, play, position),
                Report::Metadata {
                    device,
                    play,
                    metadata,
                } => self.host.metadata_changed(device, play, metadata),
                Report::Volume { device, percent } => {
                    self.volumes.insert(device.clone(), percent);
                    self.host.volume_changed(device, percent);
                }
                // What someone else plays may be paused and go on as a request of Jukelet's (D196).
                // Its end is news whenever it was learnt: kept back, a pause in flight would find nothing to pause,
                // and the host would show it for good.
                Report::Foreign {
                    device,
                    playing: Some(_),
                } if self.waiting.contains_key(&device) => {}
                Report::Foreign { device, playing } => {
                    match playing.as_ref().map(|foreign| foreign.state) {
                        Some(state @ (Transport::Playing | Transport::Paused)) => {
                            self.audible.insert(device.clone(), state);
                        }
                        _ => {
                            self.audible.remove(&device);
                        }
                    }
                    self.host.foreign_changed(device, playing);
                }
                Report::Took { device } => {
                    if let Some(count) = self.waiting.get_mut(&device) {
                        *count -= 1;
                        if *count == 0 {
                            self.waiting.remove(&device);
                        }
                    }
                }
                Report::Log(line) => self.log.push(line),
                Report::Detail(line) if self.detailed.load(Ordering::Relaxed) => {
                    self.log.push(line)
                }
                Report::Detail(_) => {}
            }
        }
    }

    /// Puts the lines of the log's detailed level into [`take_log`](Self::take_log) from now on, or leaves them out,
    /// as the plugin does unless told: each command sent to a speaker with its answer, and each change in what asking
    /// a speaker returns (NF-OBS-2).
    pub fn log_in_detail(&mut self, detailed: bool) {
        self.detailed.store(detailed, Ordering::Relaxed);
    }

    /// What happened that is worth a line in the program's log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// The host called for the speaker, which is then one of its outputs. The contract names no outputs to a plugin;
    /// Jukelet's host asks the volume of each output as it attaches it, and calls for an output only. What someone
    /// else plays on a speaker the host never called for is not watched, so that the speakers of a household that
    /// are no outputs of the node are not asked about it.
    fn name(&mut self, device: &str) {
        if self.named.insert(device.into()) {
            let command = Command::Name {
                device: device.into(),
            };
            self.runner.send(Message::Command(command), Instant::now());
        }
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
            accepts: accepted(self.spotify),
            volume: true,
            // The core plays a clip as a request, which the speaker fetches from the node. Its own announcement
            // (`audioClip`) waits for D40.
            announce: AnnounceStrategies {
                pause_resume: true,
                when_silent: true,
                ..AnnounceStrategies::default()
            },
            // The plugin reports no groups yet: a speaker names no coordinator and joins and leaves nothing
            // (`not-supported`). It reads the groups only to send a speaker's commands to the coordinator of its
            // group, and reports what comes of them for the speaker it was asked for (ADR 0029); so to the host each
            // speaker is a device of its own, as before. Of speakers grouped in the Sonos app this falls short of
            // contract 0.16, which has a member name its coordinator and leave the reports of what the group plays
            // to the coordinator.
            grouping: false,
            coordinator: None,
        };
        Ok(self.speakers.iter().map(device).collect())
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.known(&device)?;
        self.name(&device);
        let (handed, start_ms) = match &request.form {
            PlayableForm::HttpStream(stream)
                if stream.url.starts_with("http://") && plays(&stream.encoding) =>
            {
                let handed = Handed::Stream {
                    uri: speaker::uri_for(&stream.url, stream.live),
                    metadata: speaker::didl(&request.title, stream.live),
                };
                // A live stream has no point to move to.
                (handed, if stream.live { 0 } else { request.start_ms })
            }
            // What the speaker takes of the service is decided here, whatever its type of the service is.
            PlayableForm::ServiceUri(item)
                if self.spotify
                    && item.service == speaker::SPOTIFY
                    && speaker::spotify_item(&item.uri, speaker::SPOTIFY_TYPE, "").is_some() =>
            {
                let handed = Handed::Spotify {
                    uri: item.uri.clone(),
                };
                (handed, request.start_ms)
            }
            _ => return Err(Error::NotSupported),
        };
        *self.waiting.entry(device.clone()).or_default() += 1;
        let command = Command::Play {
            device,
            play: request.play,
            handed,
            title: request.title,
            start_ms,
        };
        self.runner.send(Message::Command(command), Instant::now());
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        self.name(&device);
        self.runner
            .send(Message::Command(Command::Stop { device }), Instant::now());
        Ok(())
    }

    /// The speaker is told to pause a moment later, and says that it paused.
    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        self.name(&device);
        if self.audible.get(&device) != Some(&Transport::Playing) {
            return Err(Error::NotPlayable(
                "the speaker plays nothing to pause".into(),
            ));
        }
        // Until the speaker says what came of it, another pause or going on would ask again.
        self.audible.remove(&device);
        *self.waiting.entry(device.clone()).or_default() += 1;
        self.runner
            .send(Message::Command(Command::Pause { device }), Instant::now());
        Ok(())
    }

    /// The speaker is told to go on a moment later, and says that it plays.
    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.known(&device)?;
        self.name(&device);
        if self.audible.get(&device) != Some(&Transport::Paused) {
            return Err(Error::NotPlayable("the speaker has nothing paused".into()));
        }
        self.audible.remove(&device);
        *self.waiting.entry(device.clone()).or_default() += 1;
        self.runner
            .send(Message::Command(Command::Resume { device }), Instant::now());
        Ok(())
    }

    /// The volume the speaker last said; a speaker found a moment ago may not have said it yet.
    fn volume(&mut self, device: String) -> Result<u8, Error> {
        self.known(&device)?;
        self.name(&device);
        (self.volumes.get(&device).copied())
            .ok_or_else(|| Error::Unreachable("the speaker has not said its volume yet".into()))
    }

    /// The speaker takes the volume a moment later and says what it took.
    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        self.known(&device)?;
        self.name(&device);
        let command = Command::SetVolume {
            device,
            percent: percent.min(100),
        };
        self.runner.send(Message::Command(command), Instant::now());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_plugin_api::output::{Foreign, NowPlaying};

    fn named(room: &str) -> Description {
        Description {
            udn: "RINCON_000E58A0B1C201400".into(),
            room: room.into(),
            model: "SYMFONISK Bookshelf".into(),
        }
    }

    #[test]
    fn a_speaker_is_named_by_its_room() {
        assert_eq!(device_id(&named("Speaker A")), "speaker-a");
        assert_eq!(device_id(&named("Pokój Mii")), "pokoj-mii");
        assert_eq!(device_id(&named("  Łazienka (góra) ")), "lazienka-gora");
        assert!(check_host("192.0.2.20").is_ok() && check_host("speaker-a.lan").is_ok());
        for wrong in ["192.0.2.20:1400", "fe80::1", "", "http://speaker-a"] {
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

    /// A worker on a thread of its own, as [`Threads`] runs it: what it reports reaches the plugin in the order the
    /// worker said it, and the plugin's commands reach the worker only after what it said before them.
    #[derive(Default)]
    struct Scripted {
        said: std::rc::Rc<std::cell::RefCell<Vec<Report>>>,
        sent: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    }

    impl Runner for Scripted {
        fn send(&mut self, message: Message, _: Instant) {
            if let Message::Command(Command::Play { device, .. } | Command::Pause { device }) =
                message
            {
                self.sent.borrow_mut().push(device);
            }
        }

        fn take(&mut self, _: Instant) -> Vec<Report> {
            std::mem::take(&mut self.said.borrow_mut())
        }
    }

    fn playing_elsewhere(state: Transport) -> Report {
        Report::Foreign {
            device: "speaker-a".into(),
            playing: Some(Foreign {
                state,
                metadata: NowPlaying::default(),
                position: None,
            }),
        }
    }

    /// What the worker said of someone else's playback before it took a command to play or to pause is passed over:
    /// after the request it would show the other's playback again, and it would come before the pause's answer
    /// (contract 0.12). What it says after it took the command is the host's.
    #[test]
    fn what_was_said_of_someone_else_before_a_command_was_taken_is_passed_over() {
        let runner = Scripted::default();
        let (said, sent) = (runner.said.clone(), runner.sent.clone());
        let host = jukelet_sdk::Recorder::new();
        let mut plugin = Sonos::with(Box::new(runner), Box::new(host.clone()));
        let speaker = Found {
            host: "192.0.2.38".into(),
            description: named("Speaker A"),
            coordinator: "192.0.2.38".into(),
            coordinator_udn: "RINCON_000E58A0B1C201400".into(),
        };
        said.borrow_mut().push(Report::Speakers(vec![speaker]));
        said.borrow_mut()
            .push(playing_elsewhere(Transport::Playing));
        plugin.poll_at(Instant::now());
        host.take();

        // Paused: a report of the speaker playing, learnt before the worker took the pause, comes first.
        plugin.pause("speaker-a".into()).unwrap();
        said.borrow_mut().extend([
            playing_elsewhere(Transport::Playing),
            Report::Took {
                device: "speaker-a".into(),
            },
            playing_elsewhere(Transport::Playing),
        ]);
        plugin.poll_at(Instant::now());
        let states: Vec<Option<Transport>> = (host.take().into_iter())
            .filter_map(|reported| match reported {
                jukelet_sdk::Reported::ForeignChanged { playing, .. } => {
                    Some(playing.map(|foreign| foreign.state))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            states,
            [Some(Transport::Playing)],
            "only the answer, a refusal"
        );

        // A request: what was learnt before it is passed over, and what comes after its end is said.
        plugin
            .play(
                "speaker-a".into(),
                PlayRequest {
                    play: 1,
                    form: PlayableForm::HttpStream(jukelet_plugin_api::types::HttpStream {
                        url: "http://192.0.2.1/stream.mp3".into(),
                        encoding: Encoding {
                            container: Some("mp3".into()),
                            codec: Some("mp3".into()),
                        },
                        live: false,
                    }),
                    title: "A story".into(),
                    start_ms: 0,
                    account: None,
                },
            )
            .unwrap();
        said.borrow_mut().extend([
            playing_elsewhere(Transport::Playing),
            Report::Took {
                device: "speaker-a".into(),
            },
            Report::Transport {
                device: "speaker-a".into(),
                play: 1,
                state: Transport::Stopped,
            },
            playing_elsewhere(Transport::Playing),
        ]);
        plugin.poll_at(Instant::now());
        let reported = host.take();
        assert!(
            matches!(
                reported.as_slice(),
                [
                    jukelet_sdk::Reported::TransportChanged { .. },
                    jukelet_sdk::Reported::ForeignChanged { .. }
                ]
            ),
            "{reported:?}"
        );
        assert_eq!(*sent.borrow(), ["speaker-a", "speaker-a"]);
    }

    /// The end of what someone else plays, learnt before the worker took a pause, is said: kept back, the host would
    /// show it for good, as the worker then has nothing to pause (found by the second reading of row D4).
    #[test]
    fn the_end_of_someone_else_s_playback_learnt_before_a_pause_is_said() {
        let runner = Scripted::default();
        let said = runner.said.clone();
        let host = jukelet_sdk::Recorder::new();
        let mut plugin = Sonos::with(Box::new(runner), Box::new(host.clone()));
        let speaker = Found {
            host: "192.0.2.38".into(),
            description: named("Speaker A"),
            coordinator: "192.0.2.38".into(),
            coordinator_udn: "RINCON_000E58A0B1C201400".into(),
        };
        said.borrow_mut().push(Report::Speakers(vec![speaker]));
        said.borrow_mut()
            .push(playing_elsewhere(Transport::Playing));
        plugin.poll_at(Instant::now());
        host.take();
        plugin.pause("speaker-a".into()).unwrap();
        said.borrow_mut().extend([
            Report::Foreign {
                device: "speaker-a".into(),
                playing: None,
            },
            Report::Took {
                device: "speaker-a".into(),
            },
        ]);
        plugin.poll_at(Instant::now());
        assert_eq!(
            host.take(),
            [jukelet_sdk::Reported::ForeignChanged {
                device: "speaker-a".into(),
                playing: None
            }]
        );
    }

    /// Two commands sent before the worker took the first: what the worker says of someone else between taking the
    /// one and the other was learnt before the second, and is passed over too (found by the third reading of row
    /// D4).
    #[test]
    fn what_was_said_of_someone_else_while_a_second_command_waits_is_passed_over() {
        let runner = Scripted::default();
        let said = runner.said.clone();
        let host = jukelet_sdk::Recorder::new();
        let mut plugin = Sonos::with(Box::new(runner), Box::new(host.clone()));
        let speaker = Found {
            host: "192.0.2.38".into(),
            description: named("Speaker A"),
            coordinator: "192.0.2.38".into(),
            coordinator_udn: "RINCON_000E58A0B1C201400".into(),
        };
        said.borrow_mut().push(Report::Speakers(vec![speaker]));
        plugin.poll_at(Instant::now());
        host.take();
        let request = |play| PlayRequest {
            play,
            form: PlayableForm::HttpStream(jukelet_plugin_api::types::HttpStream {
                url: "http://192.0.2.1/stream.mp3".into(),
                encoding: Encoding {
                    container: Some("mp3".into()),
                    codec: Some("mp3".into()),
                },
                live: false,
            }),
            title: "A story".into(),
            start_ms: 0,
            account: None,
        };
        plugin.play("speaker-a".into(), request(1)).unwrap();
        plugin.play("speaker-a".into(), request(2)).unwrap();
        let took = || Report::Took {
            device: "speaker-a".into(),
        };
        said.borrow_mut()
            .extend([took(), playing_elsewhere(Transport::Playing)]);
        plugin.poll_at(Instant::now());
        assert_eq!(host.take(), [], "learnt before the second request");
        said.borrow_mut()
            .extend([took(), playing_elsewhere(Transport::Playing)]);
        plugin.poll_at(Instant::now());
        assert!(
            matches!(
                host.take().as_slice(),
                [jukelet_sdk::Reported::ForeignChanged {
                    playing: Some(_),
                    ..
                }]
            ),
            "said once both were taken"
        );
    }
}
