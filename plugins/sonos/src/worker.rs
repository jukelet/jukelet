//! The plugin's work with the speakers, away from the node's thread (ADR 0029): it takes commands, asks the
//! speakers that play Jukelet's requests how they are doing, watches what someone else plays on a speaker once it
//! knows of it, and leaves what it learns as reports.

use crate::events::{self, Granted, Notified, Service};
use crate::http::Failed;
use crate::speaker::{self, Description, PositionInfo};
use crate::topology::Member;
use jukelet_plugin_api::output::{Foreign, NowPlaying, Position, Transport};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a speaker that plays one of Jukelet's requests is asked how it is doing.
pub const ASK: Duration = Duration::from_secs(1);

/// How long a speaker that says it stopped may take to begin the request it was handed before the request is taken
/// for one it cannot play.
pub const OPENING: Duration = Duration::from_secs(5);

/// How many answers after Jukelet paused a radio station, or went on with it, may still say what the speaker did
/// before: an answer asked at the moment of the change. A speaker stops a station within half a second of `Pause`.
const CHANGING: u8 = 2;

/// How often a speaker's volume is asked, in case an event that changed it was lost or never came.
pub const VOLUME_ASK: Duration = Duration::from_secs(30);

/// How long after a subscription that a speaker refused it is asked for again.
pub const SUBSCRIBE_AGAIN: Duration = Duration::from_secs(60);

/// How long a speaker's answer that it offers no Spotify service is kept before it is asked again, at the next item
/// of the service. A household may add the service while the node runs, and whoever added it tries a press again
/// within minutes; asking costs one short call at a press, and a speaker without the service is handed nothing
/// meanwhile.
pub const NO_SPOTIFY_KEPT: Duration = Duration::from_secs(60);

/// What the plugin needs of the network. The plugin uses [`Lan`]; tests put speakers of their own in its place.
pub trait Network: Send + Sync + 'static {
    /// The addresses of the speakers that answer a search.
    fn search(&self) -> Result<BTreeSet<String>, String>;
    fn describe(&self, host: &str) -> Result<Description, Failed>;
    fn play_uri(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed>;
    fn empty_queue(&self, host: &str) -> Result<(), Failed>;
    /// Puts an item of a service at the end of the queue of the speaker at `host`.
    fn enqueue(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed>;
    /// Points the transport of the speaker at `host`, whose UDN is `udn`, at the first entry of its own queue.
    fn point_at_queue(&self, host: &str, udn: &str) -> Result<(), Failed>;
    fn set_play_mode(&self, host: &str, mode: &str) -> Result<(), Failed>;
    /// The type the speaker has for the Spotify service; none when it offers no such service.
    fn spotify_type(&self, host: &str) -> Result<Option<u32>, Failed>;
    fn stop(&self, host: &str) -> Result<(), Failed>;
    fn pause(&self, host: &str) -> Result<(), Failed>;
    fn resume(&self, host: &str) -> Result<(), Failed>;
    fn seek(&self, host: &str, ms: u64) -> Result<(), Failed>;
    fn transport_state(&self, host: &str) -> Result<String, Failed>;
    fn current_uri(&self, host: &str) -> Result<String, Failed>;
    fn position_info(&self, host: &str) -> Result<PositionInfo, Failed>;
    /// The speakers of the household the speaker at `host` belongs to, with their groups.
    fn topology(&self, host: &str) -> Result<Vec<Member>, Failed>;
    fn volume(&self, host: &str) -> Result<u8, Failed>;
    fn set_volume(&self, host: &str, percent: u8) -> Result<(), Failed>;
    /// Subscribes to the events of a service, or renews the subscription `sid`.
    fn subscribe(
        &self,
        host: &str,
        service: Service,
        callback: &str,
        sid: Option<&str>,
    ) -> Result<Granted, Failed>;
    fn unsubscribe(&self, host: &str, service: Service, sid: &str);
    /// The address of this machine that the speaker at `host` reaches it at.
    fn own_address(&self, host: &str) -> Option<IpAddr>;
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
    fn empty_queue(&self, host: &str) -> Result<(), Failed> {
        speaker::empty_queue(host)
    }
    fn enqueue(&self, host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
        speaker::enqueue(host, uri, metadata)
    }
    fn point_at_queue(&self, host: &str, udn: &str) -> Result<(), Failed> {
        speaker::point_at_queue(host, udn)
    }
    fn set_play_mode(&self, host: &str, mode: &str) -> Result<(), Failed> {
        speaker::set_play_mode(host, mode)
    }
    fn spotify_type(&self, host: &str) -> Result<Option<u32>, Failed> {
        speaker::spotify_type(host)
    }
    fn stop(&self, host: &str) -> Result<(), Failed> {
        speaker::stop(host)
    }
    fn pause(&self, host: &str) -> Result<(), Failed> {
        speaker::pause(host)
    }
    fn seek(&self, host: &str, ms: u64) -> Result<(), Failed> {
        speaker::seek(host, ms)
    }
    fn resume(&self, host: &str) -> Result<(), Failed> {
        speaker::resume(host)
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
    fn volume(&self, host: &str) -> Result<u8, Failed> {
        speaker::volume(host)
    }
    fn set_volume(&self, host: &str, percent: u8) -> Result<(), Failed> {
        speaker::set_volume(host, percent)
    }
    fn subscribe(
        &self,
        host: &str,
        service: Service,
        callback: &str,
        sid: Option<&str>,
    ) -> Result<Granted, Failed> {
        events::subscribe(host, service, callback, sid)
    }
    fn unsubscribe(&self, host: &str, service: Service, sid: &str) {
        events::unsubscribe(host, service, sid);
    }
    fn own_address(&self, host: &str) -> Option<IpAddr> {
        events::own_address_towards(host)
    }
}

/// A speaker that was found: its address, its description, and the address of the coordinator of its group, which
/// takes the transport commands for it (its own when it plays alone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub host: String,
    pub description: Description,
    pub coordinator: String,
    /// The UDN of that coordinator, whose queue the group plays; the speaker's own when it plays alone.
    pub coordinator_udn: String,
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
                Err(Failed { reason, .. }) if self.hosts.contains(&host) => {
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
                // A coordinator whose address the household does not say is not one to send commands to: the
                // speaker is then taken to play alone.
                let coordinator_of = |udn: &str| {
                    let member = members.iter().find(|member| member.udn == udn)?;
                    Some((host_of(&member.coordinator)?, member.coordinator.clone()))
                };
                (described.into_values())
                    .filter(|(_, description)| !invisible(&description.udn))
                    .map(|(host, description)| {
                        let (coordinator, coordinator_udn) = coordinator_of(&description.udn)
                            .unwrap_or_else(|| (host.clone(), description.udn.clone()));
                        Found {
                            coordinator,
                            coordinator_udn,
                            host,
                            description,
                        }
                    })
                    .collect()
            }
            // Without the groups, each speaker that described itself plays alone.
            None => (described.into_values())
                .map(|(host, description)| Found {
                    coordinator: host.clone(),
                    coordinator_udn: description.udn.clone(),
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

/// A hand-over that failed, and whether it got as far as emptying the speaker's queue: until then nothing of
/// what the speaker plays was changed.
struct Unhanded {
    failed: Failed,
    emptied: bool,
}

/// What a speaker is handed to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handed {
    /// A stream at a URI the speaker fetches, with its DIDL-Lite metadata.
    Stream { uri: String, metadata: String },
    /// An item of the Spotify service, by the service's own URI. The speaker plays it with its own client of the
    /// service and the account it holds there: it is put into the speaker's queue and the queue is played.
    Spotify { uri: String },
}

/// What the plugin is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Play {
        device: String,
        play: u64,
        handed: Handed,
        /// The item's title, which the speaker says back until a station names what it plays.
        title: String,
        /// Where to start, in milliseconds; 0 from the beginning.
        start_ms: u64,
    },
    Stop {
        device: String,
    },
    Pause {
        device: String,
    },
    Resume {
        device: String,
    },
    SetVolume {
        device: String,
        percent: u8,
    },
    /// The host called for the speaker: it is an output of the host's.
    Name {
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
    Metadata {
        device: String,
        play: u64,
        metadata: NowPlaying,
    },
    Volume {
        device: String,
        percent: u8,
    },
    /// What someone else plays on the speaker; none once it is over (contract 0.12).
    Foreign {
        device: String,
        playing: Option<Foreign>,
    },
    /// The worker took a command to play, pause or go on on the speaker: what it says of the speaker after this was
    /// learnt after the command.
    Took {
        device: String,
    },
    Log(String),
    /// A line of the log's detailed level, which the plugin passes on only when asked.
    Detail(String),
}

/// A request a speaker was given.
struct Active {
    play: u64,
    /// The URI the speaker's transport was handed: a stream's, or that of the speaker's queue. A speaker that
    /// plays another has been given something else.
    uri: String,
    /// What the URI of the track the speaker plays contains, for one item of a service in its queue: a queue that
    /// plays another track was filled by someone else.
    track: Option<String>,
    /// What was handed over, to hand it over once more.
    handed: Handed,
    /// Whether the request was handed over a second time already.
    again: bool,
    reported: Option<Transport>,
    /// When the speaker was handed the request.
    since: Instant,
    /// Whether the speaker has said that it transitions or plays the request: a stop after that is its end.
    moved: bool,
    /// Whether the speaker has said that it plays the request, or holds it paused: until then it has not begun it.
    begun: bool,
    /// Whether the speaker answered since it was handed the request, and whether its last answer was of something
    /// else than the request.
    answered: bool,
    elsewhere: bool,
    /// When the speaker is next asked about it.
    next: Instant,
    /// How many questions in a row went unanswered: a speaker that does not answer is said once, and asked more
    /// rarely, so that it does not keep the plugin from its other speakers.
    unanswered: u32,
    /// The item's title as it was handed over, and what the speaker last said it plays.
    title: String,
    metadata: Option<NowPlaying>,
    /// A radio station Jukelet paused or went on with, and how many answers the speaker gave since.
    station: Option<(Station, u8)>,
    /// Where the request is to start, until the speaker has moved there, and how often it refused: a speaker starts
    /// what it is handed at the beginning, and takes a seek only once it plays, and may still refuse it while it fills
    /// its buffer.
    seek: Option<(u64, u8)>,
}

/// How often a speaker that plays is asked to move to where a request starts before it is left to play from the
/// beginning (found by the review of D2: a speaker may refuse a seek with 701 while it buffers a stream).
const SEEKS: u8 = 3;

/// What Jukelet asked of a radio station the speaker plays. A speaker told to pause a station stops it instead,
/// keeping its URI, and `Play` opens the stream again; so its `STOPPED` is a pause while Jukelet holds the station.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Station {
    Paused,
    GoingOn,
}

/// What someone else plays on a group of speakers that plays no request of Jukelet's (F-SES-8), watched once for the
/// group at its coordinator, which plays for all of it. The plugin learns of it when a speaker is taken from a request
/// of Jukelet's, or from an event of the coordinator; it then asks the coordinator each second while it plays, for
/// where it is, until what it plays is over or Jukelet plays there again. While it is paused the coordinator's events
/// say when it changes, and one that sends none is asked once in [`SUBSCRIBE_AGAIN`]. A speaker that sends no events
/// is not watched until it is taken from a request: of such a speaker the plugin cannot tell.
struct Watched {
    /// The speakers of the group that are watched, with what the host was last told of each; none before it was told.
    told: BTreeMap<String, Option<Foreign>>,
    /// What the coordinator last answered.
    reported: Option<Foreign>,
    /// The URI the speaker plays it from, and that of the track in its queue, as last answered.
    uri: Option<String>,
    track_uri: Option<String>,
    /// When the coordinator is next asked; none while it is paused and its events say when that changes.
    next: Option<Instant>,
    unanswered: u32,
    /// What Jukelet last asked of it, pause or go on, and how many answers the speaker gave since.
    asked: Option<(Transport, u8)>,
}

impl Watched {
    /// A group watched from now on, its coordinator asked at once.
    fn new(now: Instant) -> Self {
        Self {
            told: BTreeMap::new(),
            reported: None,
            uri: None,
            track_uri: None,
            next: Some(now),
            unanswered: 0,
            asked: None,
        }
    }
}

/// A request of Jukelet's that ended before the speaker began it, which the speaker may still begin until [`OPENING`]
/// has passed again. A stream is known by its URI; an item of a service by the queue's URI and its track, as the
/// household's app plays its own tracks through the same queue. Once the time has passed, a speaker that plays the
/// same stream was given it by someone else.
struct Late {
    uri: String,
    track: Option<String>,
    until: Instant,
}

impl Late {
    fn new(active: &Active, now: Instant) -> Self {
        Self {
            uri: active.uri.clone(),
            track: active.track.clone(),
            until: now + OPENING,
        }
    }

    /// Whether a speaker that plays `uri`, and `track_uri` in its queue, plays this request.
    fn played(&self, uri: &str, track_uri: Option<&str>, now: Instant) -> bool {
        now < self.until
            && self.uri == uri
            && (self.track.as_deref())
                .is_none_or(|track| track_uri.is_some_and(|plays| speaker::is_track(plays, track)))
    }
}

/// A subscription to the events of a speaker.
#[derive(Debug, Clone)]
struct Subscription {
    device: String,
    service: Service,
    /// The speaker's host, where the subscription is renewed, and the addresses it names, from one of which its
    /// events come.
    host: String,
    addresses: Vec<IpAddr>,
    renew: Instant,
}

/// The speakers and Jukelet's requests on them.
pub struct Worker {
    network: Arc<dyn Network>,
    /// The same network, which writes down what it is told and what it answers.
    logged: Arc<crate::logged::Logged>,
    speakers: BTreeMap<String, Found>,
    active: BTreeMap<String, Active>,
    /// What someone else plays, by the host of the coordinator of each group; never a speaker in `active`.
    watched: BTreeMap<String, Watched>,
    /// The speakers the host has called for, which are its outputs: only they are watched. The contract names no
    /// outputs to a plugin, and Jukelet's host asks the volume of each output as it attaches it.
    named: BTreeSet<String>,
    /// The transport state that the last event of each coordinator said, by its host: a speaker's first event comes as
    /// the plugin subscribes, which may be before the host calls for a speaker of its group.
    transport_said: BTreeMap<String, String>,
    /// Each speaker's last request that ended before it ever played, for a while: the host was told it stopped, and a
    /// speaker that begins it meanwhile plays Jukelet's, not someone else's.
    late: BTreeMap<String, Late>,
    reports: Vec<Report>,
    /// The port of the plugin's listener for events; without one, the speakers are only asked.
    listener: Option<u16>,
    /// The volume each speaker last said.
    volumes: BTreeMap<String, u8>,
    /// When each speaker's volume is next asked, and how often in a row it went unanswered.
    volume_asked: BTreeMap<String, (Instant, u32)>,
    /// The subscriptions, by their identifiers.
    subscriptions: BTreeMap<String, Subscription>,
    /// When to subscribe again to a speaker that refused, or did not answer, and how often in a row it did.
    refused: BTreeMap<String, (Instant, u32)>,
    /// Whether the groups changed since the last search.
    regrouped: bool,
    /// The type each speaker has for the Spotify service, by its host, once it said; none for one that offers no
    /// such service, with when it said so.
    spotify_types: BTreeMap<String, (Option<u32>, Instant)>,
    /// The speakers that did not say what they offer, of which the log said so.
    spotify_unsaid: BTreeSet<String>,
}

impl Worker {
    /// A worker whose speakers send their events to the listener at `listener`, if there is one.
    pub fn new(network: Arc<dyn Network>, listener: Option<u16>) -> Self {
        Self::logging(network, listener, Arc::default())
    }

    /// As [`new`](Self::new), with what it tells the speakers and sees of them written down while `detailed` is
    /// set (NF-OBS-2).
    pub fn logging(
        network: Arc<dyn Network>,
        listener: Option<u16>,
        detailed: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        let logged = Arc::new(crate::logged::Logged::new(network, detailed));
        Self {
            network: logged.clone(),
            logged,
            speakers: BTreeMap::new(),
            active: BTreeMap::new(),
            watched: BTreeMap::new(),
            named: BTreeSet::new(),
            transport_said: BTreeMap::new(),
            late: BTreeMap::new(),
            reports: Vec::new(),
            listener,
            volumes: BTreeMap::new(),
            volume_asked: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            refused: BTreeMap::new(),
            regrouped: false,
            spotify_types: BTreeMap::new(),
            spotify_unsaid: BTreeSet::new(),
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
        let gone: Vec<String> = (self.watched.values())
            .flat_map(|watched| watched.told.keys())
            .filter(|device| !speakers.contains_key(*device))
            .cloned()
            .collect();
        for device in gone {
            self.unwatch(&device, true);
        }
        self.late.retain(|device, _| speakers.contains_key(device));
        (self.transport_said)
            .retain(|host, _| speakers.values().any(|found| found.coordinator == *host));
        // What is known of a speaker that left, or now answers at another address, is asked anew.
        let moved = |device: &String, host: &str| {
            speakers.get(device).is_none_or(|found| found.host != host)
        };
        let dropped: Vec<String> = (self.subscriptions.iter())
            .filter(|(_, subscription)| moved(&subscription.device, &subscription.host))
            .map(|(sid, _)| sid.clone())
            .collect();
        for sid in dropped {
            if let Some(subscription) = self.subscriptions.remove(&sid) {
                self.network
                    .unsubscribe(&subscription.host, subscription.service, &sid);
            }
        }
        self.volumes
            .retain(|device, _| speakers.contains_key(device));
        self.volume_asked
            .retain(|device, _| speakers.contains_key(device));
        self.refused
            .retain(|device, _| speakers.contains_key(device));
        // What a speaker offers is asked anew of one that no longer coordinates a group.
        let coordinators: BTreeSet<&String> =
            speakers.values().map(|found| &found.coordinator).collect();
        self.spotify_types
            .retain(|host, _| coordinators.contains(host));
        self.spotify_unsaid
            .retain(|host| coordinators.contains(host));
        self.speakers = speakers;
        self.logged.name(&self.speakers);
        self.reports.push(Report::Speakers(found));
    }

    /// Ends every subscription, as the plugin ends, so that no speaker goes on sending events to a closed port.
    pub fn unsubscribe_all(&mut self) {
        for (sid, subscription) in std::mem::take(&mut self.subscriptions) {
            self.network
                .unsubscribe(&subscription.host, subscription.service, &sid);
        }
    }

    /// Lines for the log from elsewhere, said with the worker's reports.
    pub fn log(&mut self, lines: Vec<String>) {
        self.reports.extend(lines.into_iter().map(Report::Log));
    }

    /// Whether the groups changed since the last call, as a speaker's event said: the program then searches at once.
    pub fn take_regrouped(&mut self) -> bool {
        std::mem::take(&mut self.regrouped)
    }

    pub fn handle(&mut self, command: Command, now: Instant) {
        if let Command::Play { device, .. }
        | Command::Pause { device }
        | Command::Resume { device } = &command
        {
            self.reports.push(Report::Took {
                device: device.clone(),
            });
        }
        match command {
            Command::Play {
                device,
                play,
                handed,
                title,
                start_ms,
            } => {
                // What played before is over: of a replaced request only its end is reported.
                self.late.remove(&device);
                let replaced = (self.active.get(&device)).is_some_and(|active| active.play != play);
                if replaced {
                    self.end(&device, Transport::Stopped);
                }
                let Some(host) = self.host(&device) else {
                    return self.ended(device, play, "the speaker is gone".into());
                };
                // An item of a service that the speaker refused is handed over once more, at once. One that it did
                // not answer about is not: the speaker may still be doing what it was asked, and a second hand-over
                // beside the first would leave its queue with both.
                let service = matches!(handed, Handed::Spotify { .. });
                let mut taken = self.hand(&device, &host, &handed, &title, now);
                let mut emptied = taken.as_ref().is_err_and(|unhanded| unhanded.emptied);
                let again = service
                    && taken
                        .as_ref()
                        .is_err_and(|unhanded| unhanded.failed.refused);
                if again {
                    taken = self.hand(&device, &host, &handed, &title, now);
                    emptied |= taken.as_ref().is_err_and(|unhanded| unhanded.emptied);
                }
                // What someone else played is taken over by a request the speaker was handed, and is no longer
                // watched; the host knows that without being told (contract 0.12).
                let touched = replaced || emptied || taken.is_ok();
                if touched {
                    self.unwatch(&device, false);
                }
                match taken {
                    Ok((uri, track)) => {
                        let active = Active {
                            play,
                            uri,
                            track,
                            handed,
                            again,
                            reported: None,
                            since: now,
                            moved: false,
                            begun: false,
                            answered: false,
                            elsewhere: false,
                            next: now,
                            unanswered: 0,
                            title,
                            metadata: None,
                            station: None,
                            seek: (start_ms > 0).then_some((start_ms, 0)),
                        };
                        self.active.insert(device, active);
                    }
                    Err(Unhanded { failed, .. }) => {
                        // The host was told that what Jukelet played before is over, and a queue that was
                        // emptied plays nothing more: the speaker is told to stop, so that what it does is what
                        // the host knows. A start that failed before it emptied the queue changed nothing on the
                        // speaker, and what it plays, someone else's maybe, is left playing.
                        if replaced || emptied {
                            let _ = self.network.stop(&host);
                        }
                        self.ended(device.clone(), play, failed.reason);
                        // A start that failed before it changed anything on the speaker left what someone else
                        // plays there as it was, which the host took for over when it asked for the request: the
                        // speaker is asked at once, and the host told again after the request's end.
                        if !touched
                            && let Some(watched) = (self.watching(&device))
                                .and_then(|host| self.watched.get_mut(&host))
                        {
                            watched.told.insert(device, None);
                            watched.next = Some(now);
                        }
                    }
                }
            }
            // A speaker is told to stop also when no request of Jukelet's is known to play on it: one that took a
            // request after its answer came too late plays it all the same. What someone else plays is left alone:
            // a stop is of Jukelet's own requests (ADR 0014).
            Command::Stop { device } => {
                let Some(host) = self.host(&device) else {
                    return self.end(&device, Transport::Stopped);
                };
                // A request that ended before it played and began later on is Jukelet's, whoever the speaker
                // seemed to play it for.
                if let Some(watching) = self.watching(&device)
                    && !self.active.contains_key(&device)
                {
                    let late = (self.late.get(&device)).zip(self.watched.get(&watching));
                    let late = late.is_some_and(|(late, watched)| {
                        (watched.uri.as_deref())
                            .is_some_and(|uri| late.played(uri, watched.track_uri.as_deref(), now))
                    });
                    if !late {
                        return;
                    }
                    self.late.remove(&device);
                    self.unwatch_group(&watching);
                }
                if let Some(active) = (self.active.get(&device)).filter(|active| !active.moved) {
                    self.late.insert(device.clone(), Late::new(active, now));
                }
                // A speaker that last said it plays something else than the request plays someone else's: the
                // request ends without a stop, and the speaker is watched, which also stops the request should it
                // begin late after all.
                if self
                    .active
                    .get(&device)
                    .is_some_and(|active| active.elsewhere)
                {
                    self.end(&device, Transport::Stopped);
                    self.watch(device, now);
                    return;
                }
                match self.network.stop(&host) {
                    Ok(()) => self.end(&device, Transport::Stopped),
                    Err(Failed { reason, .. }) => {
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' did not stop: {reason}"
                        )));
                    }
                }
            }
            // A request of Jukelet's, or what someone else plays, is paused or goes on; it is said at once, and the
            // speaker's events say it again.
            Command::Pause { device } => self.pause_or_resume(&device, true, now),
            Command::Resume { device } => self.pause_or_resume(&device, false, now),
            // A speaker that plays on sends no event until it changes: a speaker whose group's coordinator last said
            // that it plays or holds a pause is watched as the host calls for it, as if that event came now. It is so
            // also for a speaker that joined the group before.
            Command::Name { device } => {
                let said =
                    (self.host(&device)).and_then(|host| self.transport_said.get(&host).cloned());
                if self.named.insert(device.clone())
                    && !self.active.contains_key(&device)
                    && begins(said.as_deref())
                {
                    self.watch(device, now);
                }
            }
            // The volume is a speaker's own, also in a group; it is said as the speaker took it, also when it did
            // not change.
            Command::SetVolume { device, percent } => {
                let Some(host) = self.speakers.get(&device).map(|found| found.host.clone()) else {
                    return;
                };
                let took = self
                    .network
                    .set_volume(&host, percent)
                    .and_then(|()| self.network.volume(&host));
                match took {
                    Ok(took) => self.heard_volume(&device, took, true, now),
                    Err(Failed { reason, .. }) => self.reports.push(Report::Log(format!(
                        "the speaker '{device}' did not take the volume: {reason}"
                    ))),
                }
            }
        }
    }

    /// Keeps the speakers' subscriptions and volumes: subscribes where it has not, renews what runs out, and asks
    /// each speaker's volume once in [`VOLUME_ASK`]. A speaker that does not answer is asked, and subscribed to, more
    /// and more rarely, so that it does not keep the plugin from its other speakers.
    pub fn tend(&mut self, now: Instant) {
        let speakers: Vec<(String, String)> = (self.speakers.iter())
            .map(|(device, found)| (device.clone(), found.host.clone()))
            .collect();
        for (device, host) in &speakers {
            let due = (self.volume_asked.get(device)).is_none_or(|(next, _)| *next <= now);
            if !due {
                continue;
            }
            match self.network.volume(host) {
                Ok(volume) => self.heard_volume(device, volume, false, now),
                Err(_) => {
                    let failures = self
                        .volume_asked
                        .get(device)
                        .map_or(0, |(_, failures)| *failures)
                        + 1;
                    let next = now + ASK * 2u32.pow(failures.min(5));
                    self.volume_asked.insert(device.clone(), (next, failures));
                }
            }
        }
        let Some(port) = self.listener else {
            return;
        };
        // Renew what runs out.
        let renewing: Vec<String> = (self.subscriptions.iter())
            .filter(|(_, subscription)| subscription.renew <= now)
            .map(|(sid, _)| sid.clone())
            .collect();
        for sid in renewing {
            let Some(subscription) = self.subscriptions.remove(&sid) else {
                continue;
            };
            let renewed =
                self.network
                    .subscribe(&subscription.host, subscription.service, "", Some(&sid));
            if let Ok(granted) = renewed {
                // A host name may name other addresses by now.
                let addresses = Some(events::addresses_of(&subscription.host))
                    .filter(|addresses| !addresses.is_empty())
                    .unwrap_or(subscription.addresses);
                let subscription = Subscription {
                    renew: now + granted.lease / 2,
                    addresses,
                    ..subscription
                };
                self.subscriptions.insert(granted.sid, subscription);
            }
            // A subscription that is not renewed is made anew below.
        }
        // Subscribe where there is none.
        for (device, host) in speakers {
            if (self.refused.get(&device)).is_some_and(|(after, _)| *after > now) {
                continue;
            }
            for service in Service::ALL {
                let held = (self.subscriptions.values()).any(|subscription| {
                    subscription.device == device && subscription.service == service
                });
                if held {
                    continue;
                }
                // Events can be had only from a speaker whose address is known and towards which this machine has
                // an address of its own; without them the speaker is treated as one that refused.
                let addresses = events::addresses_of(&host);
                let own = self.network.own_address(&host);
                let Some(own) = own.filter(|_| !addresses.is_empty()) else {
                    self.refuse(
                        &device,
                        now,
                        "its address, or this machine's towards it, is not known".into(),
                    );
                    break;
                };
                let callback = format!("http://{}/sonos", std::net::SocketAddr::new(own, port));
                match self.network.subscribe(&host, service, &callback, None) {
                    Ok(granted) => {
                        self.refused.remove(&device);
                        let subscription = Subscription {
                            device: device.clone(),
                            service,
                            addresses: addresses.clone(),
                            host: host.clone(),
                            renew: now + granted.lease / 2,
                        };
                        self.subscriptions.insert(granted.sid, subscription);
                    }
                    // The speaker's other services are tried with it, later.
                    Err(Failed { reason, .. }) => {
                        self.refuse(&device, now, reason);
                        break;
                    }
                }
            }
        }
    }

    /// A speaker sends no events, for this reason: it is subscribed to again after a minute, then more and more
    /// rarely, and the log says so once.
    fn refuse(&mut self, device: &str, now: Instant, reason: String) {
        let failures = self
            .refused
            .get(device)
            .map_or(0, |(_, failures)| *failures)
            + 1;
        let after = now + SUBSCRIBE_AGAIN * 2u32.pow((failures - 1).min(4));
        self.refused.insert(device.into(), (after, failures));
        if failures == 1 {
            self.reports.push(Report::Log(format!(
                "the speaker '{device}' sends no events, and is asked instead: {reason}"
            )));
        }
    }

    /// An event of a speaker. One that does not come from the speaker of a subscription the plugin holds is passed
    /// over.
    pub fn notified(&mut self, notified: Notified, now: Instant) {
        let Some(subscription) = self.subscriptions.get(&notified.sid).cloned() else {
            return;
        };
        if !subscription.addresses.contains(&notified.from) {
            return;
        }
        let change = events::change_of(&notified.body);
        match subscription.service {
            Service::Rendering => {
                if let Some(volume) = change.volume {
                    self.heard_volume(&subscription.device, volume, false, now);
                }
            }
            Service::Topology => self.regrouped |= events::regroups(&notified.body),
            // What a coordinator says is what its group plays: it is news of every speaker of the group that plays a
            // request of Jukelet's.
            Service::Transport => {
                if let Some(state) = &change.state {
                    let coordinators: BTreeSet<String> = (self.speakers.values())
                        .filter(|found| {
                            events::addresses_of(&found.coordinator).contains(&notified.from)
                        })
                        .map(|found| found.coordinator.clone())
                        .collect();
                    for coordinator in coordinators {
                        self.transport_said.insert(coordinator, state.clone());
                    }
                }
                let playing: Vec<String> = (self.active.keys())
                    .filter(|device| {
                        (self.speakers.get(*device)).is_some_and(|found| {
                            events::addresses_of(&found.coordinator).contains(&notified.from)
                        })
                    })
                    .cloned()
                    .collect();
                for device in playing {
                    self.transport_event(device, change.clone(), now);
                }
                let others: Vec<String> = (self.speakers.iter())
                    .filter(|(device, found)| {
                        !self.active.contains_key(*device)
                            && events::addresses_of(&found.coordinator).contains(&notified.from)
                    })
                    .map(|(device, _)| device.clone())
                    .collect();
                for device in others {
                    self.foreign_event(device, &change, now);
                }
            }
        }
    }

    /// What the coordinator of a speaker's group says of the request the speaker plays.
    fn transport_event(&mut self, device: String, change: events::Change, now: Instant) {
        let Some(active) = self.active.get_mut(&device) else {
            return;
        };
        if change.state.is_some() {
            // Asked at once, rather than at the next second.
            active.next = now;
        }
        // Another URI may be news that someone else took the speaker, or an event of before the request that came
        // late: the speaker is asked at once, and what it answers decides.
        if change.uri.as_ref().is_some_and(|uri| *uri != active.uri) {
            active.next = now;
            return;
        }
        // A radio station says what it plays in its stream; the fields of its track are the speaker's own,
        // which name the station's address. A track's fields are what it is, the item's title said back
        // being no news.
        let metadata = match active.uri.starts_with(speaker::RADIO) {
            true => change
                .stream_content
                .map(|content| match content.split_once(" - ") {
                    Some((artist, title)) => NowPlaying {
                        title: Some(title.trim().to_owned()),
                        artist: Some(artist.trim().to_owned()),
                        album: None,
                    },
                    None => NowPlaying {
                        title: Some(content),
                        artist: None,
                        album: None,
                    },
                }),
            false => Some(NowPlaying {
                title: change.title,
                artist: change.artist,
                album: change.album,
            })
            .filter(|metadata| {
                metadata.artist.is_some()
                    || metadata.album.is_some()
                    || metadata
                        .title
                        .as_ref()
                        .is_some_and(|title| *title != active.title)
            }),
        };
        let Some(metadata) = metadata else {
            return;
        };
        if active.metadata.as_ref() == Some(&metadata) {
            return;
        }
        active.metadata = Some(metadata.clone());
        let play = active.play;
        self.reports.push(Report::Metadata {
            device,
            play,
            metadata,
        });
    }

    /// What the coordinator of a speaker's group says while the speaker plays no request of Jukelet's: a speaker that
    /// begins to play is watched, and a group that is watched is asked at once. What it plays is decided by the answer,
    /// so that an event that came late, of a request of Jukelet's that is over, is no news.
    fn foreign_event(&mut self, device: String, change: &events::Change, now: Instant) {
        if let Some(watched) = (self.watching(&device)).and_then(|host| self.watched.get_mut(&host))
        {
            watched.next = Some(now);
            return;
        }
        if begins(change.state.as_deref()) {
            self.watch(device, now);
        }
    }

    /// The host of the coordinator whose group is watched with the speaker in it.
    fn watching(&self, device: &str) -> Option<String> {
        (self.watched.iter())
            .find(|(_, watched)| watched.told.contains_key(device))
            .map(|(host, _)| host.clone())
    }

    /// Watches what someone else plays on a speaker that is an output of the host's, with its group, asking the
    /// group's coordinator at once.
    fn watch(&mut self, device: String, now: Instant) {
        let Some(host) = self.host(&device).filter(|_| self.named.contains(&device)) else {
            return;
        };
        let watched = (self.watched.entry(host)).or_insert_with(|| Watched::new(now));
        watched.told.entry(device).or_insert(None);
        watched.next = Some(now);
    }

    /// The speaker is no longer watched: Jukelet plays there, or it is gone. When `say`, the host is told that what
    /// someone else played there is over, if it was told of it.
    fn unwatch(&mut self, device: &str, say: bool) {
        let Some(host) = self.watching(device) else {
            return;
        };
        let Some(watched) = self.watched.get_mut(&host) else {
            return;
        };
        let told = watched.told.remove(device).flatten();
        if watched.told.is_empty() {
            self.watched.remove(&host);
        }
        if say && told.is_some() {
            self.reports.push(Report::Foreign {
                device: device.into(),
                playing: None,
            });
        }
    }

    /// What someone else played on the group is over: each speaker of it that the host was told of is said to be.
    fn unwatch_group(&mut self, host: &str) {
        let Some(watched) = self.watched.remove(host) else {
            return;
        };
        for (device, told) in watched.told {
            if told.is_some() {
                self.reports.push(Report::Foreign {
                    device,
                    playing: None,
                });
            }
        }
    }

    /// A speaker that joined another group is watched with that group from now on, keeping what the host was told. A
    /// group that is watched nowhere yet takes over what was known of the group the speaker left, as when another
    /// speaker of the same group became its coordinator: what Jukelet asked of it holds, so that a station it paused,
    /// which the speaker stops, stays paused.
    fn regroup_watched(&mut self, now: Instant) {
        let moved: Vec<(String, String)> = (self.watched.iter())
            .flat_map(|(host, watched)| {
                (watched.told.keys())
                    .filter(|device| self.host(device).as_ref() != Some(host))
                    .map(|device| (host.clone(), device.clone()))
            })
            .collect();
        for (host, device) in moved {
            let Some(watched) = self.watched.get_mut(&host) else {
                continue;
            };
            let told = watched.told.remove(&device).flatten();
            let known = Watched {
                told: BTreeMap::new(),
                reported: watched.reported.clone(),
                uri: watched.uri.clone(),
                track_uri: watched.track_uri.clone(),
                asked: watched.asked,
                ..Watched::new(now)
            };
            if watched.told.is_empty() {
                self.watched.remove(&host);
            }
            match self.host(&device) {
                Some(to) => {
                    let watched = (self.watched.entry(to)).or_insert(known);
                    watched.told.insert(device, told);
                    watched.next = Some(now);
                }
                None if told.is_some() => self.reports.push(Report::Foreign {
                    device,
                    playing: None,
                }),
                None => {}
            }
        }
    }

    /// Whether the plugin holds a subscription to the events of the transport of the speaker at `host`.
    fn evented(&self, host: &str) -> bool {
        (self.subscriptions.values()).any(|subscription| {
            subscription.service == Service::Transport && subscription.host == host
        })
    }

    /// Whether the coordinator at `host` plays, from `uri`, a request of Jukelet's on another speaker of its group:
    /// that is no one else's.
    fn jukelet_s(&self, host: &str, uri: &str) -> bool {
        (self.active.iter()).any(|(device, active)| {
            active.uri == uri
                && self
                    .host(device)
                    .is_some_and(|coordinator| coordinator == host)
        })
    }

    /// Asks the coordinator of each watched group that is due what it plays, and tells the host what changed for each
    /// speaker of the group: its state, what the track is, and where it is, at most once at each question.
    fn ask_watched(&mut self, now: Instant) {
        self.regroup_watched(now);
        self.late.retain(|_, late| now < late.until);
        // A paused group waits for its coordinator's events. One whose subscription lapsed and was not had again is
        // asked at once, and then once in [`SUBSCRIBE_AGAIN`] as one that never sent any.
        let lapsed: Vec<String> = (self.watched.iter())
            .filter(|(host, watched)| watched.next.is_none() && !self.evented(host))
            .map(|(host, _)| host.clone())
            .collect();
        for host in lapsed {
            if let Some(watched) = self.watched.get_mut(&host) {
                watched.next = Some(now);
            }
        }
        let due: Vec<String> = (self.watched.iter())
            .filter(|(_, watched)| watched.next.is_some_and(|next| next <= now))
            .map(|(host, _)| host.clone())
            .collect();
        for host in due {
            let answer = self.network.transport_state(&host).and_then(|state| {
                let uri = self.network.current_uri(&host)?;
                let position = self.network.position_info(&host)?;
                Ok((state, uri, position))
            });
            let jukelet_s = (answer.as_ref()).is_ok_and(|(_, uri, _)| self.jukelet_s(&host, uri));
            // A request the host was told had stopped before it played, and that the speaker began later on: it is
            // stopped, as the host takes it to be, and is nobody's playback to report.
            let late: Vec<String> = match (&answer, self.watched.get(&host)) {
                (Ok((state, uri, position)), Some(watched)) if state != "STOPPED" => (watched
                    .told
                    .keys())
                .filter(|device| {
                    (self.late.get(*device))
                        .is_some_and(|late| late.played(uri, position.track_uri.as_deref(), now))
                })
                .cloned()
                .collect(),
                _ => Vec::new(),
            };
            if !late.is_empty() {
                for device in &late {
                    self.late.remove(device);
                }
                let stopped = match self.network.stop(&host) {
                    Ok(()) => String::new(),
                    Err(Failed { reason, .. }) => format!(", and did not stop: {reason}"),
                };
                self.reports.push(Report::Log(format!(
                    "the speaker '{}' began a request of Jukelet's after it had ended{stopped}",
                    late.join("', '")
                )));
                self.unwatch_group(&host);
                continue;
            }
            let evented = self.evented(&host);
            let Some(watched) = self.watched.get_mut(&host) else {
                continue;
            };
            let (state, uri, position) = match answer {
                Ok(answer) => {
                    watched.unanswered = 0;
                    answer
                }
                // What the host was told stands until the speaker answers again.
                Err(Failed { reason, .. }) => {
                    watched.unanswered += 1;
                    watched.next = Some(now + ASK * 2u32.pow(watched.unanswered.min(5)));
                    if watched.unanswered == 1 {
                        let devices: Vec<&str> = watched.told.keys().map(String::as_str).collect();
                        self.reports.push(Report::Log(format!(
                            "the speaker '{}' does not say what it plays: {reason}",
                            devices.join("', '")
                        )));
                    }
                    continue;
                }
            };
            if let Some((_, answers)) = watched.asked.as_mut() {
                *answers = answers.saturating_add(1);
            }
            let same = watched.uri.as_ref().is_none_or(|before| *before == uri);
            let asked = watched.asked.filter(|_| same);
            let recent = asked.is_some_and(|(_, answers)| answers <= CHANGING);
            // A speaker told to pause a radio station stops it instead, keeping its URI: while Jukelet paused it, its
            // `STOPPED` is a pause. Among the first answers after a pause or going on, one of the old state was said
            // before the change.
            let transport = match (asked.map(|(asked, _)| asked), state.as_str()) {
                _ if jukelet_s => None,
                (Some(Transport::Paused), "STOPPED") => Some(Transport::Paused),
                (Some(Transport::Paused), "PLAYING" | "TRANSITIONING") if recent => {
                    Some(Transport::Paused)
                }
                (Some(Transport::Playing), "STOPPED" | "PAUSED_PLAYBACK") if recent => {
                    Some(Transport::Transitioning)
                }
                (_, "PLAYING") => Some(Transport::Playing),
                (_, "PAUSED_PLAYBACK") => Some(Transport::Paused),
                (_, "TRANSITIONING") => Some(Transport::Transitioning),
                _ => None,
            };
            let Some(transport) = transport else {
                self.unwatch_group(&host);
                continue;
            };
            if asked.is_none() || (transport == Transport::Playing && !recent) {
                watched.asked = None;
            }
            // Asked each second while it plays, for where it is, or while it changes. A paused one does not move: its
            // events say when it changes, and without them it is asked rarely.
            watched.next = match transport {
                Transport::Paused if !recent && evented => None,
                Transport::Paused if !recent => Some(now + SUBSCRIBE_AGAIN),
                _ => Some(now + ASK),
            };
            watched.uri = Some(uri);
            watched.track_uri = position.track_uri.clone();
            let foreign = Foreign {
                state: transport,
                position: (position.elapsed_ms)
                    .filter(|_| transport != Transport::Transitioning)
                    .map(|elapsed_ms| Position {
                        elapsed_ms,
                        duration_ms: position.duration_ms,
                    }),
                metadata: position.track,
            };
            watched.reported = Some(foreign.clone());
            for (device, told) in &mut watched.told {
                if told.as_ref() != Some(&foreign) {
                    *told = Some(foreign.clone());
                    self.reports.push(Report::Foreign {
                        device: device.clone(),
                        playing: Some(foreign.clone()),
                    });
                }
            }
        }
    }

    /// A speaker said its volume: it is reported when it changed, or always when the host set it.
    fn heard_volume(&mut self, device: &str, volume: u8, always: bool, now: Instant) {
        let before = self.volumes.insert(device.into(), volume);
        self.volume_asked
            .insert(device.into(), (now + VOLUME_ASK, 0));
        if always || before != Some(volume) {
            self.reports.push(Report::Volume {
                device: device.into(),
                percent: volume,
            });
        }
    }

    /// Hands a speaker what it is to play and starts it. Returns the URI its transport then has, and what the URI
    /// of the track it plays contains when that is known.
    fn hand(
        &mut self,
        device: &str,
        host: &str,
        handed: &Handed,
        title: &str,
        now: Instant,
    ) -> Result<(String, Option<String>), Unhanded> {
        let before = |failed| Unhanded {
            failed,
            emptied: false,
        };
        match handed {
            Handed::Stream { uri, metadata } => {
                self.network.play_uri(host, uri, metadata).map_err(before)?;
                Ok((uri.clone(), None))
            }
            Handed::Spotify { uri } => {
                // The queue is that of the speaker that takes the transport's commands.
                let udn = (self.speakers.get(device))
                    .map(|found| found.coordinator_udn.clone())
                    .ok_or_else(|| {
                        before(Failed::new(format!("the speaker '{device}' is gone")))
                    })?;
                let service_type = self.spotify_type(device, host, now).map_err(before)?;
                let queued = speaker::spotify_item(uri, service_type, title).ok_or_else(|| {
                    before(Failed::new(format!(
                        "'{uri}' is nothing a speaker plays of the service"
                    )))
                })?;
                // A queue the speaker refused to empty is as it was; one it did not answer about may be empty.
                self.network.empty_queue(host).map_err(|failed| Unhanded {
                    emptied: !failed.refused,
                    failed,
                })?;
                let after = |failed| Unhanded {
                    failed,
                    emptied: true,
                };
                (self.network.enqueue(host, &queued.uri, &queued.metadata)).map_err(after)?;
                self.network.point_at_queue(host, &udn).map_err(after)?;
                // The queue is played once, in its order: in a mode that repeats, a queue would never end, and
                // the request with it. The mode is the household's, and is left as it is set here.
                (self.network.set_play_mode(host, speaker::IN_ORDER)).map_err(after)?;
                self.network.resume(host).map_err(after)?;
                Ok((speaker::queue_uri(&udn), queued.track))
            }
        }
    }

    /// The type the speaker at `host` has for the Spotify service: what it says, kept while it coordinates a group.
    /// A speaker that offers no such service plays nothing of it; that is kept for [`NO_SPOTIFY_KEPT`] only. One
    /// that does not say is handed the item with [`speaker::SPOTIFY_TYPE`], is asked again at the next item, and the
    /// log says so once.
    fn spotify_type(&mut self, device: &str, host: &str, now: Instant) -> Result<u32, Failed> {
        let kept = (self.spotify_types.get(host)).filter(|(said, when)| {
            said.is_some() || now.saturating_duration_since(*when) < NO_SPOTIFY_KEPT
        });
        let said = match kept {
            Some((known, _)) => *known,
            None => match self.network.spotify_type(host) {
                Ok(said) => {
                    self.spotify_types.insert(host.to_owned(), (said, now));
                    self.spotify_unsaid.remove(host);
                    said
                }
                Err(Failed { reason, refused }) => {
                    if self.spotify_unsaid.insert(host.to_owned()) {
                        let how = match refused {
                            true => "refuses to say",
                            false => "gave no answer that says",
                        };
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' {how} which services it offers, and is handed the item with the \
                             service's type {}: {reason}",
                            speaker::SPOTIFY_TYPE
                        )));
                    }
                    Some(speaker::SPOTIFY_TYPE)
                }
            },
        };
        said.ok_or_else(|| Failed::new(format!("{host}: the speaker offers no Spotify service")))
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
                Err(Failed { reason, .. }) => {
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
            // first answer after the request was handed over may still be about what the speaker did before.
            let other_track = matches!(state.as_str(), "PLAYING" | "PAUSED_PLAYBACK")
                && (active.track.as_deref().zip(position.track_uri.as_deref()))
                    .is_some_and(|(track, plays)| !speaker::is_track(plays, track));
            let own = uri == active.uri && !other_track;
            let first = !active.answered;
            active.answered = true;
            active.elsewhere = !own;
            if own
                && matches!(
                    state.as_str(),
                    "TRANSITIONING" | "PLAYING" | "PAUSED_PLAYBACK"
                )
            {
                active.moved = true;
                active.begun |= state != "TRANSITIONING";
            }
            // A speaker that says it stopped before it ever moved may only not have begun: it stopped for good once
            // it moved, or when it has not moved for longer than a stream takes to open.
            let settled = active.moved || now.saturating_duration_since(active.since) >= OPENING;
            // An item of a service that the speaker took and did not begin within that time, or that it stopped after
            // it only said that it transitions, is handed over once more, unless it was handed over twice already: a
            // speaker may take the commands of a start and stay stopped, or stop a start that came as what it played
            // before came to its end. One that does not begin then either has ended.
            // One that said it transitions and stops later than a stream takes to open may have played to its end
            // unheard by the plugin, between two answers: that is its end, not a start to repeat.
            let early = now.saturating_duration_since(active.since) < OPENING;
            if settled
                && !active.begun
                && (!active.moved || early)
                && !active.again
                && own
                && matches!(active.handed, Handed::Spotify { .. })
                && matches!(state.as_str(), "STOPPED" | "NO_MEDIA_PRESENT")
            {
                let (handed, title) = (active.handed.clone(), active.title.clone());
                let active_moved = active.moved;
                let taken = self.hand(&device, &host, &handed, &title, now);
                self.reports.push(Report::Log(match active_moved {
                    true => format!(
                        "the speaker '{device}' stopped before it began and was handed the request once more"
                    ),
                    false => format!(
                        "the speaker '{device}' did not begin within {} s and was handed the request once more",
                        OPENING.as_secs()
                    ),
                }));
                match (taken, self.active.get_mut(&device)) {
                    (Ok((uri, track)), Some(active)) => {
                        active.again = true;
                        active.moved = false;
                        active.answered = false;
                        active.since = now;
                        active.uri = uri;
                        active.track = track;
                    }
                    // The speaker plays the queue of Jukelet's first hand-over, or nothing: it is told to stop.
                    (Err(Unhanded { failed, .. }), _) => {
                        self.active.remove(&device);
                        let _ = self.network.stop(&host);
                        self.ended(device, play, failed.reason);
                    }
                    (Ok(_), None) => {}
                }
                continue;
            }
            // A station Jukelet paused is stopped, and one it went on with may still say it is stopped at first.
            // Among the first answers after the change, one of the old state was said before it. Once the speaker
            // plays the station again, the station is no longer held; nor when it plays later on after a pause, as
            // someone else may have gone on with it, or stays stopped after going on, as a stream that does not open.
            if let Some((_, answers)) = active.station.as_mut() {
                *answers = answers.saturating_add(1);
            }
            let station = active.station.filter(|_| own);
            let recent = station.is_some_and(|(_, answers)| answers <= CHANGING);
            let held = match (station.map(|(station, _)| station), state.as_str()) {
                (Some(Station::Paused), "STOPPED") => Some(Transport::Paused),
                (Some(Station::Paused), "PLAYING" | "TRANSITIONING") if recent => {
                    Some(Transport::Paused)
                }
                (Some(Station::GoingOn), "STOPPED") if recent => Some(Transport::Transitioning),
                _ => None,
            };
            if held.is_none() {
                active.station = None;
            }
            // A speaker that plays something else after it played the request, or from its second answer on, was
            // given it by someone else.
            let taken = !own && (!first || active.reported.is_some());
            let transport = match (held, state.as_str()) {
                _ if taken => Transport::Stopped,
                (Some(held), _) => held,
                (None, "PLAYING") => Transport::Playing,
                (None, "PAUSED_PLAYBACK") => Transport::Paused,
                // A speaker that cannot open a stream stops at once, without having played.
                (None, "STOPPED" | "NO_MEDIA_PRESENT") if settled => Transport::Stopped,
                _ => Transport::Transitioning,
            };
            if transport == Transport::Stopped {
                // A speaker that never began the request may still begin it for a while; one someone else took
                // plays theirs.
                if !active.moved && !taken {
                    self.late.insert(device.clone(), Late::new(active, now));
                }
                self.end(&device, Transport::Stopped);
                // What the other plays is watched from now on, and said after the request's end (contract 0.12).
                if taken
                    && matches!(
                        state.as_str(),
                        "PLAYING" | "PAUSED_PLAYBACK" | "TRANSITIONING"
                    )
                {
                    self.watch(device, now);
                }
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
            // A request that starts later on is moved there once it plays (D25), asked again a few times if the speaker
            // refuses. Until then what it says of its position is from the beginning, and is not reported, so that
            // the core does not take it for where the listener is; the next answer says where it really began.
            if transport == Transport::Playing
                && let Some((to, refused)) = active.seek
            {
                match self.network.seek(&host, to) {
                    Ok(()) => active.seek = None,
                    Err(Failed { reason, .. }) if refused + 1 >= SEEKS => {
                        active.seek = None;
                        self.reports.push(Report::Log(format!(
                            "the speaker '{device}' did not move to {} s and plays from the beginning: {reason}",
                            to / 1000
                        )));
                    }
                    Err(Failed { .. }) => active.seek = Some((to, refused + 1)),
                }
                continue;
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
        self.ask_watched(now);
    }

    /// When the worker next has something to ask, if it has anything.
    pub fn next(&self) -> Option<Instant> {
        let watched = self.watched.values().filter_map(|watched| watched.next);
        (self.active.values().map(|active| active.next))
            .chain(watched)
            .min()
    }

    /// What the worker learnt since the last call: what it told the speakers and saw of them first, as it came
    /// before what the worker made of it.
    pub fn take_reports(&mut self) -> Vec<Report> {
        let mut reports: Vec<Report> = (self.logged.take().into_iter())
            .map(Report::Detail)
            .collect();
        reports.append(&mut self.reports);
        reports
    }

    /// Where the transport of a speaker is: the coordinator of its group.
    fn host(&self, device: &str) -> Option<String> {
        self.speakers
            .get(device)
            .map(|found| found.coordinator.clone())
    }

    /// Pauses a request of Jukelet's on the speaker, or goes on with it, and says so at once; what the speaker
    /// says next is compared with that, so that an answer from before the change is not taken for news. Without a
    /// request, what someone else plays is paused or goes on in the same way (D196).
    fn pause_or_resume(&mut self, device: &str, pause: bool, now: Instant) {
        if !self.active.contains_key(device) && self.watching(device).is_some() {
            return self.pause_or_resume_foreign(device, pause, now);
        }
        let (Some(host), Some(play)) = (
            self.host(device),
            self.active.get(device).map(|active| active.play),
        ) else {
            self.reports.push(Report::Log(format!(
                "the speaker '{device}' plays nothing of Jukelet's to pause or to go on with"
            )));
            // Nor anything of someone else's that is watched: the pause is answered that nothing plays there, in case
            // the host still takes something to (contract 0.12). A host that knew of nothing learns nothing new.
            self.reports.push(Report::Foreign {
                device: device.into(),
                playing: None,
            });
            return;
        };
        let (done, state, verb) = match pause {
            true => (self.network.pause(&host), Transport::Paused, "pause"),
            false => (self.network.resume(&host), Transport::Playing, "go on"),
        };
        match done {
            Ok(()) => {
                if let Some(active) = self.active.get_mut(device) {
                    active.reported = Some(state);
                    // Only a station that has played is held: one that never opened may still fail to.
                    let station = active.uri.starts_with(speaker::RADIO) && active.moved;
                    active.station = match (station, pause) {
                        (false, _) => None,
                        (true, true) => Some((Station::Paused, 0)),
                        (true, false) => Some((Station::GoingOn, 0)),
                    };
                }
                self.reports.push(Report::Transport {
                    device: device.into(),
                    play,
                    state,
                });
            }
            // What it still does is said again: the host learns that the press changed nothing.
            Err(Failed { reason, .. }) => {
                self.reports.push(Report::Log(format!(
                    "the speaker '{device}' did not {verb}: {reason}"
                )));
                let had = match pause {
                    true => Transport::Playing,
                    false => Transport::Paused,
                };
                self.reports.push(Report::Transport {
                    device: device.into(),
                    play,
                    state: had,
                });
            }
        }
    }

    /// Pauses what someone else plays on the speaker's group, or goes on with it, and says so at once of each speaker
    /// of the group. A speaker that does not do it is said to be as it was, so that the host learns that the press
    /// changed nothing.
    fn pause_or_resume_foreign(&mut self, device: &str, pause: bool, now: Instant) {
        let was = (self.watching(device))
            .and_then(|host| Some((self.watched.get(&host)?.reported.clone()?, host)));
        let Some((was, host)) = was else {
            self.reports.push(Report::Log(format!(
                "the speaker '{device}' has not said yet what it plays, to pause or to go on with"
            )));
            return;
        };
        let (done, state, verb) = match pause {
            true => (self.network.pause(&host), Transport::Paused, "pause"),
            false => (self.network.resume(&host), Transport::Playing, "go on"),
        };
        let Some(watched) = self.watched.get_mut(&host) else {
            return;
        };
        let foreign = match done {
            Ok(()) => {
                watched.asked = Some((state, 0));
                watched.next = Some(now + ASK);
                Foreign { state, ..was }
            }
            Err(Failed { reason, .. }) => {
                self.reports.push(Report::Log(format!(
                    "the speaker '{device}' did not {verb} what someone else plays: {reason}"
                )));
                was
            }
        };
        watched.reported = Some(foreign.clone());
        for (device, told) in &mut watched.told {
            *told = Some(foreign.clone());
            self.reports.push(Report::Foreign {
                device: device.clone(),
                playing: Some(foreign.clone()),
            });
        }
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

/// Whether a speaker in the transport state that UPnP names plays, holds a pause or is changing: what someone else
/// plays there is watched.
fn begins(state: Option<&str>) -> bool {
    matches!(state, Some("PLAYING" | "PAUSED_PLAYBACK" | "TRANSITIONING"))
}
