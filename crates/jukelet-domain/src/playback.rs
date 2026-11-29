//! Playback resolution: how an item can reach an output (ADR 0015).
//!
//! A source offers an item in one or more *playable forms*; an output declares the forms it *accepts*; the core
//! matches them and may put one *transformer* in between. Sources and outputs know nothing about each other
//! (A-10), and the same function that plans a play command answers, without playing, whether a tile can work on
//! an output at all (F-OUT-5).
//!
//! This is the first part of the vocabulary: service URIs, HTTP streams by scheme and local files, with the
//! file server and the stream proxy. Containers, codecs, accounts, speech, content policy and connectivity are
//! added with the first source or output that needs them.

use crate::id::Slug;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// One way a source can deliver an item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Form {
    /// An identifier that only a client of the named service can play, such as a Spotify track URI.
    ServiceUri { service: Slug, uri: String },
    /// A stream at a URL, such as a radio station or a podcast enclosure.
    HttpStream { scheme: Scheme, url: String },
    /// A file on the node.
    LocalFile { path: String },
}

/// The scheme of an HTTP stream. Many network speakers fetch plain HTTP only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Http,
    Https,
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
}

impl Accepts {
    fn accepts(&self, form: &Form) -> bool {
        match form {
            Form::ServiceUri { service, .. } => self.services.contains(service),
            Form::HttpStream { scheme, .. } => self.schemes.contains(scheme),
            Form::LocalFile { .. } => self.local_files,
        }
    }
}

/// A service of the node that turns one form into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transformer {
    /// Serves a local file as a plain HTTP stream on the local network.
    FileServer,
    /// Serves an HTTPS stream again as plain HTTP, without decoding it.
    StreamProxy,
}

impl Transformer {
    /// Whether the transformer takes this form, and the scheme of the stream it then offers.
    fn output_for(self, form: &Form) -> Option<Scheme> {
        match (self, form) {
            (Self::FileServer, Form::LocalFile { .. }) => Some(Scheme::Http),
            (
                Self::StreamProxy,
                Form::HttpStream {
                    scheme: Scheme::Https,
                    ..
                },
            ) => Some(Scheme::Http),
            _ => None,
        }
    }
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
            Self::NoAcceptedForm => {
                f.write_str("the output accepts none of the forms this item is offered in")
            }
        }
    }
}

impl core::error::Error for NotPlayable {}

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
            transformer
                .output_for(form)
                .is_some_and(|scheme| accepts.schemes.contains(&scheme))
        });
        if let Some(&transformer) = through {
            return Ok(Plan {
                form: form.clone(),
                via: Some(transformer),
            });
        }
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

#[cfg(test)]
mod tests {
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
        }
    }

    fn stream(scheme: Scheme) -> Form {
        Form::HttpStream {
            scheme,
            url: "//stream.example/radio.aac".into(),
        }
    }

    fn spotify_track() -> Form {
        Form::ServiceUri {
            service: service("spotify"),
            uri: "spotify:track:4uLU6hMCjMI75M1A2tKUQC".into(),
        }
    }

    /// A network speaker: plain HTTP and its own Spotify client.
    fn network_speaker() -> Accepts {
        Accepts {
            services: vec![service("spotify")],
            schemes: vec![Scheme::Http],
            local_files: false,
        }
    }

    /// The node's own audio output: files and any stream.
    fn local_output() -> Accepts {
        Accepts {
            services: vec![],
            schemes: vec![Scheme::Http, Scheme::Https],
            local_files: true,
        }
    }

    #[test]
    fn an_accepted_form_is_handed_over_as_it_is() {
        assert_eq!(
            resolve(&[file()], &local_output(), &BOTH),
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
            resolve(&forms, &local_output(), &BOTH).unwrap().form,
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
        let error = resolve(&[spotify_track()], &local_output(), &BOTH).unwrap_err();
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
            resolve(&[], &local_output(), &BOTH),
            Err(NotPlayable::NoForms)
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
        assert_eq!(playable(&local_output()), [true, true, true, false]);
        assert_eq!(playable(&Accepts::default()), [false, false, false, false]);
    }
}
