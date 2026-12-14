//! The integrations of the configuration (F-ACT-12, contract 0.17): plugins that follow what the node does and ask it
//! to act through the application API.
//!
//! The node hands each instance what it is shown of every surface, output and station, first as it is and then each
//! time it changes, and performs what it asks at the next step, as [`Caller::integration`], answering each request
//! once. It does all of it on its own thread, in [`Node::pump`], where it also gives each instance its turn
//! ([`Integration::poll`]).
//!
//! An integration is shown the events of the API's stream, but nothing of a private profile (F-PRF-3, NF-PRIV-1,
//! C-04): whoever reaches its service, as anyone with access to a home automation system's broker, would otherwise
//! see it. In place of the profile, of what its session plays and of what the station's keys show while it listens,
//! it is told `private`, and how the session plays, so that it shows that someone listens and not who or to what.
//!
//! An integration is made by [`Node::integrate`], with the secrets its settings name filled in from the identity
//! data: at the start, again once the program gives the node its identity data, and after the configuration
//! changes. One that cannot be made does not stop the node: the log says why, and it is tried again then. One that
//! failed, by a panic in a call or while it was made, is made anew after a wait, as a source, an output or a surface
//! is ([`Node::make_anew`]).

use super::api::PRIVATE;
use super::contain::{self, Contained};
use super::{Fuse, Node, Plugins, Settings, output_key, unavailable};
use crate::identity::Identity;
use jukelet_api::Kind;
use jukelet_api::playback::{Now, Playing};
use jukelet_api::station::{Named, Profiles};
use jukelet_api::stream::{Event, Topic};
use jukelet_api::surface::{Key, Live, Shown};
use jukelet_core::config::PluginInstance;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::ScreenId;
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::integration::Integration;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// An instance of an integration plugin.
pub(super) struct IntegrationInstance {
    /// The instance as the configuration has it, with its secrets named and not filled in.
    pub(super) instance: PluginInstance,
    pub(super) plugin: Contained<dyn Integration>,
    /// What it asked and the node has not performed yet.
    asked: Shared,
    /// Whether it was handed the state the node last reported.
    started: bool,
}

/// How many requests of an instance wait at most to be performed. One asked while as many wait is refused.
pub(super) const WAITING_AT_MOST: usize = 64;

/// How many requests of an instance the node performs at most at one step; the others wait for the next steps, so
/// that an instance that asks much holds the node no longer than one that asks a little.
pub(super) const PERFORMED_A_STEP: usize = 16;

/// The requests of an instance: the number of the last one, those not performed yet, and those refused because too
/// many waited.
#[derive(Default)]
struct Asked {
    last: u64,
    waiting: VecDeque<Request>,
    /// The numbers refused, as runs from the first to the last. Between two steps the requests waiting only grow, so
    /// that once as many wait as are kept every later request is refused: the numbers refused between two steps make
    /// a run or two, however many an instance asks, and are kept in as little room.
    refused: Vec<(u64, u64)>,
}

/// A request of an integration.
struct Request {
    number: u64,
    kind: Kind,
    name: String,
    input: String,
}

/// What an instance asked, shared by the node and the host's side of the instance, which the instance may call from
/// the thread it lives on (ADR 0042).
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Asked>>);

impl Shared {
    /// What was asked. A panic while the lock was held leaves nothing half done that the node relies on: a request is
    /// numbered and then kept or refused.
    fn lock(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The host's side of an integration: each request is numbered and waits for the node's next step.
struct Requests(Shared);

impl Requests {
    fn ask(&mut self, kind: Kind, name: String, input: String) -> u64 {
        let mut asked = self.0.lock();
        asked.last += 1;
        let number = asked.last;
        match asked.waiting.len() < WAITING_AT_MOST {
            true => asked.waiting.push_back(Request {
                number,
                kind,
                name,
                input,
            }),
            false => match asked.refused.last_mut() {
                Some((_, last)) if *last + 1 == number => *last = number,
                _ => asked.refused.push((number, number)),
            },
        }
        number
    }
}

impl HostApi for Requests {
    fn command(&mut self, name: String, input: String) -> u64 {
        self.ask(Kind::Command, name, input)
    }

    fn query(&mut self, name: String, input: String) -> u64 {
        self.ask(Kind::Query, name, input)
    }
}

/// Why an integration is not made now.
pub(super) enum Unmade {
    /// Its settings could not be filled in.
    Secret(Unfilled),
    /// The program gave a reason why it has none.
    Plugin(String),
}

impl Unmade {
    /// Why, as the log says why an instance could not be made anew.
    pub(super) fn reason(self) -> String {
        match self {
            Self::Secret(Unfilled::NoIdentity(name)) => {
                format!("the secret '{name}' cannot be read: the node runs without a state folder")
            }
            Self::Secret(Unfilled::NotSet(name)) => format!("the secret '{name}' is not set"),
            Self::Plugin(reason) => reason,
        }
    }
}

/// Why an instance's settings could not be filled in.
pub(super) enum Unfilled {
    /// The node has no identity data, as before the program gives it or without a state folder.
    NoIdentity(String),
    /// A secret the settings name is not set.
    NotSet(String),
}

/// The settings with every `{ secret: <name> }` in them, at any depth, replaced by the secret of that name from the
/// identity data, as the HTTP requests of the configuration are filled in.
fn with_secrets(settings: &Settings, identity: Option<&Identity>) -> Result<Settings, Unfilled> {
    fn fill(
        value: &serde_json::Value,
        identity: Option<&Identity>,
    ) -> Result<serde_json::Value, Unfilled> {
        use serde_json::Value;
        match value {
            Value::Object(map) => match (map.len(), map.get("secret")) {
                (1, Some(Value::String(name))) => {
                    let identity = identity.ok_or_else(|| Unfilled::NoIdentity(name.clone()))?;
                    let secret = identity
                        .secret(name)
                        .ok_or_else(|| Unfilled::NotSet(name.clone()))?;
                    Ok(Value::String(secret.to_owned()))
                }
                _ => (map.iter())
                    .map(|(key, value)| Ok((key.clone(), fill(value, identity)?)))
                    .collect::<Result<_, _>>()
                    .map(Value::Object),
            },
            Value::Array(values) => (values.iter())
                .map(|value| fill(value, identity))
                .collect::<Result<_, _>>()
                .map(Value::Array),
            other => Ok(other.clone()),
        }
    }
    (settings.iter())
        .map(|(key, value)| Ok((key.clone(), fill(value, identity)?)))
        .collect()
}

/// The secrets that the settings name with `{ secret: <name> }`, at any depth, as the identity data holds them; none
/// that it does not hold.
fn secrets_named(settings: &Settings, identity: Option<&Identity>) -> Vec<String> {
    fn find(value: &serde_json::Value, identity: &Identity, secrets: &mut Vec<String>) {
        use serde_json::Value;
        match value {
            Value::Object(map) => match (map.len(), map.get("secret")) {
                (1, Some(Value::String(name))) => {
                    secrets.extend(identity.secret(name).map(str::to_owned));
                }
                _ => (map.values()).for_each(|value| find(value, identity, secrets)),
            },
            Value::Array(values) => {
                (values.iter()).for_each(|value| find(value, identity, secrets))
            }
            _ => {}
        }
    }
    let mut secrets = Vec::new();
    if let Some(identity) = identity {
        (settings.values()).for_each(|value| find(value, identity, &mut secrets));
    }
    secrets
}

/// The topic an event of the stream is of.
fn topic(event: &Event) -> Topic {
    match event {
        Event::SurfaceChanged { surface, .. } => Topic::Surface {
            surface: surface.clone(),
        },
        Event::PlaybackChanged { playing } => Topic::Playback {
            output: playing.output.clone(),
        },
        Event::ProfileChanged { profiles } => Topic::Station {
            station: profiles.station.clone(),
        },
        Event::ModeChanged { modes } => Topic::Mode {
            station: modes.station.clone(),
        },
    }
}

/// What the integrations were shown last of a surface, output or station, and how it was judged
/// ([`Node::as_reported`]).
pub(super) struct ShownToIntegrations {
    topic: Topic,
    as_reported: Option<bool>,
    event: Event,
}

/// The item an integration is told a session plays when it is not shown which: the identifier of 128 zero bits. An
/// item's identifier is a hash (A-8), which gives this one no item but by a chance of one in 2^128, so that the event
/// keeps its form and names no item.
const NO_ITEM: &str = "itm_00000000000000000000000000";

/// The key `private`, which the configuration lets no profile have: what an integration is told in place of a private
/// profile, of the title of what its session plays and of the screen a surface shows while one listens (C-04).
fn private() -> ConfigKey {
    PRIVATE.parse().expect("`private` is a valid key")
}

/// What an integration is shown of a session it may not see: how it plays, and nothing of what or whose it is.
fn private_now(now: &Now) -> Now {
    // Every field is named, so that one the API adds is withheld or shown here by a decision, not by default.
    let Now {
        item: _,
        title: _,
        state,
        owner: _,
        stream: _,
    } = now;
    Now {
        item: NO_ITEM.parse().expect("an item's identifier"),
        title: PRIVATE.into(),
        state: *state,
        owner: Some(private()),
        stream: None,
    }
}

/// What an integration is shown of a surface whose station it may not see: a screen named `private` with as many keys,
/// each without image, label or state, on one page. What the keys show of the profile's library, of what plays, of
/// its favourites, progress, series and limits, and of a PIN asked for, is left out with them.
fn private_screen(screen: &Shown) -> Shown {
    let Shown {
        screen: _,
        name: _,
        rows,
        columns,
        page: _,
        pages: _,
        keys,
        long_press_ms,
        double_press_ms,
    } = screen;
    let key = Key {
        tile: String::new(),
        label: String::new(),
        live: Live::Idle,
        text: String::new(),
        double_press: false,
        artwork_as_given: false,
        refused: None,
    };
    Shown {
        screen: ScreenId::Library(private()),
        name: PRIVATE.into(),
        rows: *rows,
        columns: *columns,
        page: 0,
        pages: 1,
        keys: vec![key; keys.len()],
        long_press_ms: *long_press_ms,
        double_press_ms: *double_press_ms,
    }
}

impl Node {
    /// Makes each integration of the configuration that has no instance, or whose instance the configuration changed,
    /// and drops those it no longer has. One that cannot be made, as one whose settings name a secret that is not set
    /// or that the node cannot read without identity data, is said in the log and tried again at the next call.
    ///
    /// A program that gives the node its identity data calls this once it has, whether it has any or not.
    pub fn integrate(&mut self, plugins: &dyn Plugins) {
        self.integrate_quietly(plugins, false);
    }

    /// Makes the integrations as [`integrate`](Self::integrate) does; `waiting` says nothing of those whose secrets
    /// wait for the identity data, as at the start, before the program could give it.
    pub(super) fn integrate_quietly(&mut self, plugins: &dyn Plugins, waiting: bool) {
        let config = self.config.integrations.clone();
        self.integrations
            .retain(|key, made| config.get(key) == Some(&made.instance));
        for (key, instance) in &config {
            if self.integrations.contains_key(key) {
                continue;
            }
            match self.new_integration(key, instance, plugins) {
                Ok(made) => drop(self.integrations.insert(key.clone(), made)),
                Err(Unmade::Secret(Unfilled::NoIdentity(_))) if waiting => continue,
                Err(Unmade::Secret(Unfilled::NoIdentity(name))) => {
                    self.log.push(format!(
                        "integration '{key}' is not made: the secret '{name}' cannot be read: the node runs without \
                         a state folder"
                    ));
                }
                Err(Unmade::Secret(Unfilled::NotSet(name))) => {
                    self.log.push(format!(
                        "integration '{key}' is not made: the secret '{name}' is not set: set it with `jukeletd \
                         secret {name} --state <folder>` and start the node again, which reads secrets when it \
                         starts"
                    ));
                }
                // What the plugin says may hold what it was handed, as a password.
                Err(Unmade::Plugin(reason)) => {
                    let secrets = secrets_named(&instance.settings, self.identity.as_deref());
                    let reason = super::redacted(reason, &secrets);
                    let said = unavailable("integration", key, &instance.plugin, &reason);
                    self.log.push(said);
                }
            }
        }
    }

    /// Makes the integration `key`, as the configuration has it in `instance`, with its secrets filled in. A panic
    /// while it is made makes one that failed, which the node says at its next step and makes anew after a wait.
    pub(super) fn new_integration(
        &self,
        key: &ConfigKey,
        instance: &PluginInstance,
        plugins: &dyn Plugins,
    ) -> Result<IntegrationInstance, Unmade> {
        let settings =
            with_secrets(&instance.settings, self.identity.as_deref()).map_err(Unmade::Secret)?;
        let asked = Shared::default();
        let host = Box::new(Requests(asked.clone()));
        let made = |fuse: &Fuse| plugins.fused_integration(&instance.plugin, &settings, host, fuse);
        let what = format!("integration '{key}' (plugin '{}')", instance.plugin);
        let plugin = contain::made(Fuse::default(), what, made).map_err(Unmade::Plugin)?;
        Ok(IntegrationInstance {
            instance: instance.clone(),
            plugin,
            asked,
            started: false,
        })
    }

    /// `said` without the secrets that the settings of the integration `key` name and the identity data holds, each
    /// left out as from the reason an HTTP request of the configuration failed: what an integration says when it
    /// fails may hold what it was handed, as a password, and the node says it in its log and in `node.overview`.
    pub(super) fn without_secrets(&self, key: &ConfigKey, said: String) -> String {
        let Some(made) = self.integrations.get(key) else {
            return said;
        };
        let secrets = secrets_named(&made.instance.settings, self.identity.as_deref());
        super::redacted(said, &secrets)
    }

    /// Hands every integration what changed since the last step, a new one the state the node last reported first;
    /// gives each its turn; and performs what each asked, answering it.
    pub(super) fn step_integrations(&mut self) {
        // What an integration asks is performed by methods that step the node themselves; the changes they make are
        // handed at the next step, and an integration that asks at every turn is not given another turn within this
        // one, which would never end.
        if self.integrating {
            return;
        }
        self.integrating = true;
        self.hand_and_perform();
        self.integrating = false;
    }

    fn hand_and_perform(&mut self) {
        let fresh: Vec<Event> = (self.unhanded.drain(..))
            .chain(self.changes[self.handed..].iter().cloned())
            .collect();
        self.handed = self.changes.len();
        let mut topics = Vec::with_capacity(fresh.len());
        for event in fresh {
            let of = topic(&event);
            match self.reported.iter_mut().find(|(topic, _)| *topic == of) {
                Some((_, last)) => *last = event,
                None => self.reported.push((of.clone(), event)),
            }
            topics.push(of);
        }
        if self.integrations.is_empty() {
            // Nothing is judged for no integration: what one made later is shown is judged anew from the node's
            // state, and not taken from what was shown before the changes since.
            self.shown_to_integrations.clear();
            return;
        }
        let changed = self.show_integrations(&topics);
        let as_json = |event: &Event| serde_json::to_string(event).unwrap_or_default();
        for made in self.integrations.values_mut() {
            match made.started {
                true => {
                    for event in &changed {
                        made.plugin.changed(as_json(event));
                    }
                }
                false => {
                    made.started = true;
                    for shown in &self.shown_to_integrations {
                        made.plugin.changed(as_json(&shown.event));
                    }
                }
            }
            made.plugin.poll();
        }
        let keys: Vec<ConfigKey> = self.integrations.keys().cloned().collect();
        for key in keys {
            let (now, refused) = match self.integrations.get(&key) {
                // What an instance that failed asked is dropped with it: nobody is left to answer.
                Some(made) if made.plugin.failed() => {
                    let mut asked = made.asked.lock();
                    asked.waiting.clear();
                    asked.refused.clear();
                    continue;
                }
                Some(made) => {
                    let mut asked = made.asked.lock();
                    let now = asked.waiting.len().min(PERFORMED_A_STEP);
                    let now: Vec<Request> = asked.waiting.drain(..now).collect();
                    (now, std::mem::take(&mut asked.refused))
                }
                None => continue,
            };
            let too_many = jukelet_api::error::Error {
                kind: jukelet_api::error::ErrorKind::Unavailable,
                message: format!(
                    "the integration asked while {WAITING_AT_MOST} of its requests waited to be performed"
                ),
                reason: Some("too-many-requests".into()),
            };
            let answers = (now.into_iter())
                .map(|request| {
                    let answer = self.operate_for_integration(
                        &key,
                        request.kind,
                        &request.name,
                        &request.input,
                    );
                    (request.number, answer)
                })
                .collect::<Vec<_>>()
                .into_iter()
                .chain(
                    (refused.into_iter())
                        .flat_map(|(first, last)| first..=last)
                        .map(|number| (number, Err(too_many.clone()))),
                );
            for (number, answer) in answers {
                let answer = match answer {
                    Ok(output) => Ok(output.to_string()),
                    Err(error) => Err(serde_json::to_string(&error).unwrap_or_default()),
                };
                if let Some(made) = self.integrations.get_mut(&key) {
                    made.plugin.answered(number, answer);
                }
            }
        }
    }

    /// Brings what the integrations are shown of each surface, output and station in step with the node, and returns
    /// what changed in it, in the order the node first reported each; `fresh` are those the node reported again since
    /// the last call.
    ///
    /// Each is shown as the node last reported it, judged by the node as it is now, so that what was reported in
    /// between, which may have been judged otherwise, is never handed. An integration is handed a change only when
    /// what it is shown changes: one that is not shown, such as another title in a private session, hands nothing, so
    /// that it learns no more from how many events it is handed and when than from the events themselves. Each is
    /// judged again at every step, which costs a few lookups; what it is shown is made again only when the node
    /// reported it again or it is judged otherwise.
    fn show_integrations(&mut self, fresh: &[Topic]) -> Vec<Event> {
        let mut changed = Vec::new();
        let mut before = std::mem::take(&mut self.shown_to_integrations);
        let mut shown = Vec::with_capacity(self.reported.len());
        for (topic, event) in &self.reported {
            let as_reported = self.as_reported(event);
            let last = (before.iter().position(|last| last.topic == *topic))
                .map(|at| before.swap_remove(at));
            let now = match last {
                Some(last) if last.as_reported == as_reported && !fresh.contains(topic) => last,
                last => {
                    let last = last.map(|last| last.event);
                    let now = self.shown_to_integration(event, as_reported, last.as_ref());
                    if last.as_ref() != Some(&now) {
                        changed.push(now.clone());
                    }
                    ShownToIntegrations {
                        topic: topic.clone(),
                        as_reported,
                        event: now,
                    }
                }
            };
            shown.push(now);
        }
        self.shown_to_integrations = shown;
        changed
    }

    /// Whether an integration is shown `event`, the state the node reported last of a surface, output or station, as
    /// it is (`Some(true)`) or in its private form (`Some(false)`); nothing for a surface whose station the node does
    /// not know. Every kind of event has its rule here and in [`shown_to_integration`](Self::shown_to_integration).
    fn as_reported(&self, event: &Event) -> Option<bool> {
        match event {
            Event::SurfaceChanged { surface, screen } => self.surface_shown(surface, screen),
            Event::PlaybackChanged { playing } => {
                Some(self.playback_shown(&playing.output, playing.now.as_ref()))
            }
            Event::ProfileChanged { profiles } => {
                let mut keys = [&profiles.active.key, &profiles.default]
                    .into_iter()
                    .chain(profiles.selectable.iter().map(|profile| &profile.key));
                Some(!keys.any(|key| self.may_be_private(key)))
            }
            // A mode is the station's, whichever profile listens there, and names no profile.
            Event::ModeChanged { .. } => Some(true),
        }
    }

    /// What an integration is shown of `event`, the state the node reported last of a surface, output or station,
    /// judged [`as_reported`](Self::as_reported); `before` is what it was shown of it last.
    fn shown_to_integration(
        &self,
        event: &Event,
        as_reported: Option<bool>,
        before: Option<&Event>,
    ) -> Event {
        if as_reported == Some(true) {
            return event.clone();
        }
        match event {
            Event::SurfaceChanged { surface, screen } => match (as_reported, before) {
                // A surface that is not attached shows nothing new: what was shown of it stays.
                (None, Some(before)) => before.clone(),
                _ => Event::SurfaceChanged {
                    surface: surface.clone(),
                    screen: private_screen(screen),
                },
            },
            Event::PlaybackChanged { playing } => {
                // The volume is heard in the room, whoever listens, and is shown as it is.
                let Playing {
                    output,
                    volume,
                    now,
                    left_owner: _,
                } = playing;
                Event::PlaybackChanged {
                    playing: Playing {
                        output: output.clone(),
                        volume: *volume,
                        now: now.as_ref().map(private_now),
                        left_owner: None,
                    },
                }
            }
            Event::ProfileChanged { profiles } => {
                let Profiles {
                    station,
                    active,
                    default,
                    selectable,
                } = profiles;
                // No station offers a private profile or starts with one (F-PRF-3); were it among them, it would not
                // be named either.
                Event::ProfileChanged {
                    profiles: Profiles {
                        station: station.clone(),
                        active: match self.may_be_private(&active.key) {
                            true => Named {
                                key: private(),
                                name: PRIVATE.into(),
                            },
                            false => active.clone(),
                        },
                        default: match self.may_be_private(default) {
                            true => private(),
                            false => default.clone(),
                        },
                        selectable: (selectable.iter())
                            .filter(|profile| !self.may_be_private(&profile.key))
                            .cloned()
                            .collect(),
                    },
                }
            }
            Event::ModeChanged { .. } => event.clone(),
        }
    }

    /// Whether an integration is shown what the output `output` plays, which is `now`: not while a station on the
    /// output has a private profile active, nor while it plays a private profile's session, also once its station has
    /// left the profile, which does not stop the session, nor while its owner is one the household no longer has
    /// ([`may_be_private`](Self::may_be_private)). The owner `now` names and the one the core knows now are both asked,
    /// so that neither one reported before nor one an answer names otherwise is shown.
    pub(super) fn playback_shown(&self, output: &ConfigKey, now: Option<&Now>) -> bool {
        let private_there = (self.config.stations.iter())
            .filter(|station| output_key(&station.output, &station.device).as_ref() == Some(output))
            .any(|station| self.private_active(&station.key));
        // What the output let go of while it held it paused is a session too, which a going on plays again for its
        // owner.
        let session = (self.core.session(output).map(|session| session.owner))
            .or_else(|| self.core.left_owner(output).cloned());
        let mut owners = (now.and_then(|now| now.owner.as_ref()))
            .into_iter()
            .chain(&session);
        !private_there && !owners.any(|owner| self.may_be_private(owner))
    }

    /// Whether an integration is shown what the surface `surface` shows, which is `screen`: not while it asks for the
    /// PIN of a private profile, nor while its station has a private profile active or what the station's output plays
    /// is not shown. A name that devices of several stations' surfaces have, as virtual surfaces may, is shown only
    /// when every one of them would be. Nothing is said of a surface that is not attached, whose station the node does
    /// not know.
    pub(super) fn surface_shown(&self, surface: &ConfigKey, screen: &Shown) -> Option<bool> {
        if let ScreenId::Pin(profile) = &screen.screen
            && self.may_be_private(profile)
        {
            return Some(false);
        }
        let name = surface.to_string();
        let mut stations = (self.surfaces.values())
            .filter(|instance| instance.devices.contains_key(&name))
            .map(|instance| &instance.station)
            .peekable();
        stations.peek()?;
        Some(stations.all(|station| self.station_shown(station)))
    }

    /// Whether an integration is shown the station `station` and may act on it: not while it has a private profile
    /// active, nor while what its output plays is not shown ([`playback_shown`](Self::playback_shown)), as after the
    /// station left a private profile whose session plays on. Nothing is shown of a station the node does not know.
    pub(super) fn station_shown(&self, station: &ConfigKey) -> bool {
        let Some(config) = (self.config.stations.iter()).find(|config| config.key == *station)
        else {
            return false;
        };
        let output = output_key(&config.output, &config.device);
        let now = (output.as_ref())
            .and_then(|output| self.playing.get(output))
            .and_then(Option::as_ref);
        let output_shown = (output.as_ref()).is_none_or(|output| self.playback_shown(output, now));
        !self.private_active(station) && output_shown
    }

    /// Keeps the changes the integrations were not handed yet, as the clients of the API take them.
    pub(super) fn keep_unhanded(&mut self) {
        let unhanded = self.changes[self.handed..].to_vec();
        self.unhanded.extend(unhanded);
        self.handed = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The requests refused while too many wait take as little room however many there are, and each is still
    /// answered once.
    #[test]
    fn requests_refused_are_kept_as_runs() {
        let asked = Shared::default();
        let mut host = Requests(asked.clone());
        for _ in 0..WAITING_AT_MOST + 100_000 {
            host.query("station.mode".into(), "{}".into());
        }
        assert_eq!(asked.lock().waiting.len(), WAITING_AT_MOST);
        let first = WAITING_AT_MOST as u64 + 1;
        assert_eq!(asked.lock().refused, [(first, first + 99_999)]);
        // A step performs some of those that wait, and those asked then wait until as many wait again.
        asked.lock().waiting.pop_front();
        asked.lock().refused.clear();
        let accepted = host.query("station.mode".into(), "{}".into());
        let refused = (0..3)
            .map(|_| host.query("station.mode".into(), "{}".into()))
            .collect::<Vec<_>>();
        assert_eq!(asked.lock().waiting.back().unwrap().number, accepted);
        assert_eq!(asked.lock().refused, [(refused[0], refused[2])]);
    }
}
