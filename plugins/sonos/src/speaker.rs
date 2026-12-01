//! What the plugin asks of one speaker: its description, and the SOAP actions of ADR 0029.

use crate::http::{self, Failed, Reply, Request};
use crate::xml;

/// The port every speaker serves its description and its services on.
pub const PORT: u16 = 1400;

const AV_TRANSPORT: Service = Service {
    urn: "urn:schemas-upnp-org:service:AVTransport:1",
    control: "/MediaRenderer/AVTransport/Control",
};

const RENDERING_CONTROL: Service = Service {
    urn: "urn:schemas-upnp-org:service:RenderingControl:1",
    control: "/MediaRenderer/RenderingControl/Control",
};

const ZONE_GROUP_TOPOLOGY: Service = Service {
    urn: "urn:schemas-upnp-org:service:ZoneGroupTopology:1",
    control: "/ZoneGroupTopology/Control",
};

struct Service {
    urn: &'static str,
    control: &'static str,
}

/// A speaker as its description names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// The UDN without `uuid:`, as `RINCON_000E58A0B1C201400`.
    pub udn: String,
    /// The room the speaker is in, as the household named it in the Sonos app.
    pub room: String,
    pub model: String,
}

/// Reads the description of the speaker at `host`, an address without a port.
pub fn describe(host: &str) -> Result<Description, Failed> {
    let reply = get(host, "/xml/device_description.xml")?;
    let text = reply.text();
    let field = |name| xml::find(&text, name).map(|element| element.text());
    let udn = field("UDN")
        .map(|udn| udn.trim_start_matches("uuid:").to_owned())
        .filter(|udn| !udn.is_empty())
        .ok_or_else(|| Failed(format!("{host}: the description names no UDN")))?;
    Ok(Description {
        udn,
        room: field("roomName").unwrap_or_else(|| host.to_owned()),
        model: field("modelName").unwrap_or_default(),
    })
}

/// The state of the speaker's transport, in the words of UPnP: `PLAYING`, `PAUSED_PLAYBACK`, `STOPPED`,
/// `TRANSITIONING`, `NO_MEDIA_PRESENT`.
pub fn transport_state(host: &str) -> Result<String, Failed> {
    let reply = action(host, &AV_TRANSPORT, "GetTransportInfo", &[])?;
    xml::find(&reply, "CurrentTransportState")
        .map(|element| element.text())
        .ok_or_else(|| Failed(format!("{host}: GetTransportInfo names no state")))
}

/// How far the speaker has played, and the track's length, in milliseconds; a live stream has no length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionInfo {
    pub elapsed_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

pub fn position_info(host: &str) -> Result<PositionInfo, Failed> {
    let reply = action(host, &AV_TRANSPORT, "GetPositionInfo", &[])?;
    let field = |name| xml::find(&reply, name).map(|element| element.text());
    Ok(PositionInfo {
        elapsed_ms: field("RelTime").as_deref().and_then(millis),
        duration_ms: field("TrackDuration")
            .as_deref()
            .and_then(millis)
            .filter(|duration| *duration > 0),
    })
}

/// Hands the speaker a URI with its DIDL-Lite metadata and starts it. A speaker that cannot open the stream
/// refuses `Play`, with UPnP error 701 ("transition not available").
pub fn play_uri(host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
    action(
        host,
        &AV_TRANSPORT,
        "SetAVTransportURI",
        &[("CurrentURI", uri), ("CurrentURIMetaData", metadata)],
    )?;
    action(host, &AV_TRANSPORT, "Play", &[("Speed", "1")]).map(drop)
}

/// The URI the speaker was last handed, by anyone. For a radio station it is the URI as handed over, whereas the
/// URI of the track it plays is not.
pub fn current_uri(host: &str) -> Result<String, Failed> {
    let reply = action(host, &AV_TRANSPORT, "GetMediaInfo", &[])?;
    Ok(xml::find(&reply, "CurrentURI")
        .map(|element| element.text())
        .unwrap_or_default())
}

/// The groups of the household the speaker belongs to, as the text of its zone group state.
pub fn zone_group_state(host: &str) -> Result<String, Failed> {
    let reply = action(host, &ZONE_GROUP_TOPOLOGY, "GetZoneGroupState", &[])?;
    (xml::find(&reply, "ZoneGroupState"))
        .map(|element| element.text())
        .ok_or_else(|| Failed(format!("{host}: GetZoneGroupState names no groups")))
}

pub fn stop(host: &str) -> Result<(), Failed> {
    action(host, &AV_TRANSPORT, "Stop", &[]).map(drop)
}

/// Pauses what the speaker plays; `Play` goes on from there.
pub fn pause(host: &str) -> Result<(), Failed> {
    action(host, &AV_TRANSPORT, "Pause", &[]).map(drop)
}

/// Moves the speaker to a point of what it plays, in milliseconds from its start. A speaker takes it while it plays
/// or is paused, and refuses it, with UPnP error 701, while it opens the stream.
pub fn seek(host: &str, ms: u64) -> Result<(), Failed> {
    let seconds = ms / 1000;
    let target = format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    action(
        host,
        &AV_TRANSPORT,
        "Seek",
        &[("Unit", "REL_TIME"), ("Target", &target)],
    )
    .map(drop)
}

/// Goes on with what the speaker paused.
pub fn resume(host: &str) -> Result<(), Failed> {
    action(host, &AV_TRANSPORT, "Play", &[("Speed", "1")]).map(drop)
}

/// The speaker's volume, in per cent.
pub fn volume(host: &str) -> Result<u8, Failed> {
    let reply = action(
        host,
        &RENDERING_CONTROL,
        "GetVolume",
        &[("Channel", "Master")],
    )?;
    (xml::find(&reply, "CurrentVolume"))
        .and_then(|element| element.text().parse::<u8>().ok())
        .filter(|volume| *volume <= 100)
        .ok_or_else(|| Failed(format!("{host}: GetVolume names no volume")))
}

pub fn set_volume(host: &str, percent: u8) -> Result<(), Failed> {
    let percent = percent.min(100).to_string();
    let arguments = [("Channel", "Master"), ("DesiredVolume", percent.as_str())];
    action(host, &RENDERING_CONTROL, "SetVolume", &arguments).map(drop)
}

/// The scheme of a URI a speaker plays as a radio station.
pub const RADIO: &str = "x-rincon-mp3radio:";

/// The metadata a URI is handed over with: its title, and whether it is a radio station or a track. The speaker
/// shows the title in its app until the stream names what it plays.
pub fn didl(title: &str, live: bool) -> String {
    let (id, parent, class) = match live {
        true => ("R:0/0/0", "R:0/0", "object.item.audioItem.audioBroadcast"),
        false => ("-1", "-1", "object.item.audioItem.musicTrack"),
    };
    format!(
        "<DIDL-Lite xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:r=\"urn:schemas-rinconnetworks-com:metadata-1-0/\" \
         xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\">\
         <item id=\"{id}\" parentID=\"{parent}\" restricted=\"true\"><dc:title>{}</dc:title>\
         <upnp:class>{class}</upnp:class>\
         <desc id=\"cdudn\" nameSpace=\"urn:schemas-rinconnetworks-com:metadata-1-0/\">SA_RINCON65031_</desc>\
         </item></DIDL-Lite>",
        xml::escape(title)
    )
}

/// The URI a speaker is given for a stream: a live one in its radio mode, which it keeps fetching as a station,
/// and any other as it is.
pub fn uri_for(url: &str, live: bool) -> String {
    match (live, url.strip_prefix("http:")) {
        (true, Some(rest)) => format!("{RADIO}{rest}"),
        _ => url.to_owned(),
    }
}

/// `H:MM:SS`, as UPnP writes a time; `NOT_IMPLEMENTED` and other words are no time.
fn millis(time: &str) -> Option<u64> {
    let mut parts = time.split('.').next()?.split(':').rev();
    let seconds: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next().map_or(Some(0), |part| part.parse().ok())?;
    let hours: u64 = parts.next().map_or(Some(0), |part| part.parse().ok())?;
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000)
}

fn get(host: &str, path: &str) -> Result<Reply, Failed> {
    let host = format!("{host}:{PORT}");
    let reply = http::send(&Request {
        method: "GET",
        host: &host,
        path,
        headers: &[],
        body: &[],
    })?;
    match reply.status {
        200 => Ok(reply),
        status => Err(Failed(format!("{host}{path}: status {status}"))),
    }
}

/// Calls an action of a service and returns the reply's text. A fault is an error with the UPnP error code.
fn action(
    host: &str,
    service: &Service,
    name: &str,
    arguments: &[(&str, &str)],
) -> Result<String, Failed> {
    // The services of a renderer name the instance; the household's topology has none.
    let mut body = match service.control {
        control if control.starts_with("/MediaRenderer/") => {
            String::from("<InstanceID>0</InstanceID>")
        }
        _ => String::new(),
    };
    for (argument, value) in arguments {
        body.push_str(&format!("<{argument}>{}</{argument}>", xml::escape(value)));
    }
    let envelope = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{name} xmlns:u=\"{}\">{body}</u:{name}>\
         </s:Body></s:Envelope>",
        service.urn
    );
    let soap_action = format!("\"{}#{name}\"", service.urn);
    let address = format!("{host}:{PORT}");
    let reply = http::send(&Request {
        method: "POST",
        host: &address,
        path: service.control,
        headers: &[
            ("Content-Type", "text/xml; charset=\"utf-8\""),
            ("SOAPACTION", &soap_action),
        ],
        body: envelope.as_bytes(),
    })?;
    let text = reply.text();
    match reply.status {
        200 => Ok(text),
        status => {
            let code = xml::find(&text, "errorCode").map(|element| element.text());
            Err(Failed(match code {
                Some(code) => format!("{host}: {name} failed with UPnP error {code}"),
                None => format!("{host}: {name} failed with status {status}"),
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_stream_is_handed_over_as_radio() {
        assert_eq!(
            uri_for("http://stream.example/trojka.mp3", true),
            "x-rincon-mp3radio://stream.example/trojka.mp3"
        );
        assert_eq!(
            uri_for("http://node.lan:7879/media/ab12.mp3", false),
            "http://node.lan:7879/media/ab12.mp3"
        );
    }

    #[test]
    fn the_metadata_carries_the_title_escaped() {
        let radio = didl("Rock & Roll <Trójka>", true);
        assert!(radio.contains("<dc:title>Rock &amp; Roll &lt;Trójka&gt;</dc:title>"));
        assert!(radio.contains("object.item.audioItem.audioBroadcast"));
        assert!(didl("Bajka", false).contains("object.item.audioItem.musicTrack"));
        let title = xml::find(&radio, "title").unwrap().text();
        assert_eq!(title, "Rock & Roll <Trójka>");
    }

    #[test]
    fn times_are_read_as_upnp_writes_them() {
        assert_eq!(millis("0:03:25"), Some(205_000));
        assert_eq!(millis("1:00:00.500"), Some(3_600_000));
        assert_eq!(millis("NOT_IMPLEMENTED"), None);
        assert_eq!(millis(""), None);
    }
}
