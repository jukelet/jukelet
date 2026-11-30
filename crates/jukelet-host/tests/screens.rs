//! Several screens on a node, from the configuration document to the simulated deck: placements that open
//! screens, "back" and "home" (F-ACT-1, ADR 0011), and a configuration that changes under it (ADR 0005).

mod common;

use common::*;
use jukelet_api::surface::{Screen, Shown};
use jukelet_core::config::Config;
use jukelet_core::{Event, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::tile::Live;
use jukelet_host::config::parse;
use jukelet_host::node::Node;

const SCREENS: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Bajki
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      to-music: { order: 20, screen: music }
      home: { order: 30, action: nav.home, label: Start }
  music:
    name: Muzyka
    placements:
      back: { order: 0, action: nav.back }
      album: { order: 10, item: { source: catalogue, path: album } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: Radio }
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn config(document: &str) -> Config {
    parse(document, "home.yaml").expect("the document is valid")
}

/// The household with one piece of its document replaced.
fn screens_with(old: &str, new: &str) -> String {
    assert!(SCREENS.contains(old), "the fixture has no {old:?}");
    SCREENS.replacen(old, new, 1)
}

/// What the deck shows, as the API says it.
fn shown(home: &Household) -> Shown {
    home.node
        .screen(&Screen {
            surface: key("deck"),
        })
        .expect("the deck shows a screen")
}

fn screen_of(home: &Household) -> (String, String, u32) {
    let shown = shown(home);
    (shown.screen.to_string(), shown.name, shown.page)
}

fn shown_event(surface: u32, screen: &str) -> Vec<Event> {
    vec![Event::ScreenShown {
        surface: SurfaceId(surface),
        screen: key(screen),
        page: 0,
    }]
}

/// A deck that opened the music screen from the stories.
fn in_music() -> Household {
    let mut home = household(SCREENS);
    home.node.take_events();
    assert_eq!(home.press(0, 1), shown_event(1, "music"));
    home
}

fn assert_shows_music(home: &Household) {
    assert_eq!(screen_of(home), ("music".into(), "Muzyka".into(), 0));
    assert_eq!(home.key(0, 0), drawn(Some("↩"), "", Live::Idle));
    assert_eq!(home.key(0, 1), drawn(None, "Kind of Blue", Live::Idle));
    assert_eq!(home.key(0, 2), drawn(None, "Radio", Live::Idle));
}

#[test]
fn a_placement_opens_its_screen_and_back_returns() {
    let mut home = household(SCREENS);
    assert_eq!(screen_of(&home), ("stories".into(), "Bajki".into(), 0));
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    // A placement without a label is named after the screen it opens; "home" at home leads nowhere.
    assert_eq!(home.key(0, 1), drawn(None, "Muzyka", Live::Idle));
    assert_eq!(home.key(0, 2), drawn(None, "", Live::Idle));
    home.node.take_events();

    assert_eq!(home.press(0, 1), shown_event(1, "music"));
    assert_shows_music(&home);
    // The stream tells the clients of the API which screen the deck shows.
    let changes = home.node.take_changes();
    assert!(
        changes.iter().any(|change| matches!(
            change,
            jukelet_api::stream::Event::SurfaceChanged { screen, .. } if screen.name == "Muzyka"
        )),
        "{changes:?}"
    );

    assert_eq!(home.press(0, 0), shown_event(1, "stories"));
    assert_eq!(screen_of(&home), ("stories".into(), "Bajki".into(), 0));
    assert_eq!(home.key(0, 1), drawn(None, "Muzyka", Live::Idle));
}

#[test]
fn home_leads_home_from_anywhere_and_an_item_still_plays() {
    let document = screens_with(
        "      radio: { order: 20, item: { source: catalogue, path: trojka }, label: Radio }",
        "      radio: { order: 20, item: { source: catalogue, path: trojka }, label: Radio }\n      \
         home: { order: 30, action: nav.home }",
    );
    let mut home = household(&document);
    home.node.take_events();
    home.press(0, 1);
    assert_eq!(home.key(1, 0), drawn(Some("🏠"), "", Live::Idle));
    assert!(matches!(
        home.press(0, 2)[..],
        [Event::PlayRequested { .. }]
    ));
    assert_eq!(home.key(0, 2), drawn(None, "Radio", Live::Starting));
    assert_eq!(home.press(1, 0), shown_event(1, "stories"));
    assert_eq!(screen_of(&home), ("stories".into(), "Bajki".into(), 0));
}

#[test]
fn a_screen_removed_while_the_deck_shows_it_sends_the_deck_back() {
    let mut home = in_music();
    let plugins = Simulators::default();
    // The screen goes, and with it the placement that opened it.
    let removed = screens_with("      to-music: { order: 20, screen: music }\n", "");
    let removed = removed[..removed.find("  music:").unwrap()].to_owned();
    assert_eq!(home.node.apply(&config(&removed), &plugins), Ok(true));
    assert_eq!(home.node.take_events(), shown_event(1, "stories"));
    assert_eq!(screen_of(&home), ("stories".into(), "Bajki".into(), 0));
    // At home with no way back, "home" leads nowhere and is dark.
    assert_eq!(home.key(0, 1), drawn(None, "", Live::Idle));
}

#[test]
fn a_changed_screen_keeps_the_deck_on_it() {
    let mut home = in_music();
    let renamed = screens_with("label: Radio", "label: Trójka");
    assert_eq!(
        home.node.apply(&config(&renamed), &Simulators::default()),
        Ok(true)
    );
    assert_eq!(home.node.take_events(), []);
    assert_eq!(screen_of(&home), ("music".into(), "Muzyka".into(), 0));
    assert_eq!(home.key(0, 2), drawn(None, "Trójka", Live::Idle));
    assert_eq!(home.press(0, 0), shown_event(1, "stories"));
}

#[test]
fn a_node_starts_on_the_home_screen_of_the_station() {
    let config = config(&screens_with(
        "family: { name: Rodzina, home: stories }",
        "family: { name: Rodzina, home: music }",
    ));
    let plugins = Simulators::default();
    let node = Node::start(&config, &plugins, None).unwrap();
    let shown = node
        .screen(&Screen {
            surface: key("deck"),
        })
        .unwrap();
    assert_eq!(shown.screen.to_string(), "music");
    // "back" at the start leads nowhere and is dark.
    assert_eq!(shown.keys[0].label, "");
    assert_eq!(shown.keys[0].text, "");
}
