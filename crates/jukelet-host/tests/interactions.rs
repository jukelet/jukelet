//! Interaction records on the node (ADR 0017, F-STAT-2, F-STAT-3, NF-PRIV-1): a press waits in the node's buffer and
//! is kept within two seconds, or as the node stops, or before a deletion of history; the fold counts the records in
//! the totals and erases them; a deletion takes those of its period; nothing is kept without statistics.

mod common;

use common::*;
use jukelet_api::history::Delete;
use jukelet_core::history::Day;
use jukelet_core::storage::{
    Entry as Stored, MemoryStore, Purge, Record, Store, StoreError, Write,
};
use jukelet_core::time::Date;
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::history::fold::{Rebuild, Rebuilt, rebuild};
use jukelet_host::node::Node;
use jukelet_plugin_simulators::VirtualSurface;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// Mia's stories, with the household's switches as `{household}` writes them.
const HOME: &str = r#"
schema: 1
household: {household}
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  hall:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

const STATISTICS: &str = "{ history: true, statistics: true }";
const TICK: Duration = Duration::from_millis(20);
const FOLD_EVERY: Duration = Duration::from_secs(15 * 60);

/// A store the test shares with the node.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<MemoryStore>>);

impl Store for Shared {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.borrow().get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.0.borrow().scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Stored>, StoreError> {
        self.0.borrow().read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.0.borrow().last(journal)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.0.borrow_mut().purge()
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        self.0.borrow_mut().apply(batch)
    }
}

impl Shared {
    /// How many of Mia's interaction records the store holds.
    fn records(&self) -> usize {
        self.read("interactions/mia", 0, usize::MAX).unwrap().len()
    }

    /// Mia's totals, by date.
    fn totals(&self) -> BTreeMap<Date, Day> {
        (self
            .scan("history-totals/mia", "", 10_000)
            .unwrap()
            .into_iter())
        .map(|record| {
            (
                record.key.parse().unwrap(),
                serde_json::from_slice(&record.value).unwrap(),
            )
        })
        .collect()
    }

    /// How many presses on Sam Mia's totals count, on every date.
    fn presses_of_sam(&self) -> u64 {
        (self.totals().values())
            .filter_map(|day| day.presses.get(&"stories".parse().unwrap()))
            .filter_map(|placements| placements.get(&"sam".parse().unwrap()))
            .sum()
    }
}

/// A node of [`HOME`] with the household's switches `household`, keeping its state in `store`, and its deck.
fn node_on(name: &str, household: &str, store: &Shared) -> (Node, Rc<RefCell<VirtualSurface>>) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("interactions")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(&HOME.replace("{household}", household), "home.yaml").unwrap();
    let plugins = Simulators::default();
    let node = Node::start_keeping(&folder, Box::new(store.clone()), &config, &plugins, None)
        .expect("the node starts");
    let surface = plugins
        .surface
        .borrow()
        .clone()
        .expect("the surface was created");
    let mut node = node;
    node.use_clock(Box::new(Noon));
    node.advance(TICK);
    (node, surface)
}

/// A synchronised clock at 2026-12-03 12:00 UTC.
struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: 1_796_299_200_000,
            synchronised: true,
        }
    }
}

fn press(node: &mut Node, surface: &Rc<RefCell<VirtualSurface>>) {
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
}

/// A press waits in the buffer for two seconds, with the presses that come meanwhile, and is then kept in one batch;
/// the next fold counts the records in the totals of their day and erases them.
#[test]
fn presses_are_kept_within_two_seconds_and_folded_into_the_totals() {
    let store = Shared::default();
    let (mut node, surface) = node_on("kept", STATISTICS, &store);
    press(&mut node, &surface);
    node.advance(Duration::from_secs(1));
    press(&mut node, &surface);
    assert_eq!(store.records(), 0, "the presses wait");
    node.advance(Duration::from_secs(1));
    assert_eq!(store.records(), 2);
    assert_eq!(store.presses_of_sam(), 0, "the totals wait for the fold");

    node.advance(FOLD_EVERY);
    node.advance(TICK);
    assert_eq!(store.presses_of_sam(), 2);
    assert_eq!(store.records(), 0, "a record counted goes");
    // Counted once, whatever the next folds find.
    node.advance(FOLD_EVERY);
    node.advance(TICK);
    assert_eq!(store.presses_of_sam(), 2);
}

/// What waits in the buffer is kept as the node stops, and counted by the fold at its stop.
#[test]
fn what_waits_is_kept_and_counted_as_the_node_stops() {
    let store = Shared::default();
    let (mut node, surface) = node_on("stop", STATISTICS, &store);
    press(&mut node, &surface);
    node.shut_down();
    assert_eq!(store.presses_of_sam(), 1);
    assert_eq!(store.records(), 0);
}

/// Without statistics nothing of the presses is kept, also where history is.
#[test]
fn without_statistics_no_record_is_kept() {
    let store = Shared::default();
    let (mut node, surface) = node_on("off", "{ history: true }", &store);
    press(&mut node, &surface);
    node.advance(Duration::from_secs(3));
    node.shut_down();
    assert_eq!(store.last("interactions/mia").unwrap(), 0);
    assert_eq!(store.presses_of_sam(), 0);
}

/// A deletion of a history keeps first what waits in the buffer, so that it takes it too: nothing of the press is
/// written after it, and the totals hold none of it (NF-PRIV-1).
#[test]
fn a_deletion_takes_the_records_that_wait_and_those_not_counted_yet() {
    let store = Shared::default();
    let (mut node, surface) = node_on("deleted", STATISTICS, &store);
    // One counted, one kept and not counted, one waiting in the buffer.
    press(&mut node, &surface);
    node.shut_down();
    let (mut node, surface) = node_on("deleted-again", STATISTICS, &store);
    press(&mut node, &surface);
    node.advance(Duration::from_secs(2));
    press(&mut node, &surface);
    assert_eq!((store.presses_of_sam(), store.records()), (1, 1));

    let part = node
        .history_delete(
            &Caller::local(),
            &Delete {
                profile: "mia".parse().unwrap(),
                from: None,
                to: None,
                after: None,
            },
        )
        .expect("whoever uses this machine deletes a history");
    assert_eq!(part.more_after, None);
    assert_eq!(store.records(), 0);
    assert!(store.totals().is_empty());
    node.advance(Duration::from_secs(3));
    node.shut_down();
    assert_eq!(store.records(), 0, "nothing comes back");
    assert!(store.totals().is_empty());
}

/// A rebuild makes the totals of the plays again, and keeps what a day counted of the interaction records, which are
/// erased as they are counted.
#[test]
fn a_rebuild_keeps_what_the_totals_counted_of_the_records() {
    let mut store = Shared::default();
    // A play of Sam that day, as the recorder writes it.
    let play = [
        serde_json::json!({
            "version": 1, "session": format!("ses_{:0>26}", 1), "at": 1_796_299_100_000_u64,
            "confidence": "trusted", "entry": "started", "item": format!("itm_{:0>26}", 1), "title": "Sam",
            "owner": "mia", "output": "browser/tab", "station": "hall", "origin": "device", "date": "2026-12-03",
        }),
        serde_json::json!({
            "version": 1, "session": format!("ses_{:0>26}", 1), "entry": "ended", "heard-ms": 1_000,
            "finished": false,
        }),
    ];
    let appended = (play.iter())
        .map(|entry| Write::Append {
            journal: "history/mia".into(),
            entry: serde_json::to_vec(entry).unwrap(),
        })
        .collect();
    store.apply(appended).unwrap();
    let (mut node, surface) = node_on("rebuilt", STATISTICS, &store);
    press(&mut node, &surface);
    node.advance(Duration::from_secs(2));
    node.shut_down();
    let before = store.totals();
    assert_eq!(store.presses_of_sam(), 1);
    assert_eq!(
        before.values().map(|day| day.all.plays).sum::<u64>(),
        1,
        "Sam played"
    );

    let mut rebuilt = store.clone();
    let made = rebuild(
        &mut rebuilt,
        &"mia".parse().unwrap(),
        "2026-12-04".parse().unwrap(),
    )
    .unwrap();
    assert!(
        matches!(made, Rebuild::Made(Rebuilt { made: 1, .. })),
        "{made:?}"
    );
    assert_eq!(store.totals(), before);
}
