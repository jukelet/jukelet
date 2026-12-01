//! Finding speakers on the local network: an SSDP search for Sonos zone players (ADR 0029).

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Where SSDP searches are sent.
const GROUP: SocketAddr = SocketAddr::new(
    std::net::IpAddr::V4(Ipv4Addr::new(239, 255, 255, 250)),
    1900,
);

/// What a Sonos speaker answers a search for.
const ZONE_PLAYER: &str = "urn:schemas-upnp-org:device:ZonePlayer:1";

/// How long answers are waited for. A speaker answers within the `MX` seconds the search allows.
pub const LISTEN: Duration = Duration::from_millis(1500);

/// The search, as it is sent.
pub fn search_message() -> String {
    format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {ZONE_PLAYER}\r\n\r\n"
    )
}

/// Searches the local network and returns the addresses of the speakers that answered, or why it could not
/// search.
pub fn search() -> Result<BTreeSet<String>, String> {
    let socket =
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|error| format!("SSDP: {error}"))?;
    socket
        .send_to(search_message().as_bytes(), GROUP)
        .map_err(|error| format!("SSDP: {error}"))?;
    let until = Instant::now() + LISTEN;
    let mut found = BTreeSet::new();
    let mut buffer = [0; 2048];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(found);
        }
        socket
            .set_read_timeout(Some(left))
            .map_err(|error| format!("SSDP: {error}"))?;
        match socket.recv_from(&mut buffer) {
            Ok((length, from)) => {
                if let Some(host) = speaker_in(&buffer[..length], from) {
                    found.insert(host);
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(found);
            }
            Err(error) => return Err(format!("SSDP: {error}")),
        }
    }
}

/// The address of the speaker that sent an answer, if it is an answer of a Sonos speaker. The address the answer
/// came from is taken, not the one its `LOCATION` names, so that an answer cannot point the plugin elsewhere.
pub fn speaker_in(answer: &[u8], from: SocketAddr) -> Option<String> {
    let text = std::str::from_utf8(answer).ok()?;
    let mut lines = text.split("\r\n");
    if !lines.next()?.starts_with("HTTP/1.1 200") {
        return None;
    }
    let mut zone_player = false;
    let mut location = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "st" => zone_player = value.trim() == ZONE_PLAYER,
            "location" => location = value.contains(":1400/"),
            _ => {}
        }
    }
    (zone_player && location).then(|| from.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_of_a_speaker_names_where_it_came_from() {
        let answer = b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age = 1800\r\nEXT:\r\n\
            LOCATION: http://192.168.1.38:1400/xml/device_description.xml\r\nSERVER: Linux UPnP/1.0 Sonos/98.0\r\n\
            ST: urn:schemas-upnp-org:device:ZonePlayer:1\r\nUSN: uuid:RINCON_000E58A0B1C201400::urn:schemas-upnp-org:device:ZonePlayer:1\r\n\r\n";
        let from = "192.168.1.38:1900".parse().unwrap();
        assert_eq!(speaker_in(answer, from).as_deref(), Some("192.168.1.38"));
        // The address is the sender's, whatever the answer says.
        let elsewhere = "192.168.1.99:1900".parse().unwrap();
        assert_eq!(
            speaker_in(answer, elsewhere).as_deref(),
            Some("192.168.1.99")
        );
    }

    #[test]
    fn other_answers_are_passed_over() {
        let from = "192.168.1.1:1900".parse().unwrap();
        let router = b"HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.1:5000/rootDesc.xml\r\n\
            ST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n";
        assert_eq!(speaker_in(router, from), None);
        assert_eq!(speaker_in(b"NOTIFY * HTTP/1.1\r\n\r\n", from), None);
        assert_eq!(speaker_in(&[0xff, 0xfe], from), None);
    }

    #[test]
    fn the_search_asks_for_zone_players() {
        let message = search_message();
        assert!(message.starts_with("M-SEARCH * HTTP/1.1\r\n"));
        assert!(message.contains("ST: urn:schemas-upnp-org:device:ZonePlayer:1\r\n"));
        assert!(message.ends_with("\r\n\r\n"));
    }
}
