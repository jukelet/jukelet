//! Several screens on a node, from the configuration document to the simulated deck: placements that open
//! screens, "back" and "home" (F-ACT-1, ADR 0011), fixed layouts with a variant per grid (F-SCR-2), a deck that
//! is unplugged in the middle of it (S-26), and a configuration that changes under it (ADR 0005).

mod common;

use common::*;
use jukelet_api::surface::{Screen, Shown};
use jukelet_core::config::Config;
use jukelet_core::{Event, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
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
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .expect("the deck shows a screen")
}

fn screen_of(home: &Household) -> (String, String, u32) {
    let shown = shown(home);
    (shown.screen.to_string(), shown.name, shown.page)
}

fn shown_event(surface: u32, screen: &str) -> Vec<Event> {
    vec![Event::ScreenShown {
        surface: SurfaceId(surface),
        screen: key(screen).into(),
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
    assert_eq!(home.key(0, 1), unavailable("Kind of Blue", Live::Idle));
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

/// S-26 with the simulators and several screens: the deck is unplugged on another screen than home, and shows
/// that screen again when it is plugged in, with its way back.
#[test]
fn an_unplugged_deck_comes_back_to_its_current_screen() {
    let mut home = in_music();
    home.surface.borrow_mut().unplug("deck");
    home.node.pump();
    assert_eq!(
        home.node.take_events(),
        [Event::SurfaceDetached {
            surface: SurfaceId(1)
        }]
    );

    home.surface.borrow_mut().plug("deck");
    home.node.pump();
    // The node knows the deck by a new handle, and by its name, which is the same.
    assert_eq!(
        home.node.take_events(),
        [Event::SurfaceAttached {
            surface: SurfaceId(2)
        }]
    );
    assert_shows_music(&home);
    assert_eq!(home.press(0, 0), shown_event(2, "stories"));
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
fn a_screen_removed_while_the_deck_is_unplugged_is_not_where_it_comes_back() {
    let mut home = in_music();
    home.surface.borrow_mut().unplug("deck");
    home.node.pump();
    home.node.take_events();
    let removed = screens_with("      to-music: { order: 20, screen: music }\n", "");
    let removed = removed[..removed.find("  music:").unwrap()].to_owned();
    assert_eq!(
        home.node.apply(&config(&removed), &Simulators::default()),
        Ok(true)
    );
    assert_eq!(home.node.take_events(), [], "no surface is attached");

    home.surface.borrow_mut().plug("deck");
    home.node.pump();
    assert_eq!(screen_of(&home), ("stories".into(), "Bajki".into(), 0));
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
fn a_surface_that_the_change_replaces_keeps_its_screen() {
    let mut home = in_music();
    let plugins = Simulators::default();
    let taller = screens_with("rows: 2, columns: 3", "rows: 3, columns: 3");
    assert_eq!(home.node.apply(&config(&taller), &plugins), Ok(true));
    assert_eq!(
        home.node.take_events(),
        [
            Event::SurfaceDetached {
                surface: SurfaceId(1)
            },
            Event::SurfaceAttached {
                surface: SurfaceId(2)
            },
        ]
    );
    // The new instance is a new deck to the program, with the same name.
    let deck = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        deck.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("↩"), "", Live::Idle)
    );
    let shown = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    assert_eq!((shown.screen.to_string(), shown.rows), ("music".into(), 3));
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
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    assert_eq!(shown.screen.to_string(), "music");
    // "back" at the start leads nowhere and is dark.
    assert_eq!(shown.keys[0].label, "");
    assert_eq!(shown.keys[0].text, "");
}

#[test]
fn a_renamed_screen_is_named_anew_without_drawing_the_deck_again() {
    let mut home = in_music();
    home.node.take_changes();
    let sent = home.surface.borrow().received("deck");
    let renamed = screens_with("name: Muzyka", "name: Music");
    assert_eq!(
        home.node.apply(&config(&renamed), &Simulators::default()),
        Ok(true)
    );
    assert_eq!(screen_of(&home), ("music".into(), "Music".into(), 0));
    let changes = home.node.take_changes();
    assert!(
        changes.iter().any(|change| matches!(
            change,
            jukelet_api::stream::Event::SurfaceChanged { screen, .. } if screen.name == "Music"
        )),
        "the clients of the stream are told: {changes:?}"
    );
    assert_eq!(
        home.surface.borrow().received("deck"),
        sent,
        "the tiles are as they were and are not sent again"
    );
    // A screen that the deck does not show is renamed without a word to anyone.
    let stories = screens_with("name: Bajki", "name: Opowieści");
    let stories = stories.replace("name: Muzyka", "name: Music");
    assert_eq!(
        home.node.apply(&config(&stories), &Simulators::default()),
        Ok(true)
    );
    assert_eq!(home.node.take_changes(), []);
}

/// Two virtual decks in one station: both report the device `deck`, as every virtual surface does.
fn two_decks() -> String {
    screens_with(
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n",
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n      \
         - { plugin: virtual-surface, settings: { rows: 3, columns: 3, size: 72 } }\n",
    )
}

fn press_on(
    node: &mut Node,
    deck: &std::rc::Rc<std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>>,
) {
    deck.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
}

#[test]
fn decks_of_two_instances_with_one_device_name_keep_their_own_places() {
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&two_decks()), &plugins, None).unwrap();
    let decks = plugins.surfaces.borrow().clone();
    assert_eq!(decks.len(), 2);
    // Which screen a deck shows, told by its first key.
    let shows =
        |deck: &std::rc::Rc<std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>>| {
            let first = deck.borrow().image("deck", 0, 0).cloned();
            if first == drawn(Some("↩"), "", Live::Idle) {
                "music"
            } else if first == drawn(Some("🚒"), "Wielki pożar", Live::Idle) {
                "stories"
            } else {
                "something else"
            }
        };
    press_on(&mut node, &decks[0]);
    assert_eq!(shows(&decks[0]), "music");

    // Both are unplugged, the first first, and plugged in again.
    for deck in &decks {
        deck.borrow_mut().unplug("deck");
        node.pump();
    }
    for deck in &decks {
        deck.borrow_mut().plug("deck");
        node.pump();
    }
    assert_eq!(shows(&decks[0]), "music");
    assert_eq!(shows(&decks[1]), "stories");

    // A change that replaces both instances at once keeps each deck's place too.
    let changed = two_decks()
        .replace("rows: 2, columns: 3", "rows: 2, columns: 4")
        .replace("rows: 3, columns: 3", "rows: 3, columns: 4");
    let replaced = Simulators::default();
    assert_eq!(node.apply(&config(&changed), &replaced), Ok(true));
    let decks = replaced.surfaces.borrow().clone();
    assert_eq!(decks.len(), 2);
    assert_eq!(shows(&decks[0]), "music");
    assert_eq!(shows(&decks[1]), "stories");
}

/// A fixed layout written into the stories of [`two_decks`], whose decks have 3 × 2 and 3 × 3 keys.
fn two_decks_laid_out(layout: &str) -> String {
    two_decks().replacen(
        "    name: Bajki\n",
        &format!("    name: Bajki\n    layout:\n{layout}"),
        1,
    )
}

#[test]
fn a_variant_changed_under_a_running_node_redraws_only_the_decks_of_its_grid() {
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&two_decks()), &plugins, None).unwrap();
    let decks = plugins.surfaces.borrow().clone();
    let (small, large) = (&decks[0], &decks[1]);
    let sam = drawn(Some("🚒"), "Wielki pożar", Live::Idle);
    let music = drawn(None, "Muzyka", Live::Idle);
    assert_eq!(small.borrow().image("deck", 0, 0).cloned(), sam);
    let received = |deck: &std::rc::Rc<
        std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>,
    >| { deck.borrow().received("deck") };
    let large_before = received(large);

    // A variant for 3 × 2 puts the fire engine in the middle of the bottom row; the 3 × 3 deck has none.
    let fixed = |position: &str| {
        two_decks_laid_out(&format!(
            "      mode: fixed\n      variants:\n        3x2: {{ sam: {position} }}\n"
        ))
    };
    let small_before = received(small);
    node.take_events();
    assert_eq!(node.apply(&config(&fixed("[2, 2]")), &plugins), Ok(true));
    assert_eq!(
        node.take_events(),
        [],
        "the decks stay on their screens and pages"
    );
    assert_eq!(small.borrow().image("deck", 0, 0).cloned(), music);
    assert_eq!(small.borrow().image("deck", 1, 1).cloned(), sam);
    assert!(received(small) > small_before);
    assert_eq!(
        received(large),
        large_before,
        "the 3 × 3 deck is not drawn again"
    );
    // The API says which key shows what, by position, as a client presses.
    let keys = shown_on_the_small_deck(&node);
    assert_eq!(
        (keys[0].as_str(), keys[4].as_str()),
        ("Muzyka", "Wielki pożar")
    );
    small.borrow_mut().press("deck", 1, 1).unwrap();
    node.pump();
    assert!(
        matches!(node.take_events()[..], [Event::PlayRequested { .. }]),
        "the key where the variant puts the fire engine plays it"
    );

    // Moved, and then gone: the small deck follows, the large one is left alone. The press drew both decks
    // with the fire engine starting, so they are counted from here.
    let large_before = received(large);
    let small_before = received(small);
    assert_eq!(node.apply(&config(&fixed("[1, 3]")), &plugins), Ok(true));
    assert_eq!(shown_on_the_small_deck(&node)[2], "Wielki pożar");
    assert!(received(small) > small_before);
    assert_eq!(node.apply(&config(&two_decks()), &plugins), Ok(true));
    assert_eq!(shown_on_the_small_deck(&node)[0], "Wielki pożar");
    assert_eq!(received(large), large_before);
}

/// The labels of the keys of the first deck, which the API reaches by the device name both decks share.
fn shown_on_the_small_deck(node: &Node) -> Vec<String> {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    assert_eq!((shown.rows, shown.columns), (2, 3));
    shown.keys.into_iter().map(|key| key.label).collect()
}

/// A screen arranged by hand in a file is switched back to the automatic layout by one value in a document
/// over it, as a change through the API writes it, and to its variant again when that value is dropped (ADR 0005).
#[test]
fn an_override_of_the_mode_alone_turns_a_fixed_layout_back_to_automatic() {
    use jukelet_host::config::{Layer, Layers};

    let file = screens_with(
        "    name: Bajki\n",
        "    name: Bajki\n    layout:\n      mode: fixed\n      variants:\n        3x2: { sam: [2, 2] }\n",
    );
    // What the panel wrote over the household's file: the file stands below it, as a pack's documents would.
    let layers = |changed: Option<&str>| match changed {
        Some(changed) => Layers::new()
            .with(Layer::Packs, "home.yaml", file.as_str())
            .with(Layer::Files, "changed.yaml", changed),
        None => Layers::new().with(Layer::Files, "home.yaml", file.as_str()),
    };
    let mut home = household(&file);
    let sam = drawn(Some("🚒"), "Wielki pożar", Live::Idle);
    assert_eq!(home.key(1, 1), sam);

    let automatic = "schema: 1\nscreens:\n  stories:\n    layout:\n      mode: automatic\n";
    let overridden = layers(Some(automatic))
        .config()
        .expect("the override is valid");
    assert_eq!(
        home.node.apply(&overridden, &Simulators::default()),
        Ok(true)
    );
    assert_eq!(home.key(0, 0), sam);
    assert_eq!(home.key(1, 1), drawn(None, "", Live::Idle));

    let dropped = layers(None).config().unwrap();
    assert_eq!(home.node.apply(&dropped, &Simulators::default()), Ok(true));
    assert_eq!(home.key(1, 1), sam);
    assert_eq!(home.key(0, 0), drawn(None, "Muzyka", Live::Idle));
}

/// A household template written into the household of [`SCREENS`]: "back" at the bottom left and "home" at the
/// bottom right of every screen. The music screen drops "home", so that its own "back" placement is all the way
/// back it needs.
const TEMPLATE: &str = "\
household: { layout-template: navigation }
templates:
  navigation:
    slots:
      back: { anchor: bottom-left, action: nav.back }
      home: { anchor: bottom-right, action: nav.home }
";

fn with_template() -> String {
    format!("{SCREENS}{TEMPLATE}").replacen(
        "    name: Muzyka\n",
        "    name: Muzyka\n    slots: { home: false }\n",
        1,
    )
}

/// What the deck's keys show, in words, as the API says it.
fn labels(home: &Household) -> Vec<String> {
    shown(home).keys.into_iter().map(|key| key.text).collect()
}

/// Each change a document over it makes to the template over a hand-written file is one value, as a change through
/// the API writes it: dropping a slot on a screen, bringing back a slot the file drops, opting a screen out of the
/// template over the slots the file drops, and moving a slot. The one change that needs two values is taking a
/// slot out of the template while the file drops it on a screen, because no template would have the slot the
/// file names (ADR 0005).
#[test]
fn a_document_over_a_file_changes_a_template_of_a_file_with_one_value() {
    use jukelet_host::config::{Layer, Layers};

    let file = with_template();
    // What the panel wrote over the household's file: the file stands below it, as a pack's documents would.
    let layers = |changed: Option<&str>| match changed {
        Some(changed) => Layers::new()
            .with(Layer::Packs, "home.yaml", file.as_str())
            .with(Layer::Files, "changed.yaml", changed),
        None => Layers::new().with(Layer::Files, "home.yaml", file.as_str()),
    };
    let mut home = household(&file);
    home.node.take_events();
    assert_eq!(home.press(0, 1), shown_event(1, "music"));
    // The music screen as the file has it: its placements, and "back" from the template at the bottom left.
    assert_eq!(
        labels(&home),
        ["↩", "Kind of Blue, unavailable", "Radio", "↩", "", ""]
    );

    let apply = |home: &mut Household, managed: Option<&str>| {
        let config = layers(managed).config().expect("the layers are valid");
        assert_eq!(home.node.apply(&config, &Simulators::default()), Ok(true));
        labels(home)
    };
    for (managed, expected) in [
        // "home" again on the music screen, which the file drops it from.
        (
            "schema: 1\nscreens:\n  music:\n    slots: { home: true }\n",
            ["↩", "Kind of Blue, unavailable", "Radio", "↩", "", "🏠"],
        ),
        // No template on the music screen, although the file drops a slot of it there.
        (
            "schema: 1\nscreens:\n  music:\n    template: false\n",
            ["↩", "Kind of Blue, unavailable", "Radio", "", "", ""],
        ),
        // "back" moved to the top right, for every screen.
        (
            "schema: 1\ntemplates:\n  navigation:\n    slots:\n      back: { anchor: top-right }\n",
            ["↩", "Kind of Blue, unavailable", "↩", "Radio", "", ""],
        ),
        // "back" dropped on the music screen.
        (
            "schema: 1\nscreens:\n  music:\n    slots: { back: false }\n",
            ["↩", "Kind of Blue, unavailable", "Radio", "", "", ""],
        ),
    ] {
        assert_eq!(apply(&mut home, Some(managed)), expected, "{managed}");
    }
    assert_eq!(
        apply(&mut home, None),
        ["↩", "Kind of Blue, unavailable", "Radio", "↩", "", ""]
    );

    // Taking "home" out of the template alone is refused at the file's line that drops it on the music screen;
    // with that line's value removed in the same change it is not.
    let alone = "schema: 1\ntemplates:\n  navigation:\n    slots:\n      home: { $remove: true }\n";
    let refused = layers(Some(alone)).config().unwrap_err();
    assert_eq!(
        refused.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["home.yaml:24:20: screens.music.slots.home: no template has a slot 'home'"]
    );
    let both = format!("{alone}screens:\n  music:\n    slots: {{ home: {{ $remove: true }} }}\n");
    assert_eq!(
        apply(&mut home, Some(&both)),
        ["↩", "Kind of Blue, unavailable", "Radio", "↩", "", ""]
    );
}

/// A template that changes under a running node redraws the decks that show a screen it changes, also one that
/// was unplugged meanwhile, and leaves the others alone.
#[test]
fn a_template_changed_under_a_running_node_redraws_only_the_decks_of_its_screens() {
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&two_decks()), &plugins, None).unwrap();
    let decks = plugins.surfaces.borrow().clone();
    let (small, large) = (&decks[0], &decks[1]);
    let received = |deck: &std::rc::Rc<
        std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>,
    >| { deck.borrow().received("deck") };
    // The small deck opens the music screen, the large one stays on the stories; then the small one is unplugged.
    press_on(&mut node, small);
    small.borrow_mut().unplug("deck");
    node.pump();

    // A template for the music screen only.
    let music_only = format!("{}{TEMPLATE}", two_decks()).replacen(
        "household: { layout-template: navigation }\n",
        "",
        1,
    );
    let music_only = music_only.replacen(
        "    name: Muzyka\n",
        "    name: Muzyka\n    template: navigation\n",
        1,
    );
    let large_before = received(large);
    assert_eq!(node.apply(&config(&music_only), &plugins), Ok(true));
    assert_eq!(
        received(large),
        large_before,
        "the deck on the stories is not drawn again"
    );
    small.borrow_mut().plug("deck");
    node.pump();
    assert_eq!(
        small.borrow().image("deck", 1, 0).cloned(),
        drawn(Some("↩"), "", Live::Idle),
        "the deck that comes back shows the slot of its screen"
    );
    assert_eq!(
        small.borrow().image("deck", 1, 2).cloned(),
        drawn(Some("🏠"), "", Live::Idle)
    );

    // The template for every screen. The large deck shows the stories at home, where "back" and "home" lead
    // nowhere and are dark, as the empty keys they take were: it is not drawn again. On the music screen it shows
    // them, at the same anchors of its larger grid.
    let small_before = received(small);
    let everywhere = music_only.replacen(
        "templates:\n",
        "household: { layout-template: navigation }\ntemplates:\n",
        1,
    );
    assert_eq!(node.apply(&config(&everywhere), &plugins), Ok(true));
    assert_eq!(
        received(small),
        small_before,
        "the music screen is as it was"
    );
    assert_eq!(received(large), large_before);
    press_on(&mut node, large);
    assert_eq!(
        large.borrow().image("deck", 2, 0).cloned(),
        drawn(Some("↩"), "", Live::Idle)
    );
    assert_eq!(
        large.borrow().image("deck", 2, 2).cloned(),
        drawn(Some("🏠"), "", Live::Idle)
    );
}
