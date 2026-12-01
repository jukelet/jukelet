//! The plugin's work with the speakers, away from the node's thread (ADR 0029): it takes commands, asks the
//! speakers that play Jukelet's requests how they are doing, and leaves what it learns as reports.

use crate::http::Failed;
use crate::speaker::{self, Description, PositionInfo};
use jukelet_plugin_api::output::{Position, Transport};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a speaker that plays one of Jukelet's requests is asked how it is doing.
pub const ASK: Duration = Duration::from_secs(1);

/// What the plugin needs of the network. The plugin uses [`Lan`]; tests put speakers of their own in its place.
pub trait Network: Send + Sync + 'static {
    /// The addresses of the speakers that answer a search.
    fn search(&self) -> Result<BTreeSet<String>, String>;
    fn describe(&self, host: &str) -> Result<Description, Failed>;
    fn play_uri(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed>;
    fn stop(&self, host: &str) -> Result<(), Failed>;
    fn transport_state(&self, host: &str) -> Result<String, Failed>;
    fn current_uri(&self, host: &str) -> Result<String, Failed>;
    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed>;
}

/// The local network, as it is.
pub struct Lan;

impl Network for Lan {
    fn search(&self) -> Result<BTreeSet<String>, String> {
        crate::ssdp::search()
    }
    fn describe(&self, host: &str) -> Result<Description, Failed> {
        speaker::describe(host)
    }
    fn play_uri(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        speaker::play_uri(host, uri, metadata)
    }
    fn stop(&self, host: &str) -> Result<(), Failed> {
        speaker::stop(host)
    }
    fn transport_state(&self, host: &str) -> Result<String, Failed> {
        speaker::transport_state(host)
    }
    fn current_uri(&self, host: &str) -> Result<String, Failed> {
        speaker::current_uri(host)
    }
    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed> {
        speaker::position_info(host)
    }
}

/// A speaker that was found: its address and its description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub host: String,
    pub description: Description,
}

/// Looks for speakers: those that answer a search, those named in the settings, and those found before. A
/// speaker is found if it describes itself; one found under two addresses is kept under the first.
pub fn discover(
    network: &dyn Network,
    hosts: &[String],
    known: &[Found],
) -> (Vec<Found>, Vec<String>) {
    let mut log = Vec::new();
    let mut candidates: BTreeSet<String> = hosts.iter().cloned().collect();
    candidates.extend(known.iter().map(|found| found.host.clone()));
    match network.search() {
        Ok(answered) => candidates.extend(answered),
        Err(reason) => log.push(format!("the search for Sonos speakers failed: {reason}")),
    }
    let mut found: Vec<Found> = Vec::new();
    for host in candidates {
        match network.describe(&host) {
            Ok(description) => {
                if !found
                    .iter()
                    .any(|other| other.description.udn == description.udn)
                {
                    found.push(Found { host, description });
                }
            }
            // A speaker named in the settings that does not answer is worth a line; one that was found before
            // and is gone now is said by its leaving.
            Err(Failed(reason)) if hosts.contains(&host) => {
                log.push(format!("no Sonos speaker answers at {reason}"))
            }
            Err(_) => {}
        }
    }
    found.sort_by(|a, b| a.description.udn.cmp(&b.description.udn));
    (found, log)
}

/// What the plugin is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Play {
        device: String,
        play: u64,
        uri: String,
        metadata: String,
    },
    Stop {
        device: String,
    },
}

/// What the worker learnt, for the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// The speakers that are there now.
    Speakers(Vec<Found>),
    Transport {
        device: String,
        play: u64,
        state: Transport,
    },
    Position {
        device: String,
        play: u64,
        position: Position,
    },
    Log(String),
}

/// A request a speaker was given.
struct Active {
    play: u64,
    /// The URI the speaker was handed; a speaker that plays another has been given something else.
    uri: String,
    reported: Option<Transport>,
    /// How often the speaker was asked about it.
    asked: u32,
    /// When the speaker is next asked about it.
    next: Instant,
    /// Whether the last question went unanswered, so that a speaker that does not answer is said once.
    unanswered: bool,
}

/// The speakers and Jukelet's requests on them.
pub struct Worker {
    network: Arc<dyn Network>,
    speakers: BTreeMap<String, Found>,
    active: BTreeMap<String, Active>,
    reports: Vec<Report>,
}

impl Worker {
    pub fn new(network: Arc<dyn Network>) -> Self {
        Self {
            network,
            speakers: BTreeMap::new(),
            active: BTreeMap::new(),
            reports: Vec::new(),
        }
    }

    /// The speakers that are there now, by the device identifiers the plugin gives them. A request on a speaker
    /// that is gone is over.
    pub fn found(&mut self, found: Vec<Found>) {
        let speakers: BTreeMap<String, Found> = found
            .iter()
            .map(|found| (crate::device_id(&found.description), found.clone()))
            .collect();
        if speakers == self.speakers {
            return;
        }
        let gone: Vec<String> = (self.active.keys())
            .filter(|device| !speakers.contains_key(*device))
            .cloned()
            .collect();
        for device in gone {
            self.end(&device, Transport::Stopped);
        }
        self.speakers = speakers;
        self.reports.push(Report::Speakers(found));
    }

    pub fn handle(&mut self, command: Command, now: Instant) {
        match command {
            Command::Play {
                device,
                play,
                uri,
                metadata,
            } => {
                // What played before is over: of a replaced request only its end is reported.
                if self
                    .active
                    .get(&device)
                    .is_some_and(|active| active.play != play)
                {
                    self.end(&device, Transport::Stopped);
                }
                let Some(host) = self.host(&device) else {
                    return self.ended(device, play, "the speaker is gone".into());
                };
                match self.network.play_uri(&host, &uri, &metadata) {
                    Ok(()) => {
                        let active = Active {
                            play,
                            uri,
                            reported: None,
                            asked: 0,
                            next: now,
                            unanswered: false,
                        };
                        self.active.insert(device, active);
                    }
                    Err(Failed(reason)) => self.ended(device, play, reason),
                }
            }
            Command::Stop { device } => {
                if !self.active.contains_key(&device) {
                    return;
                }
                let Some(host) = self.host(&device) else {
                    return self.end(&device, Transport::Stopped);
                };
                match self.network.stop(&host) {
                    Ok(()) => self.end(&device, Transport::Stopped),
                    Err(Failed(reason)) => {
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' did not stop: {reason}"
                        )));
                    }
                }
            }
        }
    }

    /// Asks the speakers that play Jukelet's requests how they are doing, each once in [`ASK`].
    pub fn ask(&mut self, now: Instant) {
        let due: Vec<String> = (self.active.iter())
            .filter(|(_, active)| active.next <= now)
            .map(|(device, _)| device.clone())
            .collect();
        for device in due {
            let Some(host) = self.host(&device) else {
                continue;
            };
            let answer = self.network.transport_state(&host).and_then(|state| {
                let uri = self.network.current_uri(&host)?;
                let position = self.network.position_info(&host)?;
                Ok((state, uri, position))
            });
            let Some(active) = self.active.get_mut(&device) else {
                continue;
            };
            active.next = now + ASK;
            let (state, uri, position) = match answer {
                Ok(answer) => {
                    active.unanswered = false;
                    answer
                }
                Err(Failed(reason)) => {
                    if !std::mem::replace(&mut active.unanswered, true) {
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' does not say how it plays: {reason}"
                        )));
                    }
                    continue;
                }
            };
            let play = active.play;
            active.asked += 1;
            // A speaker that was handed something else was given it by someone else: Jukelet's request is over.
            let own = uri == active.uri;
            // The first answer after the request may still be about what the speaker did before.
            let settled = active.reported.is_some() || active.asked > 1;
            let transport = match state.as_str() {
                _ if !own && settled => Transport::Stopped,
                "PLAYING" => Transport::Playing,
                "PAUSED_PLAYBACK" => Transport::Paused,
                // A speaker that cannot open a stream stops at once, without having played.
                "STOPPED" | "NO_MEDIA_PRESENT" if settled => Transport::Stopped,
                _ => Transport::Transitioning,
            };
            if transport == Transport::Stopped {
                self.end(&device, Transport::Stopped);
                continue;
            }
            if !own {
                continue;
            }
            if active.reported != Some(transport) {
                active.reported = Some(transport);
                self.reports.push(Report::Transport {
                    device: device.clone(),
                    play,
                    state: transport,
                });
            }
            if transport == Transport::Playing
                && let Some(elapsed_ms) = position.elapsed_ms
            {
                let position = Position {
                    elapsed_ms,
                    duration_ms: position.duration_ms,
                };
                self.reports.push(Report::Position {
                    device,
                    play,
                    position,
                });
            }
        }
    }

    /// When the worker next has something to ask, if it has anything.
    pub fn next(&self) -> Option<Instant> {
        self.active.values().map(|active| active.next).min()
    }

    pub fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    fn host(&self, device: &str) -> Option<String> {
        self.speakers.get(device).map(|found| found.host.clone())
    }

    /// The request on the speaker is over.
    fn end(&mut self, device: &str, state: Transport) {
        if let Some(active) = self.active.remove(device) {
            self.reports.push(Report::Transport {
                device: device.into(),
                play: active.play,
                state,
            });
        }
    }

    /// A request that the speaker did not take: it stopped before it began, and the log says why.
    fn ended(&mut self, device: String, play: u64, reason: String) {
        self.reports.push(Report::Log(format!(
            "the speaker '{device}' did not take the request: {reason}"
        )));
        self.reports.push(Report::Transport {
            device,
            play,
            state: Transport::Stopped,
        });
    }
}
