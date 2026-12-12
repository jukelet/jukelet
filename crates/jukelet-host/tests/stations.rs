//! A node with several stations (ADR 0013, F-CS-9, S-18): each with its own deck, output and active profile, all run
//! by one node, and each answered for through the API.

mod common;

use common::*;
use jukelet_api::playback::NowPlaying;
use jukelet_api::station::{Profile, SwitchProfile};
use jukelet_core::Event;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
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
    let profiles = node.station_profile(
        &Caller::local(),
        &Profile {
            station: key(station),
        },
    );
    profiles.unwrap().active.key
}

#[test]
fn each_station_plays_on_its_own_output_for_its_own_profile() {
    let plugins = Simulators::default();
    let config = parse(TWO_STATIONS, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let decks = plugins.surfaces.borrow().clone();
    assert_eq!(decks.len(), 2, "a deck for each station");
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.stations, [key("kitchen"), key("living-room")]);
    // Each station with its output and its deck. Both decks report the name `deck`, which the API lists once and
    // resolves to the kitchen's: the living room gives no name of its deck until surfaces have names of their own.
    let details: Vec<(ConfigKey, ConfigKey, Vec<ConfigKey>)> =
        (overview.station_details.into_iter())
            .map(|details| (details.station, details.output, details.surfaces))
            .collect();
    assert_eq!(
        details,
        [
            (key("kitchen"), key("kitchen/tab"), vec![key("deck")]),
            (key("living-room"), key("browser/tab"), vec![]),
        ]
    );
    assert_eq!(overview.surfaces, [key("deck")]);
    node.take_events();

    node.switch_profile(
        &Caller::local(),
        &SwitchProfile {
            station: key("kitchen"),
            profile: key("mia"),
        },
    )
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
        let playing = node.now_playing(
            &Caller::local(),
            &NowPlaying {
                output: key(output),
            },
        );
        playing.unwrap().now.and_then(|now| now.owner)
    };
    assert_eq!(owner("kitchen/tab"), Some(key("mia")));
    assert_eq!(owner("browser/tab"), Some(key("family")));
}

/// Three stations whose decks have room for the digits of a PIN, each with Mia behind a PIN.
fn three_stations() -> String {
    let station = |name: &str, output: &str| {
        format!(
            "  {name}:\n    surfaces:\n      - {{ plugin: virtual-surface, settings: {{ rows: 3, columns: 4, size: 72 }} }}\n    \
             output: {output}\n    default-profile: family\n    selectable-profiles: [family, mia]\n"
        )
    };
    format!(
        "schema: 1\nsources:\n  catalogue: {{ plugin: simulated-source }}\noutputs:\n  a: {{ plugin: simulated-output }}\n  \
         b: {{ plugin: simulated-output }}\n  c: {{ plugin: simulated-output }}\nstations:\n{}{}{}profiles:\n  \
         family: {{ name: Rodzina, home: stories }}\n  mia: {{ name: Mia, home: stories, switch: {{ pin: required }} }}\n\
         screens:\n  stories:\n    name: Stories\n    placements:\n      \
         to-mia: {{ order: 10, action: profile.switch, with: {{ profile: mia }} }}\n",
        station("first", "a/tab"),
        station("second", "b/tab"),
        station("third", "c/tab"),
    )
}

/// The PIN checks of several stations wait their turn, and none is dropped (found by the review of A5).
#[test]
fn the_pins_of_several_stations_are_all_checked() {
    let plugins = Simulators::default();
    let config = parse(&three_stations(), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let folder = Folder(std::env::temp_dir().join(format!("jukelet-pins-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    let mut identity = jukelet_host::identity::Identity::open(&folder.0).unwrap();
    identity.set_pin("mia", "2468").unwrap();
    node.use_identity(identity);
    let decks = plugins.surfaces.borrow().clone();
    assert_eq!(decks.len(), 3);

    // The PIN's screen has "back", what is entered, then 1 to 9 and 0, four keys to a row.
    let at = |digit: u8| ((digit + 1) / 4, (digit + 1) % 4);
    for deck in &decks {
        deck.borrow_mut().press("deck", 0, 0).unwrap();
        node.pump();
        for digit in [2, 4, 6, 8] {
            let (row, column) = at(digit);
            deck.borrow_mut().press("deck", row, column).unwrap();
            node.pump();
        }
    }
    node.wait_for_pins(std::time::Duration::from_secs(30));

    for station in ["first", "second", "third"] {
        assert_eq!(active(&node, station), key("mia"), "{station}");
    }
}

/// A folder of the test's, taken away also when the test fails.
struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A station that comes with a surface like those of the others gets one of its own; theirs stay where they are (found
/// by the review of A5).
#[test]
fn a_station_that_comes_leaves_the_others_their_surfaces() {
    let plugins = Simulators::default();
    let config = parse(TWO_STATIONS, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    let attic = TWO_STATIONS
        .replacen(
            "  kitchen: { plugin: simulated-output }",
            "  kitchen: { plugin: simulated-output }\n  attic: { plugin: simulated-output }",
            1,
        )
        .replacen(
            "  kitchen:\n    surfaces:",
            "  attic:\n    surfaces:\n      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n    \
             output: attic/tab\n    default-profile: family\n  kitchen:\n    surfaces:",
            1,
        );

    assert_eq!(
        node.apply(&parse(&attic, "home.yaml").unwrap(), &plugins),
        Ok(true)
    );

    let events = node.take_events();
    assert!(
        !(events.iter()).any(|event| matches!(event, Event::SurfaceDetached { .. })),
        "{events:?}"
    );
    let decks = plugins.surfaces.borrow().clone();
    assert_eq!(decks.len(), 3, "one new deck, for the attic");
    // The attic's deck is named `deck` too, which the API resolves to the kitchen's: the attic gives no name of it.
    let details = node.overview(&Caller::local()).unwrap().station_details;
    let attic = details
        .iter()
        .find(|details| details.station == key("attic"));
    assert_eq!(attic.map(|attic| attic.surfaces.len()), Some(0));
    // The kitchen's deck, the first made, still plays on the kitchen's speaker; the new one on the attic's.
    for (deck, output) in [(&decks[0], "kitchen/tab"), (&decks[2], "attic/tab")] {
        node.take_events();
        deck.borrow_mut().press("deck", 0, 0).unwrap();
        node.pump();
        let events = node.take_events();
        assert!(
            matches!(&events[..], [Event::PlayRequested { output: to, .. }] if *to == key(output)),
            "{output}: {events:?}"
        );
    }
}

/// Two virtual decks named alike work each in its own place, and the node says once that the API reaches only one of
/// them by that name; with an `id` each, the API reaches each, and each station names its own (row A4).
#[test]
fn decks_named_alike_are_said_and_decks_named_apart_are_each_reached() {
    let plugins = Simulators::default();
    let mut node = Node::start(&parse(TWO_STATIONS, "home.yaml").unwrap(), &plugins, None).unwrap();
    let clash = |log: &[String]| {
        (log.iter())
            .filter(|line| line.contains("two surfaces are named 'deck'"))
            .count()
    };
    assert_eq!(clash(&node.take_log()), 1);
    // A change that replaces one of them keeps the clash going: it is not said again.
    let taller = TWO_STATIONS.replacen(
        "rows: 2, columns: 3, size: 72 } }\n    output: kitchen/tab",
        "rows: 3, columns: 3, size: 72 } }\n    output: kitchen/tab",
        1,
    );
    let config = parse(&taller, "home.yaml").unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(clash(&node.take_log()), 0, "said once while it lasts");
    // A deck away ends it, and the deck that comes back starts it again.
    let decks = plugins.surfaces.borrow().clone();
    let last = decks.last().unwrap();
    last.borrow_mut().unplug("deck");
    node.pump();
    assert_eq!(clash(&node.take_log()), 0);
    last.borrow_mut().plug("deck");
    node.pump();
    assert_eq!(clash(&node.take_log()), 1);

    // A name that is not a key is refused, as `jukeletd` refuses it.
    let wrong = TWO_STATIONS.replacen("size: 72 } }", "size: 72, id: Kitchen } }", 1);
    assert!(
        Node::start(
            &parse(&wrong, "home.yaml").unwrap(),
            &Simulators::default(),
            None
        )
        .is_err()
    );

    let apart = TWO_STATIONS.replacen(
        "rows: 2, columns: 3, size: 72 } }\n    output: kitchen/tab",
        "rows: 2, columns: 3, size: 72, id: kitchen-deck } }\n    output: kitchen/tab",
        1,
    );
    let plugins = Simulators::default();
    let mut node = Node::start(&parse(&apart, "home.yaml").unwrap(), &plugins, None).unwrap();
    assert_eq!(clash(&node.take_log()), 0);
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.surfaces, [key("deck"), key("kitchen-deck")]);
    let names: Vec<(ConfigKey, Vec<ConfigKey>)> = (overview.station_details.into_iter())
        .map(|details| (details.station, details.surfaces))
        .collect();
    assert_eq!(
        names,
        [
            (key("kitchen"), vec![key("kitchen-deck")]),
            (key("living-room"), vec![key("deck")]),
        ]
    );
    // A press through the API on each plays on its own station's output.
    for (surface, output) in [("kitchen-deck", "kitchen/tab"), ("deck", "browser/tab")] {
        node.take_events();
        let press = jukelet_api::surface::Press {
            surface: key(surface),
            key: 0,
            gesture: Default::default(),
        };
        node.press(&Caller::local(), &press).unwrap();
        node.pump();
        let events = node.take_events();
        assert!(
            matches!(&events[..], [Event::PlayRequested { output: to, .. }] if *to == key(output)),
            "{surface}: {events:?}"
        );
    }
}
