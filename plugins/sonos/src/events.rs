//! UPnP eventing (GENA) with the speakers: subscriptions to `AVTransport` and `RenderingControl`, the listener for
//! their `NOTIFY`, and what an event says (ADR 0029).

use crate::http::{self, Failed, Request};
use crate::speaker::PORT;
use crate::xml;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::time::Duration;

/// How long a subscription is asked for. It is renewed when half of it is over.
pub const LEASE: Duration = Duration::from_secs(30 * 60);

/// The shortest lease taken: a speaker that grants less is renewed as if it had granted this.
pub const SHORTEST_LEASE: Duration = Duration::from_secs(60);

/// The longest event read: an event of the groups carries the household's whole zone group state, escaped once more,
/// which is some tens of kilobytes in a large household.
const LARGEST_EVENT: usize = http::LARGEST_REPLY;

/// How long an event may take to arrive as a whole.
const RECEIVING: Duration = Duration::from_secs(5);

/// A service a speaker sends events of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    Transport,
    Rendering,
    /// The groups of the household.
    Topology,
}

impl Service {
    pub const ALL: [Service; 3] = [Service::Transport, Service::Rendering, Service::Topology];

    fn path(self) -> &'static str {
        match self {
            Self::Transport => "/MediaRenderer/AVTransport/Event",
            Self::Rendering => "/MediaRenderer/RenderingControl/Event",
            Self::Topology => "/ZoneGroupTopology/Event",
        }
    }
}

/// A subscription a speaker granted: its identifier and how long it lasts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Granted {
    pub sid: String,
    pub lease: Duration,
}

/// Subscribes to a service of the speaker at `host`, with events sent to `callback`; or renews the subscription
/// `sid`.
pub fn subscribe(
    host: &str,
    service: Service,
    callback: &str,
    sid: Option<&str>,
) -> Result<Granted, Failed> {
    let address = format!("{host}:{PORT}");
    let timeout = format!("Second-{}", LEASE.as_secs());
    let callback = format!("<{callback}>");
    let headers: Vec<(&str, &str)> = match sid {
        Some(sid) => vec![("SID", sid), ("TIMEOUT", &timeout)],
        None => vec![
            ("CALLBACK", &callback),
            ("NT", "upnp:event"),
            ("TIMEOUT", &timeout),
        ],
    };
    let reply = http::send(&Request {
        method: "SUBSCRIBE",
        host: &address,
        path: service.path(),
        headers: &headers,
        body: &[],
    })?;
    if reply.status != 200 {
        return Err(Failed::new(format!(
            "{host}: SUBSCRIBE {} answered {}",
            service.path(),
            reply.status
        )));
    }
    let sid = (reply.header("SID")).map(str::to_owned).ok_or_else(|| {
        Failed::new(format!(
            "{host}: SUBSCRIBE was granted without an identifier"
        ))
    })?;
    let lease = (reply.header("TIMEOUT"))
        .and_then(|timeout| timeout.strip_prefix("Second-"))
        .and_then(|seconds| seconds.parse().ok())
        .map_or(LEASE, Duration::from_secs)
        // A lease is taken within bounds, whatever the speaker says.
        .clamp(SHORTEST_LEASE, LEASE);
    Ok(Granted { sid, lease })
}

/// Ends a subscription; a speaker that does not answer lets it run out by itself.
pub fn unsubscribe(host: &str, service: Service, sid: &str) {
    let address = format!("{host}:{PORT}");
    let _ = http::send(&Request {
        method: "UNSUBSCRIBE",
        host: &address,
        path: service.path(),
        headers: &[("SID", sid)],
        body: &[],
    });
}

/// The address of this machine that a speaker at `host` reaches it at: the one the system would send from. No
/// packet is sent.
pub fn own_address_towards(host: &str) -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect((host, PORT)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// An event as it came: from where, for which subscription, and the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notified {
    pub from: IpAddr,
    pub sid: String,
    pub body: String,
}

/// Opens the listener for events on every address of the machine, on a port the system chooses.
pub fn listen() -> Result<TcpListener, String> {
    TcpListener::bind(("0.0.0.0", 0))
        .map_err(|error| format!("the listener for Sonos events: {error}"))
}

/// Reads one request from a connection and answers it. A `NOTIFY` with a subscription identifier is returned;
/// anything else is refused and returns nothing.
pub fn receive(mut stream: TcpStream, from: SocketAddr) -> Option<Notified> {
    let _ = stream.set_read_timeout(Some(http::PATIENCE));
    let _ = stream.set_write_timeout(Some(http::PATIENCE));
    let until = std::time::Instant::now() + RECEIVING;
    let mut received = Vec::new();
    let mut buffer = [0; 8192];
    while !http::complete(&received)
        && received.len() <= LARGEST_EVENT
        && std::time::Instant::now() < until
    {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => received.extend_from_slice(&buffer[..read]),
        }
    }
    let notified = parse_notify(&received, from.ip());
    // A request that is not a whole event is a bad request; whether its subscription is known is the worker's to say.
    let answer: &[u8] = match notified {
        Some(_) => b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        None => b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    };
    let _ = stream.write_all(answer);
    notified
}

/// Whether an event of the groups says the groups themselves, rather than another of the household's variables, such as
/// an announcement of new software.
pub fn regroups(body: &str) -> bool {
    body.contains("ZoneGroupState")
}

/// The addresses a host names: itself, if it is an address, or every one its name resolves to.
pub fn addresses_of(host: &str) -> Vec<IpAddr> {
    if let Ok(address) = host.parse() {
        return vec![address];
    }
    use std::net::ToSocketAddrs;
    (host, PORT)
        .to_socket_addrs()
        .map(|addresses| addresses.map(|address| address.ip()).collect())
        .unwrap_or_default()
}

/// A `NOTIFY` request as it came over a connection.
pub fn parse_notify(received: &[u8], from: IpAddr) -> Option<Notified> {
    if !received.starts_with(b"NOTIFY ") {
        return None;
    }
    let as_reply = [
        b"HTTP/1.1 200 OK".as_slice(),
        &received[received.iter().position(|byte| *byte == b'\r')?..],
    ]
    .concat();
    let parsed = http::parse(&as_reply).ok()?;
    Some(Notified {
        from,
        sid: parsed.header("SID")?.to_owned(),
        body: parsed.text(),
    })
}

/// What an event of a speaker says, as far as the plugin reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    /// The transport state, in the words of UPnP.
    pub state: Option<String>,
    /// The URI the speaker was handed.
    pub uri: Option<String>,
    /// What a radio station's stream says it plays, usually as `Artist - Title`; not the speaker's own words of
    /// state, `ZPSTR_CONNECTING` and the like.
    pub stream_content: Option<String>,
    /// The fields of the track the speaker plays. For a radio station they are the speaker's own: the station's
    /// address, not what it plays.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The volume of the speaker, in per cent.
    pub volume: Option<u8>,
}

/// Reads the `LastChange` of an event's property set.
pub fn change_of(body: &str) -> Change {
    let Some(last) = xml::find(body, "LastChange") else {
        return Change::default();
    };
    let last = last.text();
    let value = |name: &str| xml::find(&last, name).and_then(|element| element.attribute("val"));
    let volume = xml::elements(&last, "Volume")
        .find(|element| element.attribute("channel").as_deref() == Some("Master"))
        .and_then(|element| element.attribute("val"))
        .and_then(|volume| volume.parse().ok())
        .filter(|volume| *volume <= 100);
    let mut change = Change {
        state: value("TransportState"),
        uri: value("AVTransportURI"),
        volume,
        ..Change::default()
    };
    if let Some(metadata) = value("CurrentTrackMetaData").filter(|metadata| !metadata.is_empty()) {
        let field = |name: &str| {
            (xml::find(&metadata, name))
                .map(|element| element.text())
                .filter(|text| !text.is_empty())
        };
        change.stream_content =
            field("streamContent").filter(|content| !content.starts_with("ZPSTR_"));
        change.title = field("title");
        change.artist = field("creator");
        change.album = field("album");
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const TRANSPORT_EVENT: &str = r#"<e:propertyset xmlns:e="urn:schemas-upnp-org:event-1-0"><e:property><LastChange>&lt;Event xmlns=&quot;urn:schemas-upnp-org:metadata-1-0/AVT/&quot;&gt;&lt;InstanceID val=&quot;0&quot;&gt;&lt;TransportState val=&quot;PLAYING&quot;/&gt;&lt;AVTransportURI val=&quot;x-rincon-mp3radio://radio.example/stream.mp3&quot;/&gt;&lt;CurrentTrackMetaData val=&quot;&amp;lt;DIDL-Lite&amp;gt;&amp;lt;item&amp;gt;&amp;lt;r:streamContent&amp;gt;Kult - Arahja&amp;lt;/r:streamContent&amp;gt;&amp;lt;/item&amp;gt;&amp;lt;/DIDL-Lite&amp;gt;&quot;/&gt;&lt;/InstanceID&gt;&lt;/Event&gt;</LastChange></e:property></e:propertyset>"#;

    #[test]
    fn a_transport_event_says_the_state_the_uri_and_what_the_station_plays() {
        let change = change_of(TRANSPORT_EVENT);
        assert_eq!(change.state.as_deref(), Some("PLAYING"));
        assert_eq!(
            change.uri.as_deref(),
            Some("x-rincon-mp3radio://radio.example/stream.mp3")
        );
        assert_eq!(change.stream_content.as_deref(), Some("Kult - Arahja"));
        assert_eq!(change.title, None);
        assert_eq!(change.volume, None);
    }

    #[test]
    fn the_speaker_s_own_words_of_state_are_not_what_a_station_plays() {
        let event = TRANSPORT_EVENT.replace("Kult - Arahja", "ZPSTR_BUFFERING");
        assert_eq!(change_of(&event).stream_content, None);
    }

    #[test]
    fn a_rendering_event_says_the_volume_of_the_master_channel() {
        let event = r#"<e:propertyset><e:property><LastChange>&lt;Event&gt;&lt;InstanceID val="0"&gt;&lt;Volume channel="LF" val="100"/&gt;&lt;Volume channel="Master" val="27"/&gt;&lt;/InstanceID&gt;&lt;/Event&gt;</LastChange></e:property></e:propertyset>"#;
        assert_eq!(change_of(event).volume, Some(27));
        assert_eq!(change_of("<nothing/>"), Change::default());
    }

    #[test]
    fn an_event_is_read_whole_and_answered() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let sender = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            // The headers and the body come apart, as they may over the network.
            stream
                .write_all(b"NOTIFY /sonos HTTP/1.1\r\nSID: uuid:x\r\nContent-Length: 6\r\n\r\n")
                .unwrap();
            std::thread::sleep(Duration::from_millis(50));
            stream.write_all(b"<a/>bc").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        let (stream, from) = listener.accept().unwrap();
        let notified = receive(stream, from).unwrap();
        assert_eq!(
            (notified.sid.as_str(), notified.body.as_str()),
            ("uuid:x", "<a/>bc")
        );
        assert!(sender.join().unwrap().starts_with("HTTP/1.1 200 OK"));
    }

    #[test]
    fn only_the_groups_themselves_regroup() {
        assert!(regroups(
            "<e:property><ZoneGroupState>&lt;ZoneGroups/&gt;</ZoneGroupState></e:property>"
        ));
        assert!(!regroups(
            "<e:property><AvailableSoftwareUpdate>x</AvailableSoftwareUpdate></e:property>"
        ));
    }

    #[test]
    fn a_notify_is_read_with_its_subscription() {
        let request = b"NOTIFY /sonos HTTP/1.1\r\nHOST: 192.168.1.10:41234\r\nCONTENT-TYPE: text/xml\r\n\
            CONTENT-LENGTH: 9\r\nNT: upnp:event\r\nNTS: upnp:propchange\r\nSID: uuid:RINCON_1_sub0000001\r\n\
            SEQ: 0\r\n\r\n<e:x/>abc";
        let from = "192.168.1.20".parse().unwrap();
        let notified = parse_notify(request, from).unwrap();
        assert_eq!(notified.sid, "uuid:RINCON_1_sub0000001");
        assert_eq!(notified.body, "<e:x/>abc");
        assert_eq!(parse_notify(b"GET / HTTP/1.1\r\n\r\n", from), None);
        assert_eq!(
            parse_notify(b"NOTIFY / HTTP/1.1\r\nNT: upnp:event\r\n\r\n", from),
            None,
            "no SID"
        );
    }
}
