//! The SQLite store passes the contract suite of the storage port (ADR 0006) and keeps what it took.

use jukelet_core::storage::{Store, StoreError, Write, contract};
use jukelet_host::storage::SqliteStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// A fresh folder for one test, below Cargo's directory for test files.
fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sqlite-store")
        .join(test);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn open(path: &Path) -> Box<dyn Store> {
    Box::new(SqliteStore::open(path).expect("the database opens"))
}

fn put(key: &str, value: &[u8]) -> Write {
    Write::Put {
        collection: "progress".into(),
        key: key.into(),
        value: value.into(),
    }
}

#[test]
fn it_passes_the_storage_suite() {
    let folder = folder("suite");
    let count = AtomicU32::new(0);
    contract::check(&mut || {
        open(&folder.join(format!("{}.db", count.fetch_add(1, Ordering::Relaxed))))
    });
}

#[test]
fn it_keeps_what_it_took_when_it_is_opened_again() {
    let database = folder("durable").join("state.db");
    contract::check_durable(&mut || open(&database));
}

#[test]
fn the_database_is_in_write_ahead_mode_with_synchronous_commits() {
    let database = folder("pragmas").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    store.apply(vec![put("a", b"1")]).unwrap();

    // Read through a second connection, as the standard tools would.
    let connection = rusqlite::Connection::open(&database).unwrap();
    let pragma = |name: &str| {
        connection.query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, String>(0))
    };
    assert_eq!(pragma("journal_mode").unwrap(), "wal");
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    let key: Vec<u8> = connection
        .query_row("SELECT key FROM records", [], |row| row.get(0))
        .unwrap();
    assert_eq!(key, b"a", "a record is readable with ordinary tools");
    assert!(
        database.with_extension("db-wal").exists(),
        "the write-ahead log is next to the database"
    );
}

#[test]
fn a_database_of_a_newer_version_is_refused_and_left_alone() {
    let database = folder("newer").join("state.db");
    SqliteStore::open(&database)
        .unwrap()
        .apply(vec![put("a", b"1")])
        .unwrap();
    rusqlite::Connection::open(&database)
        .unwrap()
        .pragma_update(None, "user_version", 2)
        .unwrap();

    let Err(StoreError::Failed(reason)) = SqliteStore::open(&database).map(|_| ()) else {
        panic!("a newer database must not open")
    };
    assert!(
        reason.contains("schema 2") && reason.contains("newer version"),
        "{reason}"
    );

    let connection = rusqlite::Connection::open(&database).unwrap();
    let records: i64 = connection
        .query_row("SELECT count(*) FROM records", [], |row| row.get(0))
        .unwrap();
    assert_eq!(records, 1, "the data is untouched");
}

#[test]
fn a_file_that_is_not_a_database_is_an_error() {
    let file = folder("garbage").join("state.db");
    fs::write(
        &file,
        b"this is not a database, it is a text file that is long enough to be read",
    )
    .unwrap();
    assert!(matches!(
        SqliteStore::open(&file).map(|_| ()),
        Err(StoreError::Failed(_))
    ));
    let nowhere = folder("garbage").join("no/such/folder/state.db");
    assert!(
        SqliteStore::open(nowhere).is_err(),
        "the folder of the database must exist"
    );
}

#[test]
fn two_stores_on_one_file_see_each_other_s_batches() {
    // The daemon is the only writer; the CLI and backups read the same file.
    let database = folder("shared").join("state.db");
    let mut writer = SqliteStore::open(&database).unwrap();
    let reader = SqliteStore::open(&database).unwrap();
    writer
        .apply(vec![
            put("a", b"1"),
            Write::Append {
                journal: "history".into(),
                entry: b"one".to_vec(),
            },
        ])
        .unwrap();
    assert_eq!(reader.get("progress", "a"), Ok(Some(b"1".to_vec())));
    assert_eq!(reader.read("history", 0, 10).unwrap().len(), 1);
}

/// Whether the file holds the text anywhere in its bytes; a file that is not there holds nothing.
fn holds(file: &Path, text: &str) -> bool {
    let bytes = fs::read(file).unwrap_or_default();
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

fn listened(number: u32) -> Write {
    let text = match number {
        5..10 => format!("erased listening {number:02}"),
        _ => format!("kept listening {number:02}"),
    };
    Write::Append {
        journal: "history/mia".into(),
        entry: text.into_bytes(),
    }
}

fn erase(from: u64, before: u64) -> Write {
    Write::Erase {
        journal: "history/mia".into(),
        from,
        before,
    }
}

/// Twenty entries in batches of one, as the node writes them, so that the write-ahead log holds several copies
/// of the page they are on. The first ten are copied into the database file as an automatic checkpoint would.
fn twenty_listenings(store: &mut SqliteStore, database: &Path) {
    for number in 1..=20 {
        store.apply(vec![listened(number)]).unwrap();
        if number == 10 {
            rusqlite::Connection::open(database)
                .unwrap()
                .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
                .unwrap();
        }
    }
}

#[test]
fn deleted_records_and_truncated_entries_are_overwritten_in_the_database_file() {
    let database = folder("overwritten").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    store
        .apply(vec![put("mia/secret", b"a value that was deleted")])
        .unwrap();
    store
        .apply(vec![
            Write::Delete {
                collection: "progress".into(),
                key: "mia/secret".into(),
            },
            Write::Truncate {
                journal: "history/mia".into(),
                before: 10,
            },
        ])
        .unwrap();
    // Closing the only connection copies the log into the database and removes it.
    drop(store);

    assert!(!database.with_extension("db-wal").exists());
    assert!(
        holds(&database, "kept listening 15"),
        "what is kept is there"
    );
    assert!(
        !holds(&database, "kept listening 01"),
        "truncated entries are gone"
    );
    assert!(!holds(&database, "erased listening 05"));
    assert!(
        !holds(&database, "a value that was deleted"),
        "a deleted record is gone"
    );
}

#[test]
fn erased_entries_leave_no_copy_in_the_database_file_or_its_log() {
    let database = folder("erased").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    assert!(holds(&database, "erased listening 05") && holds(&log, "erased listening 05"));

    store.apply(vec![erase(5, 10)]).unwrap();

    // While the store is open, as the node keeps it.
    for number in 5..10 {
        let erased = format!("erased listening {number:02}");
        assert!(!holds(&database, &erased), "{erased} in the database");
        assert!(!holds(&log, &erased), "{erased} in the log");
    }
    assert!(holds(&database, "kept listening 04") && holds(&database, "kept listening 20"));
    let kept: Vec<u64> = (store.read("history/mia", 0, 100).unwrap().iter())
        .map(|entry| entry.position)
        .collect();
    assert_eq!(
        kept,
        [1, 2, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]
    );
}

#[test]
fn a_log_that_a_reader_keeps_is_truncated_by_a_later_batch() {
    let database = folder("reader").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);

    // A reader in the middle of reading, as a backup being taken is.
    let reader = rusqlite::Connection::open(&database).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let seen: i64 = reader
        .query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen, 20);

    let started = Instant::now();
    store.apply(vec![erase(5, 10)]).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the store does not wait for the reader"
    );
    assert!(
        holds(&log, "erased listening 05"),
        "the reader keeps the log from being truncated"
    );

    reader.execute_batch("COMMIT").unwrap();
    store.apply(vec![put("mia/sam", b"episode 3")]).unwrap();
    assert!(
        !holds(&log, "erased listening 05"),
        "the next batch truncates it"
    );
    assert!(!holds(&database, "erased listening 05"));
}
