//! Rules with triggers on a node (row B2a of 0.3, D100 to D102): a press sets off a rule that starts a timer, the timer
//! is kept in the state database, and after a restart it runs out when its time has passed, setting off the rule that
//! stops playback.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;
const MINUTE: u64 = 60_000;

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
    format!(
        "{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n{}",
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
"#
    )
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
    let config = jukelet_host::config::parse(&document(), "home.yaml").unwrap();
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
                if timer.as_str() == "sleep" && *deadline_ms >= NOON + 20 * MINUTE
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
            Event::TimerRanOut { timer, .. } if timer.as_str() == "sleep"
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
