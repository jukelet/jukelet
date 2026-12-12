//! A connection that says in the node's log what became of it: that it was made, why it broke or could not be made,
//! as when the broker turns the node away for a wrong password, and that it was made again; and a message too large
//! to send. The plugin passes nothing of its connection on to the node, which would otherwise show an integration
//! that runs while the broker gets nothing, with nothing to say why.
//!
//! A connection that is tried again and again for one reason is said once, until the reason changes or a connection
//! is made: the client tries again every minute at most, which would fill the log.

use crate::{Event, Link, Refused, client};

/// A connection to a broker, as [`Link`], that says what became of it through `say`.
pub struct Said<L: Link, S: Fn(&str)> {
    link: L,
    /// The broker, as the lines name it.
    broker: String,
    say: S,
    /// Why the last connection broke or could not be made, once it was said.
    broke: Option<String>,
    /// Whether a connection was made since the client started.
    connected: bool,
}

impl<L: Link, S: Fn(&str)> Said<L, S> {
    /// The connection `link` to the broker `broker`, saying what became of it through `say`.
    pub fn new(link: L, broker: impl Into<String>, say: S) -> Self {
        Said {
            link,
            broker: broker.into(),
            say,
            broke: None,
            connected: false,
        }
    }
}

impl<L: Link, S: Fn(&str)> Link for Said<L, S> {
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<(), Refused> {
        self.link.publish(topic, payload)
    }

    fn publish_retained(&self, topic: &str, payload: &[u8]) -> Result<(), Refused> {
        let published = self.link.publish_retained(topic, payload);
        if published == Err(Refused::TooLarge) {
            (self.say)(&format!(
                "the message for '{topic}' on the MQTT broker {} has {} bytes, more than the {} the client sends: \
                 what the broker kept for it is taken away",
                self.broker,
                payload.len(),
                client::LARGEST
            ));
        }
        published
    }

    fn subscribe(&self, filter: &str) -> Result<(), Refused> {
        self.link.subscribe(filter)
    }

    fn events(&mut self) -> Vec<Event> {
        let events = self.link.events();
        for event in &events {
            match event {
                Event::Connected => {
                    let again = match (self.connected, self.broke.take()) {
                        (false, _) => "",
                        (true, Some(_)) => " again",
                        (true, None) => continue,
                    };
                    self.connected = true;
                    (self.say)(&format!(
                        "connected to the MQTT broker {}{again}",
                        self.broker
                    ));
                }
                Event::Disconnected { reason, again_in } if self.broke.as_ref() != Some(reason) => {
                    (self.say)(&format!(
                        "the MQTT broker {}: {reason}; the client tries again in {} s, and this is not said \
                         again until the reason changes or a connection is made",
                        self.broker,
                        again_in.as_secs().max(1)
                    ));
                    self.broke = Some(reason.clone());
                }
                _ => {}
            }
        }
        events
    }
}
