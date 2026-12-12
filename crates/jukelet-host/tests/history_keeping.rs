//! Keeping history only as long as the household says, and deleting it when a person asks (ADR 0017, ADR 0040,
//! F-STAT-5, NF-PRIV-1): the node trims each history at its first tick with a date and a day later, a bounded part
//! at each tick; `history.delete` deletes a period or a whole history in bounded parts, with the audit trail's entry,
//! the purge it owes and the replacement of the snapshots in each part's batch; the node purges once it is idle.

mod common;

use common::*;
use jukelet_api::audit::{Audited, Log as AuditLog, Who};
use jukelet_api::error::ErrorKind;
use jukelet_api::history::{Delete, Deleted, List};
use jukelet_core::storage::{Entry, MemoryStore, Purge, Record, Store, StoreError, Write};
use jukelet_host::caller::{Caller, Grants, Role};
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use serde_json::{Value as Json, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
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
const HOUR_MS: u64 = 3_600_000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const TICK: Duration = Duration::from_millis(100);
/// How many entries a step of trimming or a part of a deletion reads at most.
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

/// A store the test looks into while the node keeps it, which counts purges and holds them, says a size, or refuses
/// batches, as the test sets.
#[derive(Clone, Default)]
struct Shared {
    kept: Rc<RefCell<MemoryStore>>,
    purges: Rc<Cell<u32>>,
    held: Rc<Cell<bool>>,
    size: Rc<Cell<Option<u64>>>,
    refusing: Rc<Cell<bool>>,
    /// Why a purge fails, while one does, as for want of room on the disk.
    failing: Rc<RefCell<Option<String>>>,
    /// Whether the record of a purge under way was there when each purge began.
    begun: Rc<RefCell<Vec<bool>>>,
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
        if self.refusing.get() {
            return Err(StoreError::Failed("the card is full".into()));
        }
        self.kept.borrow_mut().apply(batch)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.purges.set(self.purges.get() + 1);
        let begun = self.get("purge-owed", "unfinished")?.is_some();
        self.begun.borrow_mut().push(begun);
        if let Some(why) = self.failing.borrow().clone() {
            return Err(StoreError::Failed(why));
        }
        match self.held.get() {
            true => Ok(Purge::Held),
            false => self.kept.borrow_mut().purge(),
        }
    }
    fn size(&self) -> Result<Option<u64>, StoreError> {
        Ok(self.size.get())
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

    fn put_value(&self, collection: &str, key: &str, value: &[u8]) {
        let put = Write::Put {
            collection: collection.into(),
            key: key.into(),
            value: value.to_vec(),
        };
        self.kept.borrow_mut().apply(vec![put]).unwrap();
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

    /// Whether the totals of every named history hold all of its entries.
    fn folded(&self) -> bool {
        self.keys("history-profiles").iter().all(|profile| {
            let last = self.positions(profile).last().copied();
            last.is_none() || folded_to(self, profile) == last
        })
    }
}

/// The node folds the histories into their totals a step a tick until they are up to date, which a trim waits for.
fn fold(home: &mut Household, store: &Shared) {
    for _ in 0..100 {
        if store.folded() {
            return;
        }
        home.node.advance(TICK);
    }
    panic!("the totals do not catch up with the histories");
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

    /// The clock of a board without a clock module as it starts: not synchronised, and set before any time the node
    /// kept.
    fn unsynchronised() -> Self {
        Self(Arc::new(Mutex::new(WallClock {
            unix_ms: 0,
            synchronised: false,
        })))
    }

    /// The clock synchronised, at `unix_ms`.
    fn synchronise(&self, unix_ms: u64) {
        *self.0.lock().unwrap() = WallClock {
            unix_ms,
            synchronised: true,
        };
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

fn delete(profile: &str, from: Option<&str>, to: Option<&str>, after: Option<u64>) -> Delete {
    Delete {
        profile: profile.parse().unwrap(),
        from: from.map(Into::into),
        to: to.map(Into::into),
        after,
    }
}

fn deleted(node: &mut Node, asked: &Delete) -> Deleted {
    node.history_delete(&Caller::local(), asked)
        .expect("whoever uses this machine deletes a history")
}

/// What the audit trail says of deletions of history.
fn deletions(node: &mut Node) -> Vec<(Who, Audited)> {
    let trail =
        (node.audit_log(&Caller::local(), &AuditLog::default())).expect("the trail is read");
    (trail.entries.into_iter())
        .filter(|entry| matches!(entry.what, Audited::HistoryDeleted { .. }))
        .map(|entry| (entry.who, entry.what))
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

/// A play dated after the present date, noted while the clock was ahead, counts as one without a date: it does not keep
/// the plays after it, and goes with the next play with a date.
#[test]
fn a_play_dated_ahead_does_not_keep_the_plays_after_it() {
    let store = Shared::default();
    store.append(
        "mia",
        &[
            play(1, Some("2027-06-01")),
            play(2, Some("2026-11-01")),
            play(3, Some("2026-12-03")),
        ]
        .concat(),
    );
    let (mut home, _) = started_at("ahead", HOME, &store, NOON);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 3"]);
}

/// A play dated ahead that only old plays follow goes with them: the trim does not stop at it.
#[test]
fn a_play_dated_ahead_that_old_plays_follow_goes_with_them() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2027-06-01")), play(2, Some("2026-11-01"))].concat(),
    );
    let (mut home, _) = started_at("ahead-then-old", HOME, &store, NOON);
    home.node.advance(TICK);
    assert!(store.positions("mia").is_empty());
}

/// A run of plays dated ahead, longer than a step of the trim reads, is never erased as old: the trim erases the old
/// plays before it and stops at it, and keeps it and the plays after it until its dates are past. A node that started
/// with its clock a year ahead noted these plays recently.
#[test]
fn a_long_run_of_plays_dated_ahead_is_not_erased_as_old() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-11-01")));
    let ahead: Vec<Json> = (2..=1_201)
        .flat_map(|number| play(number, Some("2027-12-03")))
        .collect();
    store.append("mia", &ahead);
    store.append("mia", &play(1_202, Some("2026-12-03")));
    let first_ahead = store.positions("mia")[2];
    let (mut home, _) = started_at("long-ahead", HOME, &store, NOON);
    for _ in 0..10 {
        home.node.advance(TICK);
    }
    let left = store.positions("mia");
    assert_eq!(left.len(), 2 * 1_201, "only the old play goes");
    assert_eq!(left[0], first_ahead, "the old play's start and end go");
}

/// The node trims again as soon as the household date changes, not a day of running later, so that `none` keeps the
/// present date's plays only.
#[test]
fn a_trim_begins_when_the_date_changes() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let none = HOME.replace("detail: 2d", "detail: none");
    let (mut home, clock) = started_at("next-date", &none, &store, NOON);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1"]);
    // Midnight in Warsaw, eleven hours later.
    runs(&mut home, &clock, NOON + 11 * 60 * 60 * 1_000, READ);
    assert!(titles(&mut home.node, "mia").is_empty());
}

/// A play recorded after the last fold of the day, as at 23:50 after the fold of 23:45, goes with the trim when the
/// date changes: the trim folds the histories before it begins, so that `none` keeps none of the day before.
#[test]
fn a_trim_at_the_date_change_takes_the_plays_since_the_last_fold() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let none = HOME.replace("detail: 2d", "detail: none");
    let (mut home, clock) = started_at("since-the-fold", &none, &store, NOON);
    home.node.advance(TICK);
    assert!(store.folded());
    // 23:50 in Warsaw, five minutes after a fold.
    clock.move_to(NOON + 10 * HOUR_MS + 50 * 60 * 1_000);
    store.append("mia", &play(2, Some("2026-12-03")));
    assert!(!store.folded());

    runs(&mut home, &clock, NOON + 11 * HOUR_MS, READ);
    assert!(store.folded(), "the trim due folds the histories first");
    // The fold finds it caught up at the next step, and the trim begins at the tick after it.
    home.node.advance(TICK);
    assert!(titles(&mut home.node, "mia").is_empty());
    let totals = store.get("history-totals/mia", "2026-12-03").unwrap();
    let totals: Json = serde_json::from_slice(&totals.expect("the day's totals")).unwrap();
    assert_eq!(totals["plays"], 2, "{totals}");
}

/// How often the node reads its clock.
const READ: Duration = Duration::from_secs(5);

/// The node runs for `run`, and its clock says `then` at the end; then a tick, in which a trim that began before ends.
fn runs(home: &mut Household, clock: &Set, then: u64, run: Duration) {
    clock.move_to(then);
    home.node.advance(run);
    home.node.advance(TICK);
}

/// A household date more than a day past the last trim's, beyond the days the node ran since, is used only once the
/// clock has kept to it for a day, moving as the node runs: a clock that stays ahead trims by its date a day later, and
/// one wrong but steady for hours erases nothing. The date of the last trim is kept in the store, so that a start holds
/// back a trim too.
#[test]
fn a_date_that_jumps_ahead_is_used_only_once_the_clock_keeps_to_it() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2026-12-02")), play(2, Some("2026-12-03"))].concat(),
    );
    let (mut home, clock) = started_at("jump", HOME, &store, NOON);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    assert_eq!(
        store.get("history-trimmed", "date").unwrap().as_deref(),
        Some(&b"2026-12-03"[..])
    );

    let later = NOON + 10 * DAY_MS;
    runs(&mut home, &clock, later, READ);
    assert_eq!(said(&mut home.node, "more than a day past 2026-12-03"), 1);
    runs(
        &mut home,
        &clock,
        later + 12 * HOUR_MS,
        Duration::from_secs(12 * 60 * 60),
    );
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    runs(
        &mut home,
        &clock,
        later + 23 * HOUR_MS,
        Duration::from_secs(11 * 60 * 60),
    );
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    runs(
        &mut home,
        &clock,
        later + DAY_MS + 60_000,
        Duration::from_secs(61 * 60),
    );
    assert!(titles(&mut home.node, "mia").is_empty());
    assert_eq!(
        store.get("history-trimmed", "date").unwrap().as_deref(),
        Some(&b"2026-12-14"[..])
    );

    // A start five days after the last trim's date holds back its trim for a day, as the node did not run between.
    drop(home);
    store.append("mia", &play(3, Some("2026-12-12")));
    let restart = later + 5 * DAY_MS;
    let (mut home, clock) = started_at("jump-start", HOME, &store, restart);
    home.node.advance(TICK);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 3"]);
    runs(
        &mut home,
        &clock,
        restart + 23 * HOUR_MS,
        Duration::from_secs(23 * 60 * 60),
    );
    assert_eq!(titles(&mut home.node, "mia"), ["Song 3"]);
    runs(
        &mut home,
        &clock,
        restart + DAY_MS + 60_000,
        Duration::from_secs(61 * 60),
    );
    assert!(titles(&mut home.node, "mia").is_empty());
}

/// A day of a board without a clock module, plugged in at `morning` and switched off at the plug `half_hours` half
/// hours later: it starts from the time it kept, unsynchronised, and a minute later the time service puts the time
/// right, a step forward over the night.
fn day_of_a_board(store: &Shared, name: &str, morning: u64, half_hours: u64) -> (Household, Set) {
    let mut home = start(name, HOME, store);
    let clock = Set::unsynchronised();
    home.node.use_clock(Box::new(clock.clone()));
    home.node.advance(READ);
    clock.synchronise(morning + 60_000);
    home.node.advance(Duration::from_secs(60));
    home.node.advance(TICK);
    half_hours_from(&mut home, &clock, morning + 60_000, 1..=half_hours);
    (home, clock)
}

/// Runs the node of `home` for the half hours `steps` from `from`, its clock moving with it.
fn half_hours_from(
    home: &mut Household,
    clock: &Set,
    from: u64,
    steps: std::ops::RangeInclusive<u64>,
) {
    for step in steps {
        runs(
            home,
            clock,
            from + step * HOUR_MS / 2,
            Duration::from_secs(30 * 60),
        );
    }
}

/// The date and the running time, in whole minutes, that the store keeps as counted towards a date that jumped ahead.
fn counted_towards(store: &Shared) -> Option<(String, u64)> {
    let record = String::from_utf8(store.get("history-trimmed", "waiting").unwrap()?).unwrap();
    let (date, seconds) = record.split_once(' ')?;
    Some((date.to_owned(), seconds.parse::<u64>().unwrap() / 60))
}

/// A store with two plays that a node trimmed on 2026-12-03, and that ran until the evening.
fn trimmed_on_the_third(name: &str) -> Shared {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2026-12-02")), play(2, Some("2026-12-03"))].concat(),
    );
    let (mut home, clock) = started_at(name, HOME, &store, NOON);
    home.node.advance(TICK);
    runs(
        &mut home,
        &clock,
        NOON + 8 * HOUR_MS,
        Duration::from_secs(8 * 60 * 60),
    );
    store
}

/// 08:00 UTC, 09:00 in Warsaw, on 2026-12-`day`.
fn morning(day: u64) -> u64 {
    NOON + (day - 3) * DAY_MS - 4 * HOUR_MS
}

/// A date that jumped ahead is confirmed by a day of running counted across starts and across the step forward with
/// which the time service puts right the time a board without a clock module starts from: a node on a plug switched
/// off every evening, after the household was away for two days, confirms it on the third day of ten hours. Each run
/// writes what it counted every hour, so that the plug loses only the part since.
#[test]
fn a_date_that_jumped_ahead_is_confirmed_over_days_of_some_hours() {
    let store = trimmed_on_the_third("plug");
    for (day, counted) in [(6, 600), (7, 1_201)] {
        drop(day_of_a_board(
            &store,
            &format!("plug-{day}"),
            morning(day),
            20,
        ));
        assert_eq!(
            counted_towards(&store),
            Some((format!("2026-12-0{day}"), counted))
        );
    }
    // 20 hours and a minute are counted: the day is made after three hours and 59 minutes.
    let (mut home, clock) = day_of_a_board(&store, "plug-8", morning(8), 7);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    half_hours_from(&mut home, &clock, morning(8) + 60_000, 8..=8);
    assert!(titles(&mut home.node, "mia").is_empty());
    assert_eq!(
        store.get("history-trimmed", "date").unwrap().as_deref(),
        Some(&b"2026-12-08"[..])
    );
    assert_eq!(counted_towards(&store), None);
}

/// A day on which the board's clock is never synchronised counts nothing towards a date that jumped ahead, and takes
/// away nothing that was counted: its time is the kept one moved on by running time.
#[test]
fn a_time_never_synchronised_counts_nothing() {
    let store = trimmed_on_the_third("offline");
    drop(day_of_a_board(&store, "offline-6", morning(6), 20));
    assert_eq!(
        counted_towards(&store),
        Some(("2026-12-06".to_owned(), 600))
    );
    let mut home = start("offline-7", HOME, &store);
    let clock = Set::unsynchronised();
    home.node.use_clock(Box::new(clock.clone()));
    home.node.advance(READ);
    clock.move_to(0);
    half_hours_from(&mut home, &clock, 0, 1..=20);
    home.node.shut_down();
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    assert_eq!(
        counted_towards(&store),
        Some(("2026-12-06".to_owned(), 600))
    );
}

/// A household that uses the node at weekends only confirms a date that jumped ahead on its second weekend, with a
/// clock that is right as the node starts: the days between are the calendar moving on while the node was off.
#[test]
fn a_date_that_jumped_ahead_is_confirmed_over_weekends() {
    let store = trimmed_on_the_third("weekends");
    for day in [5, 6, 12] {
        let (mut home, clock) = started_at(&format!("weekends-{day}"), HOME, &store, morning(day));
        runs(&mut home, &clock, morning(day), READ);
        half_hours_from(&mut home, &clock, morning(day), 1..=14);
    }
    assert_eq!(
        counted_towards(&store),
        Some(("2026-12-12".to_owned(), 1_260))
    );
    let (mut home, clock) = started_at("weekends-13", HOME, &store, morning(13));
    runs(&mut home, &clock, morning(13), READ);
    half_hours_from(&mut home, &clock, morning(13), 1..=5);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    half_hours_from(&mut home, &clock, morning(13), 6..=6);
    assert!(titles(&mut home.node, "mia").is_empty());
}

/// A time server a year ahead for 20 hours erases nothing, and what was counted towards its date goes once the clock
/// is put right: the node holds its time ahead until the clock catches up, which shows that date was wrong. A second
/// time server two years ahead then needs a day of its own, and what a run counted is kept when the node stops.
#[test]
fn a_time_server_ahead_for_hours_erases_nothing_and_is_forgotten() {
    let store = trimmed_on_the_third("year-ahead");
    let ahead = NOON + 365 * DAY_MS;
    let (mut home, clock) = started_at("year-ahead-run", HOME, &store, ahead);
    runs(&mut home, &clock, ahead, READ);
    half_hours_from(&mut home, &clock, ahead, 1..=41);
    assert_eq!(
        counted_towards(&store),
        Some(("2027-12-04".to_owned(), 1_200))
    );
    home.node.shut_down();
    assert_eq!(
        counted_towards(&store),
        Some(("2027-12-04".to_owned(), 1_230))
    );
    drop(home);

    // Put right at the next start: the node holds its time, and the count goes.
    let right = NOON + DAY_MS;
    let (mut home, clock) = started_at("year-ahead-right", HOME, &store, right);
    runs(&mut home, &clock, right, READ);
    assert_eq!(counted_towards(&store), None);
    assert_eq!(said(&mut home.node, "after 1230 min"), 1);
    for half_day in 1..=4 {
        runs(
            &mut home,
            &clock,
            right + half_day * 12 * HOUR_MS,
            Duration::from_secs(12 * 60 * 60),
        );
    }
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    assert_eq!(counted_towards(&store), None);

    // Two years ahead: the trusted time steps forward from the one held, and counts anew.
    let further = NOON + 730 * DAY_MS;
    runs(&mut home, &clock, further, READ);
    half_hours_from(&mut home, &clock, further, 1..=40);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    let (date, minutes) = counted_towards(&store).unwrap();
    assert!(date.starts_with("2028-12-"), "{date}");
    assert_eq!(minutes, 1_140);
}

/// A trusted time that steps forward from a trusted one while the node waits for a date, as a second wrong time server,
/// counts anew: what was counted towards the first date says nothing of the second.
#[test]
fn a_trusted_time_that_steps_forward_counts_anew() {
    let store = trimmed_on_the_third("steps");
    let ahead = NOON + 365 * DAY_MS;
    let (mut home, clock) = started_at("steps-run", HOME, &store, ahead);
    runs(&mut home, &clock, ahead, READ);
    half_hours_from(&mut home, &clock, ahead, 1..=40);
    assert_eq!(
        counted_towards(&store),
        Some(("2027-12-04".to_owned(), 1_200))
    );
    let further = NOON + 730 * DAY_MS;
    half_hours_from(&mut home, &clock, further, 1..=8);
    assert_eq!(said(&mut home.node, "stepped forward by"), 1);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    let (date, minutes) = counted_towards(&store).unwrap();
    assert!(date.starts_with("2028-12-"), "{date}");
    assert_eq!(minutes, 180);
}

/// A trusted date earlier than the latest one counted, as a clock put right gives, begins the count again.
#[test]
fn a_trusted_date_that_went_back_begins_the_count_again() {
    let store = trimmed_on_the_third("back");
    store.put_value("history-trimmed", "waiting", b"2026-12-09 72000");
    let now = morning(6);
    let (mut home, clock) = started_at("back-run", HOME, &store, now);
    runs(&mut home, &clock, now, READ);
    assert_eq!(counted_towards(&store), None);
    assert_eq!(
        said(&mut home.node, "went back from 2026-12-09 to 2026-12-06"),
        1
    );
    half_hours_from(&mut home, &clock, now, 1..=10);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    assert_eq!(
        counted_towards(&store),
        Some(("2026-12-06".to_owned(), 300))
    );
}

/// A trusted clock that jumps ten years ahead and back erases nothing. The node's time never goes back: it holds the
/// time ahead until the clock catches up, and a time that does not move as the node runs confirms no date.
#[test]
fn a_clock_that_jumps_ahead_and_back_erases_nothing() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2026-12-02")), play(2, Some("2026-12-03"))].concat(),
    );
    let (mut home, clock) = started_at("jump-back", HOME, &store, NOON);
    home.node.advance(TICK);
    let ahead = NOON + 3_650 * DAY_MS;
    runs(&mut home, &clock, ahead, READ);
    runs(
        &mut home,
        &clock,
        ahead + 30 * 60 * 1_000,
        Duration::from_secs(30 * 60),
    );
    runs(&mut home, &clock, NOON + 31 * 60 * 1_000, READ);
    for half_day in 1..=3 {
        runs(
            &mut home,
            &clock,
            NOON + 31 * 60 * 1_000 + half_day * 12 * HOUR_MS,
            Duration::from_secs(12 * 60 * 60),
        );
    }
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1", "Song 2"]);
    assert_eq!(said(&mut home.node, "more than a day past 2026-12-03"), 1);
}

/// A period of detail lengthened while a trim is under way keeps what it keeps from the next step on.
#[test]
fn a_period_lengthened_during_a_trim_stops_it() {
    let store = Shared::default();
    let old: Vec<Json> = (1..=1_250)
        .flat_map(|number| play(number, Some("2026-11-01")))
        .collect();
    store.append("mia", &old);
    let (mut home, _) = started_at("lengthened", HOME, &store, NOON);
    fold(&mut home, &store);
    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(AT_ONCE + 1)));
    let longer = parse(&HOME.replace("detail: 2d", "detail: 100d"), "home.yaml").unwrap();
    home.node
        .apply(&longer, &home.plugins)
        .expect("the configuration is taken");
    home.node.advance(TICK);
    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(AT_ONCE + 1)));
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

/// Without a period of detail, only the totals are kept, and the plays of the present date until the next trim.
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
    assert_eq!(
        store.keys("history-totals/mia"),
        ["2026-12-02", "2026-12-03"]
    );
}

/// A trim waits until the fold has read the histories, so that each play counts in the totals before it goes, and then
/// begins; a fold that begins while a trim is under way waits for it, so that a tick makes one step of either.
#[test]
fn a_trim_begins_once_the_totals_hold_the_history() {
    let store = Shared::default();
    let old: Vec<Json> = (1..=1_250)
        .flat_map(|number| play(number, Some("2026-11-01")))
        .collect();
    store.append("mia", &old);
    let (mut home, _) = started_at("fold-first", HOME, &store, NOON);
    assert_eq!(
        folded_to(&store, "mia"),
        Some(AT_ONCE),
        "the start folds a step"
    );
    home.node.advance(TICK);
    assert_eq!(folded_to(&store, "mia"), Some(2 * AT_ONCE));
    assert_eq!(store.positions("mia").first(), Some(&1), "no trim yet");
    home.node.advance(TICK);
    assert_eq!(folded_to(&store, "mia"), Some(2_500));
    assert_eq!(store.positions("mia").first(), Some(&1));
    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(AT_ONCE + 1)));
    assert_eq!(store.keys("history-totals/mia"), ["2026-11-01"]);
}

/// The position of the last entry of `profile`'s history the totals hold.
fn folded_to(store: &Shared, profile: &str) -> Option<u64> {
    let record = store.get("history-folded", profile).unwrap()?;
    serde_json::from_slice::<Json>(&record).unwrap()["position"].as_u64()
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
    fold(&mut home, &store);

    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(AT_ONCE + 1)));
    home.node.advance(TICK);
    assert_eq!(store.positions("mia").first(), Some(&(2 * AT_ONCE + 1)));
    home.node.advance(TICK);
    assert_eq!(store.positions("mia"), [2_501, 2_502]);
}

/// The history of a profile the configuration no longer has is trimmed too, and its name goes once it is empty, of
/// its plays and of their totals; a profile the configuration has keeps its name with an empty history, a private one
/// that no station offers as well.
#[test]
fn the_name_of_a_history_goes_once_it_is_empty_and_its_profile_is_gone() {
    let store = Shared::default();
    store.append("ghost", &play(1, Some("2026-11-01")));
    store.put("history-profiles", "ghost");
    store.append("leo", &play(2, Some("2026-11-01")));
    store.append("nana", &play(3, Some("2026-11-01")));
    let month = HOME.replace("detail: 2d", "detail: 2d, totals: 30d");
    let (mut home, _) = started_at("ghost", &month, &store, NOON);
    for _ in 0..6 {
        home.node.advance(TICK);
    }
    assert!(store.positions("ghost").is_empty());
    assert!(store.positions("leo").is_empty());
    assert!(store.positions("nana").is_empty());
    for profile in ["ghost", "leo", "nana"] {
        assert!(store.keys(&format!("history-totals/{profile}")).is_empty());
        assert!(store.keys(&format!("history-days/{profile}")).is_empty());
    }
    assert_eq!(store.keys("history-profiles"), ["leo", "nana"]);
    assert_eq!(store.keys("history-folded"), ["leo", "nana"]);
}

/// The name of a history whose profile is gone stays while totals of it are kept: a play dated ahead that an old play
/// follows goes with it, and the totals of both days stay, as the household keeps them, until the history is deleted.
#[test]
fn the_name_of_a_history_stays_while_its_totals_are_kept() {
    let store = Shared::default();
    store.append(
        "ghost",
        &[play(1, Some("2027-06-01")), play(2, Some("2026-11-01"))].concat(),
    );
    store.put("history-profiles", "ghost");
    let (mut home, _) = started_at("ghost-ahead", HOME, &store, NOON);
    for _ in 0..4 {
        home.node.advance(TICK);
    }
    assert!(store.positions("ghost").is_empty());
    assert_eq!(
        store.keys("history-totals/ghost"),
        ["2026-11-01", "2027-06-01"]
    );
    assert_eq!(
        store.keys("history-days/ghost"),
        ["2026-11-01", "2027-06-01"],
        "the day index of a date goes with its totals"
    );
    assert!(
        store
            .keys("history-profiles")
            .contains(&"ghost".to_string())
    );

    let answer = deleted(&mut home.node, &delete("ghost", None, None, None));
    assert_eq!(
        answer,
        Deleted {
            entries: 0,
            days: Some(2),
            more_after: None
        }
    );
    assert!(
        !store
            .keys("history-profiles")
            .contains(&"ghost".to_string())
    );
    assert!(store.keys("history-totals/ghost").is_empty());
    assert!(store.keys("history-days/ghost").is_empty());
    assert!(store.get("history-folded", "ghost").unwrap().is_none());
    assert_eq!(store.keys("purge-owed"), ["history"]);
}

/// A whole history goes in one part, with its totals, its day index, the record of its fold and its name; the trail
/// says who deleted it, and the batch owes a purge and new snapshots. The node purges once no key moved and nothing
/// sounded for 30 s, and the record of the purge goes.
#[test]
fn a_whole_history_goes_with_its_name_and_owes_a_purge_and_new_snapshots() {
    let store = Shared::default();
    store.append(
        "mia",
        &[play(1, Some("2026-12-02")), play(2, Some("2026-12-03"))].concat(),
    );
    let mut home = start("whole", HOME, &store);
    assert_eq!(
        store.keys("history-totals/mia"),
        ["2026-12-02", "2026-12-03"]
    );
    let answer = deleted(&mut home.node, &delete("mia", None, None, None));
    assert_eq!(
        answer,
        Deleted {
            entries: 4,
            days: Some(2),
            more_after: None
        }
    );
    assert!(titles(&mut home.node, "mia").is_empty());
    assert!(store.keys("history-profiles").is_empty());
    for collection in ["history-totals/mia", "history-days/mia"] {
        assert!(store.keys(collection).is_empty(), "{collection}");
    }
    assert!(store.get("history-folded", "mia").unwrap().is_none());
    assert_eq!(store.keys("purge-owed"), ["history"]);
    let snapshots = store.keys("snapshots-owed");
    assert!(
        snapshots.len() == 1 && snapshots[0].starts_with("evt_"),
        "{snapshots:?}"
    );
    assert_eq!(
        deletions(&mut home.node),
        [(
            Who::Local,
            Audited::HistoryDeleted {
                profile: "mia".parse().unwrap(),
                from: None,
                to: None
            }
        )]
    );

    home.node.advance(Duration::from_secs(29));
    assert_eq!(store.purges.get(), 0, "not before 30 s");
    home.node.advance(Duration::from_secs(2));
    assert_eq!(store.purges.get(), 1);
    assert!(store.keys("purge-owed").is_empty());
    assert_eq!(
        said(&mut home.node, "what was deleted of the history is purged"),
        1
    );
    home.node.advance(Duration::from_secs(60));
    assert_eq!(store.purges.get(), 1, "nothing more is owed");
}

/// The history of a profile the configuration no longer has may be deleted on the node's machine, also one recorded
/// before profiles were named, and so may a private profile's that no station offers; a profile that never had a
/// history is one the household does not have.
#[test]
fn the_history_of_a_profile_no_longer_configured_may_be_deleted() {
    let store = Shared::default();
    store.append("ghost", &play(1, Some("2026-12-03")));
    store.append("nana", &play(2, Some("2026-12-03")));
    let mut home = start("ghost-deleted", HOME, &store);
    let answer = deleted(&mut home.node, &delete("ghost", None, None, None));
    assert_eq!(answer.entries, 2);
    assert!(store.positions("ghost").is_empty());
    let answer = deleted(&mut home.node, &delete("nana", None, None, None));
    assert_eq!(answer.entries, 2);
    assert!(store.positions("nana").is_empty());
    let never = home
        .node
        .history_delete(&Caller::local(), &delete("nobody", None, None, None));
    assert_eq!(
        never.expect_err("refused").reason.as_deref(),
        Some("no-such-profile")
    );
}

/// A long history goes in parts of a thousand entries, each with its own record for the snapshots; the trail has one
/// entry for the deletion.
#[test]
fn a_long_history_goes_in_parts() {
    let store = Shared::default();
    let plays: Vec<Json> = (1..=1_250)
        .flat_map(|number| play(number, Some("2026-12-01")))
        .collect();
    store.append("mia", &plays);
    let mut home = start("parts", HOME, &store);
    let mut asked = delete("mia", None, None, None);
    let mut parts = Vec::new();
    loop {
        let part = deleted(&mut home.node, &asked);
        parts.push(part.entries);
        match part.more_after {
            Some(after) => asked.after = Some(after),
            None => break,
        }
    }
    assert_eq!(parts, [1_000, 1_000, 500]);
    assert!(store.positions("mia").is_empty());
    assert_eq!(store.keys("snapshots-owed").len(), 3);
    assert_eq!(deletions(&mut home.node).len(), 1);
}

/// A period takes the plays that started in it, starts and ends, also an end that comes after a later play; a play
/// without a date is in no period.
#[test]
fn a_period_goes_with_the_ends_of_its_plays() {
    let store = Shared::default();
    store.append(
        "mia",
        &[
            play(1, Some("2026-12-01")).to_vec(),
            vec![started(2, "kitchen", Some("2026-12-02"))],
            play(3, Some("2026-12-03")).to_vec(),
            vec![ended(2)],
            play(5, None).to_vec(),
        ]
        .concat(),
    );
    let mut home = start("period", HOME, &store);
    let answer = deleted(
        &mut home.node,
        &delete("mia", Some("2026-12-02"), Some("2026-12-02"), None),
    );
    assert_eq!(answer.entries, 2);
    assert_eq!(
        titles(&mut home.node, "mia"),
        ["Song 1", "Song 3", "Song 5"]
    );
    deleted(
        &mut home.node,
        &delete("mia", Some("2026-12-01"), None, None),
    );
    assert_eq!(titles(&mut home.node, "mia"), ["Song 5"]);
    assert_eq!(
        store.keys("history-profiles"),
        ["mia"],
        "the history is not gone whole"
    );
}

/// A caller without the permission to edit rules and correct progress and counters is refused, also one that may view
/// every profile; a caller narrowed as for a token is refused, as a deletion cannot be undone. Both are refused alike
/// for any profile, a private one, one taken out of the configuration and one the household never had, so that the
/// answer tells nothing of which profiles have a history. A member is answered for a profile it may not act as, a
/// private one of someone else's or one taken out of the configuration, as for one the household does not have. So is
/// a reversed period. Nothing is deleted or written to the trail.
#[test]
fn a_deletion_is_refused_to_whom_may_not_make_it() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    store.append("nana", &play(2, Some("2026-12-03")));
    store.append("ghost", &play(3, Some("2026-12-03")));
    let mut home = start("refused", HOME, &store);
    let sees_leo = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        BTreeSet::from(["leo".parse().unwrap()]),
    )
    .unwrap();
    // Fails closed: seeing every profile is not enough to delete one's history.
    let sees_all = Caller::local().within(&Grants {
        see_profiles: jukelet_host::caller::Access::Every,
        ..Grants::none()
    });
    let guest = Caller::user("cat", Role::Guest, None, BTreeSet::new(), BTreeSet::new()).unwrap();
    let narrowed = Caller::local().within(&Grants::every());
    let local = Caller::local();
    let mut refused = vec![(&local, delete("nobody", None, None, None))];
    for profile in ["mia", "nana", "ghost", "nobody"] {
        refused.push((&sees_all, delete(profile, None, None, None)));
        refused.push((&guest, delete(profile, None, None, None)));
        refused.push((&narrowed, delete(profile, None, None, None)));
    }
    for profile in ["mia", "nana", "ghost", "nobody"] {
        refused.push((&sees_leo, delete(profile, None, None, None)));
    }
    refused.push((
        &local,
        delete("mia", Some("2026-12-03"), Some("2026-12-01"), None),
    ));
    let reasons: Vec<(ErrorKind, Option<String>)> = (refused.iter())
        .map(|(caller, asked)| {
            let error = home
                .node
                .history_delete(caller, asked)
                .expect_err("refused");
            (error.kind, error.reason)
        })
        .collect();
    let mut expected = vec![(ErrorKind::Validation, Some("no-such-profile".to_owned()))];
    for _ in 0..4 {
        expected.push((ErrorKind::Permission, Some("rule-editing-needed".into())));
        expected.push((ErrorKind::Permission, Some("rule-editing-needed".into())));
        expected.push((ErrorKind::Permission, Some("confirmation-needed".into())));
    }
    for _ in 0..4 {
        expected.push((ErrorKind::Validation, Some("no-such-profile".into())));
    }
    expected.push((ErrorKind::Validation, Some("not-a-period".into())));
    assert_eq!(reasons, expected);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1"]);
    assert!(deletions(&mut home.node).is_empty());
}

/// A member deletes the history of a profile whose history it may view, and of a private profile of its own, which it
/// may not view as someone else's; the trail names the member.
#[test]
fn a_member_deletes_a_history_it_may_view_or_of_its_own_profile() {
    let store = Shared::default();
    store.append("leo", &play(1, Some("2026-12-03")));
    store.append("nana", &play(2, Some("2026-12-03")));
    let mut home = start("member", HOME, &store);
    let member = Caller::user(
        "bob",
        Role::Member,
        None,
        BTreeSet::from(["nana".parse().unwrap()]),
        BTreeSet::from(["leo".parse().unwrap()]),
    )
    .unwrap();
    for profile in ["leo", "nana"] {
        let answer = (home.node)
            .history_delete(&member, &delete(profile, None, None, None))
            .expect("a member deletes");
        assert_eq!(answer.entries, 2, "{profile}");
        assert!(store.positions(profile).is_empty(), "{profile}");
    }
    let trail = deletions(&mut home.node);
    assert_eq!(trail.len(), 2);
    let bob = Who::User {
        name: "bob".into(),
        token: None,
    };
    assert!(trail.iter().all(|(who, _)| *who == bob));
}

/// A signed-in administrator, not on the node's machine, may delete a history, and the trail names them.
#[test]
fn an_administrator_deletes_a_history_from_elsewhere() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let mut home = start("administrator", HOME, &store);
    let administrator = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let answer = (home.node)
        .history_delete(&administrator, &delete("mia", None, None, None))
        .expect("an administrator deletes");
    assert_eq!(answer.entries, 2);
    assert!(store.positions("mia").is_empty());
    let trail = deletions(&mut home.node);
    assert_eq!(trail.len(), 1);
    assert_eq!(
        trail[0].0,
        Who::User {
            name: "ada".into(),
            token: None,
        }
    );
}

/// Every part of a deletion is in the audit trail but one that goes on from the part the node made last, for the same
/// caller, profile and period, after the position it answered: a part asked after a position of the caller's own
/// choosing, by another caller, or after a part of something else, is audited anew, so that no deletion goes unsaid.
#[test]
fn every_part_is_audited_but_one_that_goes_on_from_an_audited_part() {
    let store = Shared::default();
    let plays = |numbers: std::ops::RangeInclusive<u64>| -> Vec<Json> {
        (numbers)
            .flat_map(|number| play(number, Some("2026-12-01")))
            .collect()
    };
    store.append("mia", &plays(1..=1_250));
    let mut home = start("audited-parts", HOME, &store);
    let first = deleted(&mut home.node, &delete("mia", None, None, Some(0)));
    assert_eq!(
        deletions(&mut home.node).len(),
        1,
        "after a position the caller chose"
    );
    let second = deleted(&mut home.node, &delete("mia", None, None, first.more_after));
    assert_eq!(deletions(&mut home.node).len(), 1, "goes on from the first");
    assert!(second.more_after.is_some());
    let administrator = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    (home.node)
        .history_delete(
            &administrator,
            &delete("mia", None, None, second.more_after),
        )
        .expect("an administrator deletes");
    assert_eq!(deletions(&mut home.node).len(), 2, "another caller");
    assert!(store.positions("mia").is_empty());

    store.append("mia", &plays(2_000..=2_001));
    deleted(&mut home.node, &delete("mia", None, None, Some(0)));
    store.append("mia", &plays(2_002..=2_003));
    deleted(&mut home.node, &delete("mia", None, None, Some(0)));
    store.append("mia", &plays(2_004..=2_005));
    deleted(
        &mut home.node,
        &delete("mia", Some("2026-12-01"), Some("2026-12-01"), Some(0)),
    );
    assert_eq!(
        deletions(&mut home.node).len(),
        5,
        "each asked after 0 again"
    );
    assert!(store.positions("mia").is_empty());
}

/// A part asked more than a minute after the part it goes on from is audited anew: a deletion left half-way and taken up
/// later is said again in the trail, with what was recorded since.
#[test]
fn a_part_asked_a_minute_after_the_last_is_audited_anew() {
    let store = Shared::default();
    let plays: Vec<Json> = (1..=1_600).flat_map(|number| play(number, None)).collect();
    store.append("mia", &plays);
    let mut home = start("audited-later", HOME, &store);
    let first = deleted(&mut home.node, &delete("mia", None, None, None));
    home.node.advance(Duration::from_secs(59));
    let second = deleted(&mut home.node, &delete("mia", None, None, first.more_after));
    assert_eq!(deletions(&mut home.node).len(), 1, "within a minute");
    home.node.advance(Duration::from_secs(61));
    let third = deleted(
        &mut home.node,
        &delete("mia", None, None, second.more_after),
    );
    assert_eq!(
        deletions(&mut home.node).len(),
        2,
        "more than a minute later"
    );
    assert!(third.more_after.is_some());
}

/// A deletion whose batch the store does not take is not made, and the trail does not say it was.
#[test]
fn a_deletion_the_store_does_not_take_is_not_made() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let mut home = start("not-kept", HOME, &store);
    store.refusing.set(true);
    let error = (home
        .node
        .history_delete(&Caller::local(), &delete("mia", None, None, None)))
    .expect_err("not kept");
    assert_eq!(error.kind, ErrorKind::Unavailable);
    store.refusing.set(false);
    assert_eq!(titles(&mut home.node, "mia"), ["Song 1"]);
    assert!(deletions(&mut home.node).is_empty());
    assert!(store.keys("purge-owed").is_empty());
}

/// A purge another program holds is tried again an hour later, not before, and the log says it once.
#[test]
fn a_held_purge_is_tried_again_an_hour_later() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let mut home = start("held", HOME, &store);
    store.held.set(true);
    deleted(&mut home.node, &delete("mia", None, None, None));
    home.node.advance(Duration::from_secs(31));
    assert_eq!(store.purges.get(), 1);
    home.node.advance(Duration::from_secs(30 * 60));
    assert_eq!(store.purges.get(), 1, "not before an hour");
    home.node.advance(Duration::from_secs(31 * 60));
    assert_eq!(store.purges.get(), 2);
    assert_eq!(said(&mut home.node, "was held by another program"), 1);
    store.held.set(false);
    home.node.advance(Duration::from_secs(61 * 60));
    assert_eq!(store.purges.get(), 3);
    assert!(store.keys("purge-owed").is_empty());
}

/// A database too large to purge while the node runs is purged at the next start, before the node takes presses.
#[test]
fn a_large_database_is_purged_at_the_next_start() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    store.size.set(Some(300 * 1024 * 1024));
    let mut home = start("large", HOME, &store);
    deleted(&mut home.node, &delete("mia", None, None, None));
    home.node.advance(Duration::from_secs(31));
    home.node.advance(Duration::from_secs(31));
    assert_eq!(store.purges.get(), 0, "not while the node runs");
    assert_eq!(said(&mut home.node, "purged at the next start"), 1);
    assert_eq!(
        (home.node.overview(&Caller::local()).unwrap().purge_owed).map(|owed| owed.waiting),
        Some(
            "the next start, as the state database is 300 MiB, larger than the node purges while it runs".into()
        )
    );

    drop(home);
    let _again = start("large-again", HOME, &store);
    assert_eq!(store.purges.get(), 1);
    assert!(store.keys("purge-owed").is_empty());
}

/// A purge that fails, as for want of room on the disk, is tried again an hour later, and `node.overview` says what it
/// waits for until it is made; the record of a purge under way is written before each purge and taken away after it.
#[test]
fn a_purge_without_room_waits_and_says_so() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    let mut home = start("no-room", HOME, &store);
    *store.failing.borrow_mut() =
        Some("the disk has 0.1 MB free, and the purge needs 20.4 MB".into());
    deleted(&mut home.node, &delete("mia", None, None, None));
    let waiting = |home: &mut Household| {
        (home.node.overview(&Caller::local()).unwrap().purge_owed).map(|owed| owed.waiting)
    };
    assert_eq!(
        waiting(&mut home).as_deref(),
        Some("nothing playing and no key pressed for 30 s")
    );
    home.node.advance(Duration::from_secs(31));
    assert_eq!(store.purges.get(), 1);
    assert_eq!(
        waiting(&mut home).as_deref(),
        Some("an hour, as it failed: the disk has 0.1 MB free, and the purge needs 20.4 MB")
    );
    assert_eq!(said(&mut home.node, "the disk has 0.1 MB free"), 1);
    *store.failing.borrow_mut() = None;
    home.node.advance(Duration::from_secs(61 * 60));
    assert_eq!(store.purges.get(), 2);
    assert_eq!(waiting(&mut home), None);
    assert_eq!(*store.begun.borrow(), [true, true]);
    assert!(store.keys("purge-owed").is_empty());

    // Once the hour is over, it waits for quiet again.
    store.held.set(true);
    store.append("mia", &play(2, Some("2026-12-03")));
    deleted(&mut home.node, &delete("mia", None, None, None));
    home.node.advance(Duration::from_secs(31));
    assert_eq!(store.purges.get(), 3);
    assert!(waiting(&mut home).is_some_and(|waiting| waiting.contains("another program held it")));
    home.node.advance(Duration::from_secs(60 * 60 - 10));
    home.press(0, 0);
    home.node.advance(Duration::from_secs(20));
    assert_eq!(store.purges.get(), 3, "not while a key was just pressed");
    assert_eq!(
        waiting(&mut home).as_deref(),
        Some("nothing playing and no key pressed for 30 s")
    );
}

/// A purge that stopped before it ended, as when the system stops the node for want of memory, is not tried at the
/// next start, which takes presses first: the node purges once it has run for an hour and is idle. A start after a run
/// that made no purge purges again before it takes presses; one after a purge that stopped too waits again.
#[test]
fn a_purge_that_stopped_is_not_tried_again_at_the_next_start() {
    let store = Shared::default();
    store.append("mia", &play(1, Some("2026-12-03")));
    store.put("purge-owed", "history");
    store.put("purge-owed", "unfinished");
    let mut home = start("stopped", HOME, &store);
    assert_eq!(store.purges.get(), 0, "not before presses");
    assert_eq!(said(&mut home.node, "stopped before it ended"), 1);
    assert!(
        (home.node.overview(&Caller::local()).unwrap().purge_owed)
            .is_some_and(|owed| owed.waiting.starts_with("an hour of running"))
    );
    assert_eq!(store.keys("purge-owed"), ["history"]);
    home.node.advance(Duration::from_secs(30 * 60));
    assert_eq!(store.purges.get(), 0, "not before an hour");

    // The system stops the node again before the hour: the next start purges.
    drop(home);
    let _again = start("stopped-again", HOME, &store);
    assert_eq!(store.purges.get(), 1);
    assert!(store.keys("purge-owed").is_empty());

    // Or the node runs an hour, and purges once it is idle.
    store.put("purge-owed", "history");
    store.put("purge-owed", "unfinished");
    let mut home = start("stopped-idle", HOME, &store);
    assert_eq!(store.purges.get(), 1);
    home.node.advance(Duration::from_secs(61 * 60));
    assert_eq!(store.purges.get(), 2);
    assert!(store.keys("purge-owed").is_empty());
}

/// Nothing is purged while something sounds.
#[test]
fn a_purge_waits_while_something_sounds() {
    let store = Shared::default();
    store.append("leo", &play(1, Some("2026-12-03")));
    let mut home = start("sounds", HOME, &store);
    home.press(0, 0);
    home.tick();
    home.tick();
    deleted(&mut home.node, &delete("leo", None, None, None));
    home.node.advance(Duration::from_secs(31));
    assert_eq!(store.purges.get(), 0, "not while something sounds");
    home.node
        .stop(
            &Caller::local(),
            &jukelet_api::playback::Stop {
                output: "browser/tab".parse().unwrap(),
            },
        )
        .expect("the station stops");
    home.node.pump();
    home.node.advance(TICK);
    assert_eq!(store.purges.get(), 1);
}

/// What plays when its profile's history is deleted is recorded no further, not even its end; the next play is
/// recorded, and names the profile again.
#[test]
fn what_plays_when_its_history_is_deleted_is_recorded_no_further() {
    let store = Shared::default();
    let mut home = start("playing", HOME, &store);
    home.press(0, 0);
    home.tick();
    home.tick();
    assert_eq!(titles(&mut home.node, "mia").len(), 1);
    deleted(&mut home.node, &delete("mia", None, None, None));
    home.node
        .stop(
            &Caller::local(),
            &jukelet_api::playback::Stop {
                output: "browser/tab".parse().unwrap(),
            },
        )
        .expect("the station stops");
    home.node.pump();
    assert!(store.positions("mia").is_empty(), "no end");
    assert!(store.keys("history-profiles").is_empty());

    home.press(0, 0);
    home.tick();
    home.tick();
    assert_eq!(titles(&mut home.node, "mia").len(), 1);
    assert_eq!(store.keys("history-profiles"), ["mia"]);
}
