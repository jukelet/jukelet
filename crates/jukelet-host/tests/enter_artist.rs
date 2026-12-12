//! What a press on an artist does where `core.on-enter` says `play` or `play-and-list` (F-BEH-2): the tracks of the
//! artist's first albums play one after another, without its albums being listed first, and with `play-and-list` the
//! list of its albums is shown as well. An album with `play-and-list` plays and shows its tracks.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_domain::id::ItemId;
use jukelet_domain::screen::ScreenId;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_plugin_api::types::ItemKind;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};

/// A catalogue with an artist of two albums, an artist whose only album holds nothing, an artist whose first release
/// is one track, a composer whose recital holds a track of another composer and whose other album names the composer
/// by another identifier, and an artist whose source keeps its tracks inside their albums only. Every identifier is
/// made up.
fn with_artists() -> SimulatedSource {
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
        Entry::folder(
            "quiet",
            "The Quiet",
            vec![Entry::folder("quiet/none", "None", vec![])],
        )
        .with_kind(Some(ItemKind::Artist)),
        Entry::folder(
            "solo",
            "The Solo",
            vec![
                Entry::folder("solo/single", "Single", vec![track("solo/single/1")]),
                Entry::folder(
                    "solo/big",
                    "Big",
                    (1..=9).map(|n| track(&format!("solo/big/{n}"))).collect(),
                ),
                Entry::folder("solo/late", "Late", vec![track("solo/late/1")]),
            ],
        )
        .with_kind(Some(ItemKind::Artist)),
        Entry::folder(
            "composer",
            "The Composer",
            vec![
                Entry::folder(
                    "composer/recital",
                    "Recital",
                    vec![
                        track("composer/recital/other")
                            .kept_in(&["composer/recital", "another-composer"]),
                        track("composer/recital/own"),
                    ],
                ),
                Entry::folder(
                    "composer/again",
                    "Again",
                    vec![
                        track("composer/again/1")
                            .kept_in(&["composer/again", "the-composer-again"]),
                    ],
                ),
            ],
        )
        .with_kind(Some(ItemKind::Artist)),
        Entry::folder(
            "loose",
            "The Loose",
            vec![Entry::folder(
                "loose/album",
                "Album",
                vec![
                    track("loose/album/1").kept_in(&["loose/album"]),
                    track("loose/album/2").kept_in(&["loose/album"]),
                ],
            )],
        )
        .with_kind(Some(ItemKind::Artist)),
    ])
}

/// A library screen with the artist, an album of it and the artist with nothing to play, each with `behaviours` on
/// its placement, then the key of `playback.next` and the artist that starts with one track; `household` is written
/// into the household's own behaviours.
fn document(behaviours: &str, household: &str) -> String {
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
      - {{ plugin: virtual-surface, settings: {{ rows: 3, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: music }}
{household}
screens:
  music:
    name: Music
    placements:
      artist: {{ order: 10, item: {{ source: music, path: band }}{behaviours} }}
      album: {{ order: 20, item: {{ source: music, path: band/one }}{behaviours} }}
      quiet: {{ order: 30, item: {{ source: music, path: quiet }}{behaviours} }}
      next: {{ order: 40, action: playback.next }}
      solo: {{ order: 50, item: {{ source: music, path: solo }}{behaviours} }}
      composer: {{ order: 60, item: {{ source: music, path: composer }}{behaviours} }}
      loose: {{ order: 70, item: {{ source: music, path: loose }}{behaviours} }}
"#
    )
}

fn start(behaviours: &str, household: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_artists));
    let config = parse(&document(behaviours, household), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.take_events();
    (node, plugins)
}

fn press(node: &mut Node, plugins: &Simulators, column: u8) -> Vec<Event> {
    press_at(node, plugins, 0, column)
}

fn press_at(node: &mut Node, plugins: &Simulators, row: u8, column: u8) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    node.take_events()
}

fn played(events: &[Event]) -> Vec<ItemId> {
    (events.iter())
        .filter_map(|event| match event {
            Event::PlayRequested { item, .. } => Some(*item),
            _ => None,
        })
        .collect()
}

fn opened(events: &[Event]) -> Option<ScreenId> {
    (events.iter()).find_map(|event| match event {
        Event::ScreenShown { screen, .. } => Some(screen.clone()),
        _ => None,
    })
}

/// What a press on the key of `playback.next` plays, if anything.
fn next(node: &mut Node, plugins: &Simulators) -> Option<ItemId> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 1, 0).unwrap();
    node.pump();
    played(&node.take_events()).first().copied()
}

/// What the next item is when the item that plays ends by itself on the simulated output, if anything: the queue goes
/// on whatever screen the surface shows.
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
    played(&node.take_events()).first().copied()
}

const PLAY: &str = ", behaviours: { core.on-enter: play }";
const PLAY_AND_LIST: &str = ", behaviours: { core.on-enter: play-and-list }";

#[test]
fn an_artist_entered_to_play_plays_the_tracks_of_its_albums() {
    let (mut node, plugins) = start(PLAY, "");
    let events = press(&mut node, &plugins, 0);
    assert_eq!(played(&events), [item("band/one/1")], "{events:?}");
    assert_eq!(opened(&events), None, "the screen stays: {events:?}");
    // The albums in the order the source lists them, each by its tracks.
    assert_eq!(next(&mut node, &plugins), Some(item("band/one/2")));
    assert_eq!(next(&mut node, &plugins), Some(item("band/two/1")));
    assert_eq!(next(&mut node, &plugins), None, "the last");
}

#[test]
fn an_artist_plays_only_its_own_tracks_of_an_album_it_shares() {
    let (mut node, plugins) = start(PLAY, "");
    // The recital's first track is another composer's, which its source keeps inside that composer.
    let events = press_at(&mut node, &plugins, 1, 2);
    assert_eq!(
        played(&events),
        [item("composer/recital/own")],
        "{events:?}"
    );
    // The other composer's track does not follow; the album that names none of its tracks by the composer plays whole.
    assert_eq!(next(&mut node, &plugins), Some(item("composer/again/1")));
    assert_eq!(next(&mut node, &plugins), None, "the last");
}

#[test]
fn an_artist_whose_source_keeps_tracks_only_in_albums_plays_them_all() {
    let (mut node, plugins) = start(PLAY, "");
    let events = press_at(&mut node, &plugins, 2, 0);
    assert_eq!(played(&events), [item("loose/album/1")], "{events:?}");
    assert_eq!(next(&mut node, &plugins), Some(item("loose/album/2")));
}

#[test]
fn an_artist_plays_where_the_households_behaviours_say_so_for_the_type() {
    let (mut node, plugins) = start("", "behaviours: { artist: { core.on-enter: play } }");
    let events = press(&mut node, &plugins, 0);
    assert_eq!(played(&events), [item("band/one/1")], "{events:?}");
    // An album keeps its own value, the default: its tracks are listed.
    let events = press(&mut node, &plugins, 1);
    assert_eq!(played(&events), [], "{events:?}");
    assert_eq!(opened(&events), Some(ScreenId::Children(item("band/one"))));
}

#[test]
fn an_artist_entered_to_play_and_list_plays_and_shows_its_albums() {
    let (mut node, plugins) = start(PLAY_AND_LIST, "");
    let events = press(&mut node, &plugins, 0);
    assert_eq!(played(&events), [item("band/one/1")], "{events:?}");
    assert_eq!(
        opened(&events),
        Some(ScreenId::Children(item("band"))),
        "{events:?}"
    );
    // The list is the artist's albums: the first opens its tracks, and what plays goes on behind it.
    let events = press(&mut node, &plugins, 1);
    assert_eq!(played(&events), [], "{events:?}");
    assert_eq!(opened(&events), Some(ScreenId::Children(item("band/one"))));
    assert_eq!(after_the_end(&mut node, &plugins), Some(item("band/one/2")));
    assert_eq!(after_the_end(&mut node, &plugins), Some(item("band/two/1")));
    assert_eq!(after_the_end(&mut node, &plugins), None, "the last");
}

#[test]
fn an_album_entered_to_play_and_list_plays_and_shows_its_tracks() {
    let (mut node, plugins) = start(PLAY_AND_LIST, "");
    let events = press(&mut node, &plugins, 1);
    assert_eq!(played(&events), [item("band/one/1")], "{events:?}");
    assert_eq!(
        opened(&events),
        Some(ScreenId::Children(item("band/one"))),
        "{events:?}"
    );
    assert_eq!(after_the_end(&mut node, &plugins), Some(item("band/one/2")));
    assert_eq!(after_the_end(&mut node, &plugins), None, "the album's end");
}

#[test]
fn an_artist_with_nothing_to_play_refuses_the_press() {
    for behaviours in [PLAY, PLAY_AND_LIST] {
        let (mut node, plugins) = start(behaviours, "");
        let events = press(&mut node, &plugins, 2);
        assert_eq!(played(&events), [], "{events:?}");
        assert_eq!(opened(&events), None, "{events:?}");
        assert!(
            (events.iter()).any(
                |event| matches!(event, Event::EntriesNotListed { item: of, .. }
                if *of == item("quiet"))
            ),
            "{events:?}"
        );
    }
}

/// A press lists the artist's albums until they hold ten tracks: a first release of one track is followed by the
/// next album at once, and an album after those is not listed for the press. `core.next: group` keeps the queue to
/// what the press listed, so it shows.
#[test]
fn an_artist_is_listed_by_its_first_ten_tracks_for_the_press() {
    let (mut node, plugins) = start(
        ", behaviours: { core.on-enter: play, core.next: group }",
        "",
    );
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 1, 1).unwrap();
    node.pump();
    let events = node.take_events();
    assert_eq!(played(&events), [item("solo/single/1")], "{events:?}");
    for n in 1..=9 {
        let big = item(&format!("solo/big/{n}"));
        assert_eq!(next(&mut node, &plugins), Some(big), "{n}");
    }
    assert_eq!(next(&mut node, &plugins), None, "the third album");
}

/// `core.resume` on the artist's key holds for the tracks a press on it plays, as it does for an album's.
#[test]
fn an_artist_entered_to_play_resumes_where_its_key_says_so() {
    let (mut node, plugins) = start(
        ", behaviours: { core.on-enter: play, core.resume: true }",
        "",
    );
    press(&mut node, &plugins, 0);
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    output
        .borrow_mut()
        .report_position("tab", 40_000, Some(600_000));
    node.pump();
    output.borrow_mut().report_position("tab", 52_000, None);
    node.pump();
    assert!(next(&mut node, &plugins).is_some());
    press(&mut node, &plugins, 0);
    let taken = (output.borrow().taken("tab").cloned()).expect("the artist was asked to play");
    assert_eq!(taken.start_ms, 52_000);
}
