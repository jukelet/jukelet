//! What plays after an item that a press on a library screen started, where `core.next` says `artist` or `group`
//! (row C2 of plan 0.4, D32): the albums of the item's artist, which its source lists once the item plays, or the
//! items that follow it on its screen.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_domain::id::ItemId;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{ARTIST_WAIT, Node};
use jukelet_plugin_api::types::ItemKind;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::time::Duration;

/// A catalogue with an artist of two albums and an album of no artist. Every identifier is made up.
fn with_an_artist() -> SimulatedSource {
    let track = |id: &str| Entry::track(id, id, stream(&format!("https://files.example/{id}")));
    SimulatedSource::new(vec![
        Entry::folder(
            "band",
            "The Band",
            vec![
                Entry::folder(
                    "band/one",
                    "One",
                    vec![track("band/one/1"), track("band/one/2")],
                ),
                Entry::folder("band/two", "Two", vec![track("band/two/1")]),
            ],
        )
        .with_kind(Some(ItemKind::Artist)),
        Entry::folder("loose", "Loose", vec![track("loose/1")]),
        track("single"),
    ])
}

/// A library screen whose placements play the artist's albums or the group after them, as `next` says, with the key
/// of `playback.next` last.
fn household(next: &str) -> String {
    format!(
        r#"
schema: 1
sources:
  music: {{ plugin: simulated-source }}
outputs:
  browser: {{ plugin: simulated-output }}
stations:
  demo:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ rows: 2, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: music }}
screens:
  music:
    name: Music
    behaviours: {{ core.next: {next} }}
    placements:
      first: {{ order: 10, item: {{ source: music, path: band/one/2 }} }}
      second: {{ order: 20, item: {{ source: music, path: loose/1 }} }}
      third: {{ order: 30, item: {{ source: music, path: single }} }}
      next: {{ order: 40, action: playback.next }}
"#
    )
}

fn start(next: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_an_artist));
    let config = parse(&household(next), "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).unwrap();
    (node, plugins)
}

fn press(node: &mut Node, plugins: &Simulators, column: u8) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, column).unwrap();
    node.pump();
    node.take_events()
}

/// What a press on the key of `playback.next` plays, if anything.
fn next(node: &mut Node, plugins: &Simulators) -> Option<ItemId> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 1, 0).unwrap();
    node.pump();
    (node.take_events().into_iter()).find_map(|event| match event {
        Event::PlayRequested { item, .. } => Some(item),
        _ => None,
    })
}

#[test]
fn an_item_of_an_artist_is_followed_by_the_artists_albums() {
    let (mut node, plugins) = start("artist");
    let events = press(&mut node, &plugins, 0);
    assert!(
        (events.iter()).any(
            |event| matches!(event, Event::PlayRequested { item: played, .. }
            if *played == item("band/one/2"))
        ),
        "{events:?}"
    );
    // The albums in the order the source lists them, the item pressed passed over.
    assert_eq!(next(&mut node, &plugins), Some(item("band/one/1")));
    assert_eq!(next(&mut node, &plugins), Some(item("band/two/1")));
    assert_eq!(next(&mut node, &plugins), None, "the last");

    // An item of no artist plays alone, and the log says why.
    node.take_log();
    press(&mut node, &plugins, 1);
    assert_eq!(next(&mut node, &plugins), None);
    let log = node.take_log().join("\n");
    assert!(
        log.contains("it names no artist that the item is of"),
        "{log}"
    );
}

#[test]
fn a_source_that_answers_timeout_is_asked_for_the_artist_again() {
    let (mut node, plugins) = start("artist");
    // Each container's entries are answered `timeout` once more, as a source that asks on a thread of its own.
    plugins.waiting.set(2);
    press(&mut node, &plugins, 0);
    assert_eq!(next(&mut node, &plugins), None, "not listed yet");
    node.advance(Duration::from_millis(1));
    node.advance(Duration::from_millis(1));
    node.advance(Duration::from_millis(1));
    assert_eq!(next(&mut node, &plugins), Some(item("band/one/1")));

    // One that never answers is given up after a while, and the item plays alone.
    plugins.waiting.set(u32::MAX);
    node.take_log();
    press(&mut node, &plugins, 0);
    node.advance(ARTIST_WAIT);
    node.advance(Duration::from_millis(1));
    assert_eq!(next(&mut node, &plugins), None);
    let log = node.take_log().join("\n");
    assert!(
        log.contains("it did not answer within 30 s; it plays alone"),
        "{log}"
    );
}

#[test]
fn a_group_goes_on_with_the_items_after_the_one_pressed_and_then_round() {
    let (mut node, plugins) = start("group");
    press(&mut node, &plugins, 1);
    assert_eq!(next(&mut node, &plugins), Some(item("single")));
    assert_eq!(next(&mut node, &plugins), Some(item("band/one/2")));
    assert_eq!(next(&mut node, &plugins), None, "once round");
}

#[test]
fn a_press_on_a_library_screen_plays_alone_for_the_other_values() {
    for value in ["container", "shuffle", "none"] {
        let (mut node, plugins) = start(value);
        press(&mut node, &plugins, 1);
        assert_eq!(next(&mut node, &plugins), None, "{value}");
    }
}

/// The albums of an artist are listed for the account the profile hears the item with under the station's mode.
#[test]
fn the_artists_albums_are_listed_for_the_account_of_the_stations_mode() {
    let document = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { family: {}, kids: {} }
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: music }
screens:
  music:
    name: Music
    behaviours: { core.next: artist }
    placements:
      first: { order: 10, item: { source: streaming, path: band/one/1 } }
      gap1: { order: 20, label: "-" }
      gap2: { order: 30, label: "-" }
      next: { order: 40, action: playback.next }
modes:
  guests:
    name: Goście
    behaviours: { core.account.streaming: kids }
"#;
    for mode in [false, true] {
        let plugins = Simulators::default();
        plugins.accounts.sign_in("family");
        plugins.accounts.sign_in("kids");
        let mut node = Node::start(&parse(document, "home.yaml").unwrap(), &plugins, None).unwrap();
        if mode {
            node.start_mode(
                &Caller::local(),
                &jukelet_api::station::StartMode {
                    station: "demo".parse().unwrap(),
                    mode: "guests".parse().unwrap(),
                    until: None,
                    lasting: None,
                },
            )
            .expect("the mode starts");
        }
        press(&mut node, &plugins, 0);
        assert_eq!(
            next(&mut node, &plugins),
            Some(item("band/one/2")),
            "{mode}"
        );
        // The album that only `kids` has follows under the mode, which hears the source with that account.
        let after = next(&mut node, &plugins);
        assert_eq!(after, mode.then(|| item("band/two/1")), "{mode}");
    }
}

/// On a library screen only the screen's and the placement's own values count: one for the household is meant for
/// lists, and leaves a press on the library to play its item alone, without asking the source for anything.
#[test]
fn a_library_screen_reads_only_its_own_values_and_asks_nothing_for_an_item_inside_nothing() {
    let document = household("container")
        .replace("    behaviours: { core.next: container }\n", "")
        .replace(
            "profiles:\n",
            "behaviours: { core.next: artist }\nprofiles:\n",
        );
    assert!(!document.contains("core.next: container"));
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_an_artist));
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.take_log();
    press(&mut node, &plugins, 0);
    assert_eq!(
        next(&mut node, &plugins),
        None,
        "the household's value does not count"
    );

    // `artist` on the screen, and an item that is inside nothing: it plays alone, and nothing is said of it.
    let (mut node, plugins) = start("artist");
    node.take_log();
    press(&mut node, &plugins, 2);
    assert_eq!(next(&mut node, &plugins), None);
    let log = node.take_log().join("\n");
    assert!(!log.contains("artist"), "{log}");
}

/// What the next item is when the item that plays ends by itself on the simulated output, if anything.
fn after_the_end(node: &mut Node, plugins: &Simulators) -> Option<ItemId> {
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    output
        .borrow_mut()
        .report_position("tab", 59_000, Some(60_000));
    node.pump();
    output.borrow_mut().finish("tab").unwrap();
    node.pump();
    (node.take_events().into_iter()).find_map(|event| match event {
        Event::PlayRequested { item, .. } => Some(item),
        _ => None,
    })
}

/// `core.next: artist` on the placement of an artist, or on its screen, as the migration writes the PoC's
/// `continue: artist` of an artist entry or of its genre (row F1), plays nothing of the artist's by itself: a press on
/// the artist opens its albums, a press on an album opens its tracks, and a track pressed there is followed by the
/// rest of its album only. The value is read for the artist's own list, whose entries are albums, and not for the
/// album's list one level further down.
#[test]
fn artist_on_an_artists_placement_leaves_a_track_of_its_album_to_the_album() {
    let placement = concat!(
        "      first: { order: 10, item: { source: music, path: band }, ",
        "behaviours: { core.next: artist } }\n",
    );
    let screen = "      first: { order: 10, item: { source: music, path: band } }\n";
    for (on, first, screen_value) in [
        ("placement", placement, ""),
        ("screen", screen, "    behaviours: { core.next: artist }\n"),
    ] {
        let document = (household("container"))
            .replace("    behaviours: { core.next: container }\n", screen_value)
            .replace(
                "      first: { order: 10, item: { source: music, path: band/one/2 } }\n",
                first,
            );
        let plugins = Simulators::default();
        plugins.changed.set(Some(with_an_artist));
        let mut node =
            Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
        node.take_events();
        let opened = |events: &[Event]| {
            (events.iter()).find_map(|event| match event {
                Event::ScreenShown { screen, .. } => Some(screen.clone()),
                _ => None,
            })
        };
        let played = |events: &[Event]| {
            (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
        };
        // The artist's tile opens its albums and plays nothing.
        let events = press(&mut node, &plugins, 0);
        assert!(!played(&events), "{on}: {events:?}");
        assert_eq!(
            opened(&events),
            Some(jukelet_domain::screen::ScreenId::Children(item("band"))),
            "{on}"
        );
        // An album opens its tracks and plays nothing.
        let events = press(&mut node, &plugins, 1);
        assert!(!played(&events), "{on}: {events:?}");
        assert_eq!(
            opened(&events),
            Some(jukelet_domain::screen::ScreenId::Children(item("band/one"))),
            "{on}"
        );
        // A track of the album is followed by the rest of the album, and not by the artist's other album.
        let events = press(&mut node, &plugins, 1);
        assert!(
            (events.iter()).any(
                |event| matches!(event, Event::PlayRequested { item: played, .. }
                if *played == item("band/one/1"))
            ),
            "{on}: {events:?}"
        );
        assert_eq!(
            after_the_end(&mut node, &plugins),
            Some(item("band/one/2")),
            "{on}"
        );
        assert_eq!(
            after_the_end(&mut node, &plugins),
            None,
            "{on}: the album's end"
        );
    }
}

/// A call of next whose entry its source has not described yet is answered that it waits; a call of previous that plays
/// at once meanwhile is not, though the first still waits.
#[test]
fn only_the_call_that_waits_for_its_entry_is_answered_so() {
    // One key to a page besides those that turn it: the third is not in sight, so the node has not described it.
    let household = household("group")
        .replace("rows: 2, columns: 3", "rows: 1, columns: 3")
        .replace("      next: { order: 40, action: playback.next }\n", "");
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_an_artist));
    let config = parse(&household, "home.yaml").unwrap();
    plugins.describing.set(u32::MAX);
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    plugins.describing.set(0);
    let output = || "browser/tab".parse().unwrap();
    let call = |node: &mut Node, forward: bool| {
        let asked = match forward {
            true => node.next_entry(
                &Caller::local(),
                &jukelet_api::playback::Next { output: output() },
            ),
            false => node.previous_entry(
                &Caller::local(),
                &jukelet_api::playback::Previous { output: output() },
            ),
        };
        let played = (node.take_events().into_iter()).find_map(|event| match event {
            Event::PlayRequested { item, .. } => Some(item),
            _ => None,
        });
        (asked.unwrap().waiting, played)
    };
    press(&mut node, &plugins, 0);
    node.advance(Duration::from_millis(1));
    node.take_events();
    assert_eq!(call(&mut node, true), (false, Some(item("loose/1"))));
    plugins.describing.set(1);
    assert_eq!(
        call(&mut node, true),
        (true, None),
        "the third is asked for"
    );
    assert_eq!(call(&mut node, false), (false, Some(item("band/one/2"))));
}
