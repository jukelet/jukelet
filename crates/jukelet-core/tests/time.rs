//! The time service through the core (ADR 0018, NF-OFF-4): readings of the host's clock become a time with a
//! confidence and a household date, the last known time is kept in the store and restored, and a restart with a clock
//! that is behind starts uncertain at the kept time (S-27, its first criterion).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::{self, Confidence, Reading};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::screen::Screen;
use std::collections::BTreeMap;

const HOUR: u64 = 3_600_000;
/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn core() -> Core {
    let family = Profile::new(key("family"), "Family", key("home"));
    Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: key("home"),
            profiles: Profiles::new(vec![family], &key("family")).unwrap(),
            output: key("speaker"),
            light: None,
        }],
        screens: BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", []).unwrap())]),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Default::default(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    })
}

fn read(core: &mut Core, running_ms: u64, unix_ms: u64, synchronised: bool) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms,
            unix_ms,
            synchronised,
            offset_s: 3600,
        },
    })
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            Output::Effect(_) => None,
        })
        .collect()
}

/// The records of the time service's collection among the writes of the outputs.
fn kept(outputs: &[Output]) -> Vec<Record> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == time::COLLECTION => Some(Record {
                key: key.clone(),
                value: value.clone(),
            }),
            _ => None,
        })
        .collect()
}

#[test]
fn the_time_service_is_one_of_the_collections_kept_across_a_restart() {
    assert!(jukelet_core::RESTORED.contains(&time::COLLECTION));
}

#[test]
fn the_first_reading_says_the_confidence_and_the_date_and_keeps_the_time() {
    let mut core = core();
    assert_eq!(core.now(), None);
    let outputs = read(&mut core, 0, NOON, true);
    let date = "2026-12-03".parse().unwrap();
    assert_eq!(
        events(&outputs),
        [
            &Event::ClockConfidenceChanged {
                confidence: Confidence::Trusted
            },
            &Event::HouseholdDateChanged { date }
        ]
    );
    assert_eq!(kept(&outputs).len(), 1);
    let now = core.now().unwrap();
    assert_eq!(
        (now.unix_ms, now.confidence, now.date),
        (NOON, Confidence::Trusted, date)
    );
    // Nothing changed and the minute is not over: nothing is said or written.
    assert_eq!(read(&mut core, 1000, NOON + 1000, true), []);
}

#[test]
fn the_time_is_kept_at_shutdown() {
    let mut core = core();
    read(&mut core, 0, NOON, true);
    read(&mut core, 30_000, NOON + 30_000, true);
    let outputs = core.step(Input::ShuttingDown);
    assert_eq!(kept(&outputs).len(), 1);
}

/// S-27, its first criterion: a Raspberry Pi without a clock module restarts with no network and its clock behind.
/// The time is uncertain and not earlier than the last recorded time, and the household date stays.
#[test]
fn s27_a_restart_with_a_clock_behind_is_uncertain_and_never_earlier_than_the_kept_time() {
    let mut before = core();
    read(&mut before, 0, NOON, true);
    let records = kept(&before.step(Input::ShuttingDown));

    let mut after = core();
    let restored = after.step(Input::Restored {
        collection: time::COLLECTION.into(),
        records,
    });
    assert_eq!(restored, []);
    let outputs = read(&mut after, 0, NOON - 24 * HOUR, false);
    assert_eq!(
        events(&outputs),
        [&Event::ClockConfidenceChanged {
            confidence: Confidence::Uncertain
        }]
    );
    let now = after.now().unwrap();
    assert_eq!((now.unix_ms, now.confidence), (NOON, Confidence::Uncertain));
    assert_eq!(now.date.to_string(), "2026-12-03");
    // It moves on by running time.
    read(&mut after, 5000, NOON - 24 * HOUR + 5000, false);
    assert_eq!(after.now().unwrap().unix_ms, NOON + 5000);
}

#[test]
fn a_kept_time_that_cannot_be_read_is_said_and_passed_over() {
    let mut core = core();
    let outputs = core.step(Input::Restored {
        collection: time::COLLECTION.into(),
        records: vec![Record {
            key: time::KEY.into(),
            value: b"not json".to_vec(),
        }],
    });
    assert_eq!(
        events(&outputs),
        [&Event::StateNotRead {
            collection: time::COLLECTION.into(),
            key: time::KEY.into(),
        }]
    );
}

/// A host restores before it reads the clock; one that restores a later date after the first reading says it, and
/// keeps it (found by the review of A1).
#[test]
fn a_later_date_restored_after_the_first_reading_is_said_and_kept() {
    let mut later = core();
    read(&mut later, 0, NOON + 24 * HOUR, true);
    let records = kept(&later.step(Input::ShuttingDown));

    let mut core = core();
    read(&mut core, 0, NOON, false);
    let outputs = core.step(Input::Restored {
        collection: time::COLLECTION.into(),
        records,
    });
    let date = "2026-12-04".parse().unwrap();
    assert_eq!(events(&outputs), [&Event::HouseholdDateChanged { date }]);
    assert_eq!(kept(&outputs).len(), 1);
}

/// ADR 0033: a clock set two years ahead, with no time kept and no network; the first synchronisation takes the time
/// and the household date back, says how far, and keeps the time at once.
#[test]
fn a_trusted_time_replaces_an_uncertain_one_ahead_of_it_and_says_how_far() {
    let ahead = 730 * 24 * HOUR;
    let mut core = core();
    read(&mut core, 0, NOON + ahead, false);
    assert_eq!(core.now().unwrap().date.to_string(), "2028-12-02");

    let outputs = read(&mut core, 1000, NOON, true);
    let date = "2026-12-03".parse().unwrap();
    assert_eq!(
        events(&outputs),
        [
            &Event::ClockConfidenceChanged {
                confidence: Confidence::Trusted
            },
            &Event::TimeWentBack {
                by_ms: ahead + 1000,
                since_trusted: false
            },
            &Event::HouseholdDateChanged { date }
        ]
    );
    assert_eq!(kept(&outputs).len(), 1);
    let now = core.now().unwrap();
    assert_eq!((now.unix_ms, now.date), (NOON, date));

    // Kept as trusted: after a restart with the clock ahead again and then set back, nothing goes back.
    let records = kept(&core.step(Input::ShuttingDown));
    let mut after = self::core();
    after.step(Input::Restored {
        collection: time::COLLECTION.into(),
        records,
    });
    read(&mut after, 0, NOON + ahead, false);
    let outputs = read(&mut after, 1000, NOON - 24 * HOUR, true);
    assert!(
        !(events(&outputs).iter()).any(|event| matches!(event, Event::HouseholdDateChanged { .. })),
        "{outputs:?}"
    );
    assert_eq!(after.now().unwrap().unix_ms, NOON + 1000);
    assert_eq!(after.now().unwrap().date, date);
}

/// A host restores before it reads the clock; one that restores a trusted time after readings that were never
/// trusted and were ahead of it says the kept date, which is earlier, and keeps it (ADR 0033).
#[test]
fn a_trusted_date_restored_after_readings_never_trusted_is_said_and_kept() {
    let mut before = core();
    read(&mut before, 0, NOON, true);
    let records = kept(&before.step(Input::ShuttingDown));

    let mut core = core();
    read(&mut core, 0, NOON + 730 * 24 * HOUR, false);
    let outputs = core.step(Input::Restored {
        collection: time::COLLECTION.into(),
        records,
    });
    let date = "2026-12-03".parse().unwrap();
    assert_eq!(events(&outputs), [&Event::HouseholdDateChanged { date }]);
    assert_eq!(kept(&outputs).len(), 1);
}
