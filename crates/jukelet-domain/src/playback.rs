//! Playback resolution: how an item can reach an output (ADR 0015).
//!
//! A source offers an item in one or more *playable forms*; an output declares the forms it *accepts*; the core
//! matches them and may put one *transformer* in between. Sources and outputs know nothing about each other
//! (A-10), and the same function that plans a play command answers, without playing, whether a tile can work on
//! an output at all (F-OUT-5).
//!
//! This is the vocabulary of plugin contract 0.2: service URIs, HTTP streams by scheme and local files, each
//! stream and file with the container and the codec it is stored in, and the file server and the stream proxy.
//! Accounts, speech and content policy are added with the first source or output that needs them. Whether a form
//! needs the internet ([`Form::needs_internet`]) is what the connectivity service of ADR 0018 asks of it.

use crate::id::Slug;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use serde::{Deserialize, Serialize};

/// One way a source can deliver an item. A node keeps the forms of a series' entries in its state (row D4), so
/// that a series plays from the list it kept while its source does not answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "kebab-case")]
pub enum Form {
    /// An identifier that only a client of the named service can play, such as a Spotify track URI.
    ServiceUri { service: Slug, uri: String },
    /// A stream at a URL, such as a radio station or a podcast enclosure.
    HttpStream {
        scheme: Scheme,
        url: String,
        encoding: Encoding,
        /// Whether the stream is live, as a radio station is: it has no end and no length.
        live: bool,
    },
    /// A file on the node.
    LocalFile { path: String, encoding: Encoding },
}

/// The scheme of an HTTP stream. Many network speakers fetch plain HTTP only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scheme {
    Http,
    Https,
}

/// How the sound of a stream or a file is stored: its container, such as `mp4` or `hls`, and its codec, such as
/// `aac`, in the words of `docs/plugin-api.md`, section 14. Either is unknown where the source does not say.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Encoding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<Slug>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codec: Option<Slug>,
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.container, &self.codec) {
            (Some(container), Some(codec)) => write!(f, "{codec} in {container}"),
            (Some(container), None) => write!(f, "the container {container}"),
            (None, Some(codec)) => write!(f, "the codec {codec}"),
            (None, None) => f.write_str("an unknown encoding"),
        }
    }
}

/// The forms an output can play.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Accepts {
    /// Services whose URIs the output plays with its own client.
    pub services: Vec<Slug>,
    /// Schemes of HTTP streams the output fetches itself.
    pub schemes: Vec<Scheme>,
    /// Whether the output reads files on the node, as the node's own audio output does.
    pub local_files: bool,
    /// The containers and the codecs the output plays. A stream or a file that names one the output does not
    /// list is not accepted; one whose encoding is unknown is accepted, and may fail when it is played (ADR 0015,
    /// consequences).
    pub containers: Vec<Slug>,
    pub codecs: Vec<Slug>,
    /// Of `services`, those whose items the output plays with an account it holds itself, whatever account a request
    /// names, as a network speaker does (contract 0.15). The household's configuration says which account that is
    /// (F-OUT-6); a service not listed is played with the account of whoever listens.
    pub own_accounts: Vec<Slug>,
}

impl Accepts {
    fn accepts(&self, form: &Form) -> bool {
        match form {
            Form::ServiceUri { service, .. } => self.services.contains(service),
            Form::HttpStream {
                scheme, encoding, ..
            } => self.schemes.contains(scheme) && self.plays(encoding),
            Form::LocalFile { encoding, .. } => self.local_files && self.plays(encoding),
        }
    }

    /// Whether the output plays sound stored in this way, as far as the encoding is known.
    pub fn plays(&self, encoding: &Encoding) -> bool {
        let listed = |known: &Option<Slug>, list: &[Slug]| {
            known.as_ref().is_none_or(|known| list.contains(known))
        };
        listed(&encoding.container, &self.containers) && listed(&encoding.codec, &self.codecs)
    }

    /// Whether the output would take the form, or a transformer's stream of it, if it played its encoding.
    fn reaches(&self, form: &Form, transformers: &[Transformer]) -> bool {
        let scheme = |scheme: &Scheme| self.schemes.contains(scheme);
        let directly = match form {
            Form::ServiceUri { .. } => false,
            Form::HttpStream { scheme: own, .. } => scheme(own),
            Form::LocalFile { .. } => self.local_files,
        };
        directly
            || transformers.iter().any(|transformer| {
                transformer
                    .output_for(form)
                    .is_some_and(|offered| scheme(&offered))
            })
    }
}

/// A service of the node that turns one form into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transformer {
    /// Serves a local file as a plain HTTP stream on the local network.
    FileServer,
    /// Serves an HTTPS stream again as plain HTTP, without decoding it. A stream of HLS is not taken: its playlist
    /// names segments the proxy would have to serve too.
    StreamProxy,
}

impl Transformer {
    /// Whether the transformer takes this form, and the scheme of the stream it then offers. Neither decodes, so
    /// the stream is stored as the form is.
    fn output_for(self, form: &Form) -> Option<Scheme> {
        match (self, form) {
            (Self::FileServer, Form::LocalFile { .. }) => Some(Scheme::Http),
            (
                Self::StreamProxy,
                Form::HttpStream {
                    scheme: Scheme::Https,
                    encoding,
                    url,
                    ..
                },
            ) if !hls(encoding, url) => Some(Scheme::Http),
            _ => None,
        }
    }
}

/// Whether a stream is HLS: by its container, or by the playlist its address names, when the source does not say.
fn hls(encoding: &Encoding, url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let named = encoding
        .container
        .as_ref()
        .map(|container| container.as_str());
    named == Some("hls") || (named.is_none() && path.to_ascii_lowercase().ends_with(".m3u8"))
}

/// How an item is played on an output: one of its forms, handed over as it is or through a transformer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub form: Form,
    /// The transformer between the form and the output, if the output does not accept the form itself. The
    /// host that runs the transformer supplies the address the output is given.
    pub via: Option<Transformer>,
}

/// Why an item cannot be played on an output. The reason is shown on the tile and on a press (F-OUT-5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotPlayable {
    /// The source offers the item in no form at all.
    NoForms,
    /// The item exists only at a service whose client the output does not have.
    ServiceNotSupported { service: Slug },
    /// The output would fetch the stream or read the file, directly or through a transformer, but does not play
    /// the way its sound is stored: the first such form's encoding.
    EncodingNotSupported { encoding: Encoding },
    /// The output accepts none of the forms, also not through a transformer.
    NoAcceptedForm,
}

impl fmt::Display for NotPlayable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoForms => f.write_str("the source offers no playable form of this item"),
            Self::ServiceNotSupported { service } => {
                write!(
                    f,
                    "the output cannot play content of the service '{service}'"
                )
            }
            Self::EncodingNotSupported { encoding } => {
                write!(f, "the output does not play {encoding}")
            }
            Self::NoAcceptedForm => {
                f.write_str("the output accepts none of the forms this item is offered in")
            }
        }
    }
}

impl core::error::Error for NotPlayable {}

impl Form {
    /// Whether playing the form needs the internet, as far as the form tells: a service's URI does, and so does a
    /// stream at a host that is not on the local network. A host is local when it is `localhost`, an address of a
    /// private, loopback, link-local or shared (100.64.0.0/10) range, a name of one label, such as `nas`, or a name
    /// under `.local`, `.lan`, `.home.arpa` or `.internal`. Any other name is taken for one of the internet: a
    /// household whose own servers have such names sees their tiles offline while the internet is away. A file on
    /// the node never needs it.
    pub fn needs_internet(&self) -> bool {
        match self {
            Form::ServiceUri { .. } => true,
            Form::HttpStream { url, .. } => address_needs_internet(url),
            Form::LocalFile { .. } => false,
        }
    }

    /// Whether playing the form needs a network at all: everything but a file on the node.
    pub fn needs_network(&self) -> bool {
        !matches!(self, Form::LocalFile { .. })
    }

    /// How the stream or the file is stored; nothing for a service URI, which the service's client plays.
    pub fn encoding(&self) -> Option<&Encoding> {
        match self {
            Self::ServiceUri { .. } => None,
            Self::HttpStream { encoding, .. } | Self::LocalFile { encoding, .. } => Some(encoding),
        }
    }
}

/// Picks how to play an item on an output.
///
/// `forms` are the item's forms in the source's order of preference and `transformers` the ones this node
/// runs, in the node's order of preference. A form the output accepts directly wins over any transformer; among
/// several, the source's order decides. At most one transformer is used.
pub fn resolve(
    forms: &[Form],
    accepts: &Accepts,
    transformers: &[Transformer],
) -> Result<Plan, NotPlayable> {
    if let Some(form) = forms.iter().find(|form| accepts.accepts(form)) {
        return Ok(Plan {
            form: form.clone(),
            via: None,
        });
    }
    for form in forms {
        let through = transformers.iter().find(|transformer| {
            transformer.output_for(form).is_some_and(|scheme| {
                accepts.schemes.contains(&scheme)
                    && form
                        .encoding()
                        .is_none_or(|encoding| accepts.plays(encoding))
            })
        });
        if let Some(&transformer) = through {
            return Ok(Plan {
                form: form.clone(),
                via: Some(transformer),
            });
        }
    }
    // A form that the output would fetch or read was not taken for the way its sound is stored.
    let undecoded = (forms.iter())
        .find(|form| accepts.reaches(form, transformers))
        .and_then(Form::encoding);
    if let Some(encoding) = undecoded {
        return Err(NotPlayable::EncodingNotSupported {
            encoding: encoding.clone(),
        });
    }
    Err(match forms {
        [] => NotPlayable::NoForms,
        [Form::ServiceUri { service, .. }, rest @ ..]
            if rest
                .iter()
                .all(|form| matches!(form, Form::ServiceUri { .. })) =>
        {
            NotPlayable::ServiceNotSupported {
                service: service.clone(),
            }
        }
        _ => NotPlayable::NoAcceptedForm,
    })
}

/// The host of a URL: what follows the scheme, without a user, a port, a path, a query or a fragment.
fn host_of(url: &str) -> &str {
    host_and_port(url).0
}

/// The host of a URL and its port, if it names one: what follows the scheme, or the `//` of a URL without one, without
/// a user, a path, a query or a fragment; an IPv6 address without its brackets.
pub fn host_and_port(url: &str) -> (&str, Option<u16>) {
    let rest = (url.split_once("://").map(|(_, rest)| rest))
        .or_else(|| url.strip_prefix("//"))
        .unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (name, port) = match host.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((name, after)) => (name, after.strip_prefix(':')),
            None => (bracketed, None),
        },
        None => match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        },
    };
    (name, port.and_then(|port| port.parse().ok()))
}

/// Whether reaching an HTTP address needs the internet: whether its host is not on the local network, as
/// [`Form::needs_internet`] says of a stream.
pub fn address_needs_internet(url: &str) -> bool {
    !host_is_local(host_of(url))
}

fn host_is_local(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" {
        return true;
    }
    if [".localhost", ".local", ".lan", ".home.arpa", ".internal"]
        .iter()
        .any(|suffix| host.ends_with(suffix))
    {
        return true;
    }
    if let Ok(ip) = host.parse::<core::net::Ipv4Addr>() {
        // The shared range of RFC 6598 (100.64.0.0/10), which overlay networks such as Tailscale use at home.
        let shared = ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64;
        return ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_unspecified()
            || shared;
    }
    if let Ok(ip) = host.parse::<core::net::Ipv6Addr>() {
        let first = ip.segments()[0];
        // Unique local (fc00::/7) and link-local (fe80::/10) addresses, and the loopback.
        return ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80;
    }
    // A name of one label is found on the local network: the internet has no such names.
    !host.contains('.')
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_form_needs_the_internet_unless_it_is_on_the_node_or_the_local_network() {
        let stream = |url: &str| Form::HttpStream {
            scheme: Scheme::Http,
            url: url.into(),
            encoding: Encoding::default(),
            live: true,
        };
        for url in [
            "http://stream.example.com/radio.mp3",
            "https://user@icecast.example.org:8000/live?x=1",
            "http://203.0.113.7/stream",
            "http://[2001:db8::1]:8000/a",
            "//stream.example/trojka.aac",
        ] {
            assert!(stream(url).needs_internet(), "{url}");
        }
        for url in [
            "http://localhost:7878/media/abc",
            "http://192.168.1.20:8000/radio",
            "http://10.0.0.5/a",
            "http://172.16.4.1/a",
            "http://127.0.0.1/a",
            "http://169.254.1.1/a",
            "http://[fe80::1]/a",
            "http://[fd00::5]:80/a",
            "http://nas.local/music.mp3",
            "http://Music.LAN./a",
            "http://server.home.arpa/a",
            "http://nas:8080/a",
            "http://100.101.102.103:8000/radio",
        ] {
            assert!(!stream(url).needs_internet(), "{url}");
        }
        let service = Form::ServiceUri {
            service: "spotify".parse().unwrap(),
            uri: "spotify:track:1".into(),
        };
        assert!(service.needs_internet());
        let file = Form::LocalFile {
            path: "/media/a.mp3".into(),
            encoding: Encoding::default(),
        };
        assert!(!file.needs_internet());
        assert!(!file.needs_network());
        assert!(service.needs_network());
    }

    #[test]
    fn the_host_and_port_of_a_url_are_found_with_or_without_a_scheme() {
        assert_eq!(
            host_and_port("//stream.example/a.aac"),
            ("stream.example", None)
        );
        assert_eq!(
            host_and_port("http://u:p@radio.example.org:8000/x?y"),
            ("radio.example.org", Some(8000))
        );
        assert_eq!(
            host_and_port("https://[2001:db8::1]:8443/a"),
            ("2001:db8::1", Some(8443))
        );
        assert_eq!(host_and_port("rtsp://cam.example/a"), ("cam.example", None));
    }

    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    const BOTH: [Transformer; 2] = [Transformer::FileServer, Transformer::StreamProxy];

    fn service(name: &str) -> Slug {
        name.parse().unwrap()
    }

    fn file() -> Form {
        Form::LocalFile {
            path: "stories/bookworm.mp3".into(),
            encoding: Encoding::default(),
        }
    }

    fn stream(scheme: Scheme) -> Form {
        Form::HttpStream {
            scheme,
            url: "//stream.example/radio.aac".into(),
            encoding: Encoding::default(),
            live: true,
        }
    }

    fn stored(container: &str, codec: &str) -> Encoding {
        Encoding {
            container: Some(container.parse().unwrap()),
            codec: Some(codec.parse().unwrap()),
        }
    }

    /// The same form, stored as `encoding` says.
    fn as_stored(form: Form, encoding: Encoding) -> Form {
        match form {
            Form::HttpStream {
                scheme, url, live, ..
            } => Form::HttpStream {
                scheme,
                url,
                encoding,
                live,
            },
            Form::LocalFile { path, .. } => Form::LocalFile { path, encoding },
            other => other,
        }
    }

    fn spotify_track() -> Form {
        Form::ServiceUri {
            service: service("spotify"),
            uri: "spotify:track:0000000000000000000T01".into(),
        }
    }

    fn words(list: &[&str]) -> Vec<Slug> {
        list.iter().map(|word| word.parse().unwrap()).collect()
    }

    /// A network speaker: plain HTTP and its own Spotify client; MP3 and AAC, not Opus.
    fn network_speaker() -> Accepts {
        Accepts {
            services: vec![service("spotify")],
            schemes: vec![Scheme::Http],
            local_files: false,
            containers: words(&["adts", "mp3", "mp4"]),
            codecs: words(&["aac", "mp3"]),
            own_accounts: vec![service("spotify")],
        }
    }

    /// An output that plays files and any stream, also Opus in Ogg, but not HLS, as a player on the node does.
    fn file_player() -> Accepts {
        Accepts {
            services: vec![],
            schemes: vec![Scheme::Http, Scheme::Https],
            local_files: true,
            containers: words(&["mp3", "ogg"]),
            codecs: words(&["mp3", "opus"]),
            own_accounts: vec![],
        }
    }

    #[test]
    fn an_accepted_form_is_handed_over_as_it_is() {
        assert_eq!(
            resolve(&[file()], &file_player(), &BOTH),
            Ok(Plan {
                form: file(),
                via: None
            })
        );
        assert_eq!(
            resolve(&[spotify_track()], &network_speaker(), &[])
                .unwrap()
                .via,
            None
        );
    }

    #[test]
    fn a_local_file_reaches_a_network_speaker_through_the_file_server() {
        assert_eq!(
            resolve(&[file()], &network_speaker(), &BOTH),
            Ok(Plan {
                form: file(),
                via: Some(Transformer::FileServer)
            })
        );
    }

    /// The proxy passes bytes on and serves nothing else, so an HLS playlist, whose segments a speaker would fetch
    /// next, is not taken (found by the review of C3b).
    #[test]
    fn an_https_stream_of_hls_does_not_go_through_the_proxy() {
        let hls = Form::HttpStream {
            scheme: Scheme::Https,
            url: "//stream.example/live.m3u8".into(),
            encoding: stored("hls", "aac"),
            live: true,
        };
        let mut speaker = network_speaker();
        speaker.containers.push("hls".parse().unwrap());
        assert!(resolve(&[hls], &speaker, &BOTH).is_err());
        // Nor one whose source does not say, but whose address names a playlist of HLS.
        let unnamed = Form::HttpStream {
            scheme: Scheme::Https,
            url: "//stream.example/live/playlist.M3U8?token=1".into(),
            encoding: Encoding::default(),
            live: true,
        };
        assert!(resolve(&[unnamed], &network_speaker(), &BOTH).is_err());
    }

    #[test]
    fn an_https_stream_reaches_a_plain_http_speaker_through_the_proxy() {
        let plan = resolve(&[stream(Scheme::Https)], &network_speaker(), &BOTH).unwrap();
        assert_eq!(plan.via, Some(Transformer::StreamProxy));
        // A plain stream needs nothing in between.
        let plain = resolve(&[stream(Scheme::Http)], &network_speaker(), &BOTH).unwrap();
        assert_eq!(plain.via, None);
    }

    #[test]
    fn the_source_s_preference_decides_between_accepted_forms() {
        let forms = [stream(Scheme::Https), stream(Scheme::Http)];
        assert_eq!(
            resolve(&forms, &file_player(), &BOTH).unwrap().form,
            stream(Scheme::Https)
        );
    }

    #[test]
    fn a_direct_form_wins_over_a_preferred_form_that_needs_a_transformer() {
        // The source prefers HTTPS, but the speaker fetches the plain stream itself.
        let forms = [stream(Scheme::Https), stream(Scheme::Http)];
        assert_eq!(
            resolve(&forms, &network_speaker(), &BOTH),
            Ok(Plan {
                form: stream(Scheme::Http),
                via: None
            })
        );
    }

    #[test]
    fn a_node_without_the_transformer_cannot_use_it() {
        assert_eq!(
            resolve(&[file()], &network_speaker(), &[Transformer::StreamProxy]),
            Err(NotPlayable::NoAcceptedForm)
        );
    }

    #[test]
    fn a_transformer_helps_only_if_the_output_accepts_what_it_offers() {
        let service_only = Accepts {
            services: vec![service("spotify")],
            ..Accepts::default()
        };
        assert_eq!(
            resolve(&[file()], &service_only, &BOTH),
            Err(NotPlayable::NoAcceptedForm)
        );
    }

    #[test]
    fn service_content_needs_the_service_s_client() {
        let error = resolve(&[spotify_track()], &file_player(), &BOTH).unwrap_err();
        assert_eq!(
            error,
            NotPlayable::ServiceNotSupported {
                service: service("spotify")
            }
        );
        assert_eq!(
            error.to_string(),
            "the output cannot play content of the service 'spotify'"
        );
    }

    #[test]
    fn an_item_without_forms_is_not_playable_anywhere() {
        assert_eq!(
            resolve(&[], &file_player(), &BOTH),
            Err(NotPlayable::NoForms)
        );
    }

    #[test]
    fn a_known_encoding_must_be_one_the_output_plays() {
        let opus = as_stored(file(), stored("ogg", "opus"));
        assert_eq!(
            resolve(core::slice::from_ref(&opus), &file_player(), &BOTH)
                .unwrap()
                .via,
            None
        );
        let error = resolve(&[opus], &network_speaker(), &BOTH).unwrap_err();
        assert_eq!(
            error,
            NotPlayable::EncodingNotSupported {
                encoding: stored("ogg", "opus")
            }
        );
        assert_eq!(error.to_string(), "the output does not play opus in ogg");
        // An unknown codec in a known container is judged by the container alone.
        let hls = Encoding {
            container: Some("hls".parse().unwrap()),
            codec: None,
        };
        assert_eq!(
            resolve(
                &[as_stored(stream(Scheme::Http), hls)],
                &file_player(),
                &BOTH
            ),
            Err(NotPlayable::EncodingNotSupported {
                encoding: Encoding {
                    container: Some("hls".parse().unwrap()),
                    codec: None
                }
            })
        );
    }

    #[test]
    fn a_transformer_keeps_the_encoding_and_the_output_must_play_it() {
        let mp3 = as_stored(file(), stored("mp3", "mp3"));
        assert_eq!(
            resolve(core::slice::from_ref(&mp3), &network_speaker(), &BOTH),
            Ok(Plan {
                form: mp3,
                via: Some(Transformer::FileServer)
            })
        );
        let opus = as_stored(stream(Scheme::Https), stored("ogg", "opus"));
        assert!(matches!(
            resolve(&[opus], &network_speaker(), &BOTH),
            Err(NotPlayable::EncodingNotSupported { .. })
        ));
    }

    #[test]
    fn a_later_form_in_an_encoding_the_output_plays_is_taken() {
        let forms = [
            as_stored(stream(Scheme::Http), stored("ogg", "opus")),
            as_stored(stream(Scheme::Http), stored("mp3", "mp3")),
        ];
        assert_eq!(
            resolve(&forms, &network_speaker(), &BOTH).unwrap().form,
            forms[1]
        );
    }

    #[test]
    fn a_form_the_output_cannot_fetch_is_not_blamed_on_its_encoding() {
        // The speaker takes no files and the node has no file server: the encoding is not the reason.
        let opus = as_stored(file(), stored("ogg", "opus"));
        assert_eq!(
            resolve(&[opus], &network_speaker(), &[]),
            Err(NotPlayable::NoAcceptedForm)
        );
    }

    /// The matrix of F-OUT-5 is this function run for every pair, without playing.
    #[test]
    fn the_compatibility_matrix_is_computed() {
        let items = [
            file(),
            stream(Scheme::Http),
            stream(Scheme::Https),
            spotify_track(),
        ];
        let playable = |accepts: &Accepts| {
            items
                .clone()
                .map(|form| resolve(&[form], accepts, &BOTH).is_ok())
        };
        assert_eq!(playable(&network_speaker()), [true, true, true, true]);
        assert_eq!(playable(&file_player()), [true, true, true, false]);
        assert_eq!(playable(&Accepts::default()), [false, false, false, false]);
    }
}
