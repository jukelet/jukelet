//! The MQTT plugin (F-ACT-12, C-15): the node's state and commands on a broker of the household, where Home Assistant
//! discovers them.
//!
//! This part is the client: [`Client`] keeps a connection to the broker of the [`Settings`] on a thread of its own,
//! so that a call from the host never waits for the network, and the rest of the plugin uses it through
//! [`Link`]. MQTT 3.1.1 over TCP, without TLS.
//!
//! - The node says whether it is connected at `<base>/status`, retained: the broker publishes `offline` there for it
//!   when the connection is lost (its last will), the client publishes `online` on every connection and `offline`
//!   before it disconnects. These are the payloads Home Assistant takes for available and not available by default.
//! - The session is clean: the broker keeps nothing for the node while it is away, so that no command waits there to
//!   be run late. On each connection the client sends `online` and subscribes again to every filter before anything
//!   else, and then says [`Event::Connected`]; what the plugin keeps retained is its to publish again then.
//! - A message goes at most once. One published while the client is not connected is refused rather than kept. One
//!   the client took just before a connection broke may be lost, or sent on the next connection after `online`; the
//!   state published again on that connection replaces it.
//! - A message larger than [`client::LARGEST`] is neither sent nor passed on; one larger than [`client::READ`] cannot
//!   be read past, and ends the connection. Events wait for [`Link::events`] within [`client::KEPT_EVENTS`] and
//!   [`client::KEPT_BYTES`]; past them the oldest messages are dropped, and that is said. A connection or its break
//!   is never dropped.
//! - A connection that breaks or cannot be made is tried again after a pause that doubles from
//!   [`Timing::first_retry`] up to [`Timing::longest_retry`], and starts again from the first once a connection has
//!   lasted as long as the longest pause.

pub mod client;
pub mod integration;
pub mod said;
pub mod settings;
pub mod state;

pub use client::{Client, Timing};
pub use integration::Mqtt;
pub use said::Said;
pub use settings::{Broker, Password, SETTINGS_SCHEMA, Settings, SettingsDocument};

use std::fmt;
use std::time::Duration;

/// What the plugin needs of a connection to a broker. The plugin uses [`Client`]; tests of what the plugin publishes
/// and how it answers put a connection of their own in its place.
pub trait Link {
    /// Publishes a message that the broker hands to the subscribers of the topic now, and keeps for none.
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<(), Refused>;
    /// Publishes a message that the broker keeps for the topic and hands to every later subscriber, in place of the
    /// one it kept. An empty payload takes the kept message away.
    fn publish_retained(&self, topic: &str, payload: &[u8]) -> Result<(), Refused>;
    /// Subscribes to the topics a filter matches (`+` one level, `#` every level below): now when connected, and on
    /// every later connection. A filter subscribed to twice is one subscription; one refused is not kept, and is
    /// subscribed to when asked again.
    fn subscribe(&self, filter: &str) -> Result<(), Refused>;
    /// What happened since the last call, in order, without waiting.
    fn events(&mut self) -> Vec<Event>;
}

/// What happened to the connection, or came through it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The broker took a connection. The client sends `online` and its subscriptions on it before anything else.
    Connected,
    /// A connection broke, or the broker could not be reached or refused the node; the client tries again after
    /// `again_in`.
    Disconnected { reason: String, again_in: Duration },
    /// A message on a topic one of the filters matches. `retained` is set for a message the broker kept from
    /// before the subscription.
    Message {
        topic: String,
        payload: Vec<u8>,
        retained: bool,
    },
    /// A message larger than [`client::LARGEST`] came on a topic one of the filters matches, and was dropped.
    TooLarge { topic: String, bytes: usize },
    /// Messages were dropped because more waited than the client keeps: the oldest ones, those too large counted with
    /// them. It comes first in what [`Link::events`] gives.
    Overflow { dropped: usize },
}

/// Why a message was not published or a filter not subscribed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The topic or the filter is not one MQTT allows.
    Topic(String),
    /// The message is larger than the client sends ([`client::LARGEST`]).
    TooLarge,
    /// The client is not connected; nothing is kept for later.
    NotConnected,
    /// More is waiting to be sent than the client keeps.
    Full,
    /// The client has stopped.
    Stopped,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Topic(why) => f.write_str(why),
            Refused::TooLarge => write!(
                f,
                "the message is larger than the {} bytes the client sends",
                client::LARGEST
            ),
            Refused::NotConnected => f.write_str("the client is not connected to the broker"),
            Refused::Full => {
                f.write_str("more is waiting to be sent to the broker than the client keeps")
            }
            Refused::Stopped => f.write_str("the client has stopped"),
        }
    }
}

impl std::error::Error for Refused {}
