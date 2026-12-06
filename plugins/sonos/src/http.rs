//! A small HTTP/1.1 client for the speakers on the local network: one request per connection, with timeouts.
//!
//! Speakers answer SOAP, descriptions and subscriptions in short replies, and nothing here follows redirects or
//! speaks TLS. A reply is read to its `Content-Length`, as chunks, or to the end of the connection, and never
//! beyond [`LARGEST_REPLY`].

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// How long a speaker may take to accept a connection, and to send each part of its reply.
pub const PATIENCE: Duration = Duration::from_secs(3);

/// The longest reply read. A zone group state of a large household is some tens of kilobytes.
pub const LARGEST_REPLY: usize = 1 << 20;

/// A request to a speaker.
pub struct Request<'a> {
    pub method: &'a str,
    /// Host and port, as `192.168.1.20:1400`.
    pub host: &'a str,
    /// The path and query, starting with `/`.
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}

/// What a speaker answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    /// The headers, with names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    /// The first header with this name, in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        (self.headers.iter())
            .find(|(header, _)| *header == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Why a request did not do what it asked, in words for a log, and whether the speaker refused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub reason: String,
    /// Whether the speaker answered that it will not do what it was asked, with an error of its service: only
    /// then is it known that it did not do it. A request that got no answer, or one whose answer could not be
    /// read, may have been done all the same.
    pub refused: bool,
}

impl Failed {
    /// A request that got no answer, or an answer that does not say what was asked.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: false,
        }
    }

    /// A request the speaker answered with a refusal.
    pub fn refusal(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            refused: true,
        }
    }
}

/// Sends the request and reads the reply.
pub fn send(request: &Request) -> Result<Reply, Failed> {
    let address = resolve(request.host)?;
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE)
        .map_err(|error| Failed::new(format!("{}: {error}", request.host)))?;
    let fail = |error: std::io::Error| Failed::new(format!("{}: {error}", request.host));
    stream.set_read_timeout(Some(PATIENCE)).map_err(fail)?;
    stream.set_write_timeout(Some(PATIENCE)).map_err(fail)?;
    stream.write_all(&head(request)).map_err(fail)?;
    stream.write_all(request.body).map_err(fail)?;
    // Read until the reply is whole, which a speaker that keeps the connection open never says by closing it.
    let mut received = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        if complete(&received) {
            break;
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => received.extend_from_slice(&buffer[..read]),
            Err(error) => return Err(fail(error)),
        }
        if received.len() > LARGEST_REPLY {
            return Err(Failed::new(format!(
                "{}: the reply is too long",
                request.host
            )));
        }
    }
    parse(&received).map_err(|reason| Failed::new(format!("{}: {reason}", request.host)))
}

/// Whether what came so far is a whole reply, or a whole request: its headers and as much of its body as they
/// announce, or the last chunk. One that announces neither lasts until the connection ends.
pub(crate) fn complete(received: &[u8]) -> bool {
    let Some(end) = find(received, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&received[..end]).to_ascii_lowercase();
    let header = |name: &str| {
        (head.split("\r\n").skip(1))
            .filter_map(|line| line.split_once(':'))
            .find(|(header, _)| header.trim() == name)
            .map(|(_, value)| value.trim().to_owned())
    };
    let body = &received[end + 4..];
    if header("transfer-encoding").is_some_and(|value| value == "chunked") {
        return body.ends_with(b"0\r\n\r\n") && unchunk(body).is_ok();
    }
    match header("content-length").and_then(|length| length.parse::<usize>().ok()) {
        Some(length) => body.len() >= length,
        None => false,
    }
}

fn resolve(host: &str) -> Result<SocketAddr, Failed> {
    (host.to_socket_addrs().ok())
        .and_then(|mut addresses| addresses.next())
        .ok_or_else(|| Failed::new(format!("'{host}' is not an address")))
}

/// The request line and the headers. The connection is closed after the reply, so the reply ends with it.
pub fn head(request: &Request) -> Vec<u8> {
    let mut head = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        request.method,
        request.path,
        request.host,
        request.body.len()
    );
    for (name, value) in request.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head.into_bytes()
}

/// Reads a whole reply as it came over the connection.
pub fn parse(received: &[u8]) -> Result<Reply, String> {
    let end = find(received, b"\r\n\r\n").ok_or("the reply has no end of its headers")?;
    let head = std::str::from_utf8(&received[..end]).map_err(|_| "the headers are not text")?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = (status_line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .filter(|_| status_line.starts_with("HTTP/1."))
        .ok_or_else(|| format!("'{status_line}' is not an HTTP status line"))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let rest = &received[end + 4..];
    let header = |name: &str| {
        (headers.iter())
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    };
    let body = if (header("transfer-encoding"))
        .is_some_and(|value| value.eq_ignore_ascii_case("chunked"))
    {
        unchunk(rest)?
    } else if let Some(length) = header("content-length") {
        let length: usize = length
            .parse()
            .map_err(|_| format!("'{length}' is not a length"))?;
        rest.get(..length)
            .ok_or("the reply is shorter than it says")?
            .to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Reply {
        status,
        headers,
        body,
    })
}

fn unchunk(mut rest: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let line_end = find(rest, b"\r\n").ok_or("a chunk has no size")?;
        let size =
            std::str::from_utf8(&rest[..line_end]).map_err(|_| "a chunk size is not text")?;
        let size = size.split(';').next().unwrap_or_default().trim();
        let size =
            usize::from_str_radix(size, 16).map_err(|_| format!("'{size}' is not a chunk size"))?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(body);
        }
        body.extend_from_slice(rest.get(..size).ok_or("a chunk is shorter than it says")?);
        rest = rest.get(size + 2..).ok_or("a chunk does not end")?;
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_read_to_its_length() {
        let reply =
            parse(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nSERVER: Sonos\r\n\r\nhello and more")
                .unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body, b"hello");
        assert_eq!(reply.header("Server"), Some("Sonos"));
    }

    #[test]
    fn a_chunked_reply_is_put_together() {
        let reply = parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;x=y\r\n world\r\n0\r\n\r\n").unwrap();
        assert_eq!(reply.body, b"hello world");
    }

    #[test]
    fn a_reply_without_a_length_lasts_to_the_end() {
        let reply = parse(b"HTTP/1.0 500 Internal Server Error\r\n\r\n<fault/>").unwrap();
        assert_eq!(
            (reply.status, reply.body.as_slice()),
            (500, &b"<fault/>"[..])
        );
    }

    #[test]
    fn a_reply_is_whole_once_its_body_or_its_last_chunk_is_there() {
        assert!(!complete(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n"));
        assert!(!complete(
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel"
        ));
        assert!(complete(
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"
        ));
        assert!(!complete(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n"
        ));
        assert!(complete(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"
        ));
        assert!(!complete(b"HTTP/1.0 200 OK\r\n\r\nuntil the end"));
    }

    /// A server that answers and keeps the connection open: the reply is taken without waiting for the end.
    #[test]
    fn a_whole_reply_is_taken_although_the_connection_stays_open() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
            // Held open for longer than a request may wait.
            std::thread::sleep(PATIENCE + std::time::Duration::from_secs(1));
        });
        let started = std::time::Instant::now();
        let reply = send(&Request {
            method: "GET",
            host: &host,
            path: "/",
            headers: &[],
            body: &[],
        })
        .unwrap();
        assert_eq!(reply.body, b"ok");
        assert!(started.elapsed() < PATIENCE);
        drop(server);
    }

    #[test]
    fn what_is_not_a_reply_is_said() {
        assert!(parse(b"SSH-2.0-OpenSSH\r\n").is_err());
        assert!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort").is_err());
        assert!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n").is_err());
    }

    #[test]
    fn the_head_names_the_host_and_the_length() {
        let request = Request {
            method: "POST",
            host: "192.168.1.20:1400",
            path: "/MediaRenderer/AVTransport/Control",
            headers: &[("SOAPACTION", "\"urn:x#Play\"")],
            body: b"<x/>",
        };
        assert_eq!(
            String::from_utf8(head(&request)).unwrap(),
            "POST /MediaRenderer/AVTransport/Control HTTP/1.1\r\nHost: 192.168.1.20:1400\r\nConnection: close\r\n\
             Content-Length: 4\r\nSOAPACTION: \"urn:x#Play\"\r\n\r\n"
        );
    }
}
