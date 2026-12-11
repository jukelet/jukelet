//! Counters on a node (F-RULE-1, row B3 of 0.3, D108): `rules.explain` says what the profile has played today of each
//! counter and the counts the conditions compare it with ("today 1 of 1"); the count is kept in the state database, so
//! that a restart keeps it (S-16); `counters.reset` sets it to 0.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::rules::{CounterCount, Explain, Reset};
use jukelet_core::Event;
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

/// A clock that stands at noon, synchronised.
struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: NOON,
            synchronised: true,
        }
    }
}

/// The household of the tests with one episode of Strażak Sam a day for the family, counted once it was heard for
/// `grace`, or as soon as it is heard.
fn document(grace: Option<&str>) -> String {
    let grace = grace.map_or(String::new(), |grace| format!("    grace: {grace}\n"));
    format!(
        "{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n{}{grace}",
        r#"rules:
  one-sam:
    scope: { profile: family }
    counter:
      name: sam-today
      window: day
      counts: { items: [ { source: catalogue, path: sam/1 } ] }
    if: { counter: sam-today, at-least: 1 }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
        feedback: { badge: limit }
"#
    )
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("counters")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the state database in `folder`, with the simulators and a clock at noon.
fn start(folder: &Path) -> (Node, Simulators) {
    start_with(folder, None)
}

fn start_with(folder: &Path, grace: Option<&str>) -> (Node, Simulators) {
    let config = jukelet_host::config::parse(&document(grace), "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let plugins = Simulators::default();
    let mut node =
        Node::start_keeping(folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    (node, plugins)
}

/// Presses the episode's key and lets the output play it.
fn play_sam(node: &mut Node, plugins: &Simulators) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    // Asked for, then audible.
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

fn counters(node: &Node) -> Vec<CounterCount> {
    let explain = Explain {
        station: None,
        profile: None,
        item: None,
    };
    node.explain_rules(&Caller::local(), &explain)
        .unwrap()
        .counters
}

fn sam_today(count: u32) -> Vec<CounterCount> {
    vec![CounterCount {
        counter: "sam-today".into(),
        rule: "one-sam".parse().unwrap(),
        count,
        at_least: vec![1],
        minutes: false,
    }]
}

fn refused(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRefused { .. }))
}

#[test]
fn the_count_is_explained_kept_over_a_restart_and_reset() {
    let folder = folder("kept");
    let (mut node, plugins) = start(&folder);
    assert_eq!(counters(&node), sam_today(0));
    let events = play_sam(&mut node, &plugins);
    assert!(!refused(&events), "{events:?}");
    assert_eq!(counters(&node), sam_today(1));
    node.shut_down();
    drop(node);

    let (mut node, plugins) = start(&folder);
    assert_eq!(counters(&node), sam_today(1), "a restart keeps the count");
    assert!(refused(&play_sam(&mut node, &plugins)));

    node.reset_counter(
        &Caller::local(),
        &Reset {
            counter: "sam-today".into(),
            profile: "family".parse().unwrap(),
        },
    )
    .unwrap();
    assert_eq!(counters(&node), sam_today(0));
    assert!(!refused(&play_sam(&mut node, &plugins)));
}

#[test]
fn a_reset_of_what_the_household_does_not_have_is_refused() {
    let (mut node, _plugins) = start(&folder("unknown"));
    let reason = |node: &mut Node, counter: &str, profile: &str| {
        let error = node
            .reset_counter(
                &Caller::local(),
                &Reset {
                    counter: counter.into(),
                    profile: profile.parse().unwrap(),
                },
            )
            .unwrap_err();
        (error.kind, error.reason)
    };
    assert_eq!(
        reason(&mut node, "elsewhere", "family"),
        (ErrorKind::Validation, Some("no-such-counter".into()))
    );
    assert_eq!(
        reason(&mut node, "sam-today", "nobody").0,
        ErrorKind::Validation
    );
}

/// The grace period runs on the node's own time: an episode that plays counts once the node has run that long, also
/// after everything else the node waits for, as the press kept for "oops" for five minutes, is over.
#[test]
fn an_episode_counts_once_the_node_has_run_its_grace_period() {
    let (mut node, plugins) = start_with(&folder("grace"), Some("600s"));
    // Five seconds of it pass in `play_sam`.
    play_sam(&mut node, &plugins);
    for _ in 0..590 {
        node.advance(std::time::Duration::from_secs(1));
    }
    assert_eq!(counters(&node), sam_today(0));
    for _ in 0..5 {
        node.advance(std::time::Duration::from_secs(1));
    }
    assert_eq!(counters(&node), sam_today(1));
}
