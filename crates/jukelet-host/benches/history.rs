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
//! - **the last day from the start**: the period of the year's last day asked for without a position, which reads as
//!   many entries as an answer reads for starts and finds none in the period;
//! - **the most an answer reads**: a period whose hundredth play comes at the last entry an answer reads for starts,
//!   with a play whose end is never found, so that the answer reads as far for ends as it may.
//!
//! Beside them it reports how many answers and how long, all told, it takes to read the whole year, and to reach the
//! last day from the start, as the command line does when it is asked for that day; between two answers the node
//! takes presses.
//!
//! The run fails if the 95th percentile of one answer exceeds the budget of press feedback for the Full variant, which
//! a press waiting behind it would spend. The budgets are for a Raspberry Pi 4, and this runs wherever it is started,
//! so on a build machine the check only catches a regression of one or two orders of magnitude; the table is the
//! result worth reading.
//!
//! ```sh
//! cargo bench -p jukelet-host --bench history
//! ```

use jukelet_api::history::{List, Listened};
use jukelet_core::storage::{Store, Write};
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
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

/// Leo's history: the starts of 2026-01-01 an answer reads past for a period of 2026-01-02, then that day's hundred
/// plays on speakers of their own, whose ends never come, and more plays than an answer reads for their ends.
fn the_most() -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    let mut session = 0;
    let mut start = |output: String, date: &str| {
        session += 1;
        started(session, NEW_YEAR + session * 1_000, &output, Some(date))
    };
    for _ in 0..ENTRIES_AT_ONCE - 100 {
        entries.push(start("tab".into(), "2026-01-01"));
    }
    for speaker in 0..100 {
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
    let _ = std::fs::remove_dir_all(&folder);
    if over {
        println!("\n**A 95th percentile above exceeds its budget on this machine.**");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
