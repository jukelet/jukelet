//! A configuration that changes while the node runs (ADR 0005, flow 7, S-25): the change is applied as a
//! whole without a restart, or the node runs on as it was.

mod common;

use common::*;
use jukelet_api::playback::{NowPlaying, State};
use jukelet_core::config::Config;
use jukelet_core::config::layers::Layer;
use jukelet_core::{Event, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::tile::Live;
use jukelet_host::config::{Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_simulators::{Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface};
use std::cell::RefCell;
use std::rc::Rc;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The household with one piece of its document replaced.
fn household_with(old: &str, new: &str) -> Config {
    assert!(HOUSEHOLD.contains(old), "the fixture has no {old:?}");
    parse(&HOUSEHOLD.replacen(old, new, 1), "home.yaml").expect("the document is valid")
}

/// A started node, with the plugins it was started with and can be changed with.
struct Running {
    node: Node,
    plugins: Simulators,
}

impl Running {
    fn start() -> Self {
        let plugins = Simulators::default();
        let config = parse(HOUSEHOLD, "home.yaml").unwrap();
        let mut node = Node::start(&config, &plugins, None).expect("the node starts");
        node.take_events();
        node.take_log();
        Running { node, plugins }
    }

    /// The surface and the output that were created last.
    fn surface(&self) -> Rc<RefCell<VirtualSurface>> {
        self.plugins.surface.borrow().clone().unwrap()
    }

    fn output(&self) -> Rc<RefCell<SimulatedOutput>> {
        self.plugins.output.borrow().clone().unwrap()
    }

    fn apply(&mut self, config: &Config) -> Result<bool, Vec<String>> {
        self.node.apply(config, &self.plugins)
    }

    fn press(&mut self, row: u8, column: u8) -> Vec<Event> {
        self.surface()
            .borrow_mut()
            .press("deck", row, column)
            .unwrap();
        self.node.pump();
        self.node.take_events()
    }

    fn tick(&mut self) -> Vec<Event> {
        self.output().borrow_mut().tick();
        self.node.pump();
        self.node.take_events()
    }

    fn state(&self, output: &str) -> Option<State> {
        let playing = self.node.now_playing(&NowPlaying {
            output: key(output),
        });
        playing.unwrap().now.map(|now| now.state)
    }
}

#[test]
fn a_changed_screen_shows_without_a_restart_and_what_plays_goes_on() {
    let mut home = Running::start();
    let (surface, output) = (home.surface(), home.output());
    home.press(0, 0);
    home.tick();
    assert_eq!(home.state("browser/tab"), Some(State::Starting));
    let sent = surface.borrow().received("deck");

    // The same configuration is no change.
    assert_eq!(
        home.apply(&parse(HOUSEHOLD, "home.yaml").unwrap()),
        Ok(false)
    );
    assert_eq!(surface.borrow().received("deck"), sent);

    let renamed = household_with("label: \"Radio\"", "label: \"Trójka\"");
    assert_eq!(home.apply(&renamed), Ok(true));
    assert_eq!(home.node.config(), &renamed);
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        drawn(None, "Trójka", Live::Idle)
    );
    assert_eq!(home.node.take_events(), [], "no device came or went");

    // The plugins are the ones the node started with, and the item that was starting goes on to play.
    assert!(Rc::ptr_eq(&surface, &home.surface()) && Rc::ptr_eq(&output, &home.output()));
    home.tick();
    assert_eq!(home.state("browser/tab"), Some(State::Playing));
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Playing)
    );
}

#[test]
fn a_change_that_cannot_be_applied_leaves_the_node_as_it_was() {
    let mut home = Running::start();
    let surface = home.surface();
    let before = parse(HOUSEHOLD, "home.yaml").unwrap();
    let sent = surface.borrow().received("deck");

    // One document changes a label, adds an output the program has no plugin for, a surface that lacks its
    // settings, and a surface that is in order. Nothing of it happens, the label included.
    let change = HOUSEHOLD
        .replacen("label: \"Radio\"", "label: \"Trójka\"", 1)
        .replacen(
            "  browser: { plugin: simulated-output }",
            "  browser: { plugin: simulated-output }\n  kitchen: { plugin: no-such-plugin }",
            1,
        )
        .replacen(
            "    output: browser/tab",
            "      - { plugin: virtual-surface, settings: { rows: 1 } }\n      \
             - { plugin: virtual-surface, settings: { rows: 1, columns: 2, size: 72 } }\n    \
             output: browser/tab",
            1,
        );
    let refused = home
        .apply(&parse(&change, "home.yaml").unwrap())
        .unwrap_err();
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(
        refused[0].contains("output 'kitchen'") && refused[0].contains("'no-such-plugin'"),
        "{refused:?}"
    );
    assert!(refused[1].contains("'columns' is missing"), "{refused:?}");

    assert_eq!(home.node.config(), &before);
    assert_eq!(
        surface.borrow().received("deck"),
        sent,
        "nothing was redrawn"
    );
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        drawn(None, "Radio", Live::Idle)
    );
    assert_eq!(home.node.take_events(), []);
    assert_eq!(home.node.overview().outputs, [key("browser/tab")]);

    // The surface that was in order was created for the change and dropped with it: it was sent nothing, and
    // a press on it reaches nothing.
    let dropped = home.surface();
    assert!(!Rc::ptr_eq(&dropped, &surface));
    assert_eq!(dropped.borrow().received("deck"), 0);
    dropped.borrow_mut().press("deck", 0, 0).unwrap();
    home.node.pump();
    assert_eq!(home.node.take_events(), []);
    *home.plugins.surface.borrow_mut() = Some(surface.clone());

    // The node works as before, and a change that can be applied still is.
    assert!(matches!(
        home.press(0, 0)[..],
        [Event::PlayRequested { .. }]
    ));
    assert_eq!(
        home.apply(&household_with("label: \"Radio\"", "label: \"Trójka\"")),
        Ok(true)
    );
}

#[test]
fn an_item_that_joins_a_screen_is_asked_of_its_source() {
    let mut home = Running::start();
    let surface = home.surface();
    // The album leaves the screen and comes back under another key; a story the source lacks joins too.
    let without = household_with(
        "      album: { order: 30, item: { source: catalogue, path: album } }\n",
        "",
    );
    assert_eq!(home.apply(&without), Ok(true));
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        unavailable("Missing", Live::Idle)
    );
    home.node.take_log();

    let with = household_with(
        "      album: { order: 30, item: { source: catalogue, path: album } }\n",
        "      jazz: { order: 5, item: { source: catalogue, path: album } }\n      \
         lost: { order: 6, item: { source: catalogue, path: nowhere }, label: Lost }\n",
    );
    assert_eq!(home.apply(&with), Ok(true));
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        unavailable("Kind of Blue", Live::Idle),
        "named after its item, as the source names it"
    );
    // As at the start, what a source does not have is no reason to refuse the change.
    let log = home.node.take_log();
    assert!(log.iter().any(|line| line.contains("'nowhere'")), "{log:?}");
}

#[test]
fn a_changed_surface_is_replaced_and_the_one_it_was_is_cleared() {
    let mut home = Running::start();
    let old = home.surface();
    let output = home.output();

    let taller = household_with("rows: 2, columns: 3", "rows: 3, columns: 3");
    assert_eq!(home.apply(&taller), Ok(true));
    let new = home.surface();
    assert!(!Rc::ptr_eq(&old, &new));
    assert!(
        Rc::ptr_eq(&output, &home.output()),
        "the output was not touched"
    );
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
    assert_eq!(
        old.borrow().image("deck", 0, 0),
        None,
        "the old surface shows nothing of the node's"
    );
    assert_eq!(new.borrow().received("deck"), 9);
    assert_eq!(
        new.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );

    // A press on the surface that is gone reaches nothing; one on the new surface plays.
    old.borrow_mut().press("deck", 0, 0).unwrap();
    home.node.pump();
    assert_eq!(home.node.take_events(), []);
    assert!(matches!(
        home.press(0, 0)[..],
        [Event::PlayRequested { .. }]
    ));
}

#[test]
fn an_output_that_leaves_the_configuration_stops_and_the_new_one_plays() {
    let mut home = Running::start();
    let old = home.output();
    home.press(0, 0);
    assert_eq!(home.state("browser/tab"), Some(State::Starting));

    // The output gets another key, so it is another output: the station plays on `kitchen/tab` now.
    let moved = HOUSEHOLD
        .replacen(
            "  browser: { plugin: simulated-output }",
            "  kitchen: { plugin: simulated-output }",
            1,
        )
        .replacen("output: browser/tab", "output: kitchen/tab", 1);
    assert_eq!(home.apply(&parse(&moved, "home.yaml").unwrap()), Ok(true));
    assert_eq!(
        home.node.take_events(),
        [
            Event::OutputDetached {
                output: key("browser/tab")
            },
            Event::OutputAttached {
                output: key("kitchen/tab")
            },
        ]
    );
    assert!(
        !old.borrow_mut().tick(),
        "what Jukelet started on the old output was stopped"
    );
    assert!(
        home.node
            .now_playing(&NowPlaying {
                output: key("browser/tab")
            })
            .is_err()
    );
    assert_eq!(home.node.overview().default_output, key("kitchen/tab"));
    assert_eq!(home.state("kitchen/tab"), None);

    let events = home.press(0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { output, .. }] if *output == key("kitchen/tab")),
        "{events:?}"
    );
    assert!(home.output().borrow().taken("tab").is_some());
}

/// S-25 as far as the node goes: a broken configuration is not applied and says where it is broken; after
/// the fix the change applies without a restart and the screen is redrawn.
#[test]
fn a_broken_configuration_is_not_applied_and_the_fixed_one_is() {
    let mut home = Running::start();
    let surface = home.surface();
    let files = |text: &str| Layers::new().with(Layer::Files, "home.yaml", text);

    // The maker saves the file with a reference to an item of a source that is not there.
    let broken = HOUSEHOLD.replacen(
        "radio: { order: 20, item: { source: catalogue, path: trojka }, label: \"Radio\" }",
        "radio: { order: 20, item: { source: wireless, path: trojka }, label: \"Wireless\" }",
        1,
    );
    let problems = files(&broken).config().unwrap_err();
    assert_eq!(
        problems[0].to_string(),
        "home.yaml:20:43: screens.stories.placements.radio.item.source: there is no source 'wireless'"
    );
    // Nothing reached the node: it shows what it showed.
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        drawn(None, "Radio", Live::Idle)
    );

    let fixed = broken.replacen("source: wireless", "source: catalogue", 1);
    let config = files(&fixed).config().expect("the fixed document is valid");
    assert_eq!(home.apply(&config), Ok(true));
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        drawn(None, "Wireless", Live::Idle)
    );
}

#[test]
fn a_changed_instance_under_the_same_key_is_another_instance() {
    let mut home = Running::start();
    let (old, surface) = (home.output(), home.surface());
    home.press(0, 0);

    // The output's settings change: it is the same key and another output.
    let tuned = household_with(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { latency: 2 } }",
    );
    assert_eq!(home.apply(&tuned), Ok(true));
    assert!(!Rc::ptr_eq(&old, &home.output()));
    assert_eq!(
        home.node.take_events(),
        [
            Event::OutputDetached {
                output: key("browser/tab")
            },
            Event::OutputAttached {
                output: key("browser/tab")
            },
        ]
    );
    assert!(
        !old.borrow_mut().tick(),
        "the old instance was told to stop"
    );
    assert_eq!(
        home.state("browser/tab"),
        None,
        "the new one plays nothing yet"
    );
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle),
        "the tile no longer says that its item is starting"
    );

    // A source whose settings change is created anew and asked for its items again.
    assert_eq!(home.plugins.sources.get(), 1);
    let asked = home.plugins.asked.get();
    let moved = household_with(
        "catalogue: { plugin: simulated-source }",
        "catalogue: { plugin: simulated-source, settings: { region: pl } }",
    );
    assert_eq!(home.apply(&moved), Ok(true));
    assert_eq!(home.plugins.sources.get(), 2);
    assert_eq!(
        home.plugins.asked.get(),
        asked + 4,
        "one question per item of the screen"
    );
}

/// A change costs what it changes: the items of a source that stays are not asked for again, so a source that
/// does not answer just now takes no working tile away.
#[test]
fn a_source_that_is_out_of_reach_keeps_the_items_it_described() {
    let mut home = Running::start();
    let surface = home.surface();
    let asked = home.plugins.asked.get();

    home.plugins.offline.set(true);
    assert_eq!(
        home.apply(&household_with("label: \"Radio\"", "label: \"Trójka\"")),
        Ok(true)
    );
    // Only the item the source never had is asked for again, and it is still missing.
    assert_eq!(home.plugins.asked.get(), asked + 1);
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle),
        "still named after its item"
    );
    assert!(matches!(
        home.press(0, 0)[..],
        [Event::PlayRequested { .. }]
    ));

    // An item that joins while the source is away is missing until a later change asks again.
    let without = household_with(
        "      album: { order: 30, item: { source: catalogue, path: album } }\n",
        "",
    );
    home.plugins.offline.set(false);
    assert_eq!(home.apply(&without), Ok(true));
    home.plugins.offline.set(true);
    assert_eq!(
        home.apply(&parse(HOUSEHOLD, "home.yaml").unwrap()),
        Ok(true)
    );
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle),
        "an item whose source could not reach it is offline, not unavailable (D11)"
    );
    home.plugins.offline.set(false);
    assert_eq!(
        home.apply(&household_with("label: \"Radio\"", "label: \"Trójka\"")),
        Ok(true)
    );
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        unavailable("Kind of Blue", Live::Idle)
    );
}

/// A press that a surface reported before the change is a press on what its key showed then.
#[test]
fn a_press_from_before_the_change_plays_what_the_key_showed() {
    let mut home = Running::start();
    home.surface().borrow_mut().press("deck", 0, 0).unwrap();
    // The radio moves to the first key before the node has looked at the press.
    let reordered = household_with("radio: { order: 20,", "radio: { order: 1,");
    assert_eq!(home.apply(&reordered), Ok(true));
    let events = home.node.take_events();
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
}

/// An item whose source could not be reached is asked for again after a while, without a change of the
/// configuration, as on a node that started before its network did (found by the review of C4).
#[test]
fn an_item_whose_source_was_out_of_reach_is_asked_for_again() {
    let mut home = Running::start();
    let surface = home.surface();
    let without = household_with(
        "      album: { order: 30, item: { source: catalogue, path: album } }\n",
        "",
    );
    assert_eq!(home.apply(&without), Ok(true));
    home.plugins.offline.set(true);
    assert_eq!(
        home.apply(&parse(HOUSEHOLD, "home.yaml").unwrap()),
        Ok(true)
    );
    let said = home.node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("asked again in a moment, then every 30 s")),
        "{said:?}"
    );
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle)
    );

    // Still away: nothing changes, and nothing more is said.
    home.node.advance(jukelet_host::node::DESCRIBE_AGAIN);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
    home.plugins.offline.set(false);
    home.node
        .advance(jukelet_host::node::DESCRIBE_AGAIN - std::time::Duration::from_secs(1));
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle)
    );
    home.node.advance(std::time::Duration::from_secs(1));
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        unavailable("Kind of Blue", Live::Idle)
    );
    // An item the source does not have, which it could not say while it was away, is said once (found by the review
    // of C4). It is asked for again only with every item each minute (D20), which says nothing of what did not
    // change.
    let said = home.node.take_log();
    assert_eq!(
        said.iter()
            .filter(|line| line.contains("does not offer 'deleted'"))
            .count(),
        1,
        "{said:?}"
    );
    // The retry of what was out of reach is over: in the 30 s before the minute nothing is asked.
    let asked = home.plugins.asked.get();
    home.node
        .advance(jukelet_host::node::DESCRIBE_AGAIN - std::time::Duration::from_secs(1));
    assert_eq!(home.plugins.asked.get(), asked);
    home.node.advance(jukelet_host::node::DESCRIBE_EVERY);
    home.node.advance(jukelet_host::node::DESCRIBE_EVERY);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// The catalogue after a household changed its files: the album was retagged, the radio station removed, and the
/// item a tile was missing added.
fn changed_catalogue() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::track(
            "album",
            "Kind of Blue (Legacy)",
            stream("http://files/album.flac"),
        ),
        Entry::track("deleted", "Found again", stream("http://files/found.mp3")),
    ])
}

/// Items that changed at their source are seen within a minute without a change of the configuration (D20): a
/// retagged item shows its new title, a removed one is marked unavailable and an added one plays. Only what
/// changed is said, and a source out of reach takes away no tile that works.
#[test]
fn items_that_changed_at_their_source_are_seen_within_a_minute() {
    use jukelet_host::node::DESCRIBE_EVERY;
    use std::time::Duration;

    let mut home = Running::start();
    let surface = home.surface();
    let shown = |surface: &Rc<RefCell<VirtualSurface>>| {
        let surface = surface.borrow();
        [(0, 1), (0, 2), (1, 0)].map(|(row, column)| surface.image("deck", row, column).cloned())
    };
    let before = [
        drawn(None, "Radio", Live::Idle),
        unavailable("Kind of Blue", Live::Idle),
        unavailable("Missing", Live::Idle),
    ];
    assert_eq!(shown(&surface), before);

    home.plugins.changed.set(Some(changed_catalogue));
    home.node.advance(DESCRIBE_EVERY - Duration::from_secs(1));
    assert_eq!(shown(&surface), before, "not asked yet");
    home.node.advance(Duration::from_secs(1));
    let after = [
        unavailable("Radio", Live::Idle),
        drawn(None, "Kind of Blue (Legacy)", Live::Idle),
        drawn(None, "Missing", Live::Idle),
    ];
    assert_eq!(shown(&surface), after);
    let said = home.node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("does not offer 'trojka'"))
            && said
                .iter()
                .any(|line| line == "items that changed at their sources: 3"),
        "{said:?}"
    );

    // Nothing changed since: the sources are asked again, and nothing is said or drawn.
    let (asked, sent) = (home.plugins.asked.get(), surface.borrow().received("deck"));
    home.node.advance(DESCRIBE_EVERY);
    assert!(home.plugins.asked.get() > asked);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
    assert_eq!(surface.borrow().received("deck"), sent);

    // The source does not answer, or cannot read its catalogue: its items stay as they were last described, and that
    // it is away is not said (found by the review of C5).
    home.plugins.offline.set(true);
    home.node.advance(DESCRIBE_EVERY);
    assert_eq!(shown(&surface), after);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
    home.plugins.offline.set(false);
    home.plugins.broken.set(true);
    home.node.advance(DESCRIBE_EVERY);
    assert_eq!(shown(&surface), after);
    assert_eq!(home.node.take_log(), Vec::<String>::new());

    // A press on the added item plays it.
    home.plugins.broken.set(false);
    assert!(matches!(
        home.press(1, 0)[..],
        [Event::PlayRequested { .. }]
    ));
}

/// An item that was out of reach and that the minute's ask finds its source does not have, before the retry of C4
/// asks for it, is said once all the same (found by the review of C5).
#[test]
fn an_item_out_of_reach_that_the_minute_finds_missing_is_said_once() {
    use jukelet_host::node::{DESCRIBE_AGAIN, DESCRIBE_EVERY};
    use std::time::Duration;

    let mut home = Running::start();
    let without = household_with(
        "      album: { order: 30, item: { source: catalogue, path: album } }\n",
        "",
    );
    assert_eq!(home.apply(&without), Ok(true));
    home.node.advance(Duration::from_secs(30));
    home.plugins.offline.set(true);
    assert_eq!(
        home.apply(&parse(HOUSEHOLD, "home.yaml").unwrap()),
        Ok(true)
    );
    // The retry a moment later finds the source still away and waits 30 s more.
    home.node.advance(Duration::from_secs(2));
    home.node.take_log();
    home.plugins.offline.set(false);
    // The minute comes 2 s before the retry would.
    home.node.advance(DESCRIBE_EVERY - Duration::from_secs(32));
    let said = home.node.take_log();
    assert_eq!(
        said.iter()
            .filter(|line| line.contains("does not offer 'deleted'"))
            .count(),
        1,
        "{said:?}"
    );
    assert_eq!(
        home.surface().borrow().image("deck", 0, 2).cloned(),
        unavailable("Kind of Blue", Live::Idle)
    );
    home.node.advance(DESCRIBE_AGAIN);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// The minute's ask is spread over the ticks, a few items at each, so that a press waits for no more than those
/// (found by the review of C5).
#[test]
fn the_minute_asks_a_few_items_at_each_tick() {
    use jukelet_host::node::{DESCRIBE_AT_ONCE, DESCRIBE_EVERY};
    use std::time::Duration;

    let more: String = (1..=6)
        .map(|n| format!("      extra-{n}: {{ order: {}, item: {{ source: catalogue, path: extra/{n} }} }}\n", 40 + n))
        .collect();
    let gone = "      gone: { order: 40, item: { source: catalogue, path: deleted }, label: \"Missing\" }\n";
    let mut home = Running::start();
    assert_eq!(
        home.apply(&household_with(gone, &format!("{gone}{more}"))),
        Ok(true)
    );
    // Ten items: four of the household and six more.
    let asked = home.plugins.asked.get();
    home.node.advance(DESCRIBE_EVERY);
    assert_eq!(home.plugins.asked.get(), asked + DESCRIBE_AT_ONCE);
    home.node.advance(Duration::from_millis(20));
    assert_eq!(home.plugins.asked.get(), asked + 10);
    home.node.advance(Duration::from_millis(20));
    assert_eq!(home.plugins.asked.get(), asked + 10);
}

#[test]
fn a_renamed_station_keeps_its_surfaces() {
    let mut home = Running::start();
    let surface = home.surface();

    let renamed = household_with("stations:\n  demo:", "stations:\n  living-room:");
    assert_eq!(home.apply(&renamed), Ok(true));
    assert!(
        matches!(
            &home.node.take_events()[..],
            [Event::SurfaceDetached { .. }, Event::SurfaceAttached { .. }]
        ),
        "the deck leaves the station that is gone and is attached to the renamed one"
    );

    // The deck is the same and is the renamed station's: a press on it still plays (found by the review of A5).
    assert!(Rc::ptr_eq(&surface, &home.surface()));
    let events = home.press(0, 0);
    assert!(
        matches!(&events[..], [Event::PlayRequested { .. }]),
        "{events:?}"
    );
}
