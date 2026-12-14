//! Reading history (`history.list`, F-STAT-4) against the budget of press feedback
//! (`docs/architecture/performance-budgets.md`).
//!
//! An answer of `history.list` runs on the node's thread, so a press that comes meanwhile waits for it. This measures
//! answers over a year of a profile's history in the node's own store, a database file: 20 plays a day for 365 days,
//! each a start and an end, every other play on a second speaker whose end comes after the next play's start. It
//! measures, each on the real node with the time of a whole answer:
//!
//! - **the first page**: the first hundred plays and their ends;
//! - **a page in the middle**: a hundred plays after a position half-way through the year;
//! - **the last day from the start**: the period of the year's last day asked for without a position, before the node
//!   has folded the year into its totals and day index, as at the first start of a node that has a year of history and
//!   no index yet: an answer reads as many entries as it reads for starts and finds none in the period;
//! - **the most an answer reads**: a period whose hundredth play comes at the last entry an answer reads for starts,
//!   with a play whose end is never found, so that the answer reads as far for ends as it may. The period's first play
//!   is the history's first entry, so that the day index begins the answer there.
//!
//! Beside them it reports how many answers and how long, all told, it takes to read the whole year, and to reach the
//! last day from the start, as the command line does when it is asked for that day; between two answers the node
//! takes presses.
//!
//! Then it keeps the history as the household says (ADR 0017, F-STAT-5, NF-PRIV-1), each also on the node's thread:
//!
//! - **a step of trimming**: the node's clock on the year's last day, which keeps the last 90 days of its plays and the
//!   last 180 of its totals, the node folds the year into its totals, which a trim waits for, and finds 1,200 days of
//!   totals, each the largest record of a day: one that names a hundred items, artists and series. It then trims the
//!   rest a step at each tick, the plays and the totals of the days before; this measures every tick of the trim until
//!   it is done;
//! - **a part of a deletion of a day**: `history.delete` of a day half-way through what is kept, part by part from
//!   the start, each part reading as many entries as a part reads, with the day's totals;
//! - **a part of a deletion of a whole history**: `history.delete` of what is left, part by part, with its totals;
//! - **the purge**: the tick at which the node, idle, purges what the deletions erased.
//!
//! Then it measures the totals (ADR 0017, F-STAT-3), which the node makes on its thread too:
//!
//! - **a tick that folds the year**: the node folds a history a step of at most 1,000 entries at a tick until it has
//!   caught up, and this measures every tick from the first until the year is folded, five times over, the totals
//!   taken away before each;
//! - **a tick that folds a quarter of an hour**: ten plays of the last day, twenty entries, recorded between two folds,
//!   which the node makes every quarter of an hour;
//! - **the last day from the start, with the index**: the same period as above, which the day index now begins at the
//!   day's first play.
//!
//! Then the statistics read from those totals, over days whose totals are each the largest record of a day:
//! `statistics.listening` of a year, each answer as a chart reads the year from answer to answer, and
//! `statistics.top` of a month, the longest period it takes. Over days whose totals are each the largest record of a
//! day with the interaction records too, five hundred placements pressed among six hundred: `statistics.blocked` and
//! `statistics.limits` of a year, each answer as a dashboard reads the year from answer to answer, and
//! `statistics.unused` of a month, the longest period it takes, for three profiles.
//!
//! The run fails as well if the 95th percentile of a tick that folds exceeds the budget of press feedback. It reports
//! how long `jukeletd history rebuild` takes to make the year's totals again, which runs only while no node does.
//!
//! Last it measures **what an hour of playing writes** to the state store, against the budget of state writes while
//! playing: from noon on the year's last day, one profile or three at once, each two plays a minute, as a child who
//! skips from one track to the next, after a morning of playing as long, so that the day's totals are as large as such
//! a day makes them; once of a varied day and once of plays of more items, artists and series than a day names. A
//! reader keeps SQLite's write-ahead log from being copied into the database during the hour, so that the log holds all
//! the hour wrote: what the batches of the fold added to it, what the history's entries did, a batch each as the
//! recorder writes them, and all of it; and, from the pages it holds, what copying it into the database writes there,
//! as SQLite copies it each time it is a thousand frames long. These figures have no check.
//!
//! The run fails if the 95th percentile of one answer, or the longest step or part, exceeds the budget of press
//! feedback for the Full variant, which a press waiting behind it would spend. The purge has no such budget: the node
//! purges only when nothing sounds and no key moved for 30 seconds, and the table says how long a press that came then
//! would wait. The budgets are for a Raspberry Pi 4, and this runs wherever it is started,
//! so on a build machine the check only catches a regression of one or two orders of magnitude; the table is the
//! result worth reading.
//!
//! ```sh
//! cargo bench -p jukelet-host --bench history
//! ```

use jukelet_api::history::Delete;
use jukelet_api::history::{Blocked, Limits, List, Listened, Listening, Top, Unused};
use jukelet_core::history::{Count, Day, Folded, Other};
use jukelet_core::storage::{Entry as Stored, Purge, Record, Store, StoreError, Write};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::history::fold;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_host::storage::SqliteStore;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as Speaker, Output};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_simulators::SimulatedOutput;
use serde_json::json;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Press feedback of the Full variant, 95th percentile.
const PRESS_FEEDBACK: Duration = Duration::from_millis(100);
const DAYS: u64 = 365;
const PLAYS_A_DAY: u64 = 20;
const SAMPLES: usize = 200;
/// 2026-01-01 00:00 UTC.
const NEW_YEAR: u64 = 1_767_225_600_000;
const DAY_MS: u64 = 86_400_000;
/// How many entries an answer reads at most for starts, and past them for ends, as the node reads them.
const ENTRIES_AT_ONCE: u64 = 1_000;
const ENDS_AHEAD: u64 = 500;
/// How often the server lets the node take a step of its own.
const TICK: Duration = Duration::from_millis(100);
/// How often the node folds the histories into their totals.
const FOLD_EVERY: Duration = Duration::from_secs(15 * 60);
const MINUTE: Duration = Duration::from_secs(60);
/// How many times the year is folded from the start, and how many quarters of an hour of plays are folded.
const CATCH_UPS: usize = 5;
const FOLDS: u64 = 60;

/// A household whose history is on, with Mia, whose history is the year, and Leo, whose history makes an answer read
/// all it may.
const HOME: &str = "
schema: 1
household: { history: true }
outputs: { room: { plugin: speaker } }
stations:
  hall: { surfaces: [], output: room/speaker, default-profile: mia }
profiles:
  mia: { name: Mia, home: home }
  leo: { name: Leo, home: home }
screens:
  home: { name: Home, placements: {} }
";

/// The household of the keeping of history: 90 days of plays and 180 days of totals.
fn keeping_home() -> jukelet_host::config::Config {
    let kept = HOME.replace(
        "household: { history: true }",
        "household: { history: true, retention: { detail: 90d, totals: 180d } }",
    );
    parse(&kept, "home.yaml").expect("the document is valid")
}

/// A simulated speaker for the station, and nothing else: the household has no source and the station no surface.
struct Plugged;

impl Plugins for Plugged {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        Err(format!("no source '{plugin}' here"))
    }
    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let speaker = Speaker {
            id: "speaker".into(),
            name: "Speaker".into(),
            accepts: AcceptedForms::default(),
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        Ok(Box::new(SimulatedOutput::new(vec![speaker], host)))
    }
    fn surface(
        &self,
        plugin: &Slug,
        _: &Settings,
        _: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        Err(format!("no surface '{plugin}' here"))
    }
}

/// The date `day` days after 2026-01-01.
fn date(day: u64) -> String {
    let (mut year, mut day) = (2026, day + 1);
    let months = |year: u64| {
        let february = if year.is_multiple_of(4) { 29 } else { 28 };
        [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };
    loop {
        for (month, days) in months(year).into_iter().enumerate() {
            if day <= days {
                return format!("{year}-{:02}-{day:02}", month + 1);
            }
            day -= days;
        }
        year += 1;
    }
}

fn started(session: u64, at: u64, output: &str, date: Option<&str>) -> Vec<u8> {
    let mut entry = json!({
        "version": 1,
        "session": format!("ses_{session:0>26}"),
        "at": at,
        "confidence": "trusted",
        "entry": "started",
        "item": "itm_00000000000000000000000002",
        "title": format!("A story of the year, chapter {session}"),
        "owner": "mia",
        "output": output,
        "station": "hall",
        "origin": "device",
    });
    if let Some(date) = date {
        entry["date"] = json!(date);
    }
    serde_json::to_vec(&entry).unwrap()
}

fn ended(session: u64, at: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 1,
        "session": format!("ses_{session:0>26}"),
        "at": at,
        "confidence": "trusted",
        "entry": "ended",
        "heard-ms": 180_000,
        "finished": true,
    }))
    .unwrap()
}

/// Mia's year: each day's plays three minutes apart from 08:00, every other one on the kitchen's speaker, whose end
/// comes after the next play has started on the hall's.
fn year() -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    for day in 0..DAYS {
        let today = date(day);
        let mut kitchen = None;
        for play in 0..PLAYS_A_DAY {
            let session = day * PLAYS_A_DAY + play + 1;
            let at = NEW_YEAR + day * DAY_MS + 8 * 3_600_000 + play * 180_000;
            let output = if play % 2 == 0 { "kitchen" } else { "tab" };
            entries.push(started(session, at, output, Some(&today)));
            if let Some((session, at)) = kitchen.take() {
                entries.push(ended(session, at));
            }
            match output {
                "kitchen" => kitchen = Some((session, at + 180_000)),
                _ => entries.push(ended(session, at + 180_000)),
            }
        }
        if let Some((session, at)) = kitchen {
            entries.push(ended(session, at));
        }
    }
    entries
}

/// Leo's history: a play of 2026-01-02, then the starts of 2026-01-01 an answer reads past for a period of 2026-01-02,
/// then that day's other 99 plays, each on a speaker of its own, whose ends never come, and more plays than an answer
/// reads for their ends. The first play of 2026-01-02 is the history's first entry, as when the clock was ahead
/// before it was set right, so that the day index begins the period there.
fn the_most() -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    let mut session = 0;
    let mut start = |output: String, date: &str| {
        session += 1;
        started(session, NEW_YEAR + session * 1_000, &output, Some(date))
    };
    entries.push(start("speaker-0".into(), "2026-01-02"));
    for _ in 0..ENTRIES_AT_ONCE - 100 {
        entries.push(start("tab".into(), "2026-01-01"));
    }
    for speaker in 1..100 {
        entries.push(start(format!("speaker-{speaker}"), "2026-01-02"));
    }
    for _ in 0..ENDS_AHEAD + 100 {
        entries.push(start("tab".into(), "2026-01-02"));
    }
    entries
}

fn keep(store: &mut SqliteStore, profile: &str, entries: Vec<Vec<u8>>) {
    let journal = format!("history/{profile}");
    for chunk in entries.chunks(1_000) {
        let batch = (chunk.iter())
            .map(|entry| Write::Append {
                journal: journal.clone(),
                entry: entry.clone(),
            })
            .collect();
        store.apply(batch).expect("the store keeps the history");
    }
}

fn query(profile: &str, from: Option<&str>, after: Option<u64>) -> List {
    List {
        profile: profile.parse::<ConfigKey>().unwrap(),
        from: from.map(Into::into),
        to: None,
        after,
    }
}

fn answer(node: &mut Node, query: &List) -> Listened {
    (node.history_list(&Caller::local(), query)).expect("whoever uses this machine reads history")
}

/// The time of one answer to `query`, [`SAMPLES`] times, sorted.
fn measure(node: &mut Node, query: &List) -> Vec<Duration> {
    let mut samples: Vec<Duration> = (0..SAMPLES)
        .map(|_| {
            let started = Instant::now();
            std::hint::black_box(answer(node, query));
            started.elapsed()
        })
        .collect();
    samples.sort();
    samples
}

/// Every answer from `query` on, as a client reads on: how many, and their time all told.
fn walk(node: &mut Node, mut query: List) -> (usize, Duration, usize) {
    let (mut answers, mut plays) = (0, 0);
    let started = Instant::now();
    loop {
        let listened = answer(node, &query);
        answers += 1;
        plays += listened.plays.len();
        match listened.more_after {
            Some(after) => query.after = Some(after),
            None => return (answers, started.elapsed(), plays),
        }
    }
}

/// How many times the history is kept over a new database file.
const ROUNDS: usize = 10;

/// What keeping the history took, round after round.
#[derive(Default)]
struct Kept {
    /// What the node said of the trim.
    trimmed: String,
    steps: Vec<Duration>,
    day: Vec<Duration>,
    whole: Vec<Duration>,
    purges: Vec<Duration>,
    /// The size of the database file and its log before the purge.
    size: u64,
}

/// Keeps the history once over a new database file in `folder`: the year of Mia and the history of Leo, folded into
/// their totals and then trimmed with the node's clock on the year's last day, which keeps the 90 days up to it of
/// plays and 180 of totals; then a day of what is left deleted, then the rest, then the purge the deletions owe, once
/// the node is idle.
fn keeping(folder: &Path, config: &jukelet_host::config::Config, kept: &mut Kept) {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let mut store = SqliteStore::open(folder.join("state.db")).expect("the store opens");
    keep(&mut store, "mia", year());
    keep(&mut store, "leo", the_most());
    let mut node = Node::start_keeping(
        &folder.join("node"),
        Box::new(store),
        config,
        &Plugged,
        None,
    )
    .expect("the node starts");
    node.use_clock(Box::new(Stopped(WallClock {
        unix_ms: NEW_YEAR + (DAYS - 1) * DAY_MS + DAY_MS / 2,
        synchronised: true,
    })));
    // The fold goes first, which the other measures time.
    let mut reader = SqliteStore::open(folder.join("state.db")).expect("the store opens again");
    while !(folded(&reader, "mia") && folded(&reader, "leo")) {
        node.advance(TICK);
    }
    full_days(&mut reader, "mia");
    let mut trimmed = None;
    let mut ticks = 0;
    while trimmed.is_none() {
        assert!(ticks < 1_000, "the node trims the year");
        ticks += 1;
        let started = Instant::now();
        node.advance(TICK);
        kept.steps.push(started.elapsed());
        trimmed =
            (node.take_log().into_iter()).find(|line| line.contains("as the household keeps it"));
    }
    kept.trimmed = trimmed.expect("the node trims the year");
    let middle = date(DAYS - 45);
    let day = Delete {
        profile: "mia".parse().unwrap(),
        from: Some(middle.clone()),
        to: Some(middle),
        after: None,
    };
    kept.day.extend(delete(&mut node, day));
    let whole = Delete {
        profile: "mia".parse().unwrap(),
        from: None,
        to: None,
        after: None,
    };
    kept.whole.extend(delete(&mut node, whole));
    let database = |name: &str| std::fs::metadata(folder.join(name)).map_or(0, |file| file.len());
    kept.size = database("state.db") + database("state.db-wal");
    let started = Instant::now();
    node.advance(Duration::from_secs(31));
    kept.purges.push(started.elapsed());
    let purged = (node.take_log().into_iter())
        .any(|line| line.contains("is purged from the state database"));
    assert!(purged, "the idle node purges what was deleted");
}

/// How many days of Mia's totals the keeping of history finds, each a day's record of the most it names, up to the
/// year's last day: more than the trim erases at once.
const FULL_DAYS: i32 = 1_200;

/// The totals of a day that names the most a day names, a hundred items, artists and series each, with the plays of
/// others besides: the largest record of a day.
fn full_day() -> Day {
    let count = |number: u64| Count {
        plays: 10 + number % 90,
        heard_ms: 1_000_000 + number * 7_919,
    };
    let items = (0..100_u64)
        .map(|number| (format!("itm_{number:0>26}").parse().unwrap(), count(number)))
        .collect();
    let artists = (0..100_u64)
        .map(|number| {
            (
                format!("itm_{:0>26}", 1_000 + number).parse().unwrap(),
                count(number),
            )
        })
        .collect();
    let series = (0..100_u64)
        .map(|number| {
            (
                format!("a-series-of-stories-{number}").parse().unwrap(),
                count(number),
            )
        })
        .collect();
    Day {
        version: 1,
        all: count(1_000),
        items,
        artists,
        series,
        other: Other {
            items: count(7),
            artists: count(8),
            series: count(9),
            ..Other::default()
        },
        ..Day::default()
    }
}

/// Puts the totals of a day that names the most into `profile`'s history for each of the [`FULL_DAYS`] days up to the
/// year's last day, over those the fold made.
fn full_days(reader: &mut SqliteStore, profile: &str) {
    let last: Date = date(DAYS - 1).parse().unwrap();
    let value = serde_json::to_vec(&full_day()).unwrap();
    let days: Vec<Write> = (last.days() - FULL_DAYS + 1..=last.days())
        .map(|day| Write::Put {
            collection: format!("history-totals/{profile}"),
            key: Date::from_days(day).to_string(),
            value: value.clone(),
        })
        .collect();
    for chunk in days.chunks(100) {
        reader.apply(chunk.to_vec()).unwrap();
    }
}

/// How many days `statistics.listening` is asked for, each day's totals the largest record of a day, and how many
/// `statistics.top` is.
const LISTENING_DAYS: i32 = 366;
const TOP_DAYS: i32 = 31;

/// The statistics over the last [`LISTENING_DAYS`] days up to the year's last day, each day's totals the largest record
/// of a day: the time of each answer of `statistics.listening` as a chart reads the period, from answer to answer, and
/// of `statistics.top` over the last [`TOP_DAYS`], [`SAMPLES`] times each in all; how many answers the period took, and
/// the record's size in bytes.
fn statistics(folder: &Path) -> (Vec<Duration>, Vec<Duration>, usize, usize) {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let mut store = SqliteStore::open(folder.join("state.db")).expect("the store opens");
    let last: Date = date(DAYS - 1).parse().unwrap();
    let first = Date::from_days(last.days() - LISTENING_DAYS + 1);
    let value = serde_json::to_vec(&full_day()).unwrap();
    let days: Vec<Write> = (first.days()..=last.days())
        .map(|day| Write::Put {
            collection: "history-totals/mia".into(),
            key: Date::from_days(day).to_string(),
            value: value.clone(),
        })
        .collect();
    for chunk in days.chunks(100) {
        store.apply(chunk.to_vec()).unwrap();
    }
    let config = parse(HOME, "home.yaml").expect("the document is valid");
    let mut node = Node::start_keeping(
        &folder.join("node"),
        Box::new(store),
        &config,
        &Plugged,
        None,
    )
    .expect("the node starts");
    node.use_clock(Box::new(Stopped(WallClock {
        unix_ms: NEW_YEAR + (DAYS - 1) * DAY_MS + DAY_MS / 2,
        synchronised: true,
    })));
    for _ in 0..10 {
        node.advance(TICK);
    }
    let caller = Caller::local();
    let mut listened = Vec::new();
    let mut answers = 0;
    while listened.len() < SAMPLES {
        let mut from = first.to_string();
        answers = 0;
        loop {
            let listening = Listening {
                profile: "mia".parse().unwrap(),
                from,
                to: last.to_string(),
            };
            let started = Instant::now();
            let answer =
                (node.statistics_listening(&caller, &listening)).expect("the node answers");
            listened.push(started.elapsed());
            answers += 1;
            match answer.more_from {
                Some(more) => from = more,
                None => break,
            }
        }
    }
    let top = Top {
        profile: "mia".parse().unwrap(),
        from: Date::from_days(last.days() - TOP_DAYS + 1).to_string(),
        to: last.to_string(),
        limit: None,
        by: None,
    };
    let ranked = (0..SAMPLES)
        .map(|_| {
            let started = Instant::now();
            let answer = (node.statistics_top(&caller, &top)).expect("the node answers");
            assert_eq!(answer.items.rows.len(), 10);
            started.elapsed()
        })
        .collect::<Vec<_>>();
    listened.sort();
    let mut ranked = ranked;
    ranked.sort();
    (listened, ranked, answers, value.len())
}

/// The profiles whose statistics `statistics.unused` counts in the benchmark, each with the largest record of a day.
const COUNTED: [&str; 3] = ["mia", "leo", "ida"];
/// How many screens of [`PLACEMENTS_A_SCREEN`] placements each the household of the interaction statistics has: more
/// placements than a day names, so that some are not pressed.
const SCREENS: usize = 30;
const PLACEMENTS_A_SCREEN: usize = 20;

/// A household whose history and statistics are on, with the profiles of [`COUNTED`] and [`SCREENS`] screens.
fn counted_home() -> jukelet_host::config::Config {
    let mut screens = String::new();
    for screen in 0..SCREENS {
        screens.push_str(&format!(
            "  screen-{screen}:\n    name: Screen {screen}\n    placements:\n"
        ));
        for placement in 0..PLACEMENTS_A_SCREEN {
            screens.push_str(&format!(
                "      tile-{placement}: {{ order: {placement}, label: Tile {placement} }}\n"
            ));
        }
    }
    let document = format!(
        "
schema: 1
household: {{ history: true, statistics: true }}
outputs: {{ room: {{ plugin: speaker }} }}
stations:
  hall: {{ surfaces: [], output: room/speaker, default-profile: mia, selectable-profiles: [mia, leo, ida] }}
profiles:
  mia: {{ name: Mia, home: screen-0 }}
  leo: {{ name: Leo, home: screen-0 }}
  ida: {{ name: Ida, home: screen-0 }}
screens:
{screens}"
    );
    parse(&document, "home.yaml").expect("the document is valid")
}

/// The totals of a day that names the most a day names of plays and of interaction records: [`full_day`]'s plays, the
/// presses of 500 placements, a hundred rules and a hundred counters, and the presses past them: the largest record
/// of a day.
fn full_interactions() -> Day {
    let mut day = full_day();
    for placement in 0..jukelet_core::history::PLACEMENTS_A_DAY {
        let screen: ConfigKey = format!("screen-{}", placement / PLACEMENTS_A_SCREEN)
            .parse()
            .unwrap();
        let tile: Slug = format!("tile-{}", placement % PLACEMENTS_A_SCREEN)
            .parse()
            .unwrap();
        (day.presses.entry(screen).or_default()).insert(tile, 1 + placement as u64 % 7);
    }
    for number in 0..100_u64 {
        let rule: ConfigKey = format!("a-rule-of-the-household-{number}").parse().unwrap();
        day.blocked.insert(rule, 1 + number % 5);
        let counter: Slug = format!("a-counter-of-the-household-{number}")
            .parse()
            .unwrap();
        let limit = jukelet_core::history::Limit {
            count: number as u32,
            minutes: true,
            limit: Some(120),
        };
        day.limits.insert(counter, limit);
    }
    day.other.presses = 11;
    day.other.blocked = 12;
    day.switching.locked = 2;
    day.switching.refused = 3;
    day
}

/// What the interaction statistics took: each answer of `statistics.blocked` and `statistics.limits` of
/// [`LISTENING_DAYS`] days as a dashboard reads them, from answer to answer, and how many answers that took; each
/// answer of `statistics.unused` of [`TOP_DAYS`] for the profiles of [`COUNTED`]; and the record's size in bytes.
struct Interacted {
    blocked: Vec<Duration>,
    blocked_answers: usize,
    limits: Vec<Duration>,
    limits_answers: usize,
    unused: Vec<Duration>,
    size: usize,
}

/// The answers of `statistics.blocked`, `statistics.limits` and `statistics.unused` over days whose totals are each the
/// largest record of a day, [`SAMPLES`] times each in all.
fn interactions(folder: &Path) -> Interacted {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let mut store = SqliteStore::open(folder.join("state.db")).expect("the store opens");
    let last: Date = date(DAYS - 1).parse().unwrap();
    let first = Date::from_days(last.days() - LISTENING_DAYS + 1);
    let value = serde_json::to_vec(&full_interactions()).unwrap();
    for profile in COUNTED {
        let days: Vec<Write> = (first.days()..=last.days())
            .map(|day| Write::Put {
                collection: format!("history-totals/{profile}"),
                key: Date::from_days(day).to_string(),
                value: value.clone(),
            })
            .collect();
        for chunk in days.chunks(100) {
            store.apply(chunk.to_vec()).unwrap();
        }
    }
    let mut node = Node::start_keeping(
        &folder.join("node"),
        Box::new(store),
        &counted_home(),
        &Plugged,
        None,
    )
    .expect("the node starts");
    node.use_clock(Box::new(Stopped(WallClock {
        unix_ms: NEW_YEAR + (DAYS - 1) * DAY_MS + DAY_MS / 2,
        synchronised: true,
    })));
    for _ in 0..10 {
        node.advance(TICK);
    }
    let caller = Caller::local();
    // Each answer of a period read from answer to answer, until there are enough of them.
    let mut walk = |ask: &mut dyn FnMut(&mut Node, String) -> Option<String>| {
        let (mut samples, mut answers) = (Vec::new(), 0);
        while samples.len() < SAMPLES {
            let mut from = first.to_string();
            answers = 0;
            loop {
                let started = Instant::now();
                let more = ask(&mut node, from);
                samples.push(started.elapsed());
                answers += 1;
                match more {
                    Some(more) => from = more,
                    None => break,
                }
            }
        }
        samples.sort();
        (samples, answers)
    };
    let (blocked, blocked_answers) = walk(&mut |node, from| {
        let query = Blocked {
            profile: "mia".parse().unwrap(),
            from,
            to: last.to_string(),
        };
        let answer = (node.statistics_blocked(&caller, &query)).expect("the node answers");
        assert_eq!(answer.rules.len(), 100);
        answer.more_from
    });
    let (limits, limits_answers) = walk(&mut |node, from| {
        let query = Limits {
            profile: "mia".parse().unwrap(),
            from,
            to: last.to_string(),
        };
        let answer = (node.statistics_limits(&caller, &query)).expect("the node answers");
        assert!(answer.days.iter().all(|day| day.counters.len() == 100));
        answer.more_from
    });
    let query = Unused {
        profile: None,
        from: Date::from_days(last.days() - TOP_DAYS + 1).to_string(),
        to: last.to_string(),
    };
    let mut unused: Vec<Duration> = (0..SAMPLES)
        .map(|_| {
            let started = Instant::now();
            let answer = (node.statistics_unused(&caller, &query)).expect("the node answers");
            assert_eq!(answer.profiles.len(), COUNTED.len());
            assert_eq!(
                answer.placements.len(),
                SCREENS * PLACEMENTS_A_SCREEN - jukelet_core::history::PLACEMENTS_A_DAY
            );
            started.elapsed()
        })
        .collect();
    unused.sort();
    Interacted {
        blocked,
        blocked_answers,
        limits,
        limits_answers,
        unused,
        size: value.len(),
    }
}

/// A clock that says the same time for ever.
struct Stopped(WallClock);

impl Clock for Stopped {
    fn read(&self) -> WallClock {
        self.0
    }
}

/// The time of each part of the deletion `asked`, until the node has deleted all of it.
fn delete(node: &mut Node, mut asked: Delete) -> Vec<Duration> {
    let mut parts = Vec::new();
    loop {
        let started = Instant::now();
        let part = (node.history_delete(&Caller::local(), &asked))
            .expect("whoever uses this machine deletes history");
        parts.push(started.elapsed());
        match part.more_after {
            Some(after) => asked.after = Some(after),
            None => return parts,
        }
    }
}

/// Whether the node has folded the history of `profile` up to its last entry, as `reader` reads the database.
fn folded(reader: &SqliteStore, profile: &str) -> bool {
    let last = reader.last(&format!("history/{profile}")).unwrap();
    let kept = reader.get("history-folded", profile).unwrap();
    let position = kept.map(|kept| serde_json::from_slice::<Folded>(&kept).unwrap().position);
    position == Some(last)
}

/// Takes away the totals of every history, their day index and the records of their fold, as if the node had never
/// folded them.
fn forget_totals(reader: &mut SqliteStore) {
    let mut batch = Vec::new();
    for profile in ["mia", "leo"] {
        batch.push(Write::Delete {
            collection: "history-folded".into(),
            key: profile.into(),
        });
        for collection in [
            format!("history-totals/{profile}"),
            format!("history-days/{profile}"),
        ] {
            for record in reader.scan(&collection, "", 10_000).unwrap() {
                batch.push(Write::Delete {
                    collection: collection.clone(),
                    key: record.key,
                });
            }
        }
    }
    reader.apply(batch).unwrap();
}

/// The time of each tick from a fold that begins until the node has folded the histories of Mia and Leo.
fn catch_up(node: &mut Node, reader: &SqliteStore) -> Vec<Duration> {
    let mut ticks = Vec::new();
    let mut tick = FOLD_EVERY;
    while !(folded(reader, "mia") && folded(reader, "leo")) {
        assert!(ticks.len() < 100, "the node folds the year");
        let started = Instant::now();
        node.advance(tick);
        ticks.push(started.elapsed());
        tick = TICK;
    }
    ticks
}

/// The time of the tick at which the node folds the plays of Mia's that `reader` records between two folds, [`FOLDS`]
/// times.
fn quarters(node: &mut Node, reader: &mut SqliteStore) -> Vec<Duration> {
    let last_day = date(DAYS - 1);
    let mut session = DAYS * PLAYS_A_DAY;
    let mut ticks = Vec::new();
    for fold in 0..FOLDS {
        let at = NEW_YEAR + DAYS * DAY_MS - DAY_MS / 2 + fold * 900_000;
        let mut batch = Vec::new();
        for play in 0..10 {
            session += 1;
            for entry in [
                started(session, at + play * 6_000, "tab", Some(&last_day)),
                ended(session, at + play * 6_000 + 5_000),
            ] {
                batch.push(Write::Append {
                    journal: "history/mia".into(),
                    entry,
                });
            }
        }
        reader.apply(batch).unwrap();
        let mut tick = FOLD_EVERY;
        while !folded(reader, "mia") {
            assert!(
                ticks.len() < 10 * FOLDS as usize,
                "the node folds every quarter of an hour"
            );
            let started = Instant::now();
            node.advance(tick);
            let took = started.elapsed();
            tick = TICK;
            if folded(reader, "mia") {
                ticks.push(took);
            }
        }
    }
    ticks
}

/// The profiles that play at once in the measure of what the totals write, and how many plays each starts a minute, as
/// a child does who skips from one track to the next.
const PLAYERS: [&str; 3] = ["mia", "leo", "ida"];
const PLAYS_A_MINUTE: u64 = 2;
/// How many minutes each has played before the hour measured: from 08:00 to noon.
const MORNING: u64 = 240;
/// How many frames SQLite's write-ahead log takes before a commit copies it into the database: its default.
const CHECKPOINT_FRAMES: usize = 1_000;

/// How varied a day's plays are: of how many items, artists and series.
#[derive(Clone, Copy)]
struct Variety {
    name: &'static str,
    items: u64,
    artists: u64,
    series: u64,
}

const VARIED: Variety = Variety {
    name: "a varied day",
    items: 120,
    artists: 40,
    series: 15,
};
const THE_MOST: Variety = Variety {
    name: "the most a day names",
    items: 300,
    artists: 300,
    series: 300,
};

/// The start and the end of the `number`th play of the `player`th profile, `profile`, at `at` on `today`: an item,
/// artist and series of `variety`, heard for 25 seconds.
fn played(
    player: usize,
    profile: &str,
    number: u64,
    at: u64,
    today: &str,
    variety: Variety,
) -> [Vec<u8>; 2] {
    let session = format!("ses_{:0>26}", player as u64 * 1_000_000 + number);
    let item = number * 7 % variety.items;
    let start = json!({
        "version": 1,
        "session": session,
        "at": at,
        "confidence": "trusted",
        "date": today,
        "entry": "started",
        "item": format!("itm_{item:0>26}"),
        "artist": format!("itm_{:0>26}", 1_000 + item % variety.artists),
        "series": format!("a-series-of-stories-{}", item % variety.series),
        "title": format!("Track {item}"),
        "owner": profile,
        "output": "tab",
        "station": "hall",
        "origin": "device",
    });
    let end = json!({
        "version": 1,
        "session": session,
        "at": at + 25_000,
        "confidence": "trusted",
        "entry": "ended",
        "heard-ms": 25_000,
        "finished": false,
    });
    [
        serde_json::to_vec(&start).unwrap(),
        serde_json::to_vec(&end).unwrap(),
    ]
}

/// What the batches of the fold wrote.
#[derive(Clone, Copy, Default)]
struct Writes {
    batches: u64,
    /// The bytes of the keys and values of the records they put.
    records: u64,
    /// The largest record of a day's totals among them.
    largest: u64,
    /// The bytes they added to the write-ahead log.
    logged: u64,
}

/// The node's state store, which counts what the batches of the fold write: those that put the record of a fold. A
/// reader of the measure keeps the write-ahead log from being copied into the database meanwhile, so that each batch
/// adds what it writes to its end.
struct Counted {
    store: SqliteStore,
    log: PathBuf,
    fold: Rc<Cell<Writes>>,
}

impl Store for Counted {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.store.get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.store.scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Stored>, StoreError> {
        self.store.read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.store.last(journal)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.store.purge()
    }
    fn size(&self) -> Result<Option<u64>, StoreError> {
        self.store.size()
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        let folds = (batch.iter()).any(|write| {
            matches!(write, Write::Put { collection, .. } if collection == "history-folded")
        });
        if !folds {
            return self.store.apply(batch);
        }
        let mut writes = self.fold.get();
        for write in &batch {
            if let Write::Put {
                collection,
                key,
                value,
            } = write
            {
                writes.records += (key.len() + value.len()) as u64;
                if collection.starts_with("history-totals/") {
                    writes.largest = writes.largest.max(value.len() as u64);
                }
            }
        }
        let before = logged(&self.log);
        let applied = self.store.apply(batch);
        let added = logged(&self.log) - before;
        assert!(added > 0, "the write-ahead log grows with each batch");
        writes.batches += 1;
        writes.logged += added;
        self.fold.set(writes);
        applied
    }
}

/// The size of the write-ahead log `log`.
fn logged(log: &Path) -> u64 {
    std::fs::metadata(log).map_or(0, |log| log.len())
}

/// The bytes that copying the write-ahead log `log` into the database writes there, as SQLite copies it once a commit
/// leaves it [`CHECKPOINT_FRAMES`] frames long: each page of the database it holds once a copy, and those of the
/// frames after the last copy as well, which a later one writes.
fn copied(log: &Path) -> u64 {
    let bytes = std::fs::read(log).unwrap();
    let page = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let (mut copied, mut pages, mut frames, mut at) = (0, BTreeSet::new(), 0, 32);
    while at + 24 + page <= bytes.len() {
        let number = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        let commit = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) != 0;
        pages.insert(number);
        frames += 1;
        at += 24 + page;
        if commit && frames >= CHECKPOINT_FRAMES {
            copied += pages.len() * page;
            pages.clear();
            frames = 0;
        }
    }
    (copied + pages.len() * page) as u64
}

/// What an hour of playing wrote to the state store.
struct Hour {
    fold: Writes,
    /// The bytes that the entries of the history, a batch each as the recorder writes them, added to the log.
    entries: u64,
    /// The bytes that the hour added to the log, all told.
    logged: u64,
    /// The bytes that copying the log into the database writes there.
    copied: u64,
}

/// An hour of playing over a new database file in `folder`, noon to one on the year's last day: `players` profiles,
/// each [`PLAYS_A_MINUTE`] plays a minute of `variety`, after they played so all morning; the node folds their
/// histories as it does while it runs.
fn an_hour(folder: &Path, variety: Variety, players: usize) -> Hour {
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let database = folder.join("state.db");
    let log = folder.join("state.db-wal");
    let today = date(DAYS - 1);
    let noon = NEW_YEAR + (DAYS - 1) * DAY_MS + DAY_MS / 2;
    let profiles = &PLAYERS[..players];
    let mut store = SqliteStore::open(&database).expect("the store opens");
    for (player, profile) in profiles.iter().enumerate() {
        let morning = (0..MORNING * PLAYS_A_MINUTE)
            .flat_map(|number| {
                let at = noon - MORNING * 60_000 + number * 60_000 / PLAYS_A_MINUTE;
                played(player, profile, number, at, &today, variety)
            })
            .collect();
        keep(&mut store, profile, morning);
        let named = Write::Put {
            collection: "history-profiles".into(),
            key: (*profile).into(),
            value: Vec::new(),
        };
        store.apply(vec![named]).unwrap();
    }
    drop(store);
    let fold = Rc::new(Cell::new(Writes::default()));
    let counted = Counted {
        store: SqliteStore::open(&database).expect("the store opens"),
        log: log.clone(),
        fold: fold.clone(),
    };
    let home = HOME.replace(
        "  leo: { name: Leo, home: home }\n",
        "  leo: { name: Leo, home: home }\n  ida: { name: Ida, home: home }\n",
    );
    let config = parse(&home, "home.yaml").expect("the document is valid");
    let mut node = Node::start_keeping(
        &folder.join("node"),
        Box::new(counted),
        &config,
        &Plugged,
        None,
    )
    .expect("the node starts");
    node.use_clock(Box::new(Stopped(WallClock {
        unix_ms: noon,
        synchronised: true,
    })));
    let mut reader = SqliteStore::open(&database).expect("the store opens again");
    let mut ticks = 0;
    while !profiles.iter().all(|profile| folded(&reader, profile)) {
        assert!(ticks < 1_000, "the node folds the morning");
        ticks += 1;
        node.advance(TICK);
    }
    for _ in 0..100 {
        node.advance(TICK);
    }

    let pin = rusqlite::Connection::open(&database).unwrap();
    let busy: i64 = pin
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(busy, 0, "the log is copied and emptied");
    pin.execute_batch("BEGIN").unwrap();
    let _: i64 = pin
        .query_row("SELECT count(*) FROM journals", [], |row| row.get(0))
        .unwrap();
    fold.set(Writes::default());
    let mut entries = 0;
    let first = MORNING * PLAYS_A_MINUTE;
    for minute in 0..60 {
        for (player, profile) in profiles.iter().enumerate() {
            for number in first + minute * PLAYS_A_MINUTE..first + (minute + 1) * PLAYS_A_MINUTE {
                let at = noon + number * 60_000 / PLAYS_A_MINUTE - MORNING * 60_000;
                for entry in played(player, profile, number, at, &today, variety) {
                    let before = logged(&log);
                    let journal = format!("history/{profile}");
                    reader
                        .apply(vec![Write::Append { journal, entry }])
                        .unwrap();
                    entries += logged(&log) - before;
                }
            }
        }
        node.advance(MINUTE - TICK * (players as u32 + 1));
        for _ in 0..=players {
            node.advance(TICK);
        }
    }
    let hour = Hour {
        fold: fold.get(),
        entries,
        logged: logged(&log),
        copied: copied(&log),
    };
    drop(node);
    drop(pin);
    hour
}

fn percentile(samples: &[Duration], percent: usize) -> Duration {
    samples[(samples.len() * percent / 100).min(samples.len() - 1)]
}

fn main() -> ExitCode {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("history-bench");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut store = SqliteStore::open(folder.join("state.db")).expect("the store opens");
    let year = year();
    let entries = year.len();
    keep(&mut store, "mia", year);
    keep(&mut store, "leo", the_most());
    let config = parse(HOME, "home.yaml").expect("the document is valid");
    let mut node = Node::start_keeping(
        &folder.join("node"),
        Box::new(store),
        &config,
        &Plugged,
        None,
    )
    .expect("the node starts");

    let last_day = date(DAYS - 1);
    let middle = answer(&mut node, &query("mia", Some(&date(DAYS / 2)), None));
    let middle = middle.more_after.unwrap_or_default();
    let most = answer(&mut node, &query("leo", Some("2026-01-02"), None));
    assert_eq!(
        most.plays.len(),
        100,
        "the answer is full at its last entry for starts"
    );
    assert!(most.plays.iter().all(|play| play.end.is_none()));

    println!(
        "Answers of `history.list` over a year of a profile's history in a database file: {DAYS} days of \
         {PLAYS_A_DAY} plays, {entries} entries; {SAMPLES} times each, in milliseconds.\n"
    );
    println!("| Answer | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|");
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
    let mut over = false;
    for (name, query) in [
        ("The first page", query("mia", None, None)),
        ("A page in the middle", query("mia", None, Some(middle))),
        (
            "The last day from the start",
            query("mia", Some(&last_day), None),
        ),
        (
            "The most an answer reads",
            query("leo", Some("2026-01-02"), None),
        ),
    ] {
        let samples = measure(&mut node, &query);
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {:.3} | {:.3} | {:.3} | {:.0} |",
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(PRESS_FEEDBACK)
        );
        over |= p95 > PRESS_FEEDBACK;
    }

    println!("\n| Reading | Answers | Plays | All told |");
    println!("|---|---|---|---|");
    for (name, query) in [
        ("The whole year", query("mia", None, None)),
        ("The last day", query("mia", Some(&last_day), None)),
    ] {
        let (answers, took, plays) = walk(&mut node, query);
        println!("| {name} | {answers} | {plays} | {:.1} |", ms(took));
    }

    let mut reader = SqliteStore::open(folder.join("state.db")).expect("the store opens again");
    let mut years = Vec::new();
    for round in 0..CATCH_UPS {
        if round > 0 {
            forget_totals(&mut reader);
        }
        years.extend(catch_up(&mut node, &reader));
    }
    let indexed = measure(&mut node, &query("mia", Some(&last_day), None));
    let (answers, took, plays) = walk(&mut node, query("mia", Some(&last_day), None));
    let quarters = quarters(&mut node, &mut reader);
    println!(
        "\nThe totals of the year, folded {CATCH_UPS} times from the start, and {FOLDS} quarters of an hour of ten \
         plays each; in milliseconds.\n"
    );
    println!("| Measured | Times | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|---|");
    for (name, mut samples) in [
        ("A tick that folds the year", years),
        ("A tick that folds a quarter of an hour", quarters),
        ("The last day from the start, with the index", indexed),
    ] {
        samples.sort();
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {} | {:.3} | {:.3} | {:.3} | {:.0} |",
            samples.len(),
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(PRESS_FEEDBACK)
        );
        over |= p95 > PRESS_FEEDBACK;
    }
    println!("\n| Reading | Answers | Plays | All told |");
    println!("|---|---|---|---|");
    println!(
        "| The last day, with the index | {answers} | {plays} | {:.1} |",
        ms(took)
    );
    drop(node);
    let mut rebuilds: Vec<Duration> = (0..CATCH_UPS)
        .map(|_| {
            let started = Instant::now();
            let present = fold::present(std::time::SystemTime::now());
            fold::rebuild(&mut reader, &"mia".parse().unwrap(), present)
                .expect("the year is folded again");
            started.elapsed()
        })
        .collect();
    rebuilds.sort();
    println!(
        "\n`jukeletd history rebuild` of the year, {CATCH_UPS} times: {:.1} ms at the median, at most {:.1} ms.",
        ms(percentile(&rebuilds, 50)),
        ms(*rebuilds.last().unwrap())
    );

    let mut kept = Kept::default();
    let keeping_home = keeping_home();
    for round in 0..ROUNDS {
        keeping(
            &folder.join(format!("keeping-{round}")),
            &keeping_home,
            &mut kept,
        );
    }
    println!(
        "\nKeeping the history, {ROUNDS} times over a new database file of the year with {FULL_DAYS} days of totals, \
         each a record of {:.1} kB: {}; in milliseconds.\n",
        serde_json::to_vec(&full_day()).unwrap().len() as f64 / 1_000.0,
        kept.trimmed
    );
    println!("| Step | Steps | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|---|");
    for (name, mut samples) in [
        ("A tick that trims", kept.steps),
        ("A part of a deletion of a day", kept.day),
        ("A part of a deletion of a whole history", kept.whole),
    ] {
        samples.sort();
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {} | {:.3} | {:.3} | {:.3} | {:.0} |",
            samples.len(),
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(PRESS_FEEDBACK)
        );
        over |= p95 > PRESS_FEEDBACK;
    }
    kept.purges.sort();
    println!(
        "| The purge of a database file of {:.1} MB, most of it erased | {} | {:.3} | {:.3} | {:.3} | none: only \
         when idle |",
        kept.size as f64 / 1_000_000.0,
        kept.purges.len(),
        ms(percentile(&kept.purges, 50)),
        ms(percentile(&kept.purges, 95)),
        ms(*kept.purges.last().unwrap()),
    );

    let (listened, ranked, answers, size) = statistics(&folder.join("statistics"));
    println!(
        "\nAnswers of the statistics, each day's totals a record of {:.1} kB, in a database file: \
         `statistics.listening` of {LISTENING_DAYS} days, which takes {answers} answers, and `statistics.top` of \
         {TOP_DAYS}; {} and {} answers, in milliseconds.\n",
        size as f64 / 1_000.0,
        listened.len(),
        ranked.len()
    );
    println!("| Answer | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|");
    for (name, samples) in [
        ("`statistics.listening`", listened),
        ("`statistics.top`", ranked),
    ] {
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {:.3} | {:.3} | {:.3} | {:.0} |",
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(PRESS_FEEDBACK)
        );
        over |= p95 > PRESS_FEEDBACK;
    }

    let interacted = interactions(&folder.join("interactions"));
    println!(
        "\nAnswers of the statistics of interaction records, each day's totals a record of {:.1} kB, in a database \
         file: `statistics.blocked` and `statistics.limits` of {LISTENING_DAYS} days, which take {} and {} answers, \
         and `statistics.unused` of {TOP_DAYS} days of {} profiles; {}, {} and {} answers, in milliseconds.\n",
        interacted.size as f64 / 1_000.0,
        interacted.blocked_answers,
        interacted.limits_answers,
        COUNTED.len(),
        interacted.blocked.len(),
        interacted.limits.len(),
        interacted.unused.len(),
    );
    println!("| Answer | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|");
    for (name, samples) in [
        ("`statistics.blocked`", interacted.blocked),
        ("`statistics.limits`", interacted.limits),
        ("`statistics.unused`", interacted.unused),
    ] {
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {:.3} | {:.3} | {:.3} | {:.0} |",
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(PRESS_FEEDBACK)
        );
        over |= p95 > PRESS_FEEDBACK;
    }

    println!(
        "\nWhat an hour of playing writes to the state store, noon to one, after a morning of playing as long: each \
         profile {PLAYS_A_MINUTE} plays a minute, skipping; in kB.\n"
    );
    println!(
        "| Day | Profiles | Batches of the fold | Largest day's record | The fold's records | The fold, logged | \
         The entries, logged | All logged | Copied into the database | All told |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    let kb = |bytes: u64| bytes as f64 / 1_000.0;
    for (variety, players) in [(VARIED, 1), (THE_MOST, 1), (THE_MOST, 3)] {
        let hour = an_hour(&folder.join("an-hour"), variety, players);
        println!(
            "| {} | {players} | {} | {:.1} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} |",
            variety.name,
            hour.fold.batches,
            kb(hour.fold.largest),
            kb(hour.fold.records),
            kb(hour.fold.logged),
            kb(hour.entries),
            kb(hour.logged),
            kb(hour.copied),
            kb(hour.logged + hour.copied),
        );
    }

    let _ = std::fs::remove_dir_all(&folder);
    if over {
        println!("\n**A 95th percentile above exceeds its budget on this machine.**");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
