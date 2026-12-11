//! A state database read as it was at one moment (`Snapshot`, ADR 0006): everything in order, nothing committed after
//! the moment, also while another connection commits, and nothing of a schema this program does not know.

use jukelet_core::storage::{Purge, Store, StoreError, Write};
use jukelet_host::storage::{Snapshot, SqliteStore};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A fresh folder for one test, below Cargo's directory for test files.
fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("snapshot")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn put(collection: &str, key: &str, value: &[u8]) -> Write {
    Write::Put {
        collection: collection.into(),
        key: key.into(),
        value: value.into(),
    }
}

fn append(journal: &str, entry: &[u8]) -> Write {
    Write::Append {
        journal: journal.into(),
        entry: entry.into(),
    }
}

/// Every record, journal and entry, each in the order of its bytes or its position, with the last position of a journal
/// whose first entries were dropped.
#[test]
fn a_snapshot_gives_everything_in_order() {
    let database = folder("in-order").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    store
        .apply(vec![
            put("progress", "b", b"2"),
            put("favourites", "z", b"{}"),
            put("progress", "a", &[0, 0xff]),
            put("progress", "\u{e9}", b"3"),
            append("rules", b"one"),
            append("rules", b"two"),
            append("blocked", b"three"),
            Write::Truncate {
                journal: "rules".into(),
                before: 2,
            },
        ])
        .unwrap();

    let snapshot = Snapshot::open(&database).unwrap();
    assert_eq!(snapshot.schema(), 1);
    let mut records = Vec::new();
    snapshot
        .records(|collection, key, value| -> Result<(), StoreError> {
            records.push((collection.to_owned(), key.to_owned(), value.to_vec()));
            Ok(())
        })
        .unwrap();
    let expected = [
        ("favourites", "z", &b"{}"[..]),
        ("progress", "a", &[0, 0xff][..]),
        ("progress", "b", &b"2"[..]),
        ("progress", "\u{e9}", &b"3"[..]),
    ]
    .map(|(collection, key, value)| (collection.to_owned(), key.to_owned(), value.to_vec()));
    assert_eq!(records, expected);
    assert_eq!(
        snapshot.journals().unwrap(),
        vec![("blocked".to_owned(), 1), ("rules".to_owned(), 2)]
    );
    let mut entries = Vec::new();
    snapshot
        .entries("rules", |position, entry| -> Result<(), StoreError> {
            entries.push((position, entry.to_vec()));
            Ok(())
        })
        .unwrap();
    assert_eq!(entries, vec![(2, b"two".to_vec())]);

    // What `each` returns stops the reading.
    let mut seen = 0;
    let stopped = snapshot.records(|_, _, _| {
        seen += 1;
        Err(StoreError::Failed("enough".into()))
    });
    assert_eq!(stopped, Err(StoreError::Failed("enough".into())));
    assert_eq!(seen, 1);
}

/// A database of a newer schema, or one that is not there, is not read.
#[test]
fn a_snapshot_of_a_database_it_does_not_know_is_refused() {
    let folder = folder("refused");
    let newer = folder.join("newer.db");
    drop(SqliteStore::open(&newer).unwrap());
    let connection = rusqlite::Connection::open(&newer).unwrap();
    connection.execute_batch("PRAGMA user_version = 2").unwrap();
    drop(connection);
    let refused = Snapshot::open(&newer).err().unwrap().to_string();
    assert!(refused.contains("written by a newer version"), "{refused}");
    assert!(Snapshot::open(&folder.join("none.db")).is_err());
    assert!(!folder.join("none.db").exists());
}

/// The reading is one transaction: checked with the SQLite this program is built with. After the first record it waits
/// until another connection has committed three more batches, each of which changes the first record, the last one and
/// the journal together; what it reads after is still of its moment.
#[test]
fn a_snapshot_read_while_the_database_is_written_is_of_one_moment() {
    let database = folder("while-written").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    let round = |round: u64| {
        let value = round.to_string().into_bytes();
        vec![
            put("a-first", "round", &value),
            append("rounds", &value),
            put("z-last", "round", &value),
        ]
    };
    store.apply(round(1)).unwrap();

    let committed = Arc::new(AtomicU64::new(1));
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (committed, stop) = (committed.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut next = 2;
            while !stop.load(Ordering::Relaxed) {
                store.apply(round(next)).unwrap();
                committed.store(next, Ordering::Release);
                next += 1;
            }
        })
    };

    let snapshot = Snapshot::open(&database).unwrap();
    let number = |value: &[u8]| -> u64 { std::str::from_utf8(value).unwrap().parse().unwrap() };
    let (mut first, mut last) = (None, None);
    snapshot
        .records(|collection, _, value| -> Result<(), StoreError> {
            match collection {
                "a-first" => {
                    first = Some(number(value));
                    let waited = Instant::now();
                    while committed.load(Ordering::Acquire) < number(value) + 3 {
                        assert!(
                            waited.elapsed() < Duration::from_secs(30),
                            "the writer goes on"
                        );
                        std::thread::yield_now();
                    }
                }
                _ => last = Some(number(value)),
            }
            Ok(())
        })
        .unwrap();
    let mut entries = 0;
    snapshot
        .entries("rounds", |_, _| -> Result<(), StoreError> {
            entries += 1;
            Ok(())
        })
        .unwrap();
    let journals = snapshot.journals().unwrap();
    drop(snapshot);
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();

    let first = first.unwrap();
    assert!(committed.load(Ordering::Acquire) >= first + 3);
    assert_eq!(last, Some(first), "both records of one round");
    assert_eq!(entries, first, "the entries of the same moment");
    assert_eq!(journals, vec![("rounds".to_owned(), first)]);
}

/// A snapshot is a reader that is reading for as long as it is kept, as a backup being taken is: a purge meanwhile
/// is held, and done once the snapshot is dropped.
#[test]
fn a_purge_while_a_snapshot_is_kept_is_held() {
    let database = folder("purge").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    store
        .apply(
            (1..=20)
                .map(|number| append("history/made-up", format!("{number}").as_bytes()))
                .collect(),
        )
        .unwrap();
    let snapshot = Snapshot::open(&database).unwrap();
    store
        .apply(vec![Write::Erase {
            journal: "history/made-up".into(),
            from: 5,
            before: 10,
        }])
        .unwrap();
    assert_eq!(store.purge(), Ok(Purge::Held));
    // The snapshot still gives what was erased after it began.
    let mut positions = Vec::new();
    snapshot
        .entries::<StoreError>("history/made-up", |position, _| {
            positions.push(position);
            Ok(())
        })
        .unwrap();
    assert_eq!(positions, (1..=20).collect::<Vec<_>>());
    drop(snapshot);
    assert_eq!(store.purge(), Ok(Purge::Done));
}
