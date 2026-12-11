//! The output `spotify-connect`: the Spotify Connect devices that the accounts of a source see, played through
//! the Web API with the account of whoever listens (F-OUT-3, row D3 of the plan of 0.4, D209 to D215).
//!
//! A device is named by its name as a word, as a Sonos speaker by its room (ADR 0029). The devices are those the
//! signed-in accounts of the source list, each list read every [`DEVICES_EVERY`] and when a request names a device
//! its account does not list; a name that two accounts see is one device, and a name that one account sees twice
//! gets a number (D209). The identifier the service gives a device may change, so each command takes it from the
//! latest list of the account it is sent for. A device without an identifier cannot be addressed and is not
//! listed; one that the service marks restricted takes no command of the Web API and is listed with no accepted
//! forms, so that its items say `unavailable` before a press (D215).
//!
//! A request plays with the account it names (contract 0.14, D210); one that names none plays with the source's
//! default account if that lists the device and is not restricted there, and is refused otherwise: another
//! account's player is never taken, since that would take the stream its owner hears elsewhere. A request for an
//! account that does not list the device is refused. A request
//! plays one item, by the service's URI for it: a device accepts the service `spotify` and nothing else.
//!
//! What the Web API is asked, and how often (D213): one read of the account's player confirms a request, after
//! which the player is read every [`READ_PLAYING`] while a request plays, once [`READ_AFTER_END`] after the item's
//! expected end, every [`READ_RESTING`] while a request is paused or while what someone else plays on the device is
//! watched, and never otherwise. With several accounts playing at once each is read less often, so that all fit
//! within watching's share of the window besides the lists of devices, and in turn. The position between two reads
//! is counted on from the last one. The reads, and the lists of devices while anything plays or is watched, are of
//! the urgency [`Urgency::Watching`](crate::limits::Urgency::Watching), whose ceiling of its own leaves exploration
//! its share, and which never takes what commands, playback and exploration keep of their own (D176, the table of
//! [`crate::limits`]): a read that the count holds back is asked when the count has room and is no failure. A list
//! while nothing plays or is watched is of exploration's. While the output is there, the count of the app's requests
//! serves commands ([`Client::serve_commands`]); without it, the count is the source's alone. A listener's commands
//! are of the urgency [`Urgency::Command`](crate::limits::Urgency::Command): a play, a pause, going on and a volume
//! are accepted as [`Client::accept`] says, and refused `timeout` at once otherwise, which is the contract's "not
//! now" (the plugin's own count is never `rate-limited`, D172), and the log says when the count has room; a stop is
//! always accepted. An accepted command is promised the requests it sends at most, a play [`PLAY_COSTS`], and
//! gives up the rest once it started or did not. What an accepted command needs is sent whatever the count: the
//! command, a list the play reads again, the reads of the request while it starts, repeat and shuffle of the
//! account, switched off when a read shows them on (D211) so that a request of one item does not play again or go on
//! with something else, and the pause of what the service plays on by itself after the item. An account's first
//! list, without which none of its devices takes a press, is of playback, and is asked again when the count has
//! room or the service's wait is over.
//!
//! What a read finds on a device whose request plays:
//!
//! - the request's item: its position, its pause and its going on, from whoever they came;
//! - another item that began within [`TAIL`] of the request's end: what the service plays after it by itself
//!   (autoplay). The request is over, and the item is paused unless the host hands the device another request
//!   within [`TAIL_GRACE`]; it is not reported as someone else's (D214);
//! - another item that began otherwise: someone else took the device. The request is reported stopped, and what
//!   plays is reported as someone else's and watched (contract 0.12);
//! - nothing, or the account's playback on another device: the request ended, by itself or because it was moved.
//!   What another account plays on the device cannot be seen with this account, and ends the request alike.
//!
//! The Web API has no stop: a stop pauses the device. A pause the service refuses for a while (a wait it asked for,
//! or a service that cannot be reached) is asked again, up to [`STOP_TRIES`] in all; meanwhile, and after a refusal
//! that does not pass, what plays on is watched as someone else's playback, which the log says. An account taken
//! out of the configuration pauses what it played there with its client, once. The devices declare no announcement
//! (D212): they play the service's items and no clip.
//!
//! The plugin asks the service on one thread of its own, for every account, so that a command never waits for the
//! questions of the source's screens, though it may wait for a request of another account; the accounts' clients
//! are the source's, so that their tokens and the app's count of requests are one (D176).

mod worker;

use crate::client::{Client, Failure};
use crate::library::SERVICE;
use crate::limits::Promise;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device, Output, PlayRequest, Transport};
use jukelet_plugin_api::types::{Error, PlayableForm};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use worker::{Command, Report, Worker};

/// How often each account's list of devices is read.
pub const DEVICES_EVERY: Duration = Duration::from_secs(60);

/// How often an account's player is read while a request of the host's plays there.
pub const READ_PLAYING: Duration = Duration::from_secs(5);

/// How long after the expected end of a request's item the player is read, once, so that an end is seen within
/// the core's ten seconds.
pub const READ_AFTER_END: Duration = Duration::from_secs(1);

/// How often an account's player is read while a request is paused there or what someone else plays is watched.
pub const READ_RESTING: Duration = Duration::from_secs(30);

/// How long before or after a request's end what begins on its device is taken for the service's own going on
/// with it (D214).
pub const TAIL: Duration = Duration::from_secs(3);

/// How long the host is given to hand a device the next request after its request ended, before what the service
/// plays on by itself there is paused.
pub const TAIL_GRACE: Duration = Duration::from_secs(2);

/// How often, and how many times, the player is read while a request starts and the read does not show it yet.
pub const READ_STARTING: Duration = Duration::from_secs(1);
pub const STARTING_READS: u32 = 5;

/// The most requests a play sends, which it is promised when it is accepted: the account's list of devices read
/// again, the play, the reads while it starts, and repeat and shuffle switched off. Each other command of a
/// listener's sends one.
pub const PLAY_COSTS: u32 = 1 + 1 + STARTING_READS + 2;
const _: () = assert!(PLAY_COSTS <= crate::limits::LARGEST_COMMAND);

/// How many tries a stop has to pause its device while the service refuses for a while, and how long it waits
/// between two when the service could not be reached.
pub const STOP_TRIES: u32 = 5;
pub const STOP_AGAIN: Duration = Duration::from_secs(2);

/// How many characters of the name the service gives a device are kept.
pub const NAME_LONGEST: usize = 64;

/// How often the position counted on between reads is reported.
pub const POSITION_EVERY: Duration = Duration::from_secs(1);

/// What a device accepts: the service's items, which it plays with the account the request names, not with an
/// account of its own, so it lists none among `own_accounts` (contract 0.15).
fn accepted() -> AcceptedForms {
    AcceptedForms {
        services: vec![SERVICE.into()],
        ..AcceptedForms::default()
    }
}

/// A device as the host sees it, with the accounts that list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    device: Device,
    /// Each account that lists the device, in the order of the accounts, and whether it is restricted there.
    accounts: Vec<(String, bool)>,
}

/// What the device makes heard as far as the host's commands go: its request, or what someone else plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Audible {
    own: bool,
    state: Transport,
}

/// The Spotify Connect devices of a source's accounts, as one output plugin.
pub struct Connect {
    runner: Box<dyn Runner>,
    host: Box<dyn HostEvents>,
    /// The accounts of the source in the order the source has them, with their clients.
    accounts: Vec<(String, Client)>,
    /// The source's default account, which plays a request that names none.
    default: Option<String>,
    /// What the accounts were when they were last handed to the worker: each key with its client's generation.
    handed: Vec<(String, u64)>,
    devices: Vec<Seen>,
    volumes: BTreeMap<String, u8>,
    audible: BTreeMap<String, Audible>,
    /// The account each device was last told to play with, whose client a later command of the device is sent
    /// with as far as the worker knows.
    played_with: BTreeMap<String, String>,
    log: Vec<String>,
    /// There while the output is: the count of the app's requests serves commands while it is
    /// ([`Client::serve_commands`]).
    served: Arc<()>,
}

impl Connect {
    /// The output, which asks the service on a thread of its own. It has no devices until it is handed accounts.
    pub fn new(host: Box<dyn HostEvents>) -> Self {
        Self::with(Box::new(Threads::start()), host)
    }

    /// The output worked on only when it is polled, at the time the caller names: for tests.
    pub fn inline(host: Box<dyn HostEvents>) -> Self {
        Self::with(
            Box::new(Inline {
                worker: Worker::default(),
                commands: Vec::new(),
            }),
            host,
        )
    }

    fn with(runner: Box<dyn Runner>, host: Box<dyn HostEvents>) -> Self {
        Self {
            runner,
            host,
            accounts: Vec::new(),
            default: None,
            handed: Vec::new(),
            devices: Vec::new(),
            volumes: BTreeMap::new(),
            audible: BTreeMap::new(),
            played_with: BTreeMap::new(),
            log: Vec::new(),
            served: Arc::new(()),
        }
    }

    /// The accounts of the source whose devices are played, by their keys in the configuration, in the order the
    /// source has them, each with the source's client of it. They are handed to the worker when they change, as
    /// when a source is made again or an account signs in: its devices are then read again.
    pub fn accounts(&mut self, accounts: Vec<(String, Client)>) {
        for (_, client) in &accounts {
            client.serve_commands(&self.served);
        }
        let handed: Vec<(String, u64)> = (accounts.iter())
            .map(|(key, client)| (key.clone(), client.generation()))
            .collect();
        self.accounts = accounts.clone();
        if handed != self.handed {
            self.handed = handed;
            self.runner.send(Command::Accounts(accounts));
        }
    }

    /// The source's default account (`default-account`), which plays a request that names no account.
    pub fn default_account(&mut self, account: Option<String>) {
        self.default = account;
    }

    /// Whether the log has a line for each command sent to a device and each change a read of an account's player
    /// shows, with the times they were sent and answered: the detailed level of the program's log. It has not
    /// unless told.
    pub fn log_in_detail(&mut self, on: bool) {
        self.runner.send(Command::Detailed(on));
    }

    /// Hands the host what the devices did since the last call.
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// As [`poll`](Self::poll), at a time the caller names; it matters only for an output made with
    /// [`inline`](Self::inline).
    pub fn poll_at(&mut self, now: Instant) {
        for report in self.runner.take(now) {
            match report {
                Report::Devices(devices) => {
                    self.devices = devices;
                    let known: Vec<&str> = (self.devices.iter())
                        .map(|seen| seen.device.id.as_str())
                        .collect();
                    self.volumes
                        .retain(|device, _| known.contains(&device.as_str()));
                    self.host.devices_changed();
                }
                Report::Transport {
                    device,
                    play,
                    state,
                } => {
                    match state {
                        Transport::Playing | Transport::Paused => {
                            self.audible
                                .insert(device.clone(), Audible { own: true, state });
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
                Report::Foreign { device, playing } => {
                    match playing.as_ref().map(|foreign| foreign.state) {
                        Some(state @ (Transport::Playing | Transport::Paused)) => {
                            let own = false;
                            self.audible.insert(device.clone(), Audible { own, state });
                        }
                        _ => {
                            self.audible.remove(&device);
                        }
                    }
                    self.host.foreign_changed(device, playing);
                }
                Report::Volume { device, percent } => {
                    self.volumes.insert(device.clone(), percent);
                    self.host.volume_changed(device, percent);
                }
                Report::Log(line) => self.log.push(line),
            }
        }
    }

    /// What happened that is worth a line in the program's log.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    fn seen(&self, device: &str) -> Result<&Seen, Error> {
        (self.devices.iter())
            .find(|seen| seen.device.id == device)
            .ok_or(Error::DeviceGone)
    }

    /// The account a request that names none plays with: the source's default account, if it lists the device
    /// and is not restricted there. Never another, whose owner may be listening to it elsewhere.
    fn default_for(&mut self, device: &str) -> Result<String, Error> {
        let seen = self.seen(device)?;
        let default = self.default.clone();
        let listed = (default.as_ref())
            .and_then(|default| seen.accounts.iter().find(|(key, _)| key == default));
        let refused = match (default, listed) {
            (Some(default), Some((_, false))) => return Ok(default),
            (Some(default), Some((_, true))) => {
                format!("'{device}' is restricted for the source's default account '{default}'")
            }
            (Some(default), None) => {
                format!("the source's default account '{default}' does not see '{device}'")
            }
            (None, _) => "the source has no default account".into(),
        };
        self.log.push(format!(
            "a request that names no account does not play on the Spotify Connect device '{device}': {refused}"
        ));
        Err(Error::NotPlayable(refused))
    }

    /// Accepts a command of the device that sends one request, with the account it was last told to play with, or
    /// the first that lists it.
    fn accept_for(&mut self, device: &str) -> Result<Promise, Error> {
        let account = match self.played_with.get(device) {
            Some(account) => account.clone(),
            None => self.any_account(device)?,
        };
        self.accept(&account, device, 1)
    }

    /// The account a volume is set with when no request plays on the device: the first that lists it and is not
    /// restricted there. A volume takes no account's stream.
    fn any_account(&self, device: &str) -> Result<String, Error> {
        let seen = self.seen(device)?;
        (seen.accounts.iter())
            .find(|(_, restricted)| !restricted)
            .map(|(account, _)| account.clone())
            .ok_or_else(|| restricted(device))
    }

    /// Accepts a listener's command of the device that sends at most `requests`, with the account's client, or
    /// refuses it as the answer to it: the requests are then sent whatever the count (`Urgency::Command`). A refusal
    /// of the count or of the service's wait is said in the log with how long it holds.
    fn accept(&mut self, account: &str, device: &str, requests: u32) -> Result<Promise, Error> {
        let client = (self.accounts.iter())
            .find(|(key, _)| key == account)
            .map(|(_, client)| client);
        let Some(client) = client else {
            return Err(Error::NotPlayable(format!(
                "the source has no account '{account}'"
            )));
        };
        client.accept(requests, &self.served).map_err(|failure| {
            let why = match &failure {
                Failure::Held { seconds } => Some(format!(
                    "the plugin's count of the app's requests to the service has room for one in {seconds} s"
                )),
                Failure::RateLimited { seconds } | Failure::QuotaExceeded { seconds } => {
                    Some(format!("the service asked to wait {seconds} s"))
                }
                _ => None,
            };
            if let Some(why) = why {
                self.log.push(format!(
                    "the Spotify Connect device '{device}' takes no command now: {why}"
                ));
            }
            failure.into()
        })
    }
}

fn restricted(device: &str) -> Error {
    Error::NotPlayable(format!(
        "'{device}' takes no command of the service's Web API: the service says it is restricted"
    ))
}

impl Output for Connect {
    fn devices(&mut self) -> Result<Vec<Device>, Error> {
        Ok(self
            .devices
            .iter()
            .map(|seen| seen.device.clone())
            .collect())
    }

    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        let seen = self.seen(&device)?;
        let uri = match &request.form {
            PlayableForm::ServiceUri(uri) if uri.service == SERVICE => uri.uri.clone(),
            _ => return Err(Error::NotSupported),
        };
        let account = match request.account {
            Some(account) => {
                let listed = (seen.accounts.iter()).find(|(key, _)| *key == account);
                match listed {
                    Some((_, false)) => account,
                    Some((_, true)) => return Err(restricted(&device)),
                    None => {
                        return Err(Error::NotPlayable(format!(
                            "the account '{account}' does not see '{device}'"
                        )));
                    }
                }
            }
            None => self.default_for(&device)?,
        };
        let promise = self.accept(&account, &device, PLAY_COSTS)?;
        self.played_with.insert(device.clone(), account.clone());
        self.runner.send(Command::Play {
            device,
            account,
            promise,
            play: request.play,
            uri,
            start_ms: request.start_ms,
            title: request.title,
        });
        Ok(())
    }

    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.seen(&device)?;
        self.runner.send(Command::Stop { device });
        Ok(())
    }

    fn pause(&mut self, device: String) -> Result<(), Error> {
        self.seen(&device)?;
        match self.audible.get(&device) {
            Some(Audible {
                state: Transport::Playing,
                ..
            }) => {
                let promise = self.accept_for(&device)?;
                self.runner.send(Command::Pause { device, promise });
                Ok(())
            }
            _ => Err(Error::NotPlayable(format!("'{device}' plays nothing"))),
        }
    }

    fn resume(&mut self, device: String) -> Result<(), Error> {
        self.seen(&device)?;
        match self.audible.get(&device) {
            Some(Audible {
                state: Transport::Paused,
                ..
            }) => {
                let promise = self.accept_for(&device)?;
                self.runner.send(Command::Resume { device, promise });
                Ok(())
            }
            _ => Err(Error::NotPlayable(format!("'{device}' has nothing paused"))),
        }
    }

    fn volume(&mut self, device: String) -> Result<u8, Error> {
        if !self.seen(&device)?.device.volume {
            return Err(Error::NotSupported);
        }
        (self.volumes.get(&device).copied()).ok_or_else(|| {
            Error::Unreachable(format!("the service has not said the volume of '{device}'"))
        })
    }

    fn set_volume(&mut self, device: String, percent: u8) -> Result<(), Error> {
        if !self.seen(&device)?.device.volume {
            return Err(Error::NotSupported);
        }
        let promise = self.accept_for(&device)?;
        self.runner.send(Command::Volume {
            device,
            percent: percent.min(100),
            promise,
        });
        Ok(())
    }
}

/// Where the worker runs: on a thread of its own, or when the output is polled.
trait Runner {
    fn send(&mut self, command: Command);
    /// What the worker reported since the last call.
    fn take(&mut self, now: Instant) -> Vec<Report>;
}

/// The worker on a thread of its own, which ends when the output is dropped.
struct Threads {
    commands: Sender<Command>,
    reports: Receiver<Report>,
}

impl Threads {
    fn start() -> Self {
        let (commands, taken) = mpsc::channel::<Command>();
        let (said, reports) = mpsc::channel();
        std::thread::spawn(move || {
            let mut worker = Worker::default();
            loop {
                // Woken by a command, when something is due, and at least once a position report's time, so that
                // the position goes on while a request plays.
                let now = Instant::now();
                let due = worker.due(now).map_or(POSITION_EVERY, |due| {
                    due.saturating_duration_since(now).min(POSITION_EVERY)
                });
                match taken.recv_timeout(due) {
                    Ok(command) => worker.command(command, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                worker.tick(Instant::now());
                for report in worker.take_reports() {
                    if said.send(report).is_err() {
                        return;
                    }
                }
            }
        });
        Self { commands, reports }
    }
}

impl Runner for Threads {
    fn send(&mut self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn take(&mut self, _now: Instant) -> Vec<Report> {
        self.reports.try_iter().collect()
    }
}

/// The worker on the caller's thread, which works when the output is polled.
struct Inline {
    worker: Worker,
    commands: Vec<Command>,
}

impl Runner for Inline {
    fn send(&mut self, command: Command) {
        self.commands.push(command);
    }

    fn take(&mut self, now: Instant) -> Vec<Report> {
        for command in std::mem::take(&mut self.commands) {
            self.worker.command(command, now);
        }
        self.worker.tick(now);
        self.worker.take_reports()
    }
}
