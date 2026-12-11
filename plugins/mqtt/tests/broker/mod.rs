//! A made-up MQTT broker for the tests: MQTT 3.1.1 over TCP on the loopback, with retained messages, wildcards and
//! last wills, and everything it saw kept for the tests to look at. It knows QoS 0 and 1, keeps no sessions, and can
//! be told to refuse connections, to drop every one it has, to answer none, or to stop reading what it is sent.

use bytes::BytesMut;
use rumqttc::{
    ConnAck, ConnectReturnCode, Packet, PubAck, Publish, QoS, SubAck, SubscribeReasonCode,
};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The largest packet the broker takes and sends.
const LARGEST: usize = 4 * 1024 * 1024;

/// A last will, as a client asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Will {
    pub topic: String,
    pub payload: Vec<u8>,
    pub retain: bool,
    pub qos: u8,
}

/// What the broker saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    Connected {
        client: String,
        user: Option<String>,
        password: Option<String>,
        will: Option<Will>,
        keep_alive: u16,
        clean: bool,
    },
    Refused {
        client: String,
    },
    Published {
        client: String,
        topic: String,
        payload: Vec<u8>,
        retain: bool,
        qos: u8,
    },
    Subscribed {
        client: String,
        filter: String,
    },
    /// The client said DISCONNECT before it closed the connection.
    Disconnected {
        client: String,
    },
    /// The connection closed without a DISCONNECT; the broker published the client's will.
    Lost {
        client: String,
    },
}

struct Session {
    number: u64,
    stream: TcpStream,
    filters: Vec<String>,
}

#[derive(Default)]
struct State {
    seen: Vec<(Instant, Seen)>,
    retained: BTreeMap<String, Vec<u8>>,
    sessions: Vec<Session>,
    refuse: Option<ConnectReturnCode>,
    /// Whether a connection is answered at all.
    mute: bool,
    /// Whether the broker stops reading what it is sent.
    stalled: bool,
    numbered: u64,
}

impl State {
    fn record(&mut self, seen: Seen) {
        self.seen.push((Instant::now(), seen));
    }

    /// Keeps or forgets a retained message and hands the message to every session whose filters match it.
    fn deliver(&mut self, topic: &str, payload: &[u8], retain: bool) {
        if retain {
            if payload.is_empty() {
                self.retained.remove(topic);
            } else {
                self.retained.insert(topic.to_owned(), payload.to_vec());
            }
        }
        for session in &mut self.sessions {
            if session
                .filters
                .iter()
                .any(|filter| rumqttc::matches(topic, filter))
            {
                let publish = Publish::new(topic, QoS::AtMostOnce, payload.to_vec());
                write(&mut session.stream, &Packet::Publish(publish));
            }
        }
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct Broker {
    port: u16,
    shared: Shared,
    ended: Arc<AtomicBool>,
}

impl Broker {
    /// Starts a broker on a free port of the loopback.
    pub fn start() -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared: Shared = Arc::default();
        let ended = Arc::new(AtomicBool::new(false));
        let (serving, ending) = (Arc::clone(&shared), Arc::clone(&ended));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if ending.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let shared = Arc::clone(&serving);
                std::thread::spawn(move || serve(&shared, stream));
            }
        });
        Broker {
            port,
            shared,
            ended,
        }
    }

    /// The broker as the settings name it.
    pub fn address(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.port)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.0.lock().unwrap()
    }

    /// Refuses every connection from now on with this code, or takes them again with none.
    pub fn refuse(&self, code: Option<ConnectReturnCode>) {
        self.state().refuse = code;
    }

    /// Answers no connection from now on, as a broker that hangs does, or answers them again.
    pub fn mute(&self, mute: bool) {
        self.state().mute = mute;
    }

    /// Stops reading what the clients send, as a broker that falls behind does, or reads it again.
    pub fn stall(&self, stalled: bool) {
        self.state().stalled = stalled;
    }

    /// Drops every connection, as a broker that restarts does.
    pub fn cut(&self) {
        for session in &self.state().sessions {
            let _ = session.stream.shutdown(Shutdown::Both);
        }
    }

    /// Publishes a message as another client of the broker would.
    pub fn publish(&self, topic: &str, payload: &[u8], retain: bool) {
        self.state().deliver(topic, payload, retain);
    }

    /// The message the broker keeps for the topic.
    pub fn retained(&self, topic: &str) -> Option<Vec<u8>> {
        self.state().retained.get(topic).cloned()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.state()
            .seen
            .iter()
            .map(|(_, seen)| seen.clone())
            .collect()
    }

    /// When a client asked to connect, whether the broker took it or not.
    pub fn attempts(&self) -> Vec<Instant> {
        let state = self.state();
        let attempts = state
            .seen
            .iter()
            .filter(|(_, seen)| matches!(seen, Seen::Connected { .. } | Seen::Refused { .. }));
        attempts.map(|(at, _)| *at).collect()
    }

    /// Waits until what the broker saw passes the test, and gives it; fails the test after five seconds.
    pub fn wait_for(&self, test: impl Fn(&[Seen]) -> bool) -> Vec<Seen> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut state = self.state();
        loop {
            let seen: Vec<Seen> = state.seen.iter().map(|(_, seen)| seen.clone()).collect();
            if test(&seen) {
                return seen;
            }
            let now = Instant::now();
            assert!(now < until, "the broker waited in vain; it saw {seen:#?}");
            state = self.shared.1.wait_timeout(state, until - now).unwrap().0;
        }
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        self.cut();
        // Wakes the thread that takes connections, so that it sees the end.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn write(stream: &mut TcpStream, packet: &Packet) {
    let mut bytes = BytesMut::new();
    packet.write(&mut bytes, LARGEST).unwrap();
    let _ = stream.write_all(&bytes);
}

/// Serves one connection until it closes.
fn serve(shared: &Shared, mut stream: TcpStream) {
    let (state, changed) = &**shared;
    let lock = || state.lock().unwrap();
    let mut bytes = BytesMut::new();
    // The client's identifier, its number among the sessions and its will, once it connected.
    let mut client: Option<(String, u64, Option<Will>)> = None;
    let mut clean = false;
    loop {
        let packet = match Packet::read(&mut bytes, LARGEST) {
            Ok(packet) => packet,
            Err(rumqttc::Error::InsufficientBytes(_)) => {
                while lock().stalled {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let mut chunk = [0; 4096];
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        bytes.extend_from_slice(&chunk[..read]);
                        continue;
                    }
                }
            }
            Err(_) => break,
        };
        let mut state = lock();
        let name = || {
            client
                .as_ref()
                .map(|(name, _, _)| name.clone())
                .unwrap_or_default()
        };
        match packet {
            Packet::Connect(_) if state.mute => {}
            Packet::Connect(connect) => {
                if let Some(code) = state.refuse {
                    state.record(Seen::Refused {
                        client: connect.client_id,
                    });
                    write(&mut stream, &Packet::ConnAck(ConnAck::new(code, false)));
                    changed.notify_all();
                    break;
                }
                let will = (connect.last_will).map(|will| Will {
                    topic: will.topic,
                    payload: will.message.to_vec(),
                    retain: will.retain,
                    qos: will.qos as u8,
                });
                let login = connect.login;
                state.record(Seen::Connected {
                    client: connect.client_id.clone(),
                    user: login.as_ref().map(|login| login.username.clone()),
                    password: login.map(|login| login.password),
                    will: will.clone(),
                    keep_alive: connect.keep_alive,
                    clean: connect.clean_session,
                });
                state.numbered += 1;
                let number = state.numbered;
                state.sessions.push(Session {
                    number,
                    stream: stream.try_clone().unwrap(),
                    filters: Vec::new(),
                });
                client = Some((connect.client_id, number, will));
                let accepted = ConnAck::new(ConnectReturnCode::Success, false);
                write(&mut stream, &Packet::ConnAck(accepted));
            }
            Packet::Publish(publish) => {
                state.record(Seen::Published {
                    client: name(),
                    topic: publish.topic.clone(),
                    payload: publish.payload.to_vec(),
                    retain: publish.retain,
                    qos: publish.qos as u8,
                });
                if publish.qos == QoS::AtLeastOnce {
                    write(&mut stream, &Packet::PubAck(PubAck::new(publish.pkid)));
                }
                state.deliver(&publish.topic, &publish.payload, publish.retain);
            }
            Packet::Subscribe(subscribe) => {
                let number = client.as_ref().map(|(_, number, _)| *number);
                let mut codes = Vec::new();
                let mut kept = Vec::new();
                for filter in subscribe.filters {
                    state.record(Seen::Subscribed {
                        client: name(),
                        filter: filter.path.clone(),
                    });
                    codes.push(SubscribeReasonCode::Success(QoS::AtMostOnce));
                    for (topic, payload) in &state.retained {
                        if rumqttc::matches(topic, &filter.path) {
                            kept.push((topic.clone(), payload.clone()));
                        }
                    }
                    let session =
                        (state.sessions.iter_mut()).find(|session| Some(session.number) == number);
                    if let Some(session) = session
                        && !session.filters.contains(&filter.path)
                    {
                        session.filters.push(filter.path);
                    }
                }
                write(
                    &mut stream,
                    &Packet::SubAck(SubAck::new(subscribe.pkid, codes)),
                );
                for (topic, payload) in kept {
                    let mut publish = Publish::new(topic, QoS::AtMostOnce, payload);
                    publish.retain = true;
                    write(&mut stream, &Packet::Publish(publish));
                }
            }
            Packet::PingReq => write(&mut stream, &Packet::PingResp),
            Packet::Disconnect => {
                clean = true;
                state.record(Seen::Disconnected { client: name() });
                changed.notify_all();
                break;
            }
            _ => {}
        }
        changed.notify_all();
    }
    let mut state = lock();
    if let Some((name, number, will)) = client {
        state.sessions.retain(|session| session.number != number);
        if !clean {
            state.record(Seen::Lost { client: name });
            if let Some(will) = will {
                state.deliver(&will.topic, &will.payload, will.retain);
            }
        }
    }
    changed.notify_all();
    let _ = stream.shutdown(Shutdown::Both);
}
