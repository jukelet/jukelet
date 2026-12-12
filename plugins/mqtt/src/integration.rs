//! The plugin as an integration (contract 0.17): it follows the node's stream and keeps the node's state on the
//! broker, retained, as [`state`](crate::state) says. What the broker is to keep is published when the client is
//! connected, and all of it again on every connection, as the session is clean and the broker may have lost it.

use crate::state::State;
use crate::{Link, Refused};
use jukelet_plugin_api::integration::Integration;
use std::collections::{BTreeMap, BTreeSet};

/// The plugin `mqtt` over a connection to a broker.
pub struct Mqtt<L: Link> {
    link: L,
    /// The topic every topic of the node's state begins with.
    base: String,
    state: State,
    /// What the broker is to keep, by topic.
    retained: BTreeMap<String, Vec<u8>>,
    /// The topics whose message the broker has not been sent yet.
    unsent: BTreeSet<String>,
}

impl<L: Link> Mqtt<L> {
    /// The integration over `link`, whose topics begin with `base`.
    pub fn new(link: L, base: impl Into<String>) -> Self {
        Self {
            link,
            base: base.into(),
            state: State::default(),
            retained: BTreeMap::new(),
            unsent: BTreeSet::new(),
        }
    }

    /// The connection, for a test that looks at what was sent.
    pub fn link(&mut self) -> &mut L {
        &mut self.link
    }

    /// Takes what the broker is to keep now, and marks what differs from what it was sent to be sent.
    fn retain(&mut self) {
        for (topic, payload) in self.state.retained() {
            let topic = format!("{}/{topic}", self.base);
            let payload = payload.clone().into_bytes();
            if self.retained.get(&topic) != Some(&payload) {
                self.retained.insert(topic.clone(), payload);
                self.unsent.insert(topic);
            }
        }
    }

    /// Sends the broker what it has not been sent, while the client takes it.
    fn send(&mut self) {
        while let Some(topic) = self.unsent.first().cloned() {
            let payload = &self.retained[&topic];
            match self.link.publish_retained(&topic, payload) {
                // Sent again on the next connection.
                Err(Refused::NotConnected | Refused::Stopped) => return,
                // Sent at the next turn, when the client has sent some of what waits.
                Err(Refused::Full) => return,
                // A message larger than the client sends, as one with a very long title, takes what the broker kept
                // of the topic away, rather than leaving the state before it there; the next change tries its own.
                Err(Refused::TooLarge) => match self.link.publish_retained(&topic, &[]) {
                    Err(Refused::NotConnected | Refused::Stopped | Refused::Full) => return,
                    Ok(()) | Err(Refused::Topic(_) | Refused::TooLarge) => {
                        self.unsent.remove(&topic);
                    }
                },
                // A topic the client does not take cannot be taken away either.
                Ok(()) | Err(Refused::Topic(_)) => {
                    self.unsent.remove(&topic);
                }
            }
        }
    }
}

impl<L: Link> Integration for Mqtt<L> {
    fn changed(&mut self, event: String) {
        self.state.changed(&event);
        self.retain();
    }

    /// The plugin asks the node nothing yet.
    fn answered(&mut self, _request: u64, _answer: Result<String, String>) {}

    fn poll(&mut self) {
        for event in self.link.events() {
            if event == crate::Event::Connected {
                self.unsent.extend(self.retained.keys().cloned());
            }
        }
        self.send();
    }
}
