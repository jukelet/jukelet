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

/// Opens a stream at a URL with the scheme `http`, following redirects to `http` addresses. Titles that the station
/// names in its ICY metadata are sent to `titles`.
pub fn open(url: &str, titles: Option<Sender<String>>) -> Result<Stream, String> {
    let mut url = url.to_owned();
    for _ in 0..=REDIRECTS {
        let (host, port, path) = parts(&url)?;
        let address = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|error| format!("{host}: {error}"))?
            .next()
            .ok_or_else(|| format!("{host} has no address"))?;
        let mut connection = TcpStream::connect_timeout(&address, PATIENCE)
            .map_err(|error| format!("{host}: {error}"))?;
        let fail = |error: io::Error| format!("{host}: {error}");
        connection.set_read_timeout(Some(PATIENCE)).map_err(fail)?;
        connection.set_write_timeout(Some(PATIENCE)).map_err(fail)?;
        // HTTP/1.0, so that the body is never sent in chunks.
        let request = format!(
            "GET {path} HTTP/1.0\r\nHost: {host}\r\nIcy-MetaData: 1\r\nUser-Agent: Jukelet\r\nAccept: */*\r\n\r\n"
        );
        connection.write_all(request.as_bytes()).map_err(fail)?;
        let mut body = BufReader::new(connection);
        let head = read_head(&mut body).map_err(fail)?;
        let (status, headers) = parse_head(&head)?;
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
            status => return Err(format!("{url} answered {status}")),
        }
    }
    Err(format!("{url} moved more than {REDIRECTS} times"))
}

/// The host, the port and the path of an `http` URL.
fn parts(url: &str) -> Result<(String, u16, String), String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        format!("'{url}' is not a plain HTTP address; this output does not fetch others")
    })?;
    let (authority, path) = match rest.find('/') {
        Some(slash) => (&rest[..slash], &rest[slash..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse()
                .map_err(|_| format!("'{url}' has no valid port"))?,
        ),
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(format!("'{url}' names no host"));
    }
    Ok((host.to_owned(), port, path.to_owned()))
}

/// Where a redirect leads: an absolute address, or a path on the same server.
fn resolve(from: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let origin_end = from["http://".len()..]
        .find('/')
        .map_or(from.len(), |slash| slash + "http://".len());
    format!("{}{location}", &from[..origin_end])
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

/// The status and the headers, with names in lower case. An Icecast server may answer `ICY 200 OK`.
fn parse_head(head: &str) -> Result<(u16, Vec<(String, String)>), String> {
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default();
    let status = (status_line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .filter(|_| status_line.starts_with("HTTP/") || status_line.starts_with("ICY "))
        .ok_or_else(|| format!("'{status_line}' is not an HTTP status line"))?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Ok((status, headers))
}

/// The title a block of ICY metadata names: `StreamTitle='Artist - Title';`.
pub fn stream_title(metadata: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(metadata);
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

    #[test]
    fn a_title_is_read_from_icy_metadata() {
        assert_eq!(
            stream_title(b"StreamTitle='Kult - Arahja';StreamUrl='';\0\0\0").as_deref(),
            Some("Kult - Arahja")
        );
        assert_eq!(stream_title(b"StreamTitle='';\0\0"), None);
        assert_eq!(stream_title(b"\0\0\0\0"), None);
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
