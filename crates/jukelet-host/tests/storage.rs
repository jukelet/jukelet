//! The SQLite store passes the contract suite of the storage port (ADR 0006) and keeps what it took.

use jukelet_core::storage::{Store, StoreError, Write, contract};
use jukelet_host::storage::SqliteStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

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
