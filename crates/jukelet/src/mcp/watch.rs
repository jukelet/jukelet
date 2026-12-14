//! What tells an assistant on standard output that what an output it watches plays changed: the node's event stream
//! (`/api/v1/stream`, a WebSocket), followed for the outputs watched, as the same caller the program asks the node as.
//! Each change of an output watched is followed by a read of its resources, under every guard of a read, and only a
//! resource whose read shows other than when the client was last told is told, never what
//! ([`jukelet_host::mcp::subscriptions`]). So is each change of a station's profiles, the active one or those it
//! offers, as the configuration changes them too: whose session an output plays is named by a read only where a
//! station offers that profile, so every output watched is read again.
//!
//! The stream is opened once something is watched and closed once nothing is. It gives the state of each output when
//! it is subscribed to, which is read like a change: a change made after the client began to watch and before the
//! stream was open, or while a broken stream was opened again, is told late rather than not at all.
//!
//! The stations are read again on each change of a station's profiles, as a change of the configuration that adds a
//! station may change those of another, and every [`STATIONS_AGAIN`] while something is watched, as no event of a
//! station followed says that another was added; a station added is followed from then on, and the state the stream
//! gives of it then is read like a change too. A read of them that fails keeps those followed, and is tried again a
//! moment later.

use jukelet_api::stream::{Event, Message, Subscribe, Topic};
use jukelet_host::mcp::subscriptions::{Shared, told};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tungstenite::client::IntoClientRequest;

/// How long a read of the stream waits before the program looks again at what is watched and whether it is to stop.
const GLANCE: Duration = Duration::from_millis(200);

/// How long the program waits for the node to open the stream, and before it tries again after it broke.
const PATIENCE: Duration = Duration::from_secs(2);

/// How often the stations are read again while something is watched, for one added since.
const STATIONS_AGAIN: Duration = Duration::from_secs(45);

type Socket = tungstenite::WebSocket<TcpStream>;

/// What the watcher reads of the node, as the client would: a resource watched, and the stations.
pub trait Reads {
    /// What a read of the resource `uri` shows now.
    fn seen(&mut self, uri: &str) -> Value;
    /// The node's stations by their keys, or that the node did not say.
    fn stations(&mut self) -> Result<Vec<String>, jukelet_host::mcp::Problem>;
}

impl Reads for jukelet_host::mcp::Server {
    fn seen(&mut self, uri: &str) -> Value {
        jukelet_host::mcp::Server::seen(self, uri)
    }

    fn stations(&mut self) -> Result<Vec<String>, jukelet_host::mcp::Problem> {
        jukelet_host::mcp::Server::stations(self)
    }
}

/// Follows the node at `node`, as the token of `bearer` where one is given, for what `watched` watches, reads with
/// `reader` as the client would, and calls `tell` with each notice, until `stop` is set. What fails is not said: the
/// assistant reads the resource itself and is told there why the node does not answer.
pub fn follow(
    node: &str,
    bearer: Option<&str>,
    watched: &Shared,
    reader: &mut dyn Reads,
    tell: &dyn Fn(&[Value]),
    stop: &AtomicBool,
) {
    let mut socket: Option<Socket> = None;
    let mut subscribed: BTreeSet<String> = BTreeSet::new();
    // The stations followed, and when they were last read; none where they are to be read again.
    let mut stations: Option<BTreeSet<String>> = None;
    let mut followed: BTreeSet<String> = BTreeSet::new();
    let mut looked = std::time::Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let outputs = watched
            .lock()
            .map(|watched| watched.outputs())
            .unwrap_or_default();
        if outputs.is_empty() {
            socket = None;
            subscribed.clear();
            std::thread::sleep(GLANCE);
            continue;
        }
        let open = match socket.as_mut() {
            Some(open) => open,
            None => match connect(node, bearer) {
                Ok(opened) => {
                    subscribed.clear();
                    stations = None;
                    socket.insert(opened)
                }
                Err(()) => {
                    pause(stop);
                    continue;
                }
            },
        };
        // The stations as they are when the stream is opened, when what is watched changes, after a change of a
        // station's profiles, and every while.
        let stale = looked.elapsed() >= STATIONS_AGAIN;
        let now = match stations.take() {
            Some(known) if outputs == subscribed && !stale => known,
            _ => {
                let (now, read) = stations_now(reader.stations(), &followed);
                // A read that failed is tried again a moment later, not after the whole while.
                looked = match read {
                    true => std::time::Instant::now(),
                    false => (std::time::Instant::now().checked_sub(STATIONS_AGAIN - PATIENCE))
                        .unwrap_or_else(std::time::Instant::now),
                };
                now
            }
        };
        stations = Some(now.clone());
        if outputs != subscribed || now != followed {
            let topics: Vec<Topic> = (outputs.iter())
                .filter_map(|output| output.parse().ok())
                .map(|output| Topic::Playback { output })
                .chain(
                    (now.iter())
                        .filter_map(|station| station.parse().ok())
                        .map(|station| Topic::Station { station }),
                )
                .collect();
            let subscribe = Subscribe {
                topics,
                after: None,
            };
            let text = serde_json::to_string(&subscribe).unwrap_or_default();
            if open.send(tungstenite::Message::Text(text.into())).is_err() {
                socket = None;
                continue;
            }
            subscribed = outputs;
            followed = now;
        }
        match open.read() {
            Ok(tungstenite::Message::Text(text)) => {
                let Ok(message) = serde_json::from_str::<Message>(&text) else {
                    continue;
                };
                // What is watched may have changed since; the notices are of what is watched now.
                let outputs: BTreeSet<String> = match message.event {
                    Event::PlaybackChanged { playing } => [playing.output.to_string()].into(),
                    Event::ProfileChanged { .. } => {
                        // A station may have been added with it.
                        stations = None;
                        watched
                            .lock()
                            .map(|watched| watched.outputs())
                            .unwrap_or_default()
                    }
                    _ => continue,
                };
                let mut seen = |uri: &str| reader.seen(uri);
                let notices: Vec<Value> = (outputs.iter())
                    .flat_map(|output| told(watched, output, &mut seen))
                    .collect();
                if !notices.is_empty() {
                    tell(&notices);
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                socket = None;
                pause(stop);
            }
        }
    }
}

/// The stations to follow after a read of them, and whether it was answered: those `read` lists, or where the node
/// did not answer, those `followed` until now, so that a read that fails for a moment does not stop the stream from
/// telling of a change of their profiles.
fn stations_now(
    read: Result<Vec<String>, jukelet_host::mcp::Problem>,
    followed: &BTreeSet<String>,
) -> (BTreeSet<String>, bool) {
    match read {
        Ok(stations) => (stations.into_iter().collect(), true),
        Err(_) => (followed.clone(), false),
    }
}

/// Waits a moment before the stream is opened again, unless the program is to stop.
fn pause(stop: &AtomicBool) {
    let mut waited = Duration::ZERO;
    while waited < PATIENCE && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(GLANCE);
        waited += GLANCE;
    }
}

/// Opens the node's event stream, with the token's secret where one is given.
/// A connection to the first of the node's addresses that answers, in the order its name resolves to, as the bridge's
/// requests reach it: a name such as `localhost` may resolve to `::1` before `127.0.0.1`, where the node listens.
fn reach(node: &str) -> Result<TcpStream, ()> {
    let addresses = node.to_socket_addrs().map_err(drop)?;
    addresses
        .into_iter()
        .find_map(|address| TcpStream::connect_timeout(&address, PATIENCE).ok())
        .ok_or(())
}

fn connect(node: &str, bearer: Option<&str>) -> Result<Socket, ()> {
    let stream = reach(node)?;
    stream.set_read_timeout(Some(PATIENCE)).map_err(drop)?;
    stream.set_write_timeout(Some(PATIENCE)).map_err(drop)?;
    let mut request = format!("ws://{node}/api/v1/stream")
        .into_client_request()
        .map_err(drop)?;
    if let Some(secret) = bearer {
        let value = format!("Bearer {secret}").parse().map_err(drop)?;
        request.headers_mut().insert("authorization", value);
    }
    // Opened for an assistant, as every request of this program's MCP server is.
    let via = tungstenite::http::HeaderValue::from_static("mcp");
    request
        .headers_mut()
        .insert(jukelet_host::mcp::VIA_HEADER, via);
    let (socket, _) = tungstenite::client(request, stream).map_err(drop)?;
    // Once open, a read waits only a moment, so that what is watched and whether to stop are looked at often.
    socket
        .get_ref()
        .set_read_timeout(Some(GLANCE))
        .map_err(drop)?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::{reach, stations_now};
    use std::collections::BTreeSet;
    use std::net::TcpListener;

    /// A read of the stations that fails keeps those followed: taken as none, it would stop the stream from telling
    /// of a change of their profiles until the next read.
    #[test]
    fn a_read_of_the_stations_that_fails_keeps_those_followed() {
        let followed: BTreeSet<String> = ["demo".to_owned(), "kitchen".to_owned()].into();
        let refused = jukelet_host::mcp::Problem {
            kind: None,
            reason: None,
            message: None,
            said: "the node did not answer".into(),
        };
        assert_eq!(
            stations_now(Err(refused), &followed),
            (followed.clone(), false)
        );
        let read = stations_now(Ok(vec!["demo".into()]), &followed);
        assert_eq!(read, (["demo".to_owned()].into(), true));
        assert_eq!(
            stations_now(Ok(Vec::new()), &followed),
            (BTreeSet::new(), true)
        );
    }

    /// A node named by a name that resolves to several addresses is reached at the one where it listens: `localhost`
    /// may name `::1` first, while a node listens on `127.0.0.1`.
    #[test]
    fn a_node_is_reached_at_whichever_of_its_addresses_it_listens_on() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port of this machine");
        let port = listener.local_addr().expect("its address").port();
        assert!(reach(&format!("localhost:{port}")).is_ok());
        assert!(reach(&format!("127.0.0.1:{port}")).is_ok());
    }
}
