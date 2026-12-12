//! Fetching a stream over plain HTTP: redirects followed, and the ICY metadata of a radio station taken out of the
//! sound and handed over as titles.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// How long a server may take to accept a connection, and to send each part of the stream.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// How many redirects are followed.
const REDIRECTS: usize = 5;

/// The longest header block read.
const LARGEST_HEAD: usize = 16 * 1024;

/// A stream as it is being fetched: the sound, without the metadata the server puts in between.
pub struct Stream {
    body: BufReader<TcpStream>,
    /// How many bytes of sound come between two blocks of metadata, if the server sends metadata.
    interval: Option<usize>,
    /// How many bytes of sound are left before the next block of metadata.
    left: usize,
    /// Where each title the station names is sent.
    titles: Option<Sender<String>>,
    /// The type of the sound, as the server names it.
    pub media_type: Option<String>,
}

/// Why a stream did not open, and how long to wait before asking again if its server is busy for now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// Set for a server that is busy for now and may take the stream a moment later: 429 and 503, and a 403 whose words
    /// say it has as many listeners as it takes; the wait its `Retry-After` asks for, up to [`LONGEST_WAIT`], or
    /// [`BUSY`] without one.
    pub busy: Option<Duration>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            busy: None,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// How long a busy server is waited for when it does not say.
pub const BUSY: Duration = Duration::from_secs(3);
/// The longest a server's `Retry-After` is followed.
pub const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// Whether an answer says that its server is busy for now, and how long it asks to be left alone.
fn busy(status: u16, reason: &str, retry_after: Option<&str>) -> Option<Duration> {
    let words = reason.to_ascii_lowercase();
    let full = ["too many", "client", "full", "busy", "capacity"]
        .iter()
        .any(|word| words.contains(word));
    match status {
        429 | 503 => Some(
            retry_after
                .and_then(|seconds| seconds.trim().parse::<u64>().ok())
                .map_or(BUSY, Duration::from_secs)
                .min(LONGEST_WAIT),
        ),
        403 if full => Some(BUSY),
        _ => None,
    }
}

/// Opens a stream at a URL with the scheme `http`, following redirects to `http` addresses. Titles that the station
/// names in its ICY metadata are sent to `titles`.
pub fn open(url: &str, titles: Option<Sender<String>>) -> Result<Stream, Failure> {
    let mut url = url.to_owned();
    for _ in 0..=REDIRECTS {
        let (host, port, path) = parts(&url)?;
        let mut connection = connect(&host, port)?;
        let fail = |error: io::Error| format!("{host}: {error}");
        connection.set_read_timeout(Some(PATIENCE)).map_err(fail)?;
        connection.set_write_timeout(Some(PATIENCE)).map_err(fail)?;
        // HTTP/1.0, so that the body is never sent in chunks.
        let authority = match (host.contains(':'), port) {
            (true, 80) => format!("[{host}]"),
            (true, port) => format!("[{host}]:{port}"),
            (false, 80) => host.clone(),
            (false, port) => format!("{host}:{port}"),
        };
        let request = format!(
            "GET {path} HTTP/1.0\r\nHost: {authority}\r\nIcy-MetaData: 1\r\nUser-Agent: Jukelet\r\nAccept: */*\r\n\r\n"
        );
        connection.write_all(request.as_bytes()).map_err(fail)?;
        let mut body = BufReader::new(connection);
        let head = read_head(&mut body).map_err(fail)?;
        let Head {
            status,
            reason,
            headers,
        } = parse_head(&head)?;
        let header = |name: &str| {
            (headers.iter())
                .find(|(header, _)| header == name)
                .map(|(_, value)| value.clone())
        };
        match status {
            200 => {
                let interval = header("icy-metaint")
                    .and_then(|value| value.parse().ok())
                    .filter(|value| *value > 0);
                return Ok(Stream {
                    body,
                    interval,
                    left: interval.unwrap_or(0),
                    titles,
                    media_type: header("content-type"),
                });
            }
            301 | 302 | 303 | 307 | 308 => {
                let location =
                    header("location").ok_or_else(|| format!("{url} moved and says not where"))?;
                url = resolve(&url, &location);
            }
            // The words of the status say why, as "Too many clients connected" does.
            status => {
                return Err(Failure {
                    message: format!("{url} answered {status} {reason}")
                        .trim_end()
                        .to_owned(),
                    busy: busy(status, &reason, header("retry-after").as_deref()),
                });
            }
        }
    }
    Err(format!("{url} moved more than {REDIRECTS} times").into())
}

/// A connection to the first address of `host` that takes one: a name may name an address of another family first,
/// one this machine has no way to.
fn connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("{host}: {error}"))?;
    let mut failure = format!("{host} has no address");
    for address in addresses {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(connection) => return Ok(connection),
            Err(error) => failure = format!("{host} ({address}): {error}"),
        }
    }
    Err(failure)
}

/// The host, the port and the path of an `http` URL. A host that is an IPv6 address is written in brackets.
fn parts(url: &str) -> Result<(String, u16, String), String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        format!("'{url}' is not a plain HTTP address; this output does not fetch others")
    })?;
    // A fragment is the client's, not the server's.
    let rest = rest.split('#').next().unwrap_or(rest);
    let (authority, path) = match rest.find(['/', '?']) {
        Some(end) if rest[end..].starts_with('/') => (&rest[..end], rest[end..].to_owned()),
        Some(end) => (&rest[..end], format!("/{}", &rest[end..])),
        None => (rest, "/".to_owned()),
    };
    let invalid = || format!("'{url}' has no valid port");
    let (host, port) = match authority.strip_prefix('[') {
        Some(bracketed) => {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or_else(|| format!("'{url}' has an open bracket"))?;
            match after.strip_prefix(':') {
                Some(port) => (host, port.parse().map_err(|_| invalid())?),
                None if after.is_empty() => (host, 80),
                None => return Err(invalid()),
            }
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| invalid())?),
            None => (authority, 80),
        },
    };
    if host.is_empty() {
        return Err(format!("'{url}' names no host"));
    }
    Ok((host.to_owned(), port, path))
}

/// Where a redirect leads: an absolute address, an address without a scheme, a path on the same server, or a path
/// beside the one that moved.
fn resolve(from: &str, location: &str) -> String {
    if has_scheme(location) {
        return location.to_owned();
    }
    if let Some(rest) = location.strip_prefix("//") {
        return format!("http://{rest}");
    }
    let after_scheme = "http://".len();
    let origin_end =
        (from[after_scheme..].find(['/', '?', '#'])).map_or(from.len(), |end| end + after_scheme);
    let origin = &from[..origin_end];
    if location.starts_with('/') {
        return format!("{origin}{location}");
    }
    let path = from[origin_end..].split(['?', '#']).next().unwrap_or("");
    let folder = path.rfind('/').map_or("/", |slash| &path[..=slash]);
    format!("{origin}{folder}{location}")
}

/// Whether a location begins with a scheme and `://`, as an absolute address does (RFC 3986): a letter, then letters,
/// digits, `+`, `-` or `.`. A path or a query that holds an address further on is not one.
fn has_scheme(location: &str) -> bool {
    let Some((scheme, _)) = location.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn read_head(body: &mut impl BufRead) -> io::Result<String> {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if body.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            return Ok(head);
        }
        head.push_str(&line);
        if head.len() > LARGEST_HEAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the headers are too long",
            ));
        }
    }
}

/// The head of an answer: the status, its words, and the headers, with names in lower case.
struct Head {
    status: u16,
    reason: String,
    headers: Vec<(String, String)>,
}

/// The head of an answer. An Icecast server may answer `ICY 200 OK`.
fn parse_head(head: &str) -> Result<Head, String> {
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default();
    let status = (status_line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .filter(|_| status_line.starts_with("HTTP/") || status_line.starts_with("ICY "))
        .ok_or_else(|| format!("'{status_line}' is not an HTTP status line"))?;
    let reason = (status_line.split_whitespace().skip(2))
        .collect::<Vec<_>>()
        .join(" ");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Ok(Head {
        status,
        reason,
        headers,
    })
}

/// The title a block of ICY metadata names: `StreamTitle='Artist - Title';`. Metadata that is not UTF-8 is read as
/// Windows-1250, in which Polish stations write it, and which is Latin-1 for the letters of Western languages but a
/// few.
pub fn stream_title(metadata: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(metadata) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1250
            .decode_without_bom_handling(metadata)
            .0
            .into_owned(),
    };
    let start = text.find("StreamTitle='")? + "StreamTitle='".len();
    let rest = &text[start..];
    let end = rest
        .find("';")
        .unwrap_or(rest.trim_end_matches(['\0', '\'']).len());
    let title = rest[..end].trim();
    (!title.is_empty()).then(|| title.to_owned())
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(interval) = self.interval else {
            return self.body.read(buffer);
        };
        if self.left == 0 {
            let mut length = [0];
            self.body.read_exact(&mut length)?;
            let mut metadata = vec![0; usize::from(length[0]) * 16];
            self.body.read_exact(&mut metadata)?;
            if let (Some(title), Some(titles)) = (stream_title(&metadata), &self.titles) {
                // The player may have ended; the sound goes on until it stops reading.
                let _ = titles.send(title);
            }
            self.left = interval;
        }
        let wanted = buffer.len().min(self.left);
        let read = self.body.read(&mut buffer[..wanted])?;
        self.left -= read;
        Ok(read)
    }
}

/// A stream cannot be wound; the decoder is told so and does not ask.
impl Seek for Stream {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "a stream cannot be wound",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// Only a server that is busy for now is asked again: 429 and 503, and a 403 that says it is full, waiting what
    /// `Retry-After` asks for, within reason; a 403 that forbids, and a 404, fail at once.
    #[test]
    fn a_busy_server_is_told_from_one_that_refuses() {
        assert_eq!(busy(403, "Too many clients connected", None), Some(BUSY));
        assert_eq!(busy(403, "Forbidden", None), None);
        assert_eq!(busy(404, "Not Found", None), None);
        assert_eq!(
            busy(503, "Service Unavailable", Some("5")),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            busy(429, "Too Many Requests", Some("3600")),
            Some(LONGEST_WAIT)
        );
        assert_eq!(
            busy(503, "", Some("Wed, 21 Oct 2026 07:28:00 GMT")),
            Some(BUSY)
        );
        let head = parse_head("HTTP/1.1  503   Service  Unavailable\r\n").unwrap();
        assert_eq!(
            (head.status, head.reason.as_str()),
            (503, "Service Unavailable")
        );
    }

    #[test]
    fn a_title_is_read_from_icy_metadata() {
        assert_eq!(
            stream_title(b"StreamTitle='Kult - Arahja';StreamUrl='';\0\0\0").as_deref(),
            Some("Kult - Arahja")
        );
        assert_eq!(stream_title(b"StreamTitle='';\0\0"), None);
        assert_eq!(stream_title(b"\0\0\0\0"), None);
        // "Żółć" in Windows-1250.
        assert_eq!(
            stream_title(b"StreamTitle='\xaf\xf3\xb3\xe6';").as_deref(),
            Some("Żółć")
        );
    }

    #[test]
    fn addresses_are_taken_apart_and_redirects_resolved() {
        assert_eq!(
            parts("http://radio.example:8000/live?x=1").unwrap(),
            ("radio.example".into(), 8000, "/live?x=1".into())
        );
        assert_eq!(parts("http://radio.example").unwrap().2, "/");
        assert!(parts("https://radio.example/live").is_err());
        assert_eq!(
            resolve("http://radio.example:8000/a/b", "/c?d=1"),
            "http://radio.example:8000/c?d=1"
        );
        assert_eq!(
            resolve("http://a.example/x", "http://b.example/y"),
            "http://b.example/y"
        );
        assert_eq!(
            resolve("http://radio.example:8000/listen/now", "stream.mp3"),
            "http://radio.example:8000/listen/stream.mp3"
        );
        assert_eq!(
            resolve("http://radio.example:8000", "stream.mp3"),
            "http://radio.example:8000/stream.mp3"
        );
        assert_eq!(
            resolve("http://radio.example/x", "//cdn.example/y"),
            "http://cdn.example/y"
        );
        assert_eq!(
            parts("http://[fd00::1]:8000/live").unwrap(),
            ("fd00::1".into(), 8000, "/live".into())
        );
        assert_eq!(parts("http://[fd00::1]/").unwrap().1, 80);
        assert_eq!(parts("http://radio.example?x=1").unwrap().2, "/?x=1");
        assert_eq!(parts("http://radio.example/live#start").unwrap().2, "/live");
        assert_eq!(
            resolve("http://radio.example?id=5", "/stream"),
            "http://radio.example/stream"
        );
    }

    /// A location that holds an address only in its path or query is relative, not absolute.
    #[test]
    fn an_address_in_a_query_does_not_make_a_redirect_absolute() {
        assert_eq!(
            resolve(
                "http://radio.example/live",
                "/redirect?url=http://cdn.example/live.mp3"
            ),
            "http://radio.example/redirect?url=http://cdn.example/live.mp3"
        );
        assert_eq!(
            resolve(
                "http://radio.example/listen/now",
                "next?src=http://cdn.example/a.mp3"
            ),
            "http://radio.example/listen/next?src=http://cdn.example/a.mp3"
        );
        assert_eq!(
            resolve(
                "http://radio.example/x",
                "//cdn.example/y?u=http://z.example"
            ),
            "http://cdn.example/y?u=http://z.example"
        );
        assert_eq!(
            resolve("http://radio.example/x", "HTTP://cdn.example/y"),
            "HTTP://cdn.example/y"
        );
    }

    /// A server that redirects once and then sends sound with a block of metadata after every four bytes.
    #[test]
    fn a_stream_is_followed_and_its_metadata_taken_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for answer in [
                "HTTP/1.1 302 Found\r\nLocation: /live\r\n\r\n".to_string(),
                {
                    let mut metadata = b"StreamTitle='Kult - Arahja';".to_vec();
                    metadata.resize(32, 0);
                    let mut body =
                        b"ICY 200 OK\r\nicy-metaint: 4\r\nContent-Type: audio/mpeg\r\n\r\nabcd"
                            .to_vec();
                    body.push(2);
                    body.extend(metadata);
                    body.extend(b"efgh\0ij");
                    String::from_utf8(body).unwrap()
                },
            ] {
                let (mut connection, _) = listener.accept().unwrap();
                let mut request = [0; 1024];
                let read = connection.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                assert!(request.contains("Icy-MetaData: 1"), "{request}");
                connection.write_all(answer.as_bytes()).unwrap();
            }
        });
        let (titles, said) = mpsc::channel();
        let mut stream = open(&format!("http://{address}/radio"), Some(titles)).unwrap();
        assert_eq!(stream.media_type.as_deref(), Some("audio/mpeg"));
        let mut sound = Vec::new();
        stream.read_to_end(&mut sound).unwrap();
        assert_eq!(sound, b"abcdefghij");
        assert_eq!(said.try_iter().collect::<Vec<_>>(), ["Kult - Arahja"]);
        server.join().unwrap();
    }
}
