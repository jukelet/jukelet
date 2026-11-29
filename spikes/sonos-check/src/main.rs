//! Hardware check 1 of ADR 0002, the events half.
//!
//! Subscribes to the AVTransport events of a Sonos speaker (UPnP eventing),
//! receives the notifications on a local HTTP port and prints every change of
//! transport state and track. Playback itself is started with the commands of
//! the Rust prototype (`sonos-proto`) while this program listens.
//!
//! Usage: sonos-check <speaker-ip> <local-ip> [seconds] [port]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

const EVENT_PATH: &str = "/MediaRenderer/AVTransport/Event";

fn request(speaker: &str, head: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect((speaker, 1400))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(head.as_bytes())?;
    let mut response = String::new();
    // The speaker answers with headers only and closes or idles; a timeout ends the read.
    let _ = stream.read_to_string(&mut response);
    Ok(response)
}

fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The value of `<Name val="...">` in the unescaped LastChange document.
fn value(document: &str, element: &str) -> Option<String> {
    let start = document.find(&format!("<{element} val=\""))? + element.len() + 7;
    let end = document[start..].find('"')? + start;
    Some(unescape(&document[start..end]))
}

fn read_notification(stream: TcpStream) -> std::io::Result<String> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let length: usize = header(&head, "content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    reader.into_inner().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [speaker, local, rest @ ..] = args.as_slice() else {
        return Err("usage: sonos-check <speaker-ip> <local-ip> [seconds] [port]".into());
    };
    let seconds: u64 = rest.first().map_or(Ok(120), |v| v.parse())?;
    let port: u16 = rest.get(1).map_or(Ok(8091), |v| v.parse())?;

    let listener = TcpListener::bind(("0.0.0.0", port))?;
    listener.set_nonblocking(true)?;

    let subscribed = request(
        speaker,
        &format!(
            "SUBSCRIBE {EVENT_PATH} HTTP/1.1\r\nHOST: {speaker}:1400\r\nCALLBACK: <http://{local}:{port}/notify>\r\n\
             NT: upnp:event\r\nTIMEOUT: Second-{}\r\nConnection: close\r\n\r\n",
            seconds + 60
        ),
    )?;
    let sid = header(&subscribed, "sid").ok_or_else(|| format!("subscription refused: {subscribed}"))?.to_owned();
    println!("subscribed, {sid}, timeout {}", header(&subscribed, "timeout").unwrap_or("?"));

    let started = Instant::now();
    let (mut state, mut track) = (String::new(), String::new());
    let mut notifications = 0;
    while started.elapsed() < Duration::from_secs(seconds) {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let body = read_notification(stream)?;
        notifications += 1;
        let document = unescape(&body);
        let at = started.elapsed().as_secs_f64();
        if let Some(new) = value(&document, "TransportState").filter(|new| *new != state) {
            println!("{at:>7.2} s  state  {new}");
            state = new;
        }
        if let Some(new) = value(&document, "CurrentTrackURI").filter(|new| *new != track) {
            println!("{at:>7.2} s  track  {}", new.chars().take(90).collect::<String>());
            track = new;
        }
    }

    let unsubscribed = request(
        speaker,
        &format!("UNSUBSCRIBE {EVENT_PATH} HTTP/1.1\r\nHOST: {speaker}:1400\r\nSID: {sid}\r\nConnection: close\r\n\r\n"),
    )?;
    println!(
        "notifications received: {notifications}; unsubscribe: {}",
        unsubscribed.lines().next().unwrap_or("no answer")
    );
    Ok(())
}
