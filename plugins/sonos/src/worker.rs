//! The plugin's work with the speakers, away from the node's thread (ADR 0029): it takes commands, asks the
//! speakers that play Jukelet's requests how they are doing, and leaves what it learns as reports.

use crate::http::Failed;
use crate::speaker::{self, Description, PositionInfo};
use crate::topology::Member;
use jukelet_plugin_api::output::{Position, Transport};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a speaker that plays one of Jukelet's requests is asked how it is doing.
pub const ASK: Duration = Duration::from_secs(1);

/// How long a speaker that says it stopped may take to begin the request it was handed before the request is taken
/// for one it cannot play.
pub const OPENING: Duration = Duration::from_secs(5);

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
    /// The speakers of the household the speaker at `host` belongs to, with their groups.
    fn topology(&self, host: &str) -> Result<Vec<Member>, Failed>;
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
    fn topology(&self, host: &str) -> Result<Vec<Member>, Failed> {
        crate::topology::read(host)
    }
}

/// A speaker that was found: its address, its description, and the address of the coordinator of its group, which
/// takes the transport commands for it (its own when it plays alone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub host: String,
    pub description: Description,
    pub coordinator: String,
}

/// How many searches in a row a speaker found before may miss before it is taken for gone: a speaker that is busy
/// or a network that drops a packet is not a speaker that left.
pub const MISSES: u8 = 3;

/// Looks for the speakers of the network, a search at a time, and remembers what it found.
pub struct Searcher {
    hosts: Vec<String>,
    /// What the last search had to say, so that a line is logged when it is new, not at every search.
    said: BTreeSet<String>,
    /// The speakers found before, by UDN, with how many searches in a row missed them.
    known: BTreeMap<String, (Found, u8)>,
}

impl Searcher {
    /// A searcher that also tries `hosts`, addresses of speakers that a search on the network may not find.
    pub fn new(hosts: Vec<String>) -> Self {
        Self {
            hosts,
            said: BTreeSet::new(),
            known: BTreeMap::new(),
        }
    }

    /// Looks for speakers: those that answer a search, those named in the settings and those found before; a
    /// speaker is found if it describes itself. Their zone group state says which speaker coordinates each group and
    /// which play only as a part of another: a room with several speakers, as a stereo pair or a home theatre is, is
    /// one speaker, the one the household shows. Of two speakers that would have one name, the first by UDN is
    /// kept. Returns the speakers and lines for the log.
    pub fn search(&mut self, network: &dyn Network) -> (Vec<Found>, Vec<String>) {
        let mut log = Vec::new();
        let mut candidates: BTreeSet<String> = self.hosts.iter().cloned().collect();
        candidates.extend(self.known.values().map(|(found, _)| found.host.clone()));
        match network.search() {
            Ok(answered) => candidates.extend(answered),
            Err(reason) => log.push(format!("the search for Sonos speakers failed: {reason}")),
        }
        let mut described: BTreeMap<String, (String, Description)> = BTreeMap::new();
        for host in candidates {
            match network.describe(&host) {
                Ok(description) => {
                    described
                        .entry(description.udn.clone())
                        .or_insert((host, description));
                }
                // A speaker named in the settings that does not answer is worth a line; one that was found before
                // and is gone now is said by its leaving.
                Err(Failed(reason)) if self.hosts.contains(&host) => {
                    log.push(format!("no Sonos speaker answers at {reason}"));
                }
                Err(_) => {}
            }
        }
        let members = (described.values()).find_map(|(host, _)| network.topology(host).ok());
        let mut found: Vec<Found> = match members {
            Some(members) => {
                let host_of = |udn: &str| {
                    (members.iter())
                        .find(|member| member.udn == udn)
                        .and_then(|member| member.host.clone())
                };
                let invisible = |udn: &str| {
                    (members.iter()).any(|member| member.udn == udn && member.invisible)
                };
                let coordinator_of = |udn: &str| {
                    (members.iter())
                        .find(|member| member.udn == udn)
                        .and_then(|member| host_of(&member.coordinator))
                };
                (described.into_values())
                    .filter(|(_, description)| !invisible(&description.udn))
                    .map(|(host, description)| Found {
                        coordinator: coordinator_of(&description.udn)
                            .unwrap_or_else(|| host.clone()),
                        host,
                        description,
                    })
                    .collect()
            }
            // Without the groups, each speaker that described itself plays alone.
            None => (described.into_values())
                .map(|(host, description)| Found {
                    coordinator: host.clone(),
                    host,
                    description,
                })
                .collect(),
        };
        found.sort_by(|a, b| a.description.udn.cmp(&b.description.udn));
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        found.retain(|speaker| {
            let name = crate::device_id(&speaker.description);
            match names.get(&name) {
                Some(kept) => {
                    log.push(format!(
                        "the Sonos rooms '{kept}' and '{}' have the same name, '{name}'; only '{kept}' is used",
                        speaker.description.room
                    ));
                    false
                }
                None => {
                    names.insert(name, speaker.description.room.clone());
                    true
                }
            }
        });
        // A speaker found before stays for a few searches that miss it.
        let mut known = BTreeMap::new();
        for speaker in &found {
            known.insert(speaker.description.udn.clone(), (speaker.clone(), 0));
        }
        for (udn, (speaker, missed)) in std::mem::take(&mut self.known) {
            let name = crate::device_id(&speaker.description);
            if !known.contains_key(&udn) && missed + 1 < MISSES && !names.contains_key(&name) {
                names.insert(name, speaker.description.room.clone());
                found.push(speaker.clone());
                known.insert(udn, (speaker, missed + 1));
            }
        }
        self.known = known;
        found.sort_by(|a, b| a.description.udn.cmp(&b.description.udn));
        // What was said at the last search and still holds is not said again.
        let new: Vec<String> = (log.iter())
            .filter(|line| !self.said.contains(*line))
            .cloned()
            .collect();
        self.said = log.into_iter().collect();
        (found, new)
    }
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
    /// When the speaker was handed the request.
    since: Instant,
    /// Whether the speaker has said that it transitions or plays the request: a stop after that is its end.
    moved: bool,
    /// When the speaker is next asked about it.
    next: Instant,
    /// How many questions in a row went unanswered: a speaker that does not answer is said once, and asked more
    /// rarely, so that it does not keep the plugin from its other speakers.
    unanswered: u32,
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
                            since: now,
                            moved: false,
                            next: now,
                            unanswered: 0,
                        };
                        self.active.insert(device, active);
                    }
                    Err(Failed(reason)) => self.ended(device, play, reason),
                }
            }
            // A speaker is told to stop also when no request of Jukelet's is known to play on it: one that took a
            // request after its answer came too late plays it all the same.
            Command::Stop { device } => {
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
            let (state, uri, position) = match answer {
                Ok(answer) => {
                    active.unanswered = 0;
                    active.next = now + ASK;
                    answer
                }
                Err(Failed(reason)) => {
                    active.unanswered += 1;
                    active.next = now + ASK * 2u32.pow(active.unanswered.min(5));
                    if active.unanswered == 1 {
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' does not say how it plays: {reason}"
                        )));
                    }
                    continue;
                }
            };
            let play = active.play;
            // A speaker that was handed something else was given it by someone else: Jukelet's request is over. The
            // first answer may still be about what the speaker did before.
            let own = uri == active.uri;
            if own
                && matches!(
                    state.as_str(),
                    "TRANSITIONING" | "PLAYING" | "PAUSED_PLAYBACK"
                )
            {
                active.moved = true;
            }
            // A speaker that says it stopped before it ever moved may only not have begun: it stopped for good once
            // it moved, or when it has not moved for longer than a stream takes to open.
            let settled = active.moved || now.saturating_duration_since(active.since) >= OPENING;
            let transport = match state.as_str() {
                _ if !own && active.reported.is_some() => Transport::Stopped,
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

    /// Where the transport of a speaker is: the coordinator of its group.
    fn host(&self, device: &str) -> Option<String> {
        self.speakers
            .get(device)
            .map(|found| found.coordinator.clone())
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
