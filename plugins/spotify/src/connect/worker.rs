//! What the output asks the service, on its own thread or when it is polled: the accounts' lists of devices, their
//! players, and the commands of the host, with what each answer means for the host's requests.

use super::{
    DEVICES_EVERY, NAME_LONGEST, POSITION_EVERY, READ_AFTER_END, READ_PLAYING, READ_RESTING,
    READ_STARTING, STARTING_READS, STOP_AGAIN, STOP_TRIES, Seen, TAIL, TAIL_GRACE, accepted,
};
use crate::client::{Client, Failure};
use crate::http::Method;
use crate::limits::{KEPT_FOR_COMMANDS, Limits, Promise, Urgency, WINDOW};
use jukelet_plugin_api::naming::device_word;
use jukelet_plugin_api::output::{
    AcceptedForms, AnnounceStrategies, Device, Foreign, NowPlaying, Position, Transport,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// What the host asks of the worker.
pub(crate) enum Command {
    /// The accounts of the source, in the order the source has them, each with its client.
    Accounts(Vec<(String, Client)>),
    Play {
        device: String,
        account: String,
        /// What the play was promised in the count when it was accepted.
        promise: Promise,
        play: u64,
        uri: String,
        start_ms: u64,
        title: String,
    },
    Stop {
        device: String,
    },
    Pause {
        device: String,
        promise: Promise,
    },
    Resume {
        device: String,
        promise: Promise,
    },
    Volume {
        device: String,
        percent: u8,
        promise: Promise,
    },
    /// Whether the log has a line for each command sent to a device and each change a read of a player shows.
    Detailed(bool),
}

/// What the worker tells the host.
#[derive(Debug)]
pub(crate) enum Report {
    Devices(Vec<Seen>),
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
    Foreign {
        device: String,
        playing: Option<Foreign>,
    },
    Volume {
        device: String,
        percent: u8,
    },
    Log(String),
}

/// A device in an account's list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    /// The service's identifier of the device, for this account and for now.
    id: String,
    name: String,
    /// The device's identifier for the household: its name as a word, numbered when the account lists the name
    /// twice.
    word: String,
    restricted: bool,
    supports_volume: bool,
    volume: Option<u8>,
}

/// An account of the source.
struct Account {
    client: Client,
    /// The client's generation when the list was read: another means that someone signed in or out since.
    generation: u64,
    /// The latest list of its devices, none before the first was read.
    listed: Option<Vec<Listed>>,
    /// When the list was last asked for, none when it is to be asked at once.
    listed_at: Option<Instant>,
    /// When its player was last read.
    read_at: Option<Instant>,
    /// Until when a read of its player that the count or the service's wait held back is not asked again: until
    /// the count has room, rather than a whole interval, as it was not read.
    held: Option<Instant>,
    /// What the log last said of a failure of the account, so that one failure is said once.
    said: Option<String>,
}

/// What a play request asks to be played.
struct Started {
    play: u64,
    uri: String,
    start_ms: u64,
    title: String,
}

/// A request of the host's on a device.
#[derive(Debug, Clone)]
struct Session {
    play: u64,
    account: String,
    uri: String,
    title: String,
    /// `transitioning` until a read shows the item on the device, then `playing` or `paused`.
    state: Transport,
    /// The reads left while it starts.
    starting: u32,
    /// What the play was promised in the count, until it started or did not.
    promise: Option<Promise>,
    /// The position at `at`, and from then on while it plays.
    progress_ms: u64,
    at: Instant,
    duration_ms: Option<u64>,
    /// When the position was last reported.
    said_position: Option<Instant>,
    /// What was reported of what it plays.
    metadata: Option<NowPlaying>,
    /// The position the last read showed, none before the first.
    read_progress: Option<u64>,
}

impl Session {
    fn elapsed_ms(&self, now: Instant) -> u64 {
        let mut elapsed = self.progress_ms;
        if self.state == Transport::Playing {
            let since = now.saturating_duration_since(self.at).as_millis();
            elapsed = elapsed.saturating_add(u64::try_from(since).unwrap_or(u64::MAX));
        }
        match self.duration_ms {
            Some(duration) => elapsed.min(duration),
            None => elapsed,
        }
    }

    /// When the item is to end, if it plays and its length is known.
    fn end(&self) -> Option<Instant> {
        if self.state != Transport::Playing {
            return None;
        }
        let left = self.duration_ms?.saturating_sub(self.progress_ms);
        Some(self.at + Duration::from_millis(left))
    }
}

/// What someone else plays on a device, as the last read of the account showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watched {
    account: String,
    uri: String,
    foreign: Foreign,
}

/// What the service plays on by itself after a request's end, to be paused unless the host hands the device
/// another request.
#[derive(Debug, Clone)]
struct Tail {
    account: String,
    since: Instant,
}

/// A stop whose pause the service refused for a while: asked again, and until then the device is watched as
/// playback the host did not start.
#[derive(Debug, Clone)]
struct Stopping {
    account: String,
    title: String,
    /// The tries made, and when the next is due.
    tries: u32,
    next: Instant,
}

/// The player of an account, as a read gives it.
#[derive(Debug, Default)]
struct Player {
    /// The service's identifier of the device the account plays on, and its volume.
    device: Option<String>,
    volume: Option<u8>,
    uri: Option<String>,
    playing: bool,
    progress_ms: Option<u64>,
    duration_ms: Option<u64>,
    metadata: NowPlaying,
    repeat: bool,
    shuffle: bool,
}

impl Player {
    fn of(value: Option<&Value>) -> Self {
        let Some(value) = value else {
            return Self::default();
        };
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let item = value.get("item").filter(|item| item.is_object());
        let name = |of: Option<&Value>| of.and_then(|of| of.get("name")).and_then(text);
        let artists = (item.and_then(|item| item.get("artists")))
            .and_then(Value::as_array)
            .map(|artists| {
                (artists.iter())
                    .filter_map(|artist| artist.get("name").and_then(text))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|artists| !artists.is_empty());
        let album = item.and_then(|item| item.get("album").or_else(|| item.get("show")));
        let device = value.get("device");
        Self {
            device: device.and_then(|device| device.get("id")).and_then(text),
            volume: (device.and_then(|device| device.get("volume_percent")))
                .and_then(Value::as_u64)
                .and_then(|percent| u8::try_from(percent.min(100)).ok()),
            uri: item.and_then(|item| item.get("uri")).and_then(text),
            playing: value.get("is_playing").and_then(Value::as_bool) == Some(true),
            progress_ms: value.get("progress_ms").and_then(Value::as_u64),
            duration_ms: item
                .and_then(|item| item.get("duration_ms"))
                .and_then(Value::as_u64),
            metadata: NowPlaying {
                title: name(item),
                artist: artists,
                album: name(album),
            },
            repeat: value
                .get("repeat_state")
                .and_then(Value::as_str)
                .is_some_and(|state| state != "off"),
            shuffle: value.get("shuffle_state").and_then(Value::as_bool) == Some(true),
        }
    }

    fn state(&self) -> Transport {
        match self.playing {
            true => Transport::Playing,
            false => Transport::Paused,
        }
    }

    fn foreign(&self) -> Foreign {
        Foreign {
            state: self.state(),
            metadata: self.metadata.clone(),
            position: self.progress_ms.map(|elapsed_ms| Position {
                elapsed_ms,
                duration_ms: self.duration_ms,
            }),
        }
    }
}

/// The worker: what it knows of the accounts and their devices, and the host's requests on them.
#[derive(Default)]
pub(crate) struct Worker {
    accounts: BTreeMap<String, Account>,
    /// The keys of the accounts in the order the source has them.
    order: Vec<String>,
    devices: Vec<Seen>,
    sessions: BTreeMap<String, Session>,
    watched: BTreeMap<String, Watched>,
    tails: BTreeMap<String, Tail>,
    stopping: BTreeMap<String, Stopping>,
    volumes: BTreeMap<String, u8>,
    /// The devices whose being restricted the log said, so that it says it once.
    said_restricted: BTreeSet<String>,
    reports: Vec<Report>,
    /// The count of the app's requests, kept when the accounts go, so that what a command was promised is given
    /// up whatever accounts are left.
    limits: Option<Limits>,
    /// Whether the log has the lines of its detailed level ([`Command::Detailed`]).
    detailed: bool,
    /// What the detailed log last said of each account's player, so that it says a change once.
    shown: BTreeMap<String, String>,
}

impl Worker {
    pub(crate) fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    fn log(&mut self, line: String) {
        self.reports.push(Report::Log(line));
    }

    fn transport(&mut self, device: &str, play: u64, state: Transport) {
        self.reports.push(Report::Transport {
            device: device.into(),
            play,
            state,
        });
    }

    fn foreign(&mut self, device: &str, playing: Option<Foreign>) {
        self.reports.push(Report::Foreign {
            device: device.into(),
            playing,
        });
    }

    /// When something is next due: a list or a player to read, a tail to pause.
    pub(crate) fn due(&self, now: Instant) -> Option<Instant> {
        let lists = (self.accounts.values())
            .map(|account| account.listed_at.map_or(now, |at| at + DEVICES_EVERY));
        let reads = (self.order.iter()).filter_map(|account| self.read_due(account, now));
        let tails = (self.tails.values()).map(|tail| tail.since + TAIL_GRACE);
        let stops = (self.stopping.values()).map(|stopping| stopping.next);
        lists.chain(reads).chain(tails).chain(stops).min()
    }

    /// How often an account's player is read while a request plays there: every [`READ_PLAYING`], or less often
    /// when the accounts playing at once would read more than watching's share of the window holds besides the
    /// lists of devices and the reads at rest, so that every account is read in turn and none waits for the
    /// others (D213). The position is counted on between two reads.
    fn playing_every(&self) -> Duration {
        let Some(budget) = (self.accounts.values()).next().map(|of| of.client.budget()) else {
            return READ_PLAYING;
        };
        let all = budget.all;
        let share = (all - budget.exploration.min(all)).min(all.saturating_sub(KEPT_FOR_COMMANDS));
        let window = Duration::from_secs(WINDOW);
        let accounts = u32::try_from(self.accounts.len()).unwrap_or(u32::MAX);
        let lists = (accounts.saturating_mul(window.as_secs() as u32))
            .div_ceil(DEVICES_EVERY.as_secs() as u32);
        let reading = |playing: bool| {
            (self.order.iter())
                .filter(|account| {
                    let sessions =
                        (self.sessions.values()).filter(|session| session.account == **account);
                    let plays = sessions
                        .clone()
                        .any(|session| session.state == Transport::Playing);
                    let rests = sessions.count() > 0
                        || (self.watched.values()).any(|watched| watched.account == **account);
                    match playing {
                        true => plays,
                        false => rests && !plays,
                    }
                })
                .count()
        };
        let playing = u32::try_from(reading(true)).unwrap_or(u32::MAX);
        let resting = u32::try_from(reading(false)).unwrap_or(u32::MAX);
        let left = share.saturating_sub(lists).saturating_sub(resting).max(1);
        (window * playing / left).max(READ_PLAYING)
    }

    /// When the account's player is next to be read (D213), none while nothing of the host's is watched there.
    fn read_due(&self, account: &str, now: Instant) -> Option<Instant> {
        let of = self.accounts.get(account)?;
        let (read_at, held) = (of.read_at, of.held);
        let after = |every: Duration| read_at.map_or(now, |at| at + every);
        let playing_every = self.playing_every();
        let mut due: Option<Instant> = None;
        let mut sooner = |at: Instant| due = Some(due.map_or(at, |due| due.min(at)));
        for session in self
            .sessions
            .values()
            .filter(|session| session.account == account)
        {
            match session.state {
                Transport::Transitioning => sooner(after(READ_STARTING)),
                Transport::Playing => {
                    sooner(after(playing_every));
                    // Once after the expected end, if no read came since it.
                    if let Some(end) = session.end().map(|end| end + READ_AFTER_END)
                        && read_at.is_none_or(|at| at < end)
                    {
                        sooner(end);
                    }
                }
                _ => sooner(after(READ_RESTING)),
            }
        }
        if (self.watched.values()).any(|watched| watched.account == account) {
            sooner(after(READ_RESTING));
        }
        due.map(|due| held.map_or(due, |held| due.max(held)))
    }

    pub(crate) fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Accounts(accounts) => self.take_accounts(accounts),
            Command::Play {
                device,
                account,
                promise,
                play,
                uri,
                start_ms,
                title,
            } => {
                let started = Started {
                    play,
                    uri,
                    start_ms,
                    title,
                };
                self.charged(Some(promise), |worker| {
                    worker.play(&device, &account, promise, started, now);
                });
            }
            Command::Stop { device } => self.stop(&device, now),
            Command::Pause { device, promise } => {
                self.charged(Some(promise), |worker| worker.pause(&device, now));
                self.settle_promise(promise);
            }
            Command::Resume { device, promise } => {
                self.charged(Some(promise), |worker| worker.resume(&device, now));
                self.settle_promise(promise);
            }
            Command::Volume {
                device,
                percent,
                promise,
            } => {
                self.charged(Some(promise), |worker| worker.set_volume(&device, percent));
                self.settle_promise(promise);
            }
            Command::Detailed(on) => {
                self.detailed = on;
                self.shown.clear();
            }
        }
    }

    /// Does what a command needs with every client counting the commands' requests in what `promise` was promised,
    /// and in none after.
    fn charged(&mut self, promise: Option<Promise>, does: impl FnOnce(&mut Self)) {
        for of in self.accounts.values_mut() {
            of.client.charge(promise);
        }
        does(self);
        for of in self.accounts.values_mut() {
            of.client.charge(None);
        }
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        for account in self.order.clone() {
            let listed_at = self.accounts.get(&account).and_then(|of| of.listed_at);
            // An account's first list is read as playback: until it is read, none of its devices takes a press.
            // The others watch while anything plays or is watched, and are otherwise of the screens' kind, within
            // exploration's share, so that exploration keeps its whole share while nothing is watched.
            let urgency = match self
                .accounts
                .get(&account)
                .is_some_and(|of| of.listed.is_some())
            {
                false => Urgency::Playback,
                true if !self.sessions.is_empty() || !self.watched.is_empty() => Urgency::Watching,
                true => Urgency::Exploration,
            };
            if listed_at.is_none_or(|at| now >= at + DEVICES_EVERY) {
                self.read_devices(&account, now, urgency);
            }
        }
        for account in self.order.clone() {
            if self.read_due(&account, now).is_some_and(|due| due <= now) {
                self.read_player(&account, now);
            }
        }
        let again: Vec<String> = (self.stopping.iter())
            .filter(|(_, stopping)| stopping.next <= now)
            .map(|(device, _)| device.clone())
            .collect();
        for device in again {
            self.stop_again(&device, now);
        }
        let over: Vec<String> = (self.tails.iter())
            .filter(|(_, tail)| now >= tail.since + TAIL_GRACE)
            .map(|(device, _)| device.clone())
            .collect();
        for device in over {
            if let Some(tail) = self.tails.remove(&device) {
                self.pause_tail(&device, &tail.account);
            }
        }
        let mut positions = Vec::new();
        for (device, session) in &mut self.sessions {
            let due = (session.said_position).is_none_or(|said| now >= said + POSITION_EVERY);
            if session.state == Transport::Playing && due {
                session.said_position = Some(now);
                positions.push(Report::Position {
                    device: device.clone(),
                    play: session.play,
                    position: Position {
                        elapsed_ms: session.elapsed_ms(now),
                        duration_ms: session.duration_ms,
                    },
                });
            }
        }
        self.reports.extend(positions);
    }

    fn take_accounts(&mut self, accounts: Vec<(String, Client)>) {
        if let Some((_, client)) = accounts.first() {
            self.limits = Some(client.limits().clone());
        }
        let mut before = std::mem::take(&mut self.accounts);
        self.order = accounts.iter().map(|(key, _)| key.clone()).collect();
        for (key, client) in accounts {
            let generation = client.generation();
            let account = match before.remove(&key) {
                Some(mut kept) if kept.generation == generation => {
                    kept.client = client;
                    kept
                }
                // A new account, or one that signed in or out since: its list is read at once.
                _ => Account {
                    client,
                    generation,
                    listed: None,
                    listed_at: None,
                    read_at: None,
                    held: None,
                    said: None,
                },
            };
            self.accounts.insert(key, account);
        }
        // What an account that is gone played for the host is paused with its client, the last time it is used,
        // so that it does not play on where nothing watches it; what it was seen playing for someone else is no
        // longer watched.
        for (key, mut of) in before {
            let devices: Vec<String> = (self.sessions.iter())
                .filter(|(_, session)| session.account == key && session.state != Transport::Paused)
                .map(|(device, _)| device.clone())
                .chain(
                    (self.stopping.iter())
                        .filter(|(_, stopping)| stopping.account == key)
                        .map(|(device, _)| device.clone()),
                )
                .collect();
            for device in devices {
                self.stopping.remove(&device);
                let id = (of.listed.iter().flatten())
                    .find(|listed| listed.word == device)
                    .map(|listed| listed.id.clone());
                let Some(id) = id else {
                    continue;
                };
                let path = format!("/me/player/pause?device_id={}", query(&id));
                if let Err(failure) = of.client.player(Urgency::Command, Method::Put, &path, None) {
                    let error: jukelet_plugin_api::types::Error = failure.into();
                    self.log(format!(
                        "the Spotify account '{key}' was taken out of the configuration while it played on \
                         '{device}', and could not pause it: {error:?}"
                    ));
                }
            }
            let watched: Vec<String> = (self.watched.iter())
                .filter(|(_, watched)| watched.account == key)
                .map(|(device, _)| device.clone())
                .collect();
            for device in watched {
                self.watched.remove(&device);
                self.foreign(&device, None);
            }
            self.tails.retain(|_, tail| tail.account != key);
            self.devices_changed();
        }
    }

    /// Reads the account's list of devices, and what it changes of the devices: as playback when a listener waits
    /// for it, otherwise as watching.
    fn read_devices(&mut self, account: &str, now: Instant, urgency: Urgency) {
        let Some(of) = self.accounts.get_mut(account) else {
            return;
        };
        of.listed_at = Some(now);
        of.generation = of.client.generation();
        match of
            .client
            .player(urgency, Method::Get, "/me/player/devices", None)
        {
            Ok(value) => {
                of.said = None;
                let (now_listed, numbered) = listed(account, value.as_ref());
                let before: Vec<String> = (of.listed.iter().flatten())
                    .map(|listed| listed.word.clone())
                    .collect();
                of.listed = Some(now_listed);
                for (word, line) in numbered {
                    if !before.contains(&word) {
                        self.reports.push(Report::Log(line));
                    }
                }
            }
            // A read that the plugin's own count or the service's wait holds back is asked at its next time, with
            // the list as it was: a wait is the source's to say. An account's first list, without which none of its
            // devices takes a press, is asked again as soon as the count has room, or the service's wait is over.
            Err(
                Failure::Held { seconds }
                | Failure::RateLimited { seconds }
                | Failure::QuotaExceeded { seconds },
            ) if of.listed.is_none() => {
                let room = now + Duration::from_secs(u64::from(seconds));
                of.listed_at = Some(room.checked_sub(DEVICES_EVERY).unwrap_or(now));
            }
            Err(Failure::Held { .. } | Failure::RateLimited { .. }) => {}
            // An account that is not signed in sees no devices; one the service cannot answer for now keeps
            // the list it had, until a read succeeds.
            Err(failure) => {
                if matches!(failure, Failure::SignInNeeded(_) | Failure::NotAllowed(_)) {
                    of.listed = Some(Vec::new());
                }
                self.failed(account, "could not list its devices", &failure);
            }
        }
        self.devices_changed();
    }

    /// Says a failure of the account once, until the account succeeds again.
    fn failed(&mut self, account: &str, what: &str, failure: &Failure) {
        let error: jukelet_plugin_api::types::Error = failure.clone().into();
        let line = format!("the Spotify account '{account}' {what}: {error:?}");
        let Some(of) = self.accounts.get_mut(account) else {
            return;
        };
        if of.said.as_deref() != Some(line.as_str()) {
            of.said = Some(line.clone());
            self.log(line);
        }
    }

    /// Makes the devices again from the accounts' lists, and tells the host what changed: the devices, their
    /// volumes, and the requests on a device that is gone, which ended.
    fn devices_changed(&mut self) {
        let mut devices: Vec<Seen> = Vec::new();
        for key in &self.order {
            let Some(listed) = self.accounts.get(key).and_then(|of| of.listed.as_ref()) else {
                continue;
            };
            for listed in listed {
                let at = devices
                    .iter()
                    .position(|seen| seen.device.id == listed.word);
                let at = match at {
                    Some(at) => at,
                    None => {
                        devices.push(Seen {
                            device: Device {
                                id: listed.word.clone(),
                                name: listed.name.clone(),
                                accepts: AcceptedForms::default(),
                                volume: false,
                                announce: AnnounceStrategies::default(),
                                // The service's Web API groups no devices, so neither does the output: `join` and
                                // `leave` answer `not-supported` (contract 0.16).
                                grouping: false,
                                coordinator: None,
                            },
                            accounts: Vec::new(),
                        });
                        devices.len() - 1
                    }
                };
                let seen = &mut devices[at];
                seen.accounts.push((key.clone(), listed.restricted));
                if !listed.restricted {
                    seen.device.accepts = accepted();
                    seen.device.volume |= listed.supports_volume;
                }
            }
        }
        for seen in &devices {
            let id = &seen.device.id;
            let refused = seen.accounts.iter().all(|(_, restricted)| *restricted);
            if refused && self.said_restricted.insert(id.clone()) {
                self.reports.push(Report::Log(format!(
                    "the Spotify Connect device '{id}' takes no command of the service's Web API, which says it \
                     is restricted: its items are unavailable there"
                )));
            }
            if !refused {
                self.said_restricted.remove(id);
            }
        }
        let gone: Vec<String> = (self.sessions.keys().chain(self.watched.keys()))
            .filter(|device| !devices.iter().any(|seen| seen.device.id == **device))
            .cloned()
            .collect();
        for device in gone {
            if let Some(session) = self.sessions.remove(&device) {
                self.settle(&session);
                self.log(format!(
                    "the Spotify Connect device '{device}' is gone, and with it what it played"
                ));
                self.transport(&device, session.play, Transport::Stopped);
            }
            if self.watched.remove(&device).is_some() {
                self.foreign(&device, None);
            }
            self.tails.remove(&device);
        }
        // A session whose account no longer lists the device ended likewise.
        let unlisted: Vec<String> = (self.sessions.iter())
            .filter(|(device, session)| !self.lists(&session.account, device))
            .map(|(device, _)| device.clone())
            .collect();
        for device in unlisted {
            if let Some(session) = self.sessions.remove(&device) {
                self.settle(&session);
                self.transport(&device, session.play, Transport::Stopped);
            }
        }
        if devices != self.devices {
            self.devices = devices.clone();
            self.reports.push(Report::Devices(devices));
        }
        let volumes: Vec<(String, u8)> = (self.order.iter())
            .filter_map(|key| self.accounts.get(key)?.listed.as_ref())
            .flatten()
            .filter_map(|listed| Some((listed.word.clone(), listed.volume?)))
            .collect();
        for (device, percent) in volumes {
            self.volume_is(&device, percent);
        }
    }

    fn volume_is(&mut self, device: &str, percent: u8) {
        if self.volumes.get(device) != Some(&percent) {
            self.volumes.insert(device.into(), percent);
            self.reports.push(Report::Volume {
                device: device.into(),
                percent,
            });
        }
    }

    fn lists(&self, account: &str, device: &str) -> bool {
        self.id_of(account, device).is_some()
    }

    /// The service's identifier of the device in the account's latest list.
    fn id_of(&self, account: &str, device: &str) -> Option<String> {
        let listed = self.accounts.get(account)?.listed.as_ref()?;
        (listed.iter())
            .find(|listed| listed.word == device)
            .map(|listed| listed.id.clone())
    }

    /// Asks the account's client to command its player: a listener's command, or something else of playback.
    fn ask(
        &mut self,
        urgency: Urgency,
        account: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<(), Failure> {
        let Some(of) = self.accounts.get_mut(account) else {
            return Err(Failure::Unexpected {
                status: 0,
                said: "the account is gone".into(),
            });
        };
        let sent = self.detailed.then(|| {
            let at = Instant::now();
            (time_of_day(), at)
        });
        let asked = (of.client.player(urgency, Method::Put, path, body)).map(|_| ());
        if let Some((sent, at)) = sent {
            let times = (sent, at.elapsed().as_millis(), time_of_day());
            self.say_command(account, path, body, times, &asked);
        }
        asked
    }

    /// The detailed log's line of a command sent to a device: the device by its word, the request without the
    /// service's identifier of the device, and when it was sent and answered. The account is not named.
    fn say_command(
        &mut self,
        account: &str,
        path: &str,
        body: Option<&str>,
        (sent, took, done): (String, u128, String),
        asked: &Result<(), Failure>,
    ) {
        let (path, id) = without_device(path);
        let word = (self.accounts.get(account))
            .and_then(|of| of.listed.as_ref())
            .and_then(|listed| {
                (listed.iter()).find(|listed| id.as_deref() == Some(query(&listed.id).as_str()))
            })
            .map(|listed| listed.word.clone());
        let device = word.map_or_else(
            || "a device the account does not list".to_owned(),
            |word| format!("device '{word}'"),
        );
        let body = body.map(|body| format!(" {body}")).unwrap_or_default();
        self.log(match asked {
            Ok(()) => format!("Spotify Connect {device}: PUT {path}{body}: sent {sent}, done {done} ({took} ms)"),
            Err(failure) => {
                let error: jukelet_plugin_api::types::Error = failure.clone().into();
                format!(
                    "Spotify Connect {device}: PUT {path}{body}: sent {sent}, failed {done} ({took} ms): {error:?}"
                )
            }
        });
    }

    /// The detailed log's line of what a read of an account's player shows, when the device, the state or the
    /// item differs from what the last line said. The account is named by its place among the source's accounts.
    fn say_player(&mut self, account: &str, on: Option<&str>, player: &Player, answered: String) {
        let place = (self.order.iter().position(|key| key == account)).map_or(0, |place| place + 1);
        let device = match (on, &player.device) {
            (Some(word), _) => format!("the device '{word}'"),
            (None, Some(_)) => "a device the account does not list".to_owned(),
            (None, None) => "no device".to_owned(),
        };
        let what = match &player.uri {
            Some(uri) => format!(
                "{} {uri}",
                if player.playing { "PLAYING" } else { "PAUSED" }
            ),
            None => "nothing".to_owned(),
        };
        let said = format!("{device}: {what}");
        if self.shown.get(account) == Some(&said) {
            return;
        }
        let at = (player.progress_ms).map_or_else(String::new, |elapsed| {
            format!(
                " at {}:{:02}.{:03}",
                elapsed / 60_000,
                elapsed / 1000 % 60,
                elapsed % 1000
            )
        });
        self.log(format!(
            "Spotify Connect: the player of the source's account {place} shows {said}{at} (answered {answered})"
        ));
        self.shown.insert(account.to_owned(), said);
    }

    fn play(
        &mut self,
        device: &str,
        account: &str,
        promise: Promise,
        started: Started,
        now: Instant,
    ) {
        let Started {
            play,
            uri,
            start_ms,
            title,
        } = started;
        self.tails.remove(device);
        self.stopping.remove(device);
        if self.watched.remove(device).is_some() {
            self.foreign(device, None);
        }
        // What the device played for the host before is replaced; nothing more is said of it.
        if let Some(session) = self.sessions.remove(device) {
            self.settle(&session);
        }
        if !self.lists(account, device) {
            self.read_devices(account, now, Urgency::Command);
        }
        let Some(id) = self.id_of(account, device) else {
            self.settle_promise(promise);
            self.log(format!(
                "the Spotify account '{account}' does not see the device '{device}': '{title}' does not play"
            ));
            self.transport(device, play, Transport::Stopped);
            return;
        };
        self.transport(device, play, Transport::Transitioning);
        let body = serde_json::json!({"uris": [uri], "position_ms": start_ms}).to_string();
        let path = format!("/me/player/play?device_id={}", query(&id));
        if let Err(failure) = self.ask(Urgency::Command, account, &path, Some(&body)) {
            self.settle_promise(promise);
            self.refused(device, account, &title, &failure);
            self.transport(device, play, Transport::Stopped);
            return;
        }
        self.sessions.insert(
            device.into(),
            Session {
                play,
                account: account.into(),
                uri,
                title,
                state: Transport::Transitioning,
                starting: STARTING_READS,
                promise: Some(promise),
                progress_ms: start_ms,
                at: now,
                duration_ms: None,
                said_position: None,
                metadata: None,
                read_progress: None,
            },
        );
        self.read_player(account, now);
    }

    /// Gives up what the play of a request was promised in the count and did not send: it started, or will not.
    fn settle(&self, session: &Session) {
        if let Some(promise) = session.promise {
            self.settle_promise(promise);
        }
    }

    /// Gives up what a command was promised and did not send, in the count of the app's requests that the
    /// clients of the source's accounts share.
    fn settle_promise(&self, promise: Promise) {
        if let Some(limits) = &self.limits {
            limits.settle(promise);
        }
    }

    /// Says why the service refused a command for a request, and reads the account's list again when the device
    /// was not found, as one whose identifier changed or that went away.
    fn refused(&mut self, device: &str, account: &str, title: &str, failure: &Failure) {
        self.log(format!(
            "the Spotify Connect device '{device}' did not take '{title}' for the account '{account}': {}",
            refusal(failure)
        ));
        if matches!(failure, Failure::Unexpected { status: 404, .. })
            && let Some(of) = self.accounts.get_mut(account)
        {
            of.listed_at = None;
        }
    }

    fn stop(&mut self, device: &str, now: Instant) {
        if let Some(tail) = self.tails.remove(device) {
            self.pause_tail(device, &tail.account);
        }
        let Some(session) = self.sessions.remove(device) else {
            return;
        };
        self.settle(&session);
        // The Web API has no stop: the device is paused, unless it is so already. The request is over for the host
        // either way; a device whose pause the service refuses plays on, and is watched as playback the host did
        // not start while the pause is asked again.
        let refused = match session.state {
            Transport::Paused => None,
            _ => self.pause_for_stop(device, &session.account).err(),
        };
        self.transport(device, session.play, Transport::Stopped);
        let Some(failure) = refused else {
            return;
        };
        self.refused(device, &session.account, &session.title, &failure);
        let foreign = Foreign {
            state: Transport::Playing,
            metadata: (session.metadata.clone()).unwrap_or(NowPlaying {
                title: Some(session.title.clone()),
                artist: None,
                album: None,
            }),
            position: Some(Position {
                elapsed_ms: session.elapsed_ms(now),
                duration_ms: session.duration_ms,
            }),
        };
        self.watched.insert(
            device.into(),
            Watched {
                account: session.account.clone(),
                uri: session.uri.clone(),
                foreign: foreign.clone(),
            },
        );
        self.foreign(device, Some(foreign));
        let stopping = Stopping {
            account: session.account,
            title: session.title,
            tries: 1,
            next: now,
        };
        self.stop_later(device, stopping, &failure, now);
    }

    /// Pauses the device for a stop, with the account of its request.
    fn pause_for_stop(&mut self, device: &str, account: &str) -> Result<(), Failure> {
        let Some(id) = self.id_of(account, device) else {
            return Ok(());
        };
        let path = format!("/me/player/pause?device_id={}", query(&id));
        self.ask(Urgency::Command, account, &path, None)
    }

    /// Keeps a stop whose pause was refused to be asked again while the refusal may pass, as a wait the service
    /// asked for or a service that cannot be reached for now, up to [`STOP_TRIES`] in all; otherwise, or after
    /// those, the log says that the device plays on, and it stays watched.
    fn stop_later(
        &mut self,
        device: &str,
        mut stopping: Stopping,
        failure: &Failure,
        now: Instant,
    ) {
        let after = match failure {
            Failure::RateLimited { seconds }
            | Failure::QuotaExceeded { seconds }
            | Failure::TokenRefused { seconds, .. } => {
                Some(Duration::from_secs(u64::from(*seconds).max(1)))
            }
            Failure::Unreachable(_) => Some(STOP_AGAIN),
            _ => None,
        };
        match after.filter(|_| stopping.tries < STOP_TRIES) {
            Some(after) => {
                stopping.next = now + after;
                self.stopping.insert(device.into(), stopping);
            }
            None => self.log(format!(
                "the Spotify Connect device '{device}' was told to stop '{}' and did not: it plays on, watched as \
                 playback the host did not start",
                stopping.title
            )),
        }
    }

    /// Asks again for the pause of a stop the service refused.
    fn stop_again(&mut self, device: &str, now: Instant) {
        let Some(mut stopping) = self.stopping.remove(device) else {
            return;
        };
        stopping.tries += 1;
        let account = stopping.account.clone();
        match self.pause_for_stop(device, &account) {
            Ok(()) => {
                if self.watched.remove(device).is_some() {
                    self.foreign(device, None);
                }
            }
            Err(failure) => self.stop_later(device, stopping, &failure, now),
        }
    }

    /// Pauses what the service played on by itself after a request's item: the end of the request, and so part of
    /// the command that started it.
    fn pause_tail(&mut self, device: &str, account: &str) {
        let Some(id) = self.id_of(account, device) else {
            return;
        };
        let path = format!("/me/player/pause?device_id={}", query(&id));
        if let Err(failure) = self.ask(Urgency::Command, account, &path, None) {
            self.failed(
                account,
                "could not pause what the service played on by itself",
                &failure,
            );
        }
    }

    fn pause(&mut self, device: &str, now: Instant) {
        if let Some(session) = self.sessions.get(device).cloned() {
            if session.state != Transport::Playing {
                return;
            }
            let Some(id) = self.id_of(&session.account, device) else {
                return;
            };
            let path = format!("/me/player/pause?device_id={}", query(&id));
            match self.ask(Urgency::Command, &session.account, &path, None) {
                Ok(()) => {
                    if let Some(session) = self.sessions.get_mut(device) {
                        session.progress_ms = session.elapsed_ms(now);
                        session.at = now;
                        session.state = Transport::Paused;
                    }
                    self.transport(device, session.play, Transport::Paused);
                }
                Err(failure) => {
                    self.refused(device, &session.account, &session.title, &failure);
                    self.transport(device, session.play, Transport::Playing);
                }
            }
            return;
        }
        self.foreign_command(device, "pause", Transport::Paused);
    }

    fn resume(&mut self, device: &str, now: Instant) {
        if let Some(session) = self.sessions.get(device).cloned() {
            if session.state != Transport::Paused {
                return;
            }
            let Some(id) = self.id_of(&session.account, device) else {
                return;
            };
            let path = format!("/me/player/play?device_id={}", query(&id));
            match self.ask(Urgency::Command, &session.account, &path, None) {
                Ok(()) => {
                    if let Some(session) = self.sessions.get_mut(device) {
                        session.at = now;
                        session.state = Transport::Playing;
                        session.said_position = None;
                    }
                    self.transport(device, session.play, Transport::Playing);
                }
                Err(failure) => {
                    self.refused(device, &session.account, &session.title, &failure);
                    self.transport(device, session.play, Transport::Paused);
                }
            }
            return;
        }
        self.foreign_command(device, "play", Transport::Playing);
    }

    /// Pauses or goes on with what someone else plays on the device, with the account it was seen with, and says
    /// how it is after: as it was when the service refuses.
    fn foreign_command(&mut self, device: &str, command: &str, after: Transport) {
        let Some(watched) = self.watched.get(device).cloned() else {
            return;
        };
        let Some(id) = self.id_of(&watched.account, device) else {
            return;
        };
        let path = format!("/me/player/{command}?device_id={}", query(&id));
        let mut foreign = watched.foreign.clone();
        match self.ask(Urgency::Command, &watched.account, &path, None) {
            Ok(()) => {
                foreign.state = after;
                // A command of the listener's on it ends what the stop asked again.
                self.stopping.remove(device);
            }
            Err(failure) => self.failed(
                &watched.account,
                &format!("could not {command} what someone else plays on '{device}'"),
                &failure,
            ),
        }
        if let Some(watched) = self.watched.get_mut(device) {
            watched.foreign = foreign.clone();
        }
        self.foreign(device, Some(foreign));
    }

    fn set_volume(&mut self, device: &str, percent: u8) {
        let account = (self
            .sessions
            .get(device)
            .map(|session| session.account.clone()))
        .or_else(|| {
            self.watched
                .get(device)
                .map(|watched| watched.account.clone())
        })
        .or_else(|| {
            let seen = self.devices.iter().find(|seen| seen.device.id == device)?;
            (seen.accounts.iter())
                .find(|(_, restricted)| !restricted)
                .map(|(account, _)| account.clone())
        });
        let Some((account, id)) =
            account.and_then(|account| Some((account.clone(), self.id_of(&account, device)?)))
        else {
            return;
        };
        let path = format!(
            "/me/player/volume?volume_percent={percent}&device_id={}",
            query(&id)
        );
        match self.ask(Urgency::Command, &account, &path, None) {
            Ok(()) => {
                self.volumes.insert(device.into(), percent);
                self.reports.push(Report::Volume {
                    device: device.into(),
                    percent,
                });
            }
            Err(failure) => {
                self.failed(
                    &account,
                    &format!("could not set the volume of '{device}'"),
                    &failure,
                );
                if let Some(percent) = self.volumes.get(device).copied() {
                    self.reports.push(Report::Volume {
                        device: device.into(),
                        percent,
                    });
                }
            }
        }
    }

    /// Reads the account's player, and what it says of the host's requests and of what someone else plays on
    /// the devices the account plays on.
    fn read_player(&mut self, account: &str, now: Instant) {
        // A read for a request that starts is part of the listener's command, as many as the request waits for
        // (`STARTING_READS`), and counted in what its play was promised, as what it then switches off is; the
        // others watch.
        let starting = (self.sessions.values())
            .find(|session| session.account == account && session.state == Transport::Transitioning)
            .map(|session| session.promise);
        match starting {
            Some(promise) => self.charged(promise, |worker| {
                worker.read(account, Urgency::Command, now)
            }),
            None => self.read(account, Urgency::Watching, now),
        }
    }

    fn read(&mut self, account: &str, urgency: Urgency, now: Instant) {
        let Some(of) = self.accounts.get_mut(account) else {
            return;
        };
        let read = of.client.player(urgency, Method::Get, "/me/player", None);
        let answered = self.detailed.then(time_of_day);
        // A read that the plugin's own count or the service's wait holds back is asked once the wait is over; the
        // position is counted on meanwhile, and a request that starts waits for it as it was.
        if let Err(Failure::Held { seconds } | Failure::RateLimited { seconds }) = read {
            of.held = Some(now + Duration::from_secs(u64::from(seconds).max(1)));
            return;
        }
        of.read_at = Some(now);
        of.held = None;
        let player = match read {
            Ok(value) => {
                of.said = None;
                Player::of(value.as_ref())
            }
            Err(failure) => {
                self.failed(account, "could not read its player", &failure);
                if matches!(failure, Failure::SignInNeeded(_)) {
                    self.read_devices(account, now, Urgency::Watching);
                }
                // A request that starts is given up after as many reads that failed as it waits for.
                let starting: Vec<String> = (self.sessions.iter())
                    .filter(|(_, session)| {
                        session.account == account && session.state == Transport::Transitioning
                    })
                    .map(|(device, _)| device.clone())
                    .collect();
                for device in starting {
                    self.session_read(&device, false, &Player::default(), now);
                }
                return;
            }
        };
        let on = (player.device.as_ref())
            .and_then(|id| {
                let listed = self.accounts.get(account)?.listed.as_ref()?;
                listed.iter().find(|listed| listed.id == *id)
            })
            .map(|listed| listed.word.clone());
        if let Some(answered) = answered {
            self.say_player(account, on.as_deref(), &player, answered);
        }
        if let (Some(device), Some(percent)) = (&on, player.volume) {
            self.volume_is(device, percent);
        }
        let devices: Vec<String> = (self.sessions.iter())
            .filter(|(_, session)| session.account == account)
            .map(|(device, _)| device.clone())
            .collect();
        for device in devices {
            self.session_read(
                &device,
                on.as_deref() == Some(device.as_str()),
                &player,
                now,
            );
        }
        let watched: Vec<String> = (self.watched.iter())
            .filter(|(_, watched)| watched.account == account)
            .map(|(device, _)| device.clone())
            .collect();
        for device in watched {
            match (&player.uri, on.as_deref() == Some(device.as_str())) {
                (Some(uri), true) => {
                    let foreign = player.foreign();
                    let Some(watched) = self.watched.get_mut(&device) else {
                        continue;
                    };
                    let changed = watched.uri != *uri
                        || watched.foreign.state != foreign.state
                        || watched.foreign.metadata != foreign.metadata;
                    watched.uri = uri.clone();
                    watched.foreign = foreign.clone();
                    if changed {
                        self.foreign(&device, Some(foreign));
                    }
                }
                _ => {
                    self.watched.remove(&device);
                    self.foreign(&device, None);
                }
            }
        }
    }

    /// What a read of the player says of the request on the device: `ours` when the account plays on it.
    fn session_read(&mut self, device: &str, ours: bool, player: &Player, now: Instant) {
        let Some(mut session) = self.sessions.remove(device) else {
            return;
        };
        let same = ours && player.uri.as_deref() == Some(session.uri.as_str());
        if session.state == Transport::Transitioning {
            // A read a moment after the play may show the item not going yet, as the device's player has not
            // caught up: it is read again as a request that starts, and taken for paused only at the last read.
            let stale = same && !player.playing && session.starting > 1;
            if !same || stale {
                session.starting = session.starting.saturating_sub(1);
                if session.starting == 0 {
                    self.settle(&session);
                    self.log(format!(
                        "the Spotify Connect device '{device}' did not start '{}'",
                        session.title
                    ));
                    self.transport(device, session.play, Transport::Stopped);
                } else {
                    self.sessions.insert(device.into(), session);
                }
                return;
            }
            self.started(device, &session.account, player);
            self.settle(&session);
            session.promise = None;
        }
        if same {
            let ended = !player.playing
                && session.state == Transport::Playing
                && (player.progress_ms == Some(0)
                    || session.end().is_some_and(|end| now + READ_AFTER_END >= end));
            // A player that says it goes on, but whose position stood still between two reads while the position
            // counted on from them passed the item's end, plays nothing more: the request ended.
            let stuck = player.playing
                && session.state == Transport::Playing
                && session.read_progress.is_some()
                && player.progress_ms == session.read_progress
                && session.end().is_some_and(|end| now >= end);
            if ended || stuck {
                self.transport(device, session.play, Transport::Stopped);
                return;
            }
            session.progress_ms = player.progress_ms.unwrap_or(session.progress_ms);
            session.read_progress = player.progress_ms;
            session.at = now;
            session.duration_ms = player.duration_ms.or(session.duration_ms);
            let state = player.state();
            if state != session.state {
                session.state = state;
                session.said_position = None;
                self.transport(device, session.play, state);
            }
            if session.metadata.as_ref() != Some(&player.metadata) {
                session.metadata = Some(player.metadata.clone());
                self.reports.push(Report::Metadata {
                    device: device.into(),
                    play: session.play,
                    metadata: player.metadata.clone(),
                });
            }
            self.sessions.insert(device.into(), session);
            return;
        }
        // The request is over: it ended, someone else took the device, or the service went on by itself.
        let end = session.end();
        self.transport(device, session.play, Transport::Stopped);
        let Some(uri) = player.uri.clone().filter(|_| ours) else {
            return;
        };
        let began = now.checked_sub(Duration::from_millis(player.progress_ms.unwrap_or(0)));
        let tail = end.zip(began).is_some_and(|(end, began)| {
            let apart = match began > end {
                true => began - end,
                false => end - began,
            };
            apart <= TAIL
        });
        if tail {
            self.tails.insert(
                device.into(),
                Tail {
                    account: session.account,
                    since: now,
                },
            );
            return;
        }
        let foreign = player.foreign();
        self.watched.insert(
            device.into(),
            Watched {
                account: session.account,
                uri,
                foreign: foreign.clone(),
            },
        );
        self.foreign(device, Some(foreign));
    }

    /// A request's item was seen on its device: repeat and shuffle are switched off if they are on (D211), as part
    /// of the command that started it, so that a request of one item plays it once.
    fn started(&mut self, device: &str, account: &str, player: &Player) {
        let Some(id) = self.id_of(account, device) else {
            return;
        };
        let device_id = query(&id);
        if player.repeat {
            let path = format!("/me/player/repeat?state=off&device_id={device_id}");
            if let Err(failure) = self.ask(Urgency::Command, account, &path, None) {
                self.failed(account, "could not switch repeat off", &failure);
            }
        }
        if player.shuffle {
            let path = format!("/me/player/shuffle?state=false&device_id={device_id}");
            if let Err(failure) = self.ask(Urgency::Command, account, &path, None) {
                self.failed(account, "could not switch shuffle off", &failure);
            }
        }
    }
}

/// The devices of an account's list that can be addressed, each named as a word, and a line for the log for each
/// name the list has twice, which is numbered.
fn listed(account: &str, value: Option<&Value>) -> (Vec<Listed>, Vec<(String, String)>) {
    let mut numbered = Vec::new();
    let devices = (value.and_then(|value| value.get("devices")))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut listed: Vec<Listed> = Vec::new();
    for device in devices {
        let text = |name: &str| device.get(name).and_then(Value::as_str).map(str::to_owned);
        let flag = |name: &str| device.get(name).and_then(Value::as_bool) == Some(true);
        // A device without an identifier takes no command (D209). One without a name that makes a word is not
        // listed either: the service's identifier of a device may change, and is no name for the household.
        let Some(id) = text("id").filter(|id| !id.is_empty()) else {
            continue;
        };
        // What the service names a device is shown and logged: it is kept to a length, without control characters.
        let name: String = (text("name").unwrap_or_default().chars())
            .filter(|character| !character.is_control())
            .take(NAME_LONGEST)
            .collect();
        let mut word = device_word(&name);
        if word.is_empty() {
            continue;
        }
        let first = word.clone();
        let mut number = 1;
        while listed.iter().any(|listed| listed.word == word) {
            number += 1;
            word = format!("{first}-{number}");
        }
        if number > 1 {
            let line = format!(
                "the Spotify account '{account}' sees more than one device named '{name}': this one is '{word}'"
            );
            numbered.push((word.clone(), line));
        }
        listed.push(Listed {
            id,
            name,
            word,
            restricted: flag("is_restricted"),
            supports_volume: flag("supports_volume"),
            volume: (device.get("volume_percent"))
                .and_then(Value::as_u64)
                .and_then(|percent| u8::try_from(percent.min(100)).ok()),
        });
    }
    (listed, numbered)
}

/// Why the service refused a command, as far as its words say: the subscription the player needs, a restricted
/// device, or its own words.
fn refusal(failure: &Failure) -> String {
    match failure {
        Failure::NotAllowed(said) => {
            let words = said.to_lowercase();
            if words.contains("premium") {
                "the account has no subscription that lets the service's player take commands"
                    .into()
            } else if words.contains("restricted") {
                "the service says that the device is restricted and takes no command".into()
            } else {
                format!("the service refused the command: {said}")
            }
        }
        failure => {
            let error: jukelet_plugin_api::types::Error = failure.clone().into();
            format!("{error:?}")
        }
    }
}

/// A path of the Web API without its `device_id`, the service's identifier of a device for an account, which the
/// log does not show; and that identifier as the query has it.
fn without_device(path: &str) -> (String, Option<String>) {
    let Some((path, query)) = path.split_once('?') else {
        return (path.to_owned(), None);
    };
    let mut id = None;
    let mut kept = Vec::new();
    for pair in query.split('&') {
        match pair.strip_prefix("device_id=") {
            Some(value) => id = Some(value.to_owned()),
            None => kept.push(pair),
        }
    }
    match kept.is_empty() {
        true => (path.to_owned(), id),
        false => (format!("{path}?{}", kept.join("&")), id),
    }
}

/// The local time of day to the millisecond when what a line tells of happened. The line's stamp, written at that time
/// or later, has the date: that time's, or the day after for what happened just before midnight.
fn time_of_day() -> String {
    let time = jiff::ZonedDateTime::now().time();
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        time.hour(),
        time.minute(),
        time.second(),
        time.millisecond()
    )
}

/// A value for a query of the Web API: the service's identifiers are letters and digits, and anything else is
/// written as a percent sign and its byte.
fn query(text: &str) -> String {
    let mut written = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                written.push(char::from(byte));
            }
            _ => written.push_str(&format!("%{byte:02X}")),
        }
    }
    written
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::limits::Limits;
    use crate::made_up::{MadeUp, device};
    use std::sync::Arc;

    const NOW: u64 = 1_800_000_000;

    /// A play for an account whose list does not show the device yet reads the list again as a part of the
    /// listener's command: also when everything but the commands' own requests of the window is taken.
    #[test]
    fn the_list_a_play_reads_again_is_part_of_the_command() {
        let made_up = MadeUp::default();
        made_up.account("family", vec![device("madeUpKitchen", "Kitchen")]);
        let limits = Limits::default();
        let client = made_up.client("family", limits.clone(), Arc::new(|| NOW));
        let mut worker = Worker::default();
        let now = Instant::now();
        let output = Arc::new(());
        client.serve_commands(&output);
        worker.command(Command::Accounts(vec![("family".into(), client)]), now);
        let promise = limits
            .accept(NOW, super::super::PLAY_COSTS, &output)
            .unwrap();
        while limits.admit(NOW, Urgency::Playback).is_ok() {}
        worker.command(
            Command::Play {
                device: "kitchen".into(),
                account: "family".into(),
                promise,
                play: 1,
                uri: "spotify:track:madeUpTune".into(),
                start_ms: 0,
                title: "Made-up tune".into(),
            },
            now,
        );
        assert_eq!(
            made_up.asked(),
            [
                "family GET /me/player/devices",
                "family PUT /me/player/play?device_id=madeUpKitchen",
                "family GET /me/player",
            ]
        );
        let playing = (worker.take_reports().into_iter()).any(|report| {
            matches!(
                report,
                Report::Transport {
                    play: 1,
                    state: Transport::Playing,
                    ..
                }
            )
        });
        assert!(playing);
    }
}
