//! Keeping history only as long as the household says (ADR 0017, F-STAT-5): the node trims each history at its first
//! tick with a date and a day later, a bounded part at each tick.

mod common;

use common::*;
use jukelet_api::history::List;
use jukelet_core::storage::{Entry, MemoryStore, Purge, Record, Store, StoreError, Write};
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Mia and Leo, and Dad, whose history is off; the household keeps two days of detail.
const HOME: &str = r#"
schema: 1
household: { history: true, timezone: Europe/Warsaw, retention: { detail: 2d } }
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
    selectable-profiles: [mia, leo]
profiles:
  mia: { name: Mia, home: stories }
  leo: { name: Leo, home: stories }
  dad: { name: Dad, home: stories, history: false }
  nana: { name: Nana, home: stories, visibility: private }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

/// 2026-12-03 12:00 UTC, 13:00 in Warsaw.
const NOON: u64 = 1_796_299_200_000;
const DAY_MS: u64 = 86_400_000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const TICK: Duration = Duration::from_millis(100);
/// How many entries a step of trimming reads at most.
const AT_ONCE: u64 = 1_000;

fn session(number: u64) -> String {
    format!("ses_{number:0>26}")
}

fn started(number: u64, output: &str, date: Option<&str>) -> Json {
    let mut entry = json!({
        "version": 1,
        "session": session(number),
        "at": NOON + number,
        "confidence": "trusted",
        "entry": "started",
        "item": "itm_00000000000000000000000002",
        "title": format!("Song {number}"),
        "owner": "mia",
        "output": output,
        "station": "hall",
        "origin": "device",
    });
    if let Some(date) = date {
        entry["date"] = json!(date);
    }
    entry
}

fn ended(number: u64) -> Json {
    json!({
        "version": 1,
        "session": session(number),
        "at": NOON + number + 1,
        "confidence": "trusted",
        "entry": "ended",
        "heard-ms": 1_000,
        "finished": false,
    })
}

/// A play on the hall's speaker: its start and its end.
fn play(number: u64, date: Option<&str>) -> [Json; 2] {
    [started(number, "tab", date), ended(number)]
}

/// A store the test looks into while the node keeps it.
#[derive(Clone, Default)]
struct Shared {
    kept: Rc<RefCell<MemoryStore>>,
}

impl Store for Shared {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.kept.borrow().get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.kept.borrow().scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError> {
        self.kept.borrow().read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.kept.borrow().last(journal)
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        self.kept.borrow_mut().apply(batch)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.kept.borrow_mut().purge()
    }
}

impl Shared {
    fn append(&self, profile: &str, entries: &[Json]) {
        let batch = (entries.iter())
            .map(|entry| Write::Append {
                journal: format!("history/{profile}"),
                entry: serde_json::to_vec(entry).unwrap(),
            })
            .collect();
        self.kept.borrow_mut().apply(batch).unwrap();
    }

    fn put(&self, collection: &str, key: &str) {
        let put = Write::Put {
            collection: collection.into(),
            key: key.into(),
            value: Vec::new(),
        };
        self.kept.borrow_mut().apply(vec![put]).unwrap();
    }

    /// The positions of the entries the history of `profile` holds.
    fn positions(&self, profile: &str) -> Vec<u64> {
        (self
            .read(&format!("history/{profile}"), 0, 100_000)
            .unwrap()
            .iter())
        .map(|entry| entry.position)
        .collect()
    }

    /// The keys of the records of `collection`.
    fn keys(&self, collection: &str) -> Vec<String> {
        (self.scan(collection, "", 1_000).unwrap().into_iter())
            .map(|record| record.key)
            .collect()
    }
}

/// A clock the test sets.
#[derive(Clone)]
struct Set(Arc<Mutex<WallClock>>);

impl Set {
    fn at(unix_ms: u64) -> Self {
        Self(Arc::new(Mutex::new(WallClock {
            unix_ms,
            synchronised: true,
        })))
    }

    fn move_to(&self, unix_ms: u64) {
        self.0.lock().unwrap().unix_ms = unix_ms;
    }
}

impl Clock for Set {
    fn read(&self) -> WallClock {
        *self.0.lock().unwrap()
    }
}

/// A node of `document` that keeps its state in `store`, with its simulated devices.
fn start(name: &str, document: &str, store: &Shared) -> Household {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("history-keeping")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(document, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    let node = Node::start_keeping(&folder, Box::new(store.clone()), &config, &plugins, None)
        .expect("the node starts");
    let output = plugins.output.borrow().clone().expect("an output");
    let surface = plugins.surface.borrow().clone().expect("a surface");
    Household {
        node,
        output,
        surface,
        plugins,
    }
}

/// A node of [`HOME`] over `store` whose clock says `now`, after the ticks that read it.
fn started_at(name: &str, document: &str, store: &Shared, now: u64) -> (Household, Set) {
    let mut home = start(name, document, store);
    let clock = Set::at(now);
    home.node.use_clock(Box::new(clock.clone()));
    (home, clock)
}

fn list(profile: &str) -> List {
    List {
        profile: profile.parse().unwrap(),
        from: None,
        to: None,
        after: None,
    }
}

/// The titles of the plays of `profile`'s history.
fn titles(node: &mut Node, profile: &str) -> Vec<String> {
    let listened = (node.history_list(&Caller::local(), &list(profile)))
        .expect("whoever uses this machine views every profile");
    (listened.plays.into_iter())
        .map(|play| play.title)
        .collect()
}

fn said(node: &mut Node, text: &str) -> usize {
    (node.take_log().iter())
        .filter(|line| line.contains(text))
        .count()
}

/// Two days of detail kept on 2026-12-03: the plays from before 2026-12-02 go at the first tick with the time, those of
/// 2026-12-02 a day later. A play without a date goes with the next play that has one. Mia's history, recorded before
/// profiles were named, is named at the start.
#[test]
fn history_older_than_the_household_keeps_goes_at_the_first_tick_and_a_day_later() {
    let store = Shared::default();
    store.append(
        "mia",
        &[
            play(1, Some("2026-11-30")),
            play(2, None),
            play(3, Some("2026-12-01")),
            play(4, Some("2026-12-02")),
            play(5, None),
            play(6, Some("2026-12-03")),
        ]
        .concat(),
    );
    let (mut home, clock) = started_at("daily", HOME, &store, NOON);
    assert_eq!(store.keys("history-profiles"), ["mia"]);

    home.node.advance(TICK);
    home.node.advance(TICK);
    assert_eq!(
        titles(&mut home.node, "mia"),
        ["Song 4", "Song 5", "Song 6"]
    );
    assert_eq!(
        said(
            &mut home.node,
            "history that started before 2026-12-02 was erased, as the household keeps it: 6 entries"
        ),
        1
    );

    clock.move_to(NOON + DAY_MS);
    home.node.advance(DAY);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 5", "Song 6"]);
    assert_eq!(
        store.keys("purge-owed"),
        Vec::<String>::new(),
        "retention does not purge"
    );
}

/// Plays without a date after the last play with one are kept, the next play with a date not being known; where the
/// entries a step reads end in such plays, the next step, which reads from them, keeps them with the play after them.
#[test]
fn plays_without_a_date_are_kept_until_the_next_play_with_one_goes() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2026-11-01")), play(2, None)].concat(),
    );
    let old: Vec<Json> = (10..509)
        .flat_map(|number| play(number, Some("2026-11-01")))
        .collect();
    store.append("leo", &old);
    store.append(
        "leo",
        &[
            play(600, None),
            play(601, None),
            play(602, Some("2026-12-03")),
        ]
        .concat(),
    );
    let (mut home, _) = started_at("undated", HOME, &store, NOON);
    for _ in 0..4 {
        home.node.advance(TICK);
    }
    assert_eq!(titles(&mut home.node, "mia"), ["Song 2"]);
    assert_eq!(
        titles(&mut home.node, "leo"),
        ["Song 600", "Song 601", "Song 602"]
    );
}

/// Without a period of detail, until the node makes totals, only the plays of the present date are kept.
#[test]
fn without_a_period_only_the_present_dates_plays_are_kept() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(3, Some("2026-12-02")), play(4, Some("2026-12-03"))].concat(),
    );
    let none = HOME.replace("detail: 2d", "detail: none");
    let (mut home, _) = started_at("none", &none, &store, NOON);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 4"]);
}

/// A step reads and erases at most a thousand entries, so a long history goes a step a tick.
#[test]
fn a_trim_erases_a_bounded_part_at_each_tick() {
    let store = Shared::default();
    let old: Vec<Json> = (1..=1_250)
        .flat_map(|number| play(number, Some("2026-11-01")))
        .collect();
    store.append("mia", &old);
    store.append("mia", &play(5_000, Some("2026-12-03")));
    let (mut home, _) = started_at("steps", HOME, &store, NOON);

    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(AT_ONCE + 1)));
    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(2 * AT_ONCE + 1)));
    home.node.advance(TICK);
    assert_eq!(store.positions("mia"), [2_501, 2_502]);
}

/// The history of a profile the configuration no longer has is trimmed too, and its name goes once it is empty; a
/// profile the configuration has keeps its name with an empty history, a private one that no station offers as well.
#[test]
fn the_name_of_a_history_goes_once_it_is_empty_and_its_profile_is_gone() {
    let store = Shared::default();
    store.append("ghost", &play(1, Some("2026-11-01")));
    store.put("history-profiles", "ghost");
    store.append("leo", &play(2, Some("2026-11-01")));
    store.append("nana", &play(3, Some("2026-11-01")));
    let (mut home, _) = started_at("ghost", HOME, &store, NOON);
    for _ in 0..6 {
        home.node.advance(TICK);
    }
    assert!(store.positions("ghost").is_empty());
    assert!(store.positions("leo").is_empty());
    assert!(store.positions("nana").is_empty());
    assert_eq!(store.keys("history-profiles"), ["leo", "nana"]);
}
