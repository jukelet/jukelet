//! Record identifiers (ADR 0020, F-NODE-3): the time service's time, a counter and the node, each one after every
//! identifier the node made before, also when the time goes back (ADR 0033) and across a restart.

use jukelet_core::identifiers::{self, RESERVE_MS};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::storage::{MemoryStore, Record, Store, Write};
use jukelet_core::time::Reading;
use jukelet_core::{Core, Event, Input, Output, Setup, StationSetup};
use jukelet_domain::id::{ConfigKey, NodeId, RecordId, RecordKind};
use jukelet_domain::screen::Screen;
use std::collections::BTreeMap;

const HOUR: u64 = 3_600_000;
/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;
/// A made-up node.
const NODE: NodeId = NodeId::new(0x0123_4567_89ab_cdef);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn core() -> Core {
    let family = Profile::new(key("family"), "Family", key("home"));
    Core::new(Setup {
        stations: vec![StationSetup::new(
            key("home"),
            Profiles::new(vec![family], &key("family")).unwrap(),
            key("speaker"),
        )],
        screens: BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", []).unwrap())]),
        ..Default::default()
    })
}

/// A core of the node [`NODE`].
fn node() -> Core {
    let mut core = core();
    assert_eq!(core.step(Input::NodeIdentified { node: NODE }), []);
    core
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

/// The record that a write keeps, as the store gives it back at the next start.
fn record(write: Write) -> Record {
    match write {
        Write::Put {
            collection,
            key,
            value,
        } if collection == identifiers::COLLECTION => Record { key, value },
        other => panic!("not a write of the identifiers' collection: {other:?}"),
    }
}

/// Identifiers of `count` events, and the records their writes keep, the last of each key as a store keeps them.
fn made(core: &mut Core, count: usize) -> (Vec<RecordId>, Vec<Record>) {
    let mut ids = Vec::new();
    let mut kept = BTreeMap::new();
    for _ in 0..count {
        let (id, write) = core.record_id(RecordKind::Event);
        ids.push(id);
        if let Some(record) = write.map(record) {
            kept.insert(record.key.clone(), record);
        }
    }
    (ids, kept.into_values().collect())
}

fn restored(records: Vec<Record>) -> Core {
    let mut core = node();
    let outputs = core.step(Input::Restored {
        collection: identifiers::COLLECTION.into(),
        records,
    });
    assert_eq!(outputs, []);
    core
}

#[test]
fn the_identifiers_clock_is_one_of_the_collections_kept_across_a_restart() {
    assert!(jukelet_core::RESTORED.contains(&identifiers::COLLECTION));
}

#[test]
fn identifiers_take_the_time_service_s_time_and_count_within_a_millisecond() {
    let mut core = node();
    read(&mut core, 0, NOON, false);
    let (ids, _) = made(&mut core, 3);
    let at = core.now().unwrap().unix_ms;
    let seen: Vec<_> = (ids.iter())
        .map(|id| (id.kind(), id.time_ms(), id.counter(), id.node()))
        .collect();
    assert_eq!(
        seen,
        [
            (RecordKind::Event, at, 0, NODE),
            (RecordKind::Event, at, 1, NODE),
            (RecordKind::Event, at, 2, NODE)
        ],
        "an uncertain time is taken as it is"
    );

    read(&mut core, 5000, NOON + 5000, true);
    let (later, _) = core.record_id(RecordKind::Event);
    assert_eq!(later.time_ms(), core.now().unwrap().unix_ms);
    assert!(later.time_ms() > at, "{later:?}");
    assert_eq!(later.counter(), 0);
    assert!(ids.is_sorted() && ids[2] < later);
    assert!(later.to_string() > ids[2].to_string(), "the texts sort too");

    let (session, _) = core.record_id(RecordKind::Session);
    assert_eq!(
        (session.kind(), session.time_ms(), session.counter()),
        (RecordKind::Session, later.time_ms(), 1),
        "one clock for every kind"
    );
    assert!(session.to_string().starts_with("ses_"));
}

#[test]
fn identifiers_keep_their_order_when_a_trusted_time_goes_back() {
    // ADR 0033: an uncertain clock two years ahead, then the first synchronisation.
    let ahead = 730 * 24 * HOUR;
    let mut core = node();
    read(&mut core, 0, NOON + ahead, false);
    let (before, _) = core.record_id(RecordKind::History);
    read(&mut core, 1000, NOON, true);
    assert_eq!(core.now().unwrap().unix_ms, NOON);

    let (after, _) = core.record_id(RecordKind::History);
    assert!(after > before);
    assert_eq!(
        (after.time_ms(), after.counter()),
        (before.time_ms(), 1),
        "the identifiers keep their time and count on"
    );
}

#[test]
fn a_full_counter_carries_into_the_next_millisecond() {
    let mut core = node();
    read(&mut core, 0, NOON, true);
    let at = core.now().unwrap().unix_ms;
    let (ids, kept) = made(&mut core, 65_537);
    assert_eq!(
        (ids[65_535].time_ms(), ids[65_535].counter()),
        (at, u16::MAX)
    );
    assert_eq!((ids[65_536].time_ms(), ids[65_536].counter()), (at + 1, 0));
    assert!(ids.is_sorted());
    assert_eq!(kept.len(), 1);
}

#[test]
fn the_time_up_to_which_identifiers_go_is_kept_once_in_a_while() {
    let mut core = node();
    read(&mut core, 0, NOON, true);
    let at = core.now().unwrap().unix_ms;
    let (first, write) = core.record_id(RecordKind::Event);
    let kept = record(write.expect("the first identifier keeps how far identifiers go"));
    assert_eq!(kept.key, identifiers::KEY);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&kept.value).unwrap(),
        serde_json::json!({ "until-ms": at + RESERVE_MS })
    );
    assert_eq!(first.time_ms(), at);

    read(&mut core, RESERVE_MS - 1, NOON + RESERVE_MS - 1, true);
    assert_eq!(
        core.record_id(RecordKind::Event).1,
        None,
        "within the time kept"
    );
    read(&mut core, RESERVE_MS + 1, NOON + RESERVE_MS + 1, true);
    assert!(core.record_id(RecordKind::Event).1.is_some(), "beyond it");
}

#[test]
fn identifiers_after_a_restart_come_after_every_one_made_before_it() {
    let mut before = node();
    read(&mut before, 0, NOON, true);
    let (mut ids, kept) = made(&mut before, 2);
    assert_eq!(kept.len(), 1);
    read(&mut before, 50_000, NOON + 50_000, true);
    // The power is cut after these, with only what the batches before kept.
    let (last, more) = made(&mut before, 2);
    assert_eq!(more, [], "within the time kept");
    ids.extend(last);

    // The clock is behind after the restart, and the kept time of the time service was lost.
    let mut after = restored(kept);
    read(&mut after, 0, NOON - HOUR, true);
    let (next, write) = after.record_id(RecordKind::Event);
    assert!(ids.iter().all(|id| *id < next), "{next:?} after {ids:?}");
    assert!(
        write.is_some(),
        "the first identifier after a restart keeps a new time"
    );

    // Before the first reading of the clock as well.
    let mut unread = restored(vec![record(write.unwrap())]);
    let (next_again, _) = unread.record_id(RecordKind::Event);
    assert!(next < next_again);
}

#[test]
fn identifiers_carry_node_0_until_the_host_says_the_node() {
    let mut core = core();
    assert_eq!(core.node(), NodeId::default());
    assert_eq!(core.record_id(RecordKind::Audit).0.node(), NodeId::new(0));
    core.step(Input::NodeIdentified { node: NODE });
    assert_eq!(core.node(), NODE);
    let (id, _) = core.record_id(RecordKind::Audit);
    assert_eq!(id.node(), NODE);
    assert!(id.to_string().starts_with("aud_"));
}

#[test]
fn a_kept_time_that_cannot_be_read_is_said_and_passed_over() {
    let mut core = node();
    let outputs = core.step(Input::Restored {
        collection: identifiers::COLLECTION.into(),
        records: vec![Record {
            key: identifiers::KEY.into(),
            value: b"{\"until\": soon}".to_vec(),
        }],
    });
    assert_eq!(
        outputs,
        [Output::Event(Event::StateNotRead {
            collection: identifiers::COLLECTION.into(),
            key: identifiers::KEY.into(),
        })]
    );
    read(&mut core, 0, NOON, true);
    let (id, _) = core.record_id(RecordKind::Event);
    assert_eq!(id.time_ms(), core.now().unwrap().unix_ms);
}

#[test]
fn a_batch_that_is_not_kept_makes_the_next_identifier_keep_the_time_again() {
    let mut core = node();
    read(&mut core, 0, NOON, true);
    let (_, kept) = core.record_id(RecordKind::Event);
    assert!(kept.is_some());
    assert_eq!(core.record_id(RecordKind::Event).1, None);

    // The disk was full: the batch with the time kept was not.
    core.step(Input::StoreFailed {
        reason: "no space left".into(),
        writes: kept.into_iter().collect(),
    });
    let (_, again) = core.record_id(RecordKind::Event);
    assert!(again.is_some(), "the time is kept again");
}

/// A batch that did not hold the time kept, or a journal of the host's own that is told with no writes, leaves the
/// time as kept: the next identifier writes nothing.
#[test]
fn a_batch_without_the_time_kept_that_is_not_kept_leaves_it_kept() {
    let mut core = node();
    read(&mut core, 0, NOON, true);
    assert!(core.record_id(RecordKind::Event).1.is_some());

    core.step(Input::StoreFailed {
        reason: "the audit trail was not written".into(),
        writes: Vec::new(),
    });
    core.step(Input::StoreFailed {
        reason: "no space left".into(),
        writes: vec![Write::Put {
            collection: "progress".into(),
            key: "mia".into(),
            value: vec![1],
        }],
    });
    assert_eq!(core.record_id(RecordKind::Event).1, None);
}

#[test]
fn identifiers_made_before_the_first_reading_of_the_clock_are_kept_too() {
    let mut first = node();
    let (id, write) = first.record_id(RecordKind::Event);
    assert_eq!(id.time_ms(), 0);
    let write = write.expect("the first identifier keeps how far identifiers go");

    let mut after = restored(vec![record(write)]);
    let (next, _) = after.record_id(RecordKind::Event);
    assert!(id < next, "{next:?} after {id:?}");
}

#[test]
fn a_kept_time_at_the_last_time_an_identifier_holds_is_not_read() {
    let mut core = node();
    let last = serde_json::json!({ "until-ms": RecordId::LAST_MS });
    let outputs = core.step(Input::Restored {
        collection: identifiers::COLLECTION.into(),
        records: vec![Record {
            key: identifiers::KEY.into(),
            value: serde_json::to_vec(&last).unwrap(),
        }],
    });
    assert_eq!(
        outputs,
        [Output::Event(Event::StateNotRead {
            collection: identifiers::COLLECTION.into(),
            key: identifiers::KEY.into(),
        })]
    );
    read(&mut core, 0, NOON, true);
    let (one, _) = core.record_id(RecordKind::Event);
    let (two, _) = core.record_id(RecordKind::Event);
    assert!(one < two, "identifiers still differ: {one:?} {two:?}");
}

#[test]
fn after_a_restore_identifiers_begin_past_what_the_copied_node_made_since() {
    // The node keeps its first time; a backup is taken; the node goes on for ten minutes.
    let mut before = node();
    read(&mut before, 0, NOON, true);
    let (_, kept) = made(&mut before, 1);
    let mut backup = MemoryStore::new();
    let writes = (kept.into_iter()).map(|record| Write::Put {
        collection: identifiers::COLLECTION.into(),
        key: record.key,
        value: record.value,
    });
    backup.apply(writes.collect()).unwrap();
    let ten_minutes = 10 * 60_000;
    read(&mut before, ten_minutes, NOON + ten_minutes, true);
    let (since, _) = made(&mut before, 3);

    // The backup is put back and the node starts again, at the time it stopped.
    identifiers::mark_restored(&mut backup).unwrap();
    let mut after = restored(backup.scan(identifiers::COLLECTION, "", 10).unwrap());
    read(&mut after, 0, NOON + ten_minutes, true);
    let (next, write) = after.record_id(RecordKind::Event);
    assert!(
        since.iter().all(|id| *id < next),
        "{next:?} after {since:?}"
    );
    assert_eq!(next.time_ms(), NOON + ten_minutes + RESERVE_MS + 1);
    let write = record(write.expect("the restored node keeps its time at once"));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&write.value).unwrap(),
        serde_json::json!({ "until-ms": next.time_ms() + RESERVE_MS }),
        "and the mark of the restore is gone"
    );
}

#[test]
fn a_store_without_a_kept_time_is_marked_as_restored_too() {
    let mut store = MemoryStore::new();
    identifiers::mark_restored(&mut store).unwrap();
    let mut core = restored(store.scan(identifiers::COLLECTION, "", 10).unwrap());
    read(&mut core, 0, NOON, true);
    let (id, _) = core.record_id(RecordKind::Event);
    assert_eq!(id.time_ms(), NOON + RESERVE_MS + 1);
}

#[test]
fn identifiers_made_after_a_restore_before_a_reading_of_the_clock_keep_the_mark() {
    let mut store = MemoryStore::new();
    identifiers::mark_restored(&mut store).unwrap();
    let mut core = restored(store.scan(identifiers::COLLECTION, "", 10).unwrap());
    let (_, write) = core.record_id(RecordKind::Event);
    let write = record(write.expect("the time is kept"));

    // The node stops before its clock is read, and starts again.
    let mut again = restored(vec![write]);
    read(&mut again, 0, NOON, true);
    let (id, _) = again.record_id(RecordKind::Event);
    assert_eq!(id.time_ms(), NOON + RESERVE_MS + 1);
}
