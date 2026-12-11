//! The radio directory explored on a node (D46, D49): a country's stations open from a key, a station plays, and one
//! whose stream is HLS is refused with the reason, as a station of the configuration is.

mod common;

use common::*;
use jukelet_api::surface::{Live, Screen};
use jukelet_core::{Event, Refusal};
use jukelet_domain::id::Slug;
use jukelet_domain::playback::NotPlayable;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_radio::Radio;
use std::sync::Arc;

const BASE: &str = "https://directory.test";

/// Two stations of a made-up country: one of plain MP3, one of HLS.
fn answer(url: &str) -> Result<Vec<u8>, String> {
    let path = url.strip_prefix(BASE).ok_or("another server")?;
    let (path, _) = path.split_once('?').unwrap_or((path, ""));
    let stations = r#"[
        {"stationuuid": "00aa", "name": "Radio Jeden", "countrycode": "PL", "url": "http://stream.test/jeden.mp3",
         "url_resolved": "http://stream.test/jeden.mp3", "codec": "MP3", "hls": 0},
        {"stationuuid": "00bb", "name": "Radio Trzy", "countrycode": "PL", "url": "https://stream.test/trzy.m3u8",
         "url_resolved": "https://stream.test/trzy.m3u8", "codec": "AAC", "hls": 1}
    ]"#;
    let body = match path {
        "/json/countries" => r#"[{"name": "Poland", "iso_3166_1": "PL", "stationcount": 2}]"#,
        "/json/stations/bycountrycodeexact/PL" => stations,
        _ => return Err(format!("no such path: {path}")),
    };
    Ok(body.as_bytes().to_vec())
}

/// The simulators, and the radio source over the directory above.
struct WithRadio(Simulators);

impl Plugins for WithRadio {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "radio" => Ok(Box::new(Radio::answering_at_once(
                Vec::new(),
                Some((BASE.into(), Arc::new(answer))),
            ))),
            _ => self.0.source(plugin, settings),
        }
    }

    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.0.output(plugin, settings, host)
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.0.surface(plugin, settings, host)
    }
}

const DOCUMENT: &str = r#"
schema: 1
sources:
  radio: { plugin: radio }
outputs:
  browser: { plugin: simulated-output, settings: { plays: [mp3] } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: home }
screens:
  home:
    name: Home
    placements:
      poland: { order: 10, explore: radio/country/PL, label: Polska }
"#;

fn press(node: &mut Node, plugins: &WithRadio, row: u8, column: u8) -> Vec<Event> {
    let surface = plugins
        .0
        .surface
        .borrow()
        .clone()
        .expect("the deck was made");
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    node.take_events()
}

#[test]
fn a_station_of_hls_found_in_the_directory_is_refused_with_the_reason() {
    let plugins = WithRadio(Simulators::default());
    let config = parse(DOCUMENT, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");

    press(&mut node, &plugins, 0, 0);
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen");
    assert_eq!(shown.screen.to_string(), "@tree/radio/country/PL");
    assert_eq!(shown.name, "Polska", "named as the key that opened it");
    let labels: Vec<&str> = (shown.keys.iter())
        .map(|key| key.label.as_str())
        .filter(|label| !label.is_empty())
        .collect();
    assert_eq!(labels, ["Radio Jeden", "Radio Trzy"]);

    let events = press(&mut node, &plugins, 0, 2);
    assert!(
        matches!(
            &events[..],
            [Event::PlayRefused {
                reason: Refusal::NotPlayable(NotPlayable::EncodingNotSupported { encoding }),
                ..
            }] if encoding.container.as_ref().map(Slug::as_str) == Some("hls")
        ),
        "{events:?}"
    );
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(shown.keys[2].live, Live::Refused);

    let events = press(&mut node, &plugins, 0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { .. }]),
        "{events:?}"
    );
    assert_eq!(node.take_log(), Vec::<String>::new());
}
