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
//!   last 180 of its totals, the node folds the year into its totals, which a trim waits for, and then trims the rest
//!   a step at each tick, the plays and the totals of the days before; this measures every tick of the trim until it
//!   is done;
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
//! - **a tick that folds a minute**: ten plays of the last day, twenty entries, recorded in a minute, which the node
//!   folds at the next fold of every minute;
//! - **the last day from the start, with the index**: the same period as above, which the day index now begins at the
//!   day's first play.
//!
//! The run fails as well if the 95th percentile of a tick that folds exceeds the budget of press feedback. It reports
//! how long `jukeletd history rebuild` takes to make the year's totals again, which runs only while no node does.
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
use jukelet_api::history::{List, Listened};
use jukelet_core::history::Folded;
use jukelet_core::storage::{Store, Write};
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
use std::path::Path;
use std::process::ExitCode;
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
const MINUTE: Duration = Duration::from_secs(60);
/// How many times the year is folded from the start, and how many minutes of plays are folded.
const CATCH_UPS: usize = 5;
const MINUTES: u64 = 60;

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
    let reader = SqliteStore::open(folder.join("state.db")).expect("the store opens again");
    while !(folded(&reader, "mia") && folded(&reader, "leo")) {
        node.advance(TICK);
    }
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
    let mut tick = MINUTE;
    while !(folded(reader, "mia") && folded(reader, "leo")) {
        assert!(ticks.len() < 100, "the node folds the year");
        let started = Instant::now();
        node.advance(tick);
        ticks.push(started.elapsed());
        tick = TICK;
    }
    ticks
}

/// The time of the tick at which the node folds the plays of Mia's that `reader` records in a minute, [`MINUTES`]
/// times.
fn minutes(node: &mut Node, reader: &mut SqliteStore) -> Vec<Duration> {
    let last_day = date(DAYS - 1);
    let mut session = DAYS * PLAYS_A_DAY;
    let mut ticks = Vec::new();
    for minute in 0..MINUTES {
        let at = NEW_YEAR + DAYS * DAY_MS - DAY_MS / 2 + minute * 60_000;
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
        let mut tick = MINUTE;
        while !folded(reader, "mia") {
            assert!(
                ticks.len() < 10 * MINUTES as usize,
                "the node folds each minute"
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
    let minutes = minutes(&mut node, &mut reader);
    println!(
        "\nThe totals of the year, folded {CATCH_UPS} times from the start, and {MINUTES} minutes of ten plays each; in \
         milliseconds.\n"
    );
    println!("| Measured | Times | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|---|");
    for (name, mut samples) in [
        ("A tick that folds the year", years),
        ("A tick that folds a minute", minutes),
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
        "\nKeeping the history, {ROUNDS} times over a new database file of the year: {}; in milliseconds.\n",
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

    let _ = std::fs::remove_dir_all(&folder);
    if over {
        println!("\n**A 95th percentile above exceeds its budget on this machine.**");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
