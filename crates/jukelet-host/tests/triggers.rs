//! Rules with triggers on a node (row B2a of 0.3, D100 to D102): a press sets off a rule that starts a timer, the timer
//! is kept in the state database, and after a restart it runs out when its time has passed, setting off the rule that
//! stops playback; a trigger of inactivity is told the running time while the output plays.

mod common;

use common::*;
use jukelet_api::rules::{Confidence, Outcome, RuleDid};
use jukelet_core::Event;
use jukelet_core::storage::{Store, Write};
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;
const MINUTE: u64 = 60_000;
/// The collection of the state database that the running timers are kept in.
const TIMERS: &str = "timers";

/// A synchronised clock that stands at a time.
struct At(u64);

impl Clock for At {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: self.0,
            synchronised: true,
        }
    }
}

fn document() -> String {
    document_with(
        r#"rules:
  sleep-after-sam:
    scope: { station: demo }
    when: { press: stories/sam }
    then:
      - do: timer.start
        with: { timer: sleep, after: 20m }
  stop-when-asleep:
    scope: household
    when: { timer: sleep }
    then:
      - do: playback.stop
"#,
    )
}

fn document_with(rules: &str) -> String {
    format!("{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n{rules}")
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("triggers")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the state database in `folder`, with the simulators and a clock at `unix_ms`, which it has read.
fn start(folder: &Path, unix_ms: u64) -> (Node, Simulators) {
    start_with(folder, unix_ms, &document())
}

fn start_with(folder: &Path, unix_ms: u64, document: &str) -> (Node, Simulators) {
    let config = jukelet_host::config::parse(document, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let plugins = Simulators::default();
    let mut node =
        Node::start_keeping(folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(At(unix_ms)));
    node.advance(READ_CLOCK_EVERY);
    (node, plugins)
}

#[test]
fn a_timer_a_press_started_runs_out_after_a_restart_and_stops_playback() {
    let folder = folder("timer");
    let (mut node, plugins) = start(&folder, NOON);
    node.take_events();
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::TimerStarted { timer, deadline_ms, .. }
                if timer.to_string() == "sleep" && *deadline_ms >= NOON + 20 * MINUTE
        )),
        "{events:?}"
    );
    node.shut_down();
    drop(node);

    // The node starts again half an hour later: the timer it kept has run out.
    let (mut node, _plugins) = start(&folder, NOON + 30 * MINUTE);
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::TimerRanOut { timer, .. } if timer.to_string() == "sleep"
        )),
        "{events:?}"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::RuleFired { rule, .. } if rule.to_string() == "stop-when-asleep"
        )),
        "{events:?}"
    );
}

/// A timer that an older release kept, under the key `<station>/<timer>`, is moved in the state database to the key it
/// has now when the node starts, and runs out as it would have.
#[test]
fn a_timer_kept_by_an_older_release_is_moved_in_the_database_and_runs_out() {
    let folder = folder("older-timer");
    let (mut node, plugins) = start(&folder, NOON);
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    node.shut_down();
    drop(node);

    let records = |store: &SqliteStore| -> Vec<String> {
        let records = store.scan(TIMERS, "", 10).unwrap();
        records.into_iter().map(|record| record.key).collect()
    };
    // As an older release wrote it.
    let mut store = SqliteStore::open(folder.join("state.db")).unwrap();
    assert_eq!(records(&store), ["demo sleep"]);
    let value = store.get(TIMERS, "demo sleep").unwrap().unwrap();
    store
        .apply(vec![
            Write::Delete {
                collection: TIMERS.into(),
                key: "demo sleep".into(),
            },
            Write::Put {
                collection: TIMERS.into(),
                key: "demo/sleep".into(),
                value,
            },
        ])
        .unwrap();
    drop(store);

    let (mut node, _plugins) = start(&folder, NOON + 5 * MINUTE);
    node.shut_down();
    drop(node);
    let store = SqliteStore::open(folder.join("state.db")).unwrap();
    assert_eq!(records(&store), ["demo sleep"]);
    drop(store);

    let (mut node, _plugins) = start(&folder, NOON + 30 * MINUTE);
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::TimerRanOut { timer, .. } if timer.to_string() == "sleep"
        )),
        "{events:?}"
    );
}

#[test]
fn a_trigger_of_inactivity_fires_on_a_node_while_nothing_else_waits() {
    let rules = r#"rules:
  sleep:
    scope: household
    when: { inactivity: 20m }
    then:
      - do: playback.stop
"#;
    let (mut node, plugins) = start_with(&folder("inactivity"), NOON, &document_with(rules));
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    // Asked for, then audible.
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.take_events();
    let mut fired = false;
    for _ in 0..25 {
        node.advance(std::time::Duration::from_secs(60));
        fired |= (node.take_events().iter()).any(
            |event| matches!(event, Event::RuleFired { rule, .. } if rule.to_string() == "sleep"),
        );
    }
    assert!(fired, "the rule fired within 25 minutes of playing");
    // The rule log has it, with the time service's time (D104).
    let log = node
        .rules_log(&Caller::local(), &jukelet_api::rules::Log::default())
        .unwrap();
    let entry = (log.entries.iter())
        .find(|entry| matches!(&entry.what, RuleDid::Fired { rule, .. } if rule.to_string() == "sleep"))
        .expect("the rule log says the rule fired");
    assert_eq!(entry.confidence, Some(Confidence::Trusted));
    assert!(log.entries.iter().any(|entry| matches!(
        &entry.what,
        RuleDid::Acted { action, outcome: Outcome::Done, .. } if action == "playback.stop"
    )));
}
