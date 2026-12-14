//! What tells an assistant on standard output that what an output it watches plays changed: the node's event stream
//! (`/api/v1/stream`, a WebSocket), followed for the outputs watched, as the same caller the program asks the node as.
//! Only that something changed is told, never what ([`jukelet_host::mcp::subscriptions`]).
//!
//! The stream is opened once something is watched and closed once nothing is. A stream that breaks is opened again a
//! moment later; the state it gives when it is subscribed to again is told where it differs from what was last told,
//! so a change made while it was broken is told late rather than not at all.

use jukelet_api::stream::{Event, Message, Subscribe, Topic};
use jukelet_host::mcp::subscriptions::{Played, Shared};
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

/// Follows the node at `node`, as the token of `bearer` where one is given, for what `watched` watches, and calls
/// `tell` with each notice, until `stop` is set. What fails is not said: the assistant reads the resource itself and
/// is told there why the node does not answer.
pub fn follow(
    node: &str,
    bearer: Option<&str>,
    watched: &Shared,
    tell: &dyn Fn(&[Value]),
    stop: &AtomicBool,
) {
    let mut socket: Option<Socket> = None;
    let mut subscribed: BTreeSet<String> = BTreeSet::new();
    let mut played = Played::default();
    while !stop.load(Ordering::SeqCst) {
        let outputs = watched
            .lock()
            .map(|watched| watched.outputs())
            .unwrap_or_default();
        if outputs.is_empty() {
            socket = None;
            subscribed.clear();
            played.keep_only(&outputs);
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
            played.keep_only(&outputs);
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
                let output = playing.output.to_string();
                let state = serde_json::to_value(&playing).unwrap_or_default();
                if played.changed(&output, state) {
                    // What is watched may have changed since; the notices are of what is watched now.
                    let notices = watched
                        .lock()
                        .map(|watched| watched.changed(&output))
                        .unwrap_or_default();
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
fn connect(node: &str, bearer: Option<&str>) -> Result<Socket, ()> {
    let address = node
        .to_socket_addrs()
        .ok()
        .and_then(|mut addresses| addresses.next())
        .ok_or(())?;
    let stream = TcpStream::connect_timeout(&address, PATIENCE).map_err(drop)?;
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
