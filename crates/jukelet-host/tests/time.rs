//! The time service through a node (ADR 0018, NF-OFF-4): the node reads the clock the program gives it, with the
//! offset of the household's time zone; the last known time is kept in the state database, so that a restart with a
//! clock that is behind starts uncertain at the kept time (S-27, its first criterion); a time zone the database does
//! not have is refused with the configuration.

mod common;

use common::*;
use jukelet_core::time::Confidence;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const HOUR: u64 = 3_600_000;
/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

/// A clock the test sets.
#[derive(Clone)]
struct Set(Arc<Mutex<WallClock>>);

impl Set {
    fn new(unix_ms: u64, synchronised: bool) -> Self {
        Self(Arc::new(Mutex::new(WallClock {
            unix_ms,
            synchronised,
        })))
    }

    fn set(&self, unix_ms: u64, synchronised: bool) {
        *self.0.lock().unwrap() = WallClock {
            unix_ms,
            synchronised,
        };
    }
}

impl Clock for Set {
    fn read(&self) -> WallClock {
        *self.0.lock().unwrap()
    }
}

fn household() -> String {
    format!("{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n")
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("time")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the state database in `folder`, with the simulators and the clock.
fn node(folder: &Path, clock: &Set) -> Node {
    let config = jukelet_host::config::parse(&household(), "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let plugins = Simulators::default();
    let mut node =
        Node::start_keeping(folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(clock.clone()));
    node
}

#[test]
fn a_node_without_a_clock_has_no_time_and_one_with_a_clock_reads_it_with_the_zone() {
    let config = jukelet_host::config::parse(&household(), "home.yaml").unwrap();
    let mut node = Node::start(&config, &Simulators::default(), None).unwrap();
    node.take_log();
    node.advance(READ_CLOCK_EVERY);
    assert_eq!(node.time(), None);

    let clock = Set::new(NOON, true);
    node.use_clock(Box::new(clock.clone()));
    let now = node.time().expect("read at once");
    // Warsaw is an hour ahead of UTC in December.
    assert_eq!(
        (now.unix_ms, now.confidence, now.offset_s),
        (NOON, Confidence::Trusted, 3600)
    );
    assert_eq!(
        node.take_log(),
        Vec::<String>::new(),
        "a synchronised clock is not worth a line"
    );

    // Read again every few seconds: the clock is no longer synchronised.
    clock.set(NOON + 5000, false);
    node.advance(READ_CLOCK_EVERY);
    assert_eq!(node.time().unwrap().confidence, Confidence::Uncertain);
    let said = node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("the time is uncertain")),
        "{said:?}"
    );
    clock.set(NOON + 10_000, true);
    node.advance(READ_CLOCK_EVERY);
    let said = node.take_log();
    assert!(
        said.iter().any(|line| line.contains("synchronised again")),
        "{said:?}"
    );
}

/// S-27, its first criterion, through the state database: the node restarts with no network and its clock behind.
#[test]
fn s27_a_restart_with_a_clock_behind_starts_uncertain_at_the_kept_time() {
    let folder = folder("restart");
    let clock = Set::new(NOON, true);
    let mut first = node(&folder, &clock);
    clock.set(NOON + 5000, true);
    first.advance(READ_CLOCK_EVERY);
    first.shut_down();
    drop(first);

    let clock = Set::new(NOON - 24 * HOUR, false);
    let second = node(&folder, &clock);
    let now = second.time().unwrap();
    assert_eq!(now.confidence, Confidence::Uncertain);
    assert_eq!(now.unix_ms, NOON + 5000);
    assert_eq!(now.date.to_string(), "2026-12-03");
}

#[test]
fn a_time_zone_the_database_does_not_have_is_refused_with_the_configuration() {
    let text = format!("{HOUSEHOLD}household: {{ timezone: Europe/Atlantis }}\n");
    let problems = jukelet_host::config::parse(&text, "home.yaml").unwrap_err();
    assert!(
        problems.iter().any(|problem| {
            let text = problem.to_string();
            text.contains("household.timezone") || text.contains("Europe/Atlantis")
        }),
        "{problems:?}"
    );
}

/// The offset comes from the time the node reports, not from the system's clock: a board that starts in summer
/// without a network and with its clock at 1970 has the summer's offset of its zone (found by the review of A1).
#[test]
fn an_uncertain_start_takes_the_offset_at_the_kept_time() {
    let folder = folder("summer");
    // 2026-07-10 20:30 UTC.
    let summer = 1_783_715_400_000;
    let mut first = node(&folder, &Set::new(summer, true));
    first.shut_down();
    drop(first);

    let second = node(&folder, &Set::new(0, false));
    let now = second.time().unwrap();
    assert_eq!((now.unix_ms, now.offset_s), (summer, 7200));
    // 22:30 in Warsaw: still the 10th.
    assert_eq!(now.date.to_string(), "2026-07-10");
}

/// ADR 0033 through the state database: a board whose clock module is two years ahead starts with an empty state
/// folder and no network, and is restarted; when the clock is synchronised, the time and the household date go back
/// to it, and the log says how far. S-27's first criterion still holds for a time that was trusted.
#[test]
fn a_clock_far_ahead_goes_back_at_the_first_synchronisation_after_a_restart() {
    let folder = folder("ahead");
    let ahead = 730 * 24 * HOUR;
    let clock = Set::new(NOON + ahead, false);
    let mut first = node(&folder, &clock);
    assert_eq!(first.time().unwrap().date.to_string(), "2028-12-02");
    first.shut_down();
    drop(first);

    let clock = Set::new(NOON + ahead, false);
    let mut second = node(&folder, &clock);
    assert_eq!(second.time().unwrap().date.to_string(), "2028-12-02");
    second.take_log();
    clock.set(NOON, true);
    second.advance(READ_CLOCK_EVERY);
    let now = second.time().unwrap();
    assert_eq!(
        (now.unix_ms, now.confidence, now.date.to_string().as_str()),
        (NOON, Confidence::Trusted, "2026-12-03")
    );
    let said = second.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("730 days 0 h behind") && line.contains("goes back")),
        "{said:?}"
    );
    second.shut_down();
    drop(second);

    // Kept as trusted now: a restart with the clock ahead and a time server a day behind takes nothing back.
    let clock = Set::new(NOON + ahead, false);
    let mut third = node(&folder, &clock);
    clock.set(NOON - 24 * HOUR, true);
    third.advance(READ_CLOCK_EVERY);
    let now = third.time().unwrap();
    assert!(now.unix_ms >= NOON, "{now:?}");
    assert_eq!(now.date.to_string(), "2026-12-03");
    let said = third.take_log();
    assert!(
        said.iter().any(
            |line| line.contains("no further than the last trusted time")
                && line.contains("date stays")
        ),
        "{said:?}"
    );
}
