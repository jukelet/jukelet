//! The connection to the broker, kept on a thread of the client's own.
//!
//! The thread runs rumqttc's blocking client, which drives the connection in a tokio runtime of its own on that
//! thread: the host needs no runtime for it, and the thread the host calls the plugin on only puts requests into a
//! channel and takes events out of another, neither of which waits.

use crate::settings::{Password, Settings};
use crate::{Event, Link, Refused};
use rumqttc::{
    ConnectReturnCode, ConnectionError, LastWill, MqttOptions, Outgoing, Packet, Publish, QoS,
    Request, Subscribe,
};
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What `<base>/status` says while the node is connected.
pub const ONLINE: &str = "online";

/// What `<base>/status` says when the node is not connected: published by the broker as the node's last will, or by
/// the client before it disconnects.
pub const OFFLINE: &str = "offline";

/// How many messages and subscriptions wait at most to be sent. Enough for the state and discovery of a household
/// published at once on a connection.
pub const WAITING: usize = 256;

/// The largest message the client sends or passes on, 256 KiB: much more than the discovery of a household needs,
/// and less than any broker's own limit. A larger one that comes is said ([`Event::TooLarge`]) and not passed on.
pub const LARGEST: usize = 256 * 1024;

/// The largest packet the client reads, 1 MiB. One larger cannot be passed over without reading it, so it ends the
/// connection; reading any packet MQTT allows, up to 256 MiB, would hold that much memory on a small node.
pub const READ: usize = 1024 * 1024;

/// How many messages wait at most for [`Link::events`], messages too large counted with them, and how many bytes of
/// messages. Past either, the oldest of them is dropped, and that is said ([`Event::Overflow`]). [`Event::Connected`]
/// and [`Event::Disconnected`] are never dropped, as the node publishes its state again on a connection; they come at
/// most once each per attempt to connect, which the pauses between attempts pace.
pub const KEPT_EVENTS: usize = 1024;
pub const KEPT_BYTES: usize = 4 * 1024 * 1024;

/// How long a client that is dropped waits at most for its thread to say `offline` and disconnect, well within the
/// time a press may take: the thread finishes on its own after it.
const ENDING: Duration = Duration::from_millis(50);

/// How often a client that is dropped looks whether its thread has ended.
const LOOK: Duration = Duration::from_millis(2);

/// The times of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// How long the connection may be quiet before the client asks the broker whether it is still there; the broker
    /// takes the node for lost after one and a half times as long without a word, and then publishes its last will.
    /// At least a second.
    pub keep_alive: Duration,
    /// The pause before the first attempt to connect again.
    pub first_retry: Duration,
    /// The longest pause between attempts to connect.
    pub longest_retry: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            keep_alive: Duration::from_secs(30),
            first_retry: Duration::from_secs(1),
            longest_retry: Duration::from_secs(60),
        }
    }
}

/// What the client and its thread share.
struct Shared {
    /// Whether the broker has taken the connection and it has not broken since.
    connected: AtomicBool,
    /// What the thread said, waiting for [`Link::events`].
    said: Mutex<Said>,
    /// The filters subscribed to, made again on every connection. Changed together with `connected`, so that a
    /// filter added while a connection begins is subscribed to once at least.
    filters: Mutex<BTreeSet<String>>,
    /// Whether the client was dropped.
    ending: AtomicBool,
    /// Whether the client, when dropped, asked for the connection to be closed: the thread then sends what it was
    /// given before it ends.
    parting: AtomicBool,
}

impl Shared {
    fn filters(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.filters.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The events that wait for [`Link::events`], within [`KEPT_EVENTS`] and [`KEPT_BYTES`].
#[derive(Default)]
struct Said {
    events: VecDeque<Event>,
    /// How many of them may be dropped, and the bytes of the messages among them.
    droppable: usize,
    bytes: usize,
    /// How many were dropped since the last call.
    dropped: usize,
}

impl Said {
    fn push(&mut self, event: Event) {
        self.droppable += usize::from(droppable(&event));
        self.bytes += payload(&event);
        self.events.push_back(event);
        while self.droppable > KEPT_EVENTS || self.bytes > KEPT_BYTES {
            let Some(oldest) = self.events.iter().position(droppable) else {
                break;
            };
            let Some(dropped) = self.events.remove(oldest) else {
                break;
            };
            self.droppable -= 1;
            self.bytes -= payload(&dropped);
            self.dropped += 1;
        }
    }

    /// How many events came since the last call, those dropped included.
    fn came(&self) -> usize {
        self.events.len() + self.dropped
    }

    fn take(&mut self) -> Vec<Event> {
        let overflow = (self.dropped > 0).then_some(Event::Overflow {
            dropped: self.dropped,
        });
        self.dropped = 0;
        self.droppable = 0;
        self.bytes = 0;
        overflow.into_iter().chain(self.events.drain(..)).collect()
    }
}

/// Whether an event may be dropped when too many wait: a message, or one too large.
fn droppable(event: &Event) -> bool {
    matches!(event, Event::Message { .. } | Event::TooLarge { .. })
}

/// The bytes of a message's payload; none for another event.
fn payload(event: &Event) -> usize {
    match event {
        Event::Message { payload, .. } => payload.len(),
        _ => 0,
    }
}

/// A connection to a broker, made and made again on a thread of its own until the client is dropped.
pub struct Client {
    requests: rumqttc::Client,
    shared: Arc<Shared>,
    wake: Sender<()>,
    status: String,
    working: Option<JoinHandle<()>>,
}

impl Client {
    /// Starts a client with the settings and the usual times. It connects on its own thread, and says so with
    /// [`Event::Connected`].
    pub fn start(settings: &Settings) -> Result<Client, String> {
        Client::start_with(settings, Timing::default())
    }

    pub fn start_with(settings: &Settings, timing: Timing) -> Result<Client, String> {
        settings.check()?;
        if timing.keep_alive < Duration::from_secs(1) {
            return Err("the keep-alive of MQTT is at least a second".into());
        }
        if timing.first_retry.is_zero() || timing.first_retry > timing.longest_retry {
            return Err("the first pause before connecting again is not zero, and not longer than the longest".into());
        }
        let status = settings.status_topic();
        let mut options = MqttOptions::new(
            settings.client_id(),
            settings.broker.host.as_str(),
            settings.broker.port,
        );
        options
            .set_keep_alive(timing.keep_alive)
            .set_clean_session(true)
            .set_max_packet_size(READ, LARGEST)
            .set_last_will(LastWill::new(&status, OFFLINE, QoS::AtLeastOnce, true));
        if let Some(user) = &settings.user {
            let password = settings.password.as_ref().map(Password::reveal);
            options.set_credentials(user.as_str(), password.unwrap_or_default());
        }
        let shared = Arc::new(Shared {
            connected: AtomicBool::new(false),
            said: Mutex::default(),
            filters: Mutex::new(BTreeSet::new()),
            ending: AtomicBool::new(false),
            parting: AtomicBool::new(false),
        });
        let (wake, woken) = mpsc::channel();
        let (hand, handed) = mpsc::channel();
        let worker = Worker {
            shared: Arc::clone(&shared),
            woken,
            status: status.clone(),
            timing,
        };
        let working = (std::thread::Builder::new().name("mqtt".into()))
            .spawn(move || {
                // Made on this thread, which its runtime then belongs to.
                let (requests, connection) = rumqttc::Client::new(options, WAITING);
                if hand.send(requests.clone()).is_ok() {
                    worker.run(requests, connection);
                }
            })
            .map_err(|error| format!("the MQTT client's thread could not start: {error}"))?;
        let requests = (handed.recv()).map_err(|_| "the MQTT client could not start".to_owned())?;
        Ok(Client {
            requests,
            shared,
            wake,
            status,
            working: Some(working),
        })
    }

    /// Whether the broker has taken the connection and it has not broken since.
    pub fn connected(&self) -> bool {
        self.shared.connected.load(Ordering::SeqCst)
    }

    /// How many events came since [`Link::events`] was last called, those dropped to keep within bounds included.
    pub fn waiting(&self) -> usize {
        self.shared.said().came()
    }

    fn send(&self, topic: &str, payload: &[u8], retain: bool) -> Result<(), Refused> {
        check_topic(topic)?;
        // The fixed header, the topic's length and the topic come before the payload.
        if 5 + 2 + topic.len() + payload.len() > LARGEST {
            return Err(Refused::TooLarge);
        }
        if !self.connected() {
            return Err(Refused::NotConnected);
        }
        (self
            .requests
            .try_publish(topic, QoS::AtMostOnce, retain, payload))
        .map_err(|_| self.not_taken())
    }

    /// Why the channel to the thread took no request: the thread ended, or the channel is full.
    fn not_taken(&self) -> Refused {
        if self.working.as_ref().is_none_or(JoinHandle::is_finished) {
            Refused::Stopped
        } else {
            Refused::Full
        }
    }
}

impl Link for Client {
    fn publish(&self, topic: &str, payload: &[u8]) -> Result<(), Refused> {
        self.send(topic, payload, false)
    }

    fn publish_retained(&self, topic: &str, payload: &[u8]) -> Result<(), Refused> {
        self.send(topic, payload, true)
    }

    fn subscribe(&self, filter: &str) -> Result<(), Refused> {
        check_filter(filter)?;
        let mut filters = self.shared.filters();
        if !filters.insert(filter.to_owned()) {
            return Ok(());
        }
        if self.connected()
            && self
                .requests
                .try_subscribe(filter, QoS::AtMostOnce)
                .is_err()
        {
            // Not kept either, so that asking again subscribes.
            filters.remove(filter);
            return Err(self.not_taken());
        }
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        self.shared.said().take()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Parting is said before ending, so that the thread, which ends at the first event after the end unless the
        // client parts, never sees the one without the other.
        if self.connected() {
            let offline = self
                .requests
                .try_publish(&self.status, QoS::AtMostOnce, true, OFFLINE);
            if offline.is_ok() && self.requests.try_disconnect().is_ok() {
                self.shared.parting.store(true, Ordering::SeqCst);
            }
        }
        self.shared.ending.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        // A drop takes the thread that drops the plugin for [`ENDING`] at most. A thread that has not ended by then, as
        // one in the middle of an attempt to connect, ends on its own when the attempt does, and is left to it.
        let until = Instant::now() + ENDING;
        if let Some(working) = self.working.take() {
            while !working.is_finished() && Instant::now() < until {
                std::thread::sleep(LOOK);
            }
            if working.is_finished() {
                let _ = working.join();
            }
        }
    }
}

/// The client's thread.
struct Worker {
    shared: Arc<Shared>,
    woken: Receiver<()>,
    status: String,
    timing: Timing,
}

impl Worker {
    /// Drives the connection until the client ends. `_requests` keeps the channel of requests open meanwhile.
    fn run(self, _requests: rumqttc::Client, mut connection: rumqttc::Connection) {
        let mut pause = self.timing.first_retry;
        let mut since: Option<Instant> = None;
        loop {
            let polled = connection.recv();
            let ending = self.shared.ending.load(Ordering::SeqCst);
            let parting = self.shared.parting.load(Ordering::SeqCst);
            match polled {
                // The channel of requests stays open while the thread runs; kept for safety.
                Err(_) => return,
                Ok(Err(error)) => {
                    self.lost();
                    if ending {
                        return;
                    }
                    if since
                        .take()
                        .is_some_and(|since| since.elapsed() >= self.timing.longest_retry)
                    {
                        pause = self.timing.first_retry;
                    }
                    let reason = reason(&error);
                    self.say(Event::Disconnected {
                        reason,
                        again_in: pause,
                    });
                    match self.woken.recv_timeout(pause) {
                        Err(RecvTimeoutError::Timeout) => {}
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                    }
                    pause = (pause * 2).min(self.timing.longest_retry);
                }
                Ok(Ok(rumqttc::Event::Outgoing(Outgoing::Disconnect))) => {
                    self.lost();
                    return;
                }
                // Dropped without a disconnection asked for: closing the connection lets the broker publish the
                // last will.
                Ok(Ok(_)) if ending && !parting => return,
                Ok(Ok(rumqttc::Event::Incoming(Packet::ConnAck(_)))) => {
                    since = Some(Instant::now());
                    // First on the connection, ahead of what the channel of requests still holds from before it:
                    // what rumqttc has pending goes out before that, and a clean session began with none. This rests
                    // on how rumqttc's event loop works inside (`EventLoop::pending`, checked in rumqttc 0.25.1), not
                    // on a promise of its interface: check it again on every upgrade of rumqttc.
                    let filters = self.shared.filters();
                    let pending = &mut connection.eventloop.pending;
                    let mut online = Publish::new(&self.status, QoS::AtMostOnce, ONLINE);
                    online.retain = true;
                    pending.push_back(Request::Publish(online));
                    for filter in filters.iter() {
                        let subscribe = Subscribe::new(filter.as_str(), QoS::AtMostOnce);
                        pending.push_back(Request::Subscribe(subscribe));
                    }
                    self.shared.connected.store(true, Ordering::SeqCst);
                    drop(filters);
                    self.say(Event::Connected);
                }
                Ok(Ok(rumqttc::Event::Incoming(Packet::Publish(publish)))) => {
                    let bytes = publish.payload.len();
                    self.say(match bytes > LARGEST {
                        true => Event::TooLarge {
                            topic: publish.topic,
                            bytes,
                        },
                        false => Event::Message {
                            topic: publish.topic,
                            payload: publish.payload.to_vec(),
                            retained: publish.retain,
                        },
                    });
                }
                Ok(Ok(_)) => {}
            }
        }
    }

    fn lost(&self) {
        let _filters = self.shared.filters();
        self.shared.connected.store(false, Ordering::SeqCst);
    }

    fn say(&self, event: Event) {
        self.shared.said().push(event);
    }
}

/// Why a connection broke or could not be made, in words.
fn reason(error: &ConnectionError) -> String {
    match error {
        ConnectionError::ConnectionRefused(code) => match code {
            ConnectReturnCode::BadUserNamePassword => {
                "the broker refused the node: the user or the password is wrong".into()
            }
            ConnectReturnCode::NotAuthorized => "the broker refused the node: it may not connect".into(),
            ConnectReturnCode::BadClientId => {
                "the broker refused the node: it does not take the base topic as the client's identifier".into()
            }
            ConnectReturnCode::ServiceUnavailable => "the broker refused the node: it is not available".into(),
            ConnectReturnCode::RefusedProtocolVersion => {
                "the broker refused the node: it does not speak MQTT 3.1.1".into()
            }
            ConnectReturnCode::Success => "the broker answered the connection oddly".into(),
        },
        ConnectionError::NetworkTimeout => "the broker did not answer in time".into(),
        ConnectionError::Io(error) => format!("the connection to the broker failed: {error}"),
        other => format!("the connection to the broker failed: {other}"),
    }
}

/// Checks a topic to publish to: not empty, no wildcard, no NUL, at most 65535 bytes.
pub fn check_topic(topic: &str) -> Result<(), Refused> {
    let refused = |why: &str| {
        Err(Refused::Topic(format!(
            "'{topic}' is not a topic to publish to: {why}"
        )))
    };
    if topic.is_empty() {
        return refused("it is empty");
    }
    if topic.contains(['+', '#']) {
        return refused("`+` and `#` are wildcards, for subscribing");
    }
    if topic.contains('\0') {
        return refused("it contains NUL");
    }
    if topic.len() > usize::from(u16::MAX) {
        return refused("it is longer than 65535 bytes");
    }
    Ok(())
}

/// Checks a filter to subscribe to: a topic whose levels may be `+`, and whose last level may be `#`.
pub fn check_filter(filter: &str) -> Result<(), Refused> {
    let refused = |why: &str| {
        Err(Refused::Topic(format!(
            "'{filter}' is not a filter to subscribe to: {why}"
        )))
    };
    if filter.is_empty() {
        return refused("it is empty");
    }
    if filter.contains('\0') {
        return refused("it contains NUL");
    }
    if filter.len() > usize::from(u16::MAX) {
        return refused("it is longer than 65535 bytes");
    }
    let levels: Vec<&str> = filter.split('/').collect();
    for (index, level) in levels.iter().enumerate() {
        if level.contains('#') && (*level != "#" || index + 1 != levels.len()) {
            return refused("`#` is a level of its own, and the last");
        }
        if level.contains('+') && *level != "+" {
            return refused("`+` is a level of its own");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_are_never_dropped_and_messages_too_large_are() {
        let mut said = Said::default();
        said.push(Event::Connected);
        let too_large = Event::TooLarge {
            topic: "jukelet/command/big".into(),
            bytes: LARGEST + 1,
        };
        for _ in 0..KEPT_EVENTS + 10 {
            said.push(too_large.clone());
        }
        let disconnected = Event::Disconnected {
            reason: "the broker closed the connection".into(),
            again_in: Duration::from_secs(1),
        };
        said.push(disconnected.clone());
        assert_eq!(said.came(), KEPT_EVENTS + 12);
        let events = said.take();
        assert_eq!(
            events[..2],
            [Event::Overflow { dropped: 10 }, Event::Connected]
        );
        assert_eq!(events.len(), KEPT_EVENTS + 3);
        assert_eq!(events.last(), Some(&disconnected));
        assert_eq!(said.came(), 0);
    }

    #[test]
    fn topics_and_filters_are_checked() {
        assert_eq!(check_topic("jukelet/output/den/state"), Ok(()));
        assert_eq!(check_topic("jukelet/ąę"), Ok(()));
        for topic in ["", "jukelet/+/state", "jukelet/#", "a\0b"] {
            assert!(
                matches!(check_topic(topic), Err(Refused::Topic(_))),
                "{topic:?}"
            );
        }
        assert!(matches!(
            check_topic(&"a".repeat(65536)),
            Err(Refused::Topic(_))
        ));
        for filter in [
            "jukelet/command/#",
            "#",
            "+",
            "jukelet/+/set",
            "+/+/#",
            "jukelet/status",
        ] {
            assert_eq!(check_filter(filter), Ok(()), "{filter}");
        }
        for filter in [
            "",
            "jukelet/#/set",
            "jukelet/a#",
            "jukelet/a+",
            "jukelet/+a/b",
            "a\0b",
        ] {
            assert!(
                matches!(check_filter(filter), Err(Refused::Topic(_))),
                "{filter:?}"
            );
        }
    }

    #[test]
    fn times_are_checked() {
        let settings = Settings::new(crate::Broker::parse("mqtt://127.0.0.1:9").unwrap());
        let start = |timing: Timing| Client::start_with(&settings, timing).err();
        let usual = Timing::default();
        assert!(
            start(Timing {
                keep_alive: Duration::from_millis(500),
                ..usual
            })
            .is_some()
        );
        assert!(
            start(Timing {
                first_retry: Duration::ZERO,
                ..usual
            })
            .is_some()
        );
        assert!(
            start(Timing {
                first_retry: Duration::from_secs(61),
                ..usual
            })
            .is_some()
        );
    }
}
