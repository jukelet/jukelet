//! A node with several stations (ADR 0013, F-CS-9, S-18): each with its own deck, output and active profile, all run
//! by one node, and each answered for through the API.

mod common;

use common::*;
use jukelet_api::playback::NowPlaying;
use jukelet_api::station::{Profile, SwitchProfile};
use jukelet_core::Event;
use jukelet_domain::id::ConfigKey;
use jukelet_host::config::parse;
use jukelet_host::node::Node;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The living room and the kitchen, each with a deck and a speaker of its own; Mia can be chosen on both.
const TWO_STATIONS: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
  kitchen: { plugin: simulated-output }
stations:
  living-room:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, mia]
  kitchen:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: kitchen/tab
    default-profile: family
    selectable-profiles: [family, mia]
profiles:
  family: { name: Rodzina, home: stories }
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

fn active(node: &Node, station: &str) -> ConfigKey {
    let profiles = node.station_profile(&Profile {
        station: key(station),
    });
    profiles.unwrap().active.key
}

#[test]
fn each_station_plays_on_its_own_output_for_its_own_profile() {
    let plugins = Simulators::default();
    let config = parse(TWO_STATIONS, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let decks = plugins.surfaces.borrow().clone();
    assert_eq!(decks.len(), 2, "a deck for each station");
    assert_eq!(
        node.overview().stations,
        [key("kitchen"), key("living-room")]
    );
    node.take_events();

    node.switch_profile(&SwitchProfile {
        station: key("kitchen"),
        profile: key("mia"),
    })
    .unwrap();
    assert_eq!(active(&node, "kitchen"), key("mia"));
    assert_eq!(active(&node, "living-room"), key("family"));

    // The stations come in the order of their keys, and so do their decks.
    for (deck, output) in [(&decks[0], "kitchen/tab"), (&decks[1], "browser/tab")] {
        node.take_events();
        deck.borrow_mut().press("deck", 0, 0).unwrap();
        node.pump();
        let events = node.take_events();
        assert!(
            matches!(&events[..], [Event::PlayRequested { output: to, .. }] if *to == key(output)),
            "{events:?}"
        );
    }
    let owner = |output: &str| {
        let playing = node.now_playing(&NowPlaying {
            output: key(output),
        });
        playing.unwrap().now.and_then(|now| now.owner)
    };
    assert_eq!(owner("kitchen/tab"), Some(key("mia")));
    assert_eq!(owner("browser/tab"), Some(key("family")));
}
