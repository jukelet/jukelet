//! What the plugin asks of one speaker: its description, and the SOAP actions of ADR 0029.

use crate::http::{self, Failed, Reply, Request};
use crate::xml;
use jukelet_plugin_api::output::NowPlaying;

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

const MUSIC_SERVICES: Service = Service {
    urn: "urn:schemas-upnp-org:service:MusicServices:1",
    control: "/MusicServices/Control",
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
        .ok_or_else(|| Failed::new(format!("{host}: the description names no UDN")))?;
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
        .ok_or_else(|| Failed::new(format!("{host}: GetTransportInfo names no state")))
}

/// How far the speaker has played, and the track's length, in milliseconds; a live stream has no length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionInfo {
    pub elapsed_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    /// The URI of the track the speaker plays, which for an entry of its queue is the entry's and not the queue's;
    /// none when the speaker names none.
    pub track_uri: Option<String>,
    /// What the track is, as the speaker names it: of what someone else plays, what the host is told it is.
    pub track: NowPlaying,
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
        track_uri: field("TrackURI").filter(|uri| !uri.is_empty()),
        track: field("TrackMetaData")
            .as_deref()
            .map(track_of)
            .unwrap_or_default(),
    })
}

/// What a track is, from the DIDL-Lite a speaker describes it with. A radio station says what it plays in its
/// stream, usually as `Artist - Title`; the fields of its track are the speaker's own and name the station's address,
/// so they are used only when the stream says nothing. A field that is an address, as a station's title when its
/// stream says nothing, is no name to show, and is left out. A speaker writes `NOT_IMPLEMENTED` where it has no
/// metadata.
pub fn track_of(didl: &str) -> NowPlaying {
    let field = |name: &str| {
        (xml::find(didl, name))
            .map(|element| element.text())
            .filter(|text| !text.is_empty() && !is_address(text))
    };
    let streamed = field("streamContent").filter(|content| !content.starts_with("ZPSTR_"));
    if let Some(content) = streamed {
        return match content.split_once(" - ") {
            Some((artist, title)) => NowPlaying {
                title: Some(title.trim().to_owned()),
                artist: Some(artist.trim().to_owned()),
                album: None,
            },
            None => NowPlaying {
                title: Some(content),
                artist: None,
                album: None,
            },
        };
    }
    NowPlaying {
        title: field("title"),
        artist: field("creator"),
        album: field("album"),
    }
}

/// Whether a speaker's field names an address rather than what plays: a URL, a URI of the speaker's own schemes
/// (`x-rincon-mp3radio:`, `x-sonosapi-stream:`), or without a scheme a host with a path, a port or both
/// (`radio.example/stream.mp3`, `192.0.2.10:8000`), each without a space. The host is an IPv4 address or a name in
/// lower case, as addresses are written, so that a title such as `Dr.Dre/Eminem` is kept; a bare name with a dot
/// (`radio.example`) is kept too, as it may be a title.
fn is_address(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return false;
    }
    if text.contains("://")
        || (text.split_once(':')).is_some_and(|(scheme, _)| scheme.starts_with("x-"))
    {
        return true;
    }
    let (authority, path) = match text.split_once('/') {
        Some((authority, _)) => (authority, true),
        None => (text, false),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            (host, true)
        }
        Some(_) => return false,
        None => (authority, false),
    };
    let labels: Vec<&str> = host.split('.').collect();
    let named = labels.len() >= 2
        && (labels.iter()).all(|label| {
            !label.is_empty()
                && (label.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        && (labels.last())
            .is_some_and(|top| top.len() >= 2 && top.chars().all(|c| c.is_ascii_lowercase()));
    (path || port) && (named || host.parse::<std::net::Ipv4Addr>().is_ok())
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

/// The name of the Spotify service in a service URI (ADR 0015), and as a speaker lists it among its services.
pub const SPOTIFY: &str = "spotify";
const SPOTIFY_LISTED: &str = "Spotify";

/// The type a speaker has for the Spotify service when it lists the service with the identifier 9: a speaker lists
/// each service with an identifier, and the type is that identifier times 256 plus 7. It is used while a speaker
/// does not say what it lists.
pub const SPOTIFY_TYPE: u32 = 2311;

/// The play mode in which a speaker plays its queue once, in its order.
pub const IN_ORDER: &str = "NORMAL";

/// An item of a service as a speaker takes it into its queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    /// The URI to enqueue.
    pub uri: String,
    /// Its DIDL-Lite metadata, which names the service by its type and no account: the speaker plays the item
    /// with the account it holds at the service.
    pub metadata: String,
    /// What the URI of the track the speaker then plays contains, for an item that is one track; none for an
    /// item that is many, whose tracks the speaker names itself.
    pub track: Option<String>,
}

/// The form a speaker takes a Spotify item in: `uri` is the service's own, as `spotify:track:…`; a track, an
/// episode, an album, a playlist and a show have one. None for anything else.
pub fn spotify_item(uri: &str, service_type: u32, title: &str) -> Option<Queued> {
    let mut parts = uri.split(':');
    let (Some(SPOTIFY), Some(kind), Some(key), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if key.is_empty()
        || !key
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return None;
    }
    // What controllers of the speaker send for each kind: a track and an episode as an item, the rest as a
    // container that the speaker fills its queue from.
    let (prefix, id, class, one) = match kind {
        "track" | "episode" => ("", "00032020", "object.item.audioItem.musicTrack", true),
        "album" => (
            "x-rincon-cpcontainer:1004206c",
            "1004206c",
            "object.container.album.musicAlbum",
            false,
        ),
        "playlist" | "show" => (
            "x-rincon-cpcontainer:1006206c",
            "1006206c",
            "object.container.playlistContainer",
            false,
        ),
        _ => return None,
    };
    let encoded = format!("{SPOTIFY}%3a{kind}%3a{key}");
    let metadata = format!(
        "<DIDL-Lite xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:r=\"urn:schemas-rinconnetworks-com:metadata-1-0/\" \
         xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\">\
         <item id=\"{id}{encoded}\" parentID=\"-1\" restricted=\"true\"><dc:title>{}</dc:title>\
         <upnp:class>{class}</upnp:class>\
         <desc id=\"cdudn\" nameSpace=\"urn:schemas-rinconnetworks-com:metadata-1-0/\">\
         SA_RINCON{service_type}_X_#Svc{service_type}-0-Token</desc></item></DIDL-Lite>",
        xml::escape(title)
    );
    Some(Queued {
        uri: format!("{prefix}{encoded}"),
        metadata,
        track: one.then(|| encoded.clone()),
    })
}

/// The URI of a speaker's own queue, which its transport is pointed at to play what is in it.
pub fn queue_uri(udn: &str) -> String {
    format!("x-rincon-queue:{udn}#0")
}

/// Whether the URI of a track a speaker plays is that of the item handed over as `track`, however the speaker
/// writes the colons of the service's URI.
pub fn is_track(track_uri: &str, track: &str) -> bool {
    let plain = |text: &str| text.replace("%3A", ":").replace("%3a", ":");
    plain(track_uri).contains(&plain(track))
}

/// Empties the speaker's queue.
pub fn empty_queue(host: &str) -> Result<(), Failed> {
    action(host, &AV_TRANSPORT, "RemoveAllTracksFromQueue", &[]).map(drop)
}

/// Puts an item of a service at the end of the speaker's queue. A speaker that does not have the service, or no
/// account at it, refuses the item.
pub fn enqueue(host: &str, uri: &str, metadata: &str) -> Result<(), Failed> {
    action(
        host,
        &AV_TRANSPORT,
        "AddURIToQueue",
        &[
            ("EnqueuedURI", uri),
            ("EnqueuedURIMetaData", metadata),
            ("DesiredFirstTrackNumberEnqueued", "0"),
            ("EnqueueAsNext", "0"),
        ],
    )
    .map(drop)
}

/// Points the speaker's transport at its own queue, at the first entry. `udn` is the speaker's own.
pub fn point_at_queue(host: &str, udn: &str) -> Result<(), Failed> {
    action(
        host,
        &AV_TRANSPORT,
        "SetAVTransportURI",
        &[("CurrentURI", &queue_uri(udn)), ("CurrentURIMetaData", "")],
    )?;
    action(
        host,
        &AV_TRANSPORT,
        "Seek",
        &[("Unit", "TRACK_NR"), ("Target", "1")],
    )
    .map(drop)
}

/// Sets how the speaker goes through its queue: [`IN_ORDER`], or a mode that repeats or shuffles. The mode is the
/// household's, and stays as it is set.
pub fn set_play_mode(host: &str, mode: &str) -> Result<(), Failed> {
    action(host, &AV_TRANSPORT, "SetPlayMode", &[("NewPlayMode", mode)]).map(drop)
}

/// How the speaker goes through its queue.
pub fn play_mode(host: &str) -> Result<String, Failed> {
    let reply = action(host, &AV_TRANSPORT, "GetTransportSettings", &[])?;
    xml::find(&reply, "PlayMode")
        .map(|element| element.text())
        .ok_or_else(|| Failed::new(format!("{host}: GetTransportSettings names no play mode")))
}

/// The type the speaker has for the Spotify service, from the services it lists; none when it lists no such
/// service. The list is of what the speaker offers, not of what its household has added.
pub fn spotify_type(host: &str) -> Result<Option<u32>, Failed> {
    let reply = action(host, &MUSIC_SERVICES, "ListAvailableServices", &[])?;
    let listed = xml::find(&reply, "AvailableServiceDescriptorList")
        .map(|element| element.text())
        .ok_or_else(|| Failed::new(format!("{host}: ListAvailableServices lists no services")))?;
    Ok(spotify_type_of(&listed))
}

/// The type of the Spotify service in a speaker's list of services.
pub fn spotify_type_of(listed: &str) -> Option<u32> {
    xml::elements(listed, "Service")
        .find(|service| service.attribute("Name").as_deref() == Some(SPOTIFY_LISTED))
        .and_then(|service| service.attribute("Id")?.parse::<u32>().ok())
        .and_then(|id| id.checked_mul(256)?.checked_add(7))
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
        .ok_or_else(|| Failed::new(format!("{host}: GetZoneGroupState names no groups")))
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
        .ok_or_else(|| Failed::new(format!("{host}: GetVolume names no volume")))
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
        status => Err(Failed::new(format!("{host}{path}: status {status}"))),
    }
}

/// Calls an action of a service and returns the reply's text, as [`answered`] reads it.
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
    answered(host, name, reply.status, reply.text())
}

/// What the speaker at `host` answered to the action `name`: the reply's text, or a refusal with the UPnP error
/// code of its fault, or with the status when it names none. A request without an answer fails before this, and is
/// no refusal.
fn answered(host: &str, name: &str, status: u16, text: String) -> Result<String, Failed> {
    match status {
        200 => Ok(text),
        status => {
            let code = xml::find(&text, "errorCode").map(|element| element.text());
            Err(Failed::refusal(match code {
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
    fn an_item_of_the_service_is_handed_over_as_controllers_do() {
        let track = spotify_item("spotify:track:madeUpTrack1", 2311, "Rock & Roll").unwrap();
        assert_eq!(track.uri, "spotify%3atrack%3amadeUpTrack1");
        assert_eq!(
            track.track.as_deref(),
            Some("spotify%3atrack%3amadeUpTrack1")
        );
        assert!(
            track
                .metadata
                .contains("<item id=\"00032020spotify%3atrack%3amadeUpTrack1\"")
        );
        assert!(
            track
                .metadata
                .contains("<dc:title>Rock &amp; Roll</dc:title>")
        );
        assert!(
            track
                .metadata
                .contains(">SA_RINCON2311_X_#Svc2311-0-Token</desc>")
        );
        let episode = spotify_item("spotify:episode:madeUpEpisode1", 3079, "").unwrap();
        assert_eq!(episode.uri, "spotify%3aepisode%3amadeUpEpisode1");
        assert!(
            episode
                .metadata
                .contains(">SA_RINCON3079_X_#Svc3079-0-Token</desc>")
        );
        // What holds many tracks is a container, whose tracks the speaker names itself.
        let album = spotify_item("spotify:album:madeUpAlbum1", 2311, "").unwrap();
        assert_eq!(
            album.uri,
            "x-rincon-cpcontainer:1004206cspotify%3aalbum%3amadeUpAlbum1"
        );
        assert!(album.metadata.contains("object.container.album.musicAlbum"));
        assert_eq!(album.track, None);
        for many in ["spotify:playlist:madeUpList1", "spotify:show:madeUpShow1"] {
            let queued = spotify_item(many, 2311, "").unwrap();
            assert!(
                queued
                    .uri
                    .starts_with("x-rincon-cpcontainer:1006206cspotify%3a"),
                "{many}"
            );
            assert!(
                queued
                    .metadata
                    .contains("object.container.playlistContainer")
            );
        }
        for not in [
            "spotify:artist:madeUpArtist1",
            "spotify:track:",
            "spotify:track:made up",
            "spotify:track:madeUp:more",
            "tidal:track:madeUpTrack1",
            "spotify:track:made%3aUp",
            "",
        ] {
            assert_eq!(spotify_item(not, 2311, ""), None, "{not}");
        }
        assert_eq!(
            queue_uri("RINCON_000E58A0B1C201400"),
            "x-rincon-queue:RINCON_000E58A0B1C201400#0"
        );
        // The speaker names the track it plays with the service's scheme of its own, and with more after it.
        let playing = "x-sonos-spotify:spotify%3atrack%3amadeUpTrack1?sid=9&flags=8232&sn=1";
        assert!(is_track(playing, track.track.as_deref().unwrap()));
        assert!(is_track(
            &playing.replace("%3a", "%3A"),
            "spotify%3atrack%3amadeUpTrack1"
        ));
        assert!(!is_track(playing, "spotify%3atrack%3amadeUpTrack2"));
    }

    #[test]
    fn the_type_of_the_service_is_read_from_the_speakers_list() {
        let listed = "<Services SchemaVersion=\"1\">\
            <Service Id=\"254\" Name=\"TuneIn\" Version=\"1.1\"><Policy Auth=\"Anonymous\"/></Service>\
            <Service Id=\"9\" Name=\"Spotify\" Version=\"1.1\"><Policy Auth=\"AppLink\"/></Service>\
            </Services>";
        assert_eq!(spotify_type_of(listed), Some(2311));
        assert_eq!(
            spotify_type_of(&listed.replace("\"9\"", "\"12\"")),
            Some(3079)
        );
        assert_eq!(
            spotify_type_of(&listed.replace("Spotify", "Spotify Kids")),
            None
        );
        assert_eq!(spotify_type_of(""), None);
    }

    /// A fault of the speaker's service is a refusal, after which the worker hands an item over once more.
    #[test]
    fn a_fault_of_the_speaker_is_a_refusal() {
        let fault = "<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>800</errorCode></UPnPError>\
                     </detail></s:Fault></s:Body></s:Envelope>";
        let refused = answered("192.0.2.38", "AddURIToQueue", 500, fault.into()).unwrap_err();
        assert_eq!(
            refused,
            Failed::refusal("192.0.2.38: AddURIToQueue failed with UPnP error 800")
        );
        let bare = answered("192.0.2.38", "Play", 503, String::new()).unwrap_err();
        assert_eq!(
            bare,
            Failed::refusal("192.0.2.38: Play failed with status 503")
        );
        assert_eq!(
            answered("192.0.2.38", "Play", 200, "<ok/>".into()),
            Ok("<ok/>".into())
        );
    }

    #[test]
    fn a_track_is_named_by_its_fields_and_a_station_by_its_stream() {
        let track = "<DIDL-Lite><item><dc:title>Blue in Green</dc:title><dc:creator>Miles Davis</dc:creator>\
                     <upnp:album>Kind of Blue</upnp:album></item></DIDL-Lite>";
        assert_eq!(
            track_of(track),
            NowPlaying {
                title: Some("Blue in Green".into()),
                artist: Some("Miles Davis".into()),
                album: Some("Kind of Blue".into()),
            }
        );
        let station = "<DIDL-Lite><item><dc:title>x-rincon-mp3radio://radio.example/stream.mp3</dc:title>\
                       <r:streamContent>Kult - Arahja</r:streamContent></item></DIDL-Lite>";
        assert_eq!(
            (track_of(station).artist, track_of(station).title),
            (Some("Kult".into()), Some("Arahja".into()))
        );
        assert_eq!(track_of("NOT_IMPLEMENTED"), NowPlaying::default());
        // A station whose stream says nothing is not named by its address, also one with a port or an IPv4 host,
        // and a title with a dot and a slash is kept (found by the review and the third reading of row D4).
        for address in [
            "x-rincon-mp3radio://radio.example/stream.mp3",
            "http://radio.example/stream.mp3",
            "x-sonosapi-stream:s1234?sid=254&amp;flags=8224",
            "radio.example/stream.mp3",
            "radio.example:8000/stream.mp3",
            "192.0.2.10/stream.mp3",
            "192.0.2.10:8000",
        ] {
            let station =
                format!("<DIDL-Lite><item><dc:title>{address}</dc:title></item></DIDL-Lite>");
            assert_eq!(track_of(&station), NowPlaying::default(), "{address}");
        }
        for title in [
            "x-ray: a song",
            "AC/DC",
            "1.5/10",
            "Live/Dead",
            "Dr.Dre/Eminem",
            "Vol.II/Remix",
            "Mr.Brightside/Live",
            "radio.example",
            "Track 1:30",
            "10:30/Live",
        ] {
            let named = format!("<DIDL-Lite><item><dc:title>{title}</dc:title></item></DIDL-Lite>");
            assert_eq!(track_of(&named).title.as_deref(), Some(title));
        }
    }

    #[test]
    fn times_are_read_as_upnp_writes_them() {
        assert_eq!(millis("0:03:25"), Some(205_000));
        assert_eq!(millis("1:00:00.500"), Some(3_600_000));
        assert_eq!(millis("NOT_IMPLEMENTED"), None);
        assert_eq!(millis(""), None);
    }
}
