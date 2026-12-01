//! The stream proxy of ADR 0015: an HTTPS stream served again as plain HTTP, byte for byte, for outputs that can
//! fetch plain HTTP only (row C3b of the plan for milestone 0.1).
//!
//! The node hands an output an address under `/media/{name}` for the stream, as it does for a local file, and keeps
//! the stream's URL under that name. When the output fetches the address, the proxy opens the URL with the node's
//! HTTPS client (ADR 0031), on a thread of its own, and passes on the status, the headers a player needs and the
//! bytes, without decoding them. What the output asks with `Range` and `Icy-MetaData` is passed on too, so that a
//! file can be sought in and a radio stream carries its titles. The proxy fetches only the URLs the node handed out,
//! and never at a loopback address: an address of a stream that names or resolves to one, at first or after a
//! redirect, is refused, so that data from a source cannot make the node fetch its own API (threat model 4.11). It
//! connects directly, whatever proxy the environment names, so that this check sees every address it connects to.

use axum::body::Bytes;
use std::io::Read;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// How many streams the proxy serves at once; each holds a thread and a connection to the internet.
pub(crate) const STREAMS: usize = 8;

/// How long the proxy waits for the next bytes of a stream that has started, and for an output to take them.
pub(crate) const SILENCE: Duration = Duration::from_secs(30);

/// The request headers passed on to the server.
const ASKED: [&str; 2] = ["range", "icy-metadata"];

/// The response headers passed on to the output, besides those that start with `icy-`.
const ANSWERED: [&str; 4] = [
    "content-type",
    "content-length",
    "content-range",
    "accept-ranges",
];

/// How many bytes the proxy reads at a time, and how many reads it holds for a slow output.
const CHUNK: usize = 16 * 1024;
const HELD: usize = 4;

static OPEN: AtomicUsize = AtomicUsize::new(0);

/// What the server answered: its status and the headers passed on, and the bytes that follow.
pub(crate) struct Answer {
    pub status: u16,
    /// The names, and the values as sent: a station's name may be in UTF-8 or Latin-1.
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: Chunks,
}

/// Why a stream could not be served.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// As many streams as the proxy serves are open.
    Busy,
    /// The server could not be reached or did not answer; the reason is for the log.
    Unreachable(String),
}

/// Opens `url` with the headers of `asked` that are passed on, and gives the answer once the server sent its head.
pub(crate) async fn open(url: String, asked: Vec<(String, String)>) -> Result<Answer, Refusal> {
    let Some(slot) = Slot::take() else {
        return Err(Refusal::Busy);
    };
    let (head, answered) = oneshot::channel();
    std::thread::Builder::new()
        .name("jukelet-proxy".into())
        .spawn(move || fetch(slot, &url, &asked, head))
        .map_err(|error| Refusal::Unreachable(format!("no thread for the stream: {error}")))?;
    answered
        .await
        .unwrap_or_else(|_| Err(Refusal::Unreachable("the stream's thread ended".into())))
}

/// One of the [`STREAMS`] the proxy serves, given back when the thread that holds it ends.
struct Slot;

impl Slot {
    fn take() -> Option<Self> {
        if OPEN.fetch_add(1, Ordering::AcqRel) < STREAMS {
            Some(Self)
        } else {
            OPEN.fetch_sub(1, Ordering::AcqRel);
            None
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::AcqRel);
    }
}

fn fetch(
    _slot: Slot,
    url: &str,
    asked: &[(String, String)],
    head: oneshot::Sender<Result<Answer, Refusal>>,
) {
    let mut request = crate::http::agent().get(url);
    for (name, value) in asked {
        if ASKED.contains(&name.to_ascii_lowercase().as_str()) {
            request = request.header(name.as_str(), value.as_str());
        }
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(error) => {
            let _ = head.send(Err(Refusal::Unreachable(error.to_string())));
            return;
        }
    };
    // A playlist of HLS names segments the proxy does not serve; it is refused rather than passed on to fail later.
    let playlist = (response.headers().get("content-type"))
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_ascii_lowercase())
        .is_some_and(|value| value.contains("mpegurl"));
    if playlist {
        let _ = head.send(Err(Refusal::Unreachable(
            "the stream is a playlist of HLS, which the proxy does not serve".into(),
        )));
        return;
    }
    let status = response.status().as_u16();
    let headers = (response.headers().iter())
        .filter(|(name, _)| {
            let name = name.as_str();
            ANSWERED.contains(&name) || name.starts_with("icy-")
        })
        .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
        .collect();
    let (bytes, chunks) = mpsc::channel(HELD);
    if head
        .send(Ok(Answer {
            status,
            headers,
            body: Chunks(chunks),
        }))
        .is_err()
    {
        return;
    }
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0; CHUNK];
    loop {
        let chunk = match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => Ok(Bytes::copy_from_slice(&buffer[..count])),
            Err(error) => Err(error),
        };
        let failed = chunk.is_err();
        // The output went away, or has taken nothing for as long as a silent server is waited for, as a paused
        // player that keeps its connection: the stream is closed and its place given back.
        if !hand_on(&bytes, chunk) || failed {
            return;
        }
    }
}

/// Hands a chunk to the response; false if the output went away or took nothing for [`SILENCE`].
fn hand_on(bytes: &mpsc::Sender<std::io::Result<Bytes>>, chunk: std::io::Result<Bytes>) -> bool {
    let started = std::time::Instant::now();
    let mut chunk = chunk;
    loop {
        match bytes.try_send(chunk) {
            Ok(()) => return true,
            Err(mpsc::error::TrySendError::Closed(_)) => return false,
            Err(mpsc::error::TrySendError::Full(back)) => {
                if started.elapsed() >= SILENCE {
                    return false;
                }
                chunk = back;
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// The bytes of a stream as they come, for the body of the response.
pub(crate) struct Chunks(mpsc::Receiver<std::io::Result<Bytes>>);

impl futures_core::Stream for Chunks {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(context)
    }
}

#[cfg(test)]
mod tests {
    use super::{STREAMS, Slot, open};
    use crate::http::away;
    use std::sync::Mutex;

    /// The tests that open streams take turns, as they count the same streams.
    static TURN: Mutex<()> = Mutex::new(());

    /// No more than [`STREAMS`] are served at once, and one that ends makes room for another.
    #[test]
    fn the_proxy_serves_so_many_streams_at_once() {
        let _turn = TURN.lock().unwrap();
        // A thread of another test gives its place back a moment after that test has its answer.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while super::OPEN.load(std::sync::atomic::Ordering::Acquire) > 0
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let open: Vec<Slot> = (0..STREAMS).map_while(|_| Slot::take()).collect();
        assert_eq!(open.len(), STREAMS);
        assert!(Slot::take().is_none());
        drop(open);
        assert!(Slot::take().is_some());
    }

    /// This machine is not reached, by its name or its addresses (threat model 4.11).
    #[test]
    fn the_proxy_does_not_reach_this_machine() {
        let _turn = TURN.lock().unwrap();
        for address in [
            "127.0.0.1",
            "127.8.8.8",
            "::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "::",
        ] {
            assert!(!away(address.parse().unwrap()), "{address}");
        }
        for address in ["192.168.1.10", "203.0.113.5", "2001:db8::1"] {
            assert!(away(address.parse().unwrap()), "{address}");
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for url in [
            "https://localhost:7878/api/v1/node",
            "http://127.0.0.1:7878/api/v1/node",
        ] {
            let refused = runtime.block_on(open(url.into(), Vec::new()));
            assert!(
                matches!(&refused, Err(super::Refusal::Unreachable(reason)) if reason.contains("host not found")),
                "{url}: {:?}",
                refused.as_ref().err()
            );
        }
    }
}
