//! What tells an assistant on standard output that what an output it watches plays changed: the node's event stream
//! (`/api/v1/stream`, a WebSocket), followed for the outputs watched, as the same caller the program asks the node as.
//! Each change of an output watched is followed by a read of its resources, under every guard of a read, and only a
//! resource whose read shows other than when the client was last told is told, never what
//! ([`jukelet_host::mcp::subscriptions`]).
//!
//! The stream is opened once something is watched and closed once nothing is. It gives the state of each output when
//! it is subscribed to, which is read like a change: a change made after the client began to watch and before the
//! stream was open, or while a broken stream was opened again, is told late rather than not at all.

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

type Socket = tungstenite::WebSocket<TcpStream>;

/// Follows the node at `node`, as the token of `bearer` where one is given, for what `watched` watches, reads a
/// resource watched with `seen` as the client would, and calls `tell` with each notice, until `stop` is set. What
/// fails is not said: the assistant reads the resource itself and is told there why the node does not answer.
pub fn follow(
    node: &str,
    bearer: Option<&str>,
    watched: &Shared,
    seen: &mut dyn FnMut(&str) -> Value,
    tell: &dyn Fn(&[Value]),
    stop: &AtomicBool,
) {
    let mut socket: Option<Socket> = None;
    let mut subscribed: BTreeSet<String> = BTreeSet::new();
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
                    socket.insert(opened)
                }
                Err(()) => {
                    pause(stop);
                    continue;
                }
            },
        };
        if outputs != subscribed {
            let topics: Vec<Topic> = (outputs.iter())
                .filter_map(|output| output.parse().ok())
                .map(|output| Topic::Playback { output })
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
        }
        match open.read() {
            Ok(tungstenite::Message::Text(text)) => {
                let Ok(message) = serde_json::from_str::<Message>(&text) else {
                    continue;
                };
                let Event::PlaybackChanged { playing } = message.event else {
                    continue;
                };
                // What is watched may have changed since; the notices are of what is watched now.
                let notices = told(watched, &playing.output.to_string(), seen);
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
    use super::reach;
    use std::net::TcpListener;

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
