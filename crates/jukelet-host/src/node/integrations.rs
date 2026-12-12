//! The integrations of the configuration (F-ACT-12, contract 0.17): plugins that follow what the node does and ask it
//! to act through the application API.
//!
//! The node hands each instance every change of the API's stream, after the state it last reported of every
//! surface, output and station, and performs what it asks at the next step, as [`Caller::integration`], answering
//! each request once. It does all of it on its own thread, in [`Node::pump`], where it also gives each instance its
//! turn ([`Integration::poll`]).
//!
//! An integration is made by [`Node::integrate`], with the secrets its settings name filled in from the identity
//! data: at the start, again once the program gives the node its identity data, and after the configuration
//! changes. One that cannot be made does not stop the node: the log says why, and it is tried again then. One that
//! failed, by a panic in a call or while it was made, is made anew after a wait, as a source, an output or a surface
//! is ([`Node::make_anew`]).

use super::contain::{self, Contained};
use super::{Fuse, Node, Plugins, Settings, unavailable};
use crate::identity::Identity;
use jukelet_api::Kind;
use jukelet_api::stream::{Event, Topic};
use jukelet_core::config::PluginInstance;
use jukelet_domain::id::ConfigKey;
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::integration::Integration;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// An instance of an integration plugin.
pub(super) struct IntegrationInstance {
    /// The instance as the configuration has it, with its secrets named and not filled in.
    pub(super) instance: PluginInstance,
    pub(super) plugin: Contained<dyn Integration>,
    /// What it asked and the node has not performed yet.
    asked: Rc<RefCell<Asked>>,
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

/// The host's side of an integration: each request is numbered and waits for the node's next step.
struct Requests(Rc<RefCell<Asked>>);

impl Requests {
    fn ask(&mut self, kind: Kind, name: String, input: String) -> u64 {
        let mut asked = self.0.borrow_mut();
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
                Err(Unmade::Plugin(reason)) => {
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
        let asked = Rc::new(RefCell::new(Asked::default()));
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
        for event in &fresh {
            let of = topic(event);
            match self.reported.iter_mut().find(|(topic, _)| *topic == of) {
                Some((_, last)) => *last = event.clone(),
                None => self.reported.push((of, event.clone())),
            }
        }
        if self.integrations.is_empty() {
            return;
        }
        let as_json = |event: &Event| serde_json::to_string(event).unwrap_or_default();
        for made in self.integrations.values_mut() {
            let handed = match made.started {
                true => &fresh[..],
                false => {
                    made.started = true;
                    for (_, event) in &self.reported {
                        made.plugin.changed(as_json(event));
                    }
                    &[]
                }
            };
            for event in handed {
                made.plugin.changed(as_json(event));
            }
            made.plugin.poll();
        }
        let keys: Vec<ConfigKey> = self.integrations.keys().cloned().collect();
        for key in keys {
            let (now, refused) = match self.integrations.get(&key) {
                // What an instance that failed asked is dropped with it: nobody is left to answer.
                Some(made) if made.plugin.failed() => {
                    let mut asked = made.asked.borrow_mut();
                    asked.waiting.clear();
                    asked.refused.clear();
                    continue;
                }
                Some(made) => {
                    let mut asked = made.asked.borrow_mut();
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
        let asked = Rc::new(RefCell::new(Asked::default()));
        let mut host = Requests(asked.clone());
        for _ in 0..WAITING_AT_MOST + 100_000 {
            host.query("station.mode".into(), "{}".into());
        }
        assert_eq!(asked.borrow().waiting.len(), WAITING_AT_MOST);
        let first = WAITING_AT_MOST as u64 + 1;
        assert_eq!(asked.borrow().refused, [(first, first + 99_999)]);
        // A step performs some of those that wait, and those asked then wait until as many wait again.
        asked.borrow_mut().waiting.pop_front();
        asked.borrow_mut().refused.clear();
        let accepted = host.query("station.mode".into(), "{}".into());
        let refused = (0..3)
            .map(|_| host.query("station.mode".into(), "{}".into()))
            .collect::<Vec<_>>();
        assert_eq!(asked.borrow().waiting.back().unwrap().number, accepted);
        assert_eq!(asked.borrow().refused, [(refused[0], refused[2])]);
    }
}
