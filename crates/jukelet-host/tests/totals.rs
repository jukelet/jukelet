//! The totals of each profile's history and its day index (ADR 0017, F-STAT-3, NF-REL-2): the node folds its
//! histories at the start, every quarter of an hour and as it shuts down, a bounded step at a tick, and keeps the totals with the
//! record of how far they go in one batch, so that each entry counts once; `history.list` begins a period where the
//! day index says, with the same plays; a rebuild makes the totals again from the history.

mod common;

use common::*;
use jukelet_api::history::List;
use jukelet_core::history::{self as recorded, Day, Entry, Folded};
use jukelet_core::storage::{
    Entry as Stored, MemoryStore, Purge, Record, Store, StoreError, Write,
};
use jukelet_core::time::Date;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::history::fold::{Rebuild, Rebuilt, rebuild};
use jukelet_host::node::Node;
use serde_json::{Value as Json, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

/// Mia and Leo; the household's history is on.
const HOME: &str = r#"
schema: 1
household: { history: true }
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
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

const TICK: Duration = Duration::from_millis(20);
/// How often the node folds its histories while it runs.
const FOLD_EVERY: Duration = Duration::from_secs(15 * 60);

/// A store the test shares with the node: it reads what the node kept, and may have the store refuse the batches of the
/// fold.
#[derive(Clone, Default)]
struct Watched {
    kept: Rc<RefCell<MemoryStore>>,
    refusing: Rc<Cell<bool>>,
}

impl Store for Watched {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.kept.borrow().get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.kept.borrow().scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Stored>, StoreError> {
        self.kept.borrow().read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.kept.borrow().last(journal)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.kept.borrow_mut().purge()
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        let folds = |write: &Write| matches!(write, Write::Put { collection, .. } if collection == "history-folded");
        if self.refusing.get() && batch.iter().any(folds) {
            return Err(StoreError::Failed("the disk is full".into()));
        }
        self.kept.borrow_mut().apply(batch)
    }
}

impl Watched {
    /// Appends `entries` to the history of `profile`, as the recorder does.
    fn record(&self, profile: &str, entries: &[Json]) {
        let batch = (entries.iter())
            .map(|entry| Write::Append {
                journal: format!("history/{profile}"),
                entry: match entry {
                    Json::String(raw) => raw.as_bytes().to_vec(),
                    entry => serde_json::to_vec(entry).unwrap(),
                },
            })
            .collect();
        self.kept.borrow_mut().apply(batch).unwrap();
    }

    /// The record of the fold of `profile`'s history.
    fn folded(&self, profile: &str) -> Option<Folded> {
        let kept = self.get("history-folded", profile).unwrap()?;
        Some(serde_json::from_slice(&kept).unwrap())
    }

    /// The totals of `profile`'s history, by date.
    fn totals(&self, profile: &str) -> BTreeMap<Date, Day> {
        (self
            .scan(&format!("history-totals/{profile}"), "", 10_000)
            .unwrap())
        .into_iter()
        .map(|record| {
            (
                record.key.parse().unwrap(),
                serde_json::from_slice(&record.value).unwrap(),
            )
        })
        .collect()
    }

    /// The day index of `profile`'s history, as its keys and values.
    fn index(&self, profile: &str) -> Vec<(String, String)> {
        (self
            .scan(&format!("history-days/{profile}"), "", 10_000)
            .unwrap())
        .into_iter()
        .map(|record| (record.key, String::from_utf8(record.value).unwrap()))
        .collect()
    }

    /// The totals that a fold of the whole of `profile`'s history at once gives, with its record.
    fn folded_at_once(&self, profile: &str) -> (Folded, BTreeMap<Date, Day>) {
        let journal = format!("history/{profile}");
        let read = self.read(&journal, 1, usize::MAX).unwrap();
        let entries: Vec<(u64, Entry)> = (read.iter())
            .filter_map(|stored| {
                Some((stored.position, serde_json::from_slice(&stored.entry).ok()?))
            })
            .collect();
        let (mut folded, mut days) = (Folded::default(), BTreeMap::new());
        recorded::fold(
            &mut folded,
            &mut days,
            &entries,
            self.last(&journal).unwrap(),
        );
        (folded, days)
    }
}

fn session(number: u64) -> String {
    format!("ses_{number:0>26}")
}

fn started(number: u64, output: &str, date: Option<&str>) -> Json {
    let mut entry = json!({
        "version": 1,
        "session": session(number),
        "at": 1_796_299_200_000_u64 + number * 1_000,
        "confidence": "trusted",
        "entry": "started",
        "item": format!("itm_{:0>26}", number % 5),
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

fn ended(number: u64, heard_ms: u64) -> Json {
    json!({
        "version": 1,
        "session": session(number),
        "entry": "ended",
        "heard-ms": heard_ms,
        "finished": false,
    })
}

/// The plays `from` to `to`, each its start and its end, on the household date `date`.
fn plays(from: u64, to: u64, date: &str) -> Vec<Json> {
    (from..=to)
        .flat_map(|number| [started(number, "tab", Some(date)), ended(number, number)])
        .collect()
}

/// A quarter of an hour of running, and the ticks after it at which the node folds the histories of Leo, Mia and the
/// household, one a tick.
fn a_fold(node: &mut Node) {
    node.advance(FOLD_EVERY);
    for _ in 0..3 {
        node.advance(TICK);
    }
}

/// A node of [`HOME`] that keeps its state in `store`.
fn node_on(name: &str, store: &Watched) -> Node {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("totals")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(HOME, "home.yaml").unwrap();
    Node::start_keeping(
        &folder,
        Box::new(store.clone()),
        &config,
        &Simulators::default(),
        None,
    )
    .expect("the node starts")
}

/// The node folds at its start a step of a thousand entries, and a step at each tick until the history is folded;
/// then every quarter of an hour what was recorded since, and as it shuts down what was recorded after that. The totals are those
/// that a fold of the whole history at once gives.
#[test]
fn the_node_folds_at_its_start_every_quarter_of_an_hour_and_as_it_shuts_down() {
    let store = Watched::default();
    store.record("mia", &plays(1, 1_200, "2026-12-03"));
    store.record("leo", &plays(1, 3, "2026-12-03"));
    let mut node = node_on("schedule", &store);
    assert_eq!(store.folded("leo").map(|folded| folded.position), Some(6));
    assert_eq!(store.folded("mia"), None, "one history a tick");
    node.advance(TICK);
    assert_eq!(
        store.folded("mia").map(|folded| folded.position),
        Some(1_000)
    );
    node.advance(TICK);
    assert_eq!(
        store.folded("mia").map(|folded| folded.position),
        Some(2_000)
    );
    node.advance(TICK);
    assert_eq!(
        store.folded("mia").map(|folded| folded.position),
        Some(2_400)
    );
    let (whole, days) = store.folded_at_once("mia");
    assert_eq!(store.totals("mia"), days);
    assert_eq!(store.folded("mia"), Some(whole));
    assert_eq!(days[&"2026-12-03".parse().unwrap()].all.plays, 1_200);

    // What is recorded afterwards waits for the next fold.
    store.record("mia", &plays(1_201, 1_210, "2026-12-04"));
    node.advance(FOLD_EVERY - Duration::from_secs(60));
    for _ in 0..3 {
        node.advance(TICK);
    }
    assert_eq!(
        store.folded("mia").map(|folded| folded.position),
        Some(2_400)
    );
    node.advance(Duration::from_secs(60));
    for _ in 0..3 {
        node.advance(TICK);
    }
    assert_eq!(
        store.folded("mia").map(|folded| folded.position),
        Some(2_420)
    );
    // And what is recorded after that is folded as the node shuts down: here, a start whose end is not recorded yet.
    store.record("mia", &[started(1_211, "tab", Some("2026-12-04"))]);
    node.shut_down();
    let folded = store.folded("mia").unwrap();
    assert_eq!(folded.position, 2_421);
    assert_eq!(folded.open.len(), 1, "its end may come at the next start");
    let (_, days) = store.folded_at_once("mia");
    assert_eq!(store.totals("mia"), days);
    assert_eq!(
        store.index("mia"),
        [
            ("2026-12-03".to_owned(), "1".to_owned()),
            ("2026-12-04".to_owned(), "2401".to_owned())
        ]
    );
    assert!(node.take_log().iter().all(|line| !line.contains("total")));
}

/// A fold whose batch the store does not take changes nothing, and the log says so once; once the store takes it
/// again, the fold reads the same entries again, and each counts once.
#[test]
fn a_fold_the_store_did_not_keep_is_made_again_once() {
    let store = Watched::default();
    store.record("mia", &plays(1, 10, "2026-12-03"));
    let mut node = node_on("not-kept", &store);
    node.advance(TICK);
    let _ = node.take_log();
    store.record("mia", &plays(11, 20, "2026-12-03"));
    store.refusing.set(true);
    a_fold(&mut node);
    a_fold(&mut node);
    assert_eq!(store.folded("mia").map(|folded| folded.position), Some(20));
    let said = node.take_log();
    let failed: Vec<&String> = (said.iter())
        .filter(|line| line.contains("totals of the history of mia cannot be made now"))
        .collect();
    assert_eq!(failed.len(), 1, "{said:?}");
    assert!(failed[0].contains("the disk is full"), "{said:?}");

    store.refusing.set(false);
    a_fold(&mut node);
    assert_eq!(store.folded("mia").map(|folded| folded.position), Some(40));
    let (_, days) = store.folded_at_once("mia");
    assert_eq!(store.totals("mia"), days);
    assert_eq!(days[&"2026-12-03".parse().unwrap()].all.plays, 20);
    assert!(
        (node.take_log().iter())
            .any(|line| line == "the totals of the history of mia are made again")
    );
}

/// A record of the fold that cannot be read stops the fold of that history, which the log says once with what makes
/// the totals again, and no other; a rebuild makes them again, and the node goes on from it.
#[test]
fn an_unreadable_record_of_the_fold_waits_for_a_rebuild() {
    let store = Watched::default();
    store.record("mia", &plays(1, 3, "2026-12-03"));
    store.record("leo", &plays(1, 3, "2026-12-03"));
    (store.kept.borrow_mut())
        .apply(vec![Write::Put {
            collection: "history-folded".into(),
            key: "mia".into(),
            value: b"not a record".to_vec(),
        }])
        .unwrap();
    let mut node = node_on("unreadable", &store);
    node.advance(TICK);
    a_fold(&mut node);
    assert_eq!(store.folded("leo").map(|folded| folded.position), Some(6));
    let said = node.take_log();
    let stopped: Vec<&String> = (said.iter())
        .filter(|line| line.contains("jukeletd history rebuild"))
        .collect();
    assert_eq!(stopped.len(), 1, "{said:?}");
    assert!(
        stopped[0].starts_with("the record of the totals of mia cannot be read"),
        "{said:?}"
    );
    assert!(store.totals("mia").is_empty());

    let mut kept = store.clone();
    let rebuilt = rebuild(&mut kept, &"mia".parse().unwrap(), date("2026-12-04")).unwrap();
    let Rebuild::Made(rebuilt) = rebuilt else {
        panic!("the history holds plays: {rebuilt:?}");
    };
    assert_eq!(rebuilt.from, Some(date("2026-12-03")));
    store.record("mia", &plays(4, 4, "2026-12-03"));
    a_fold(&mut node);
    let (whole, days) = store.folded_at_once("mia");
    assert_eq!(store.totals("mia"), days);
    assert_eq!(store.folded("mia"), Some(whole));
}

/// `history.list` with a period that begins on a date begins where the day index says: a period late in a long
/// history is reached in one answer. Over a history whose dates go back and forth and that has plays without a date,
/// every period gives the plays, and counts the plays without a date, that a reading from the first entry gives.
#[test]
fn a_period_begins_where_the_day_index_says_with_the_same_plays() {
    let store = Watched::default();
    let mut entries = plays(1, 750, "2026-12-01");
    entries.extend(plays(751, 753, "2026-12-03"));
    store.record("mia", &entries);
    let mut node = node_on("index", &store);
    for _ in 0..3 {
        node.advance(TICK);
    }
    let late = List {
        profile: "mia".parse().unwrap(),
        from: Some("2026-12-03".into()),
        to: None,
        after: None,
    };
    let answer = node.history_list(&Caller::local(), &late).unwrap();
    let titles: Vec<&str> = answer
        .plays
        .iter()
        .map(|play| play.title.as_str())
        .collect();
    assert_eq!(titles, ["Song 751", "Song 752", "Song 753"]);
    assert_eq!(answer.more_after, None);

    // Dates back and forth, as a clock corrected backwards gives them, and plays without a date.
    let store = Watched::default();
    let dates = [
        Some("2026-12-02"),
        None,
        Some("2026-12-04"),
        Some("2026-12-01"),
        Some("2026-12-03"),
        None,
        Some("2026-12-02"),
        Some("2026-12-05"),
    ];
    let mut entries = Vec::new();
    let mut played = Vec::new();
    for (number, date) in (1..).zip(dates.iter().cycle().take(400)) {
        let output = if number % 3 == 0 { "kitchen" } else { "tab" };
        entries.push(started(number, output, *date));
        entries.push(ended(number, 10));
        played.push((format!("Song {number}"), *date));
    }
    store.record("mia", &entries);
    let mut node = node_on("index-mixed", &store);
    node.advance(TICK);
    // And plays after those the fold read, which the index does not know yet.
    store.record(
        "mia",
        &[
            started(401, "tab", Some("2026-12-02")),
            started(402, "tab", None),
        ],
    );
    played.push(("Song 401".into(), Some("2026-12-02")));
    played.push(("Song 402".into(), None));
    for from in [
        "2026-11-30",
        "2026-12-01",
        "2026-12-02",
        "2026-12-03",
        "2026-12-05",
        "2026-12-06",
    ] {
        for to in [None, Some("2026-12-03")] {
            if to.is_some_and(|to| to < from) {
                continue;
            }
            let mut query = List {
                profile: "mia".parse().unwrap(),
                from: Some(from.into()),
                to: to.map(Into::into),
                after: None,
            };
            let (mut titles, mut undated) = (Vec::new(), 0);
            loop {
                let answer = node.history_list(&Caller::local(), &query).unwrap();
                titles.extend(answer.plays.into_iter().map(|play| play.title));
                undated += answer.undated.unwrap_or(0);
                match answer.more_after {
                    Some(after) => query.after = Some(after),
                    None => break,
                }
            }
            let expected: Vec<String> = (played.iter())
                .filter(|(_, date)| {
                    date.is_some_and(|date| date >= from && to.is_none_or(|to| date <= to))
                })
                .map(|(title, _)| title.clone())
                .collect();
            assert_eq!(titles, expected, "from {from} to {to:?}");
            let without = played.iter().filter(|(_, date)| date.is_none()).count() as u64;
            assert_eq!(undated, without, "from {from} to {to:?}");
        }
    }
}

/// A rebuild makes the totals, the day index and the record of the fold as the node's fold makes them, of the days from
/// the first that the history holds on, and keeps the totals of earlier days, and of later days it holds no play of, as
/// they were; made again, it changes nothing.
#[test]
fn a_rebuild_makes_the_totals_of_the_days_the_history_holds() {
    let mut store = Watched::default();
    store.record("mia", &plays(1, 4, "2026-12-03"));
    store.record("mia", &plays(5, 6, "2026-12-04"));
    let profile = "mia".parse().unwrap();
    let old = Day {
        version: 1,
        all: recorded::Count {
            plays: 7,
            heard_ms: 7_000,
        },
        ..Day::default()
    };
    let wrong = Day {
        version: 1,
        all: recorded::Count {
            plays: 99,
            heard_ms: 0,
        },
        ..Day::default()
    };
    let put = |key: &str, day: &Day| Write::Put {
        collection: "history-totals/mia".into(),
        key: key.into(),
        value: serde_json::to_vec(day).unwrap(),
    };
    (store.kept.borrow_mut())
        .apply(vec![
            // A day whose plays retention erased, a day the history holds with other totals, and one it has no plays of.
            put("2026-11-01", &old),
            put("2026-12-03", &wrong),
            put("2026-12-05", &wrong),
            Write::Put {
                collection: "history-days/mia".into(),
                key: "2026-11-01".into(),
                value: b"1".to_vec(),
            },
        ])
        .unwrap();
    let rebuilt = rebuild(&mut store, &profile, date("2026-12-05")).unwrap();
    assert_eq!(
        rebuilt,
        Rebuild::Made(Rebuilt {
            entries: 12,
            unreadable: 0,
            present: date("2026-12-05"),
            from: Some(date("2026-12-03")),
            made: 2,
            kept: vec!["2026-11-01".into()],
            unheld: vec!["2026-12-05".into()],
        })
    );
    let (whole, mut days) = store.folded_at_once("mia");
    days.insert(date("2026-11-01"), old.clone());
    days.insert(date("2026-12-05"), wrong.clone());
    assert_eq!(store.totals("mia"), days);
    assert_eq!(store.folded("mia"), Some(whole));
    assert_eq!(
        store.index("mia"),
        [
            ("2026-12-03".to_owned(), "1".to_owned()),
            ("2026-12-04".to_owned(), "9".to_owned())
        ]
    );
    let kept = |store: &Watched| (store.totals("mia"), store.index("mia"), store.folded("mia"));
    let before = kept(&store);
    rebuild(&mut store, &profile, date("2026-12-05")).unwrap();
    assert_eq!(kept(&store), before, "a rebuild made again changes nothing");

    // A history with no play with a date keeps every total.
    let mut store = Watched::default();
    store.record(
        "leo",
        &[
            started(1, "tab", None),
            ended(1, 10),
            Json::String("not an entry".into()),
        ],
    );
    (store.kept.borrow_mut())
        .apply(vec![Write::Put {
            collection: "history-totals/leo".into(),
            key: "2026-11-01".into(),
            value: serde_json::to_vec(&old).unwrap(),
        }])
        .unwrap();
    let rebuilt = rebuild(&mut store, &"leo".parse().unwrap(), date("2026-12-05")).unwrap();
    assert_eq!(
        rebuilt,
        Rebuild::Made(Rebuilt {
            entries: 3,
            unreadable: 1,
            present: date("2026-12-05"),
            from: None,
            made: 0,
            kept: vec!["2026-11-01".into()],
            unheld: Vec::new(),
        })
    );
    assert_eq!(
        store.index("leo"),
        [("undated/00000000000000000001".to_owned(), String::new())]
    );
    assert_eq!(store.folded("leo").map(|folded| folded.position), Some(3));
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

/// Plays dated a year ahead, by a clock that ran ahead for a while, which the retention leaves at the beginning of the
/// journal, do not hide the days a rebuild is for: it makes the totals of every day from that of the first start dated
/// up to the present on, these ahead among them, also where they cannot be read, and keeps those of earlier days. After
/// a clock set back, the date of the household's last trim is the present. With none, and a clock set back before
/// every play, the rebuild is refused and writes nothing: the record of its fold would put plays it did not count
/// behind it, and the node would never count them.
#[test]
fn a_rebuild_passes_over_plays_dated_ahead_of_the_present() {
    let wrong = Day {
        version: 1,
        all: recorded::Count {
            plays: 99,
            heard_ms: 0,
        },
        ..Day::default()
    };
    let history = || {
        let store = Watched::default();
        store.record("mia", &plays(1, 2, "2027-12-01"));
        store.record("mia", &plays(3, 4, "2026-12-02"));
        store.record("mia", &plays(5, 6, "2026-12-03"));
        let put = |key: &str, value: Vec<u8>| Write::Put {
            collection: "history-totals/mia".into(),
            key: key.into(),
            value,
        };
        (store.kept.borrow_mut())
            .apply(vec![
                put("2026-11-30", serde_json::to_vec(&wrong).unwrap()),
                put("2026-12-02", b"not totals".to_vec()),
                put("2027-12-01", serde_json::to_vec(&wrong).unwrap()),
                Write::Put {
                    collection: "history-folded".into(),
                    key: "mia".into(),
                    value: b"not a record".to_vec(),
                },
            ])
            .unwrap();
        store
    };
    let profile = "mia".parse().unwrap();

    // The clock is set back a year, before the plays; with no trim, no date is known to be later.
    let mut store = history();
    let kept = |store: &Watched| {
        let records = |collection: &str| store.kept.borrow().scan(collection, "", 100).unwrap();
        let folded = store.get("history-folded", "mia").unwrap();
        (
            records("history-totals/mia"),
            records("history-days/mia"),
            folded,
        )
    };
    let before = kept(&store);
    let back = rebuild(&mut store, &profile, date("2025-12-04")).unwrap();
    assert_eq!(back, Rebuild::Behind(date("2026-12-02")));
    assert_eq!(kept(&store), before, "nothing is written");

    let mut store = history();
    let rebuilt = rebuild(&mut store, &profile, date("2026-12-04")).unwrap();
    let expected = Rebuilt {
        entries: 12,
        unreadable: 0,
        present: date("2026-12-04"),
        from: Some(date("2026-12-02")),
        made: 3,
        kept: vec!["2026-11-30".into()],
        unheld: Vec::new(),
    };
    assert_eq!(rebuilt, Rebuild::Made(expected.clone()));
    let (whole, mut days) = store.folded_at_once("mia");
    days.insert(date("2026-11-30"), wrong);
    assert_eq!(store.totals("mia"), days);
    assert_eq!(store.folded("mia"), Some(whole));

    // The clock set back again, after a trim of the household on the present date.
    (store.kept.borrow_mut())
        .apply(vec![Write::Put {
            collection: "history-trimmed".into(),
            key: "date".into(),
            value: b"2026-12-04".to_vec(),
        }])
        .unwrap();
    let before = (store.totals("mia"), store.index("mia"), store.folded("mia"));
    let again = rebuild(&mut store, &profile, date("2025-12-04")).unwrap();
    assert_eq!(again, Rebuild::Made(expected));
    let after = (store.totals("mia"), store.index("mia"), store.folded("mia"));
    assert_eq!(after, before);
}

/// A history deleted whole leaves its journal with no entry, no totals and no day index: a rebuild writes nothing for it,
/// and does not make a record of its fold again.
#[test]
fn a_rebuild_writes_nothing_for_a_history_that_holds_nothing() {
    let mut store = Watched::default();
    store.record("leo", &plays(1, 2, "2026-12-03"));
    (store.kept.borrow_mut())
        .apply(vec![Write::Erase {
            journal: "history/leo".into(),
            from: 0,
            before: 5,
        }])
        .unwrap();
    let rebuilt = rebuild(&mut store, &"leo".parse().unwrap(), date("2026-12-04")).unwrap();
    assert_eq!(rebuilt, Rebuild::Empty);
    assert_eq!(store.folded("leo"), None);
    assert_eq!(store.get("history-profiles", "leo").unwrap(), None);
}
