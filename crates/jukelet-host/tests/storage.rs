//! The SQLite store passes the contract suite of the storage port (ADR 0006) and keeps what it took.

use jukelet_core::storage::{Purge, Store, StoreError, Write, contract};
use jukelet_host::storage::{self, SqliteStore};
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
fn a_purge_leaves_no_copy_of_erased_entries_in_the_database_file_or_its_log() {
    let database = folder("erased").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    store.apply(vec![erase(5, 10)]).unwrap();
    assert!(
        holds(&log, "erased listening 05"),
        "an erasure alone leaves copies in the log"
    );

    assert_eq!(store.purge(), Ok(Purge::Done));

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
    assert_eq!(store.last("history/mia"), Ok(20));
}

/// The store says the size of its database, which grows with what it holds.
#[test]
fn the_store_says_the_size_of_its_database() {
    let database = folder("size").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    let empty = store.size().unwrap().expect("a database has a size");
    let entries = (0..200)
        .map(|_| Write::Append {
            journal: "history/mia".into(),
            entry: vec![b'x'; 450],
        })
        .collect();
    store.apply(entries).unwrap();
    let full = store.size().unwrap().unwrap();
    assert!(full > empty, "{empty} bytes, then {full}");
    assert_eq!(full % 512, 0, "whole pages");
}

/// How many times the file holds the text.
fn copies(file: &Path, text: &str) -> usize {
    let bytes = fs::read(file).unwrap_or_default();
    (bytes.windows(text.len()))
        .filter(|window| *window == text.as_bytes())
        .count()
}

/// Copies the write-ahead log into the database and truncates it, from a connection of its own.
fn checkpoint(database: &Path) {
    let busy: i64 = rusqlite::Connection::open(database)
        .unwrap()
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(busy, 0, "nothing reads the database");
}

#[test]
fn a_purge_leaves_no_copy_of_entries_that_split_pages_copied() {
    // Five journals that grow side by side in batches, as the history of several profiles, the audit trail and the
    // rule log do: SQLite splits their pages, and a split may leave a second copy of an entry in the unused space
    // of a page in use, which `secure_delete` does not reach when the entry is deleted.
    let database = folder("interleaved").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    let journals = [
        "audit",
        "history/ada",
        "history/leo",
        "history/mia",
        "rules",
    ];
    let leo = |number: usize| format!("history/leo listening {number:04}");
    for number in 1..=300 {
        let batch = (journals.iter()).map(|journal| Write::Append {
            journal: (*journal).into(),
            entry: format!(
                "{journal} listening {number:04} {}",
                "z".repeat(300 + number % 80)
            )
            .into_bytes(),
        });
        store.apply(batch.collect()).unwrap();
    }
    checkpoint(&database);
    let copied: Vec<usize> = (1..=300)
        .filter(|number| copies(&database, &leo(*number)) > 1)
        .collect();
    assert!(
        !copied.is_empty(),
        "the layout leaves second copies of some entries"
    );

    let erased: Vec<usize> = (100..200).chain(copied.iter().copied()).collect();
    let erasures = (erased.iter()).map(|number| Write::Erase {
        journal: "history/leo".into(),
        from: *number as u64,
        before: *number as u64 + 1,
    });
    store.apply(erasures.collect()).unwrap();
    checkpoint(&database);
    assert!(
        (erased.iter()).any(|number| holds(&database, &leo(*number))),
        "an erasure and a truncated log leave some copies in the database"
    );

    assert_eq!(store.purge(), Ok(Purge::Done));

    for number in &erased {
        assert!(
            !holds(&database, &leo(*number)),
            "{} in the database",
            leo(*number)
        );
        assert!(!holds(&log, &leo(*number)), "{} in the log", leo(*number));
    }
    let kept = store.read("history/leo", 0, 1000).unwrap();
    let left = (1..=300).filter(|number| !erased.contains(number)).count();
    assert_eq!(kept.len(), left);
    assert!(
        (1..=300)
            .filter(|number| !erased.contains(number))
            .all(|number| holds(&database, &leo(number)))
    );
    assert_eq!(store.read("rules", 0, 1000).unwrap().len(), 300);
}

#[test]
fn a_purge_that_a_reader_holds_is_done_when_asked_again() {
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

    store.apply(vec![erase(5, 10)]).unwrap();
    let logged = fs::metadata(&log).unwrap().len();
    let started = Instant::now();
    assert_eq!(store.purge(), Ok(Purge::Held));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the store does not wait for the reader"
    );
    assert_eq!(
        fs::metadata(&log).unwrap().len(),
        logged,
        "a held purge does not write the database again"
    );
    assert!(
        holds(&log, "erased listening 05"),
        "the reader keeps the log from being truncated"
    );
    assert_eq!(store.read("history/mia", 0, 100).unwrap().len(), 15);

    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(store.purge(), Ok(Purge::Done));
    assert!(!holds(&log, "erased listening 05"));
    assert!(!holds(&database, "erased listening 05"));
}

#[test]
fn a_purge_that_a_reader_holds_who_began_at_an_empty_log_does_not_write_the_database_again() {
    let database = folder("idle-reader").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    store.apply(vec![erase(5, 10)]).unwrap();
    checkpoint(&database);
    assert_eq!(fs::metadata(&log).unwrap().len(), 0);

    // A reader that begins while the log is empty, as a backup taken while the node is idle does: it reads the
    // database file alone.
    let reader = rusqlite::Connection::open(&database).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let seen: i64 = reader
        .query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(seen, 15);

    assert_eq!(store.purge(), Ok(Purge::Held));
    let logged = fs::metadata(&log).unwrap().len();
    assert!(
        logged < fs::metadata(&database).unwrap().len(),
        "a held purge does not write the database again into the log: {logged} bytes"
    );

    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(store.purge(), Ok(Purge::Done));
    assert!(!holds(&database, "erased listening 05"));
    assert_eq!(fs::metadata(&log).unwrap().len(), 0);
    assert_eq!(store.read("history/mia", 0, 100).unwrap().len(), 15);
}

#[test]
fn a_purge_that_another_writer_holds_says_so_at_once() {
    let database = folder("writer").join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    store.apply(vec![erase(5, 10)]).unwrap();

    let writer = rusqlite::Connection::open(&database).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = Instant::now();
    assert_eq!(store.purge(), Ok(Purge::Held));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the store does not wait for the writer"
    );
    writer.execute_batch("COMMIT").unwrap();

    assert_eq!(store.purge(), Ok(Purge::Done));
    assert!(!holds(&database, "erased listening 05"));
    assert_eq!(
        store.apply(vec![put("mia/sam", b"episode 3")]),
        Ok(vec![]),
        "batches wait for locks again"
    );
}

#[test]
fn a_purge_after_a_power_cut_leaves_no_copy_of_what_was_erased_before() {
    let database = folder("power-cut").join("state.db");
    let log = database.with_extension("db-wal");
    let mut store = SqliteStore::open(&database).unwrap();
    twenty_listenings(&mut store, &database);
    store.apply(vec![erase(5, 10)]).unwrap();
    // The node stops before it purges and without closing the database, as when the power is cut.
    std::mem::forget(store);
    assert!(holds(&log, "erased listening 05"));

    let mut store = SqliteStore::open(&database).unwrap();
    store.apply(vec![put("mia/sam", b"episode 3")]).unwrap();
    assert_eq!(store.purge(), Ok(Purge::Done));

    assert!(!holds(&log, "erased listening 05"));
    assert!(!holds(&database, "erased listening 05"));
    assert_eq!(store.read("history/mia", 0, 100).unwrap().len(), 15);
}

/// A state database of many pages, closed, so that the file alone holds it, and the size of its pages.
fn many_pages(database: &Path) -> u64 {
    let mut store = SqliteStore::open(database).unwrap();
    store
        .apply(
            (0..400)
                .map(|number| Write::Put {
                    collection: "made-up".into(),
                    key: format!("{number:04}"),
                    value: vec![b'x'; 900],
                })
                .collect(),
        )
        .unwrap();
    drop(store);
    let page: i64 = rusqlite::Connection::open(database)
        .unwrap()
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .unwrap();
    page.try_into().unwrap()
}

/// Writes `bytes` over the file at `path` from `at` on.
fn overwrite(path: &Path, at: u64, bytes: &[u8]) {
    use std::io::{Seek, SeekFrom, Write as _};
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
}

/// The quick check that a node makes when it starts tells a damaged database from a whole one and from one that
/// cannot be looked at, and changes none.
#[test]
fn a_damaged_database_is_told_from_a_whole_one() {
    let folder = folder("damage");
    let whole = folder.join("whole.db");
    many_pages(&whole);
    assert_eq!(storage::damage(&whole), Ok(None));
    assert_eq!(storage::schema(&whole), Ok(1));

    // A page in the middle of the records' tree, written over.
    let page = folder.join("page.db");
    let size = many_pages(&page);
    overwrite(&page, 20 * size, &vec![0x5a; size as usize]);
    let before = fs::read(&page).unwrap();
    let damage = storage::damage(&page).unwrap();
    assert!(damage.is_some(), "the check finds the page");
    assert!(
        damage
            .as_deref()
            .is_some_and(|damage| !damage.contains('\n')),
        "what the check found is one line for the log: {damage:?}"
    );
    assert_eq!(
        fs::read(&page).unwrap(),
        before,
        "the check changes nothing"
    );

    // A file whose first bytes are not those of a database.
    let header = folder.join("header.db");
    many_pages(&header);
    overwrite(&header, 0, b"made-up text, not a database");
    assert!(storage::damage(&header).unwrap().is_some());

    // A file that is not there cannot be looked at, and is not made.
    let missing = folder.join("missing.db");
    assert!(storage::damage(&missing).is_err());
    assert!(!missing.exists());
}

/// The size that a copy is said to take leaves out the free pages that deleted records left, which a copy leaves out
/// too, and is not less than what a copy writes.
#[test]
fn a_copy_takes_the_pages_that_hold_something() {
    let folder = folder("copied-size");
    let database = folder.join("state.db");
    many_pages(&database);
    let full = storage::copied_size(&database).unwrap();
    let mut store = SqliteStore::open(&database).unwrap();
    store
        .apply(
            (0..400)
                .step_by(2)
                .map(|number| Write::Delete {
                    collection: "made-up".into(),
                    key: format!("{number:04}"),
                })
                .collect(),
        )
        .unwrap();
    drop(store);
    let file = fs::metadata(&database).unwrap().len();
    let needed = storage::copied_size(&database).unwrap();
    assert!(
        needed < file && needed < full,
        "{needed} of {file}, {full} before"
    );
    let copy = folder.join("copy.db");
    storage::copy(&database, &copy).unwrap();
    let written = fs::metadata(&copy).unwrap().len();
    assert!(written <= needed, "{written} written, {needed} said");
}

/// A database in WAL mode, as a node keeps its state, whose last commit `change` stays in its `-wal` file, which is
/// then cut short at the first frame of a page that `kept` refuses. The connection that wrote it is returned, open:
/// the index of the WAL that it keeps still names the frames cut off, so that SQLite fails to read their pages from
/// the file as it fails when a storage medium does not give a page. `auto_vacuum` gives the database the
/// pointer-map pages that SQLite keeps for it, the first of them page 2.
fn cut_short(
    path: &Path,
    auto_vacuum: bool,
    change: &str,
    kept: impl Fn(u32) -> bool,
) -> rusqlite::Connection {
    let writer = rusqlite::Connection::open(path).unwrap();
    let vacuum = if auto_vacuum { "FULL" } else { "NONE" };
    writer
        .execute_batch(&format!(
            "PRAGMA auto_vacuum = {vacuum}; PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE records(value BLOB);
             INSERT INTO records VALUES (x'0102'), (x'0304');
             PRAGMA wal_checkpoint(TRUNCATE);"
        ))
        .unwrap();
    writer.execute_batch(change).unwrap();
    let wal = path.with_extension("db-wal");
    let written = fs::read(&wal).unwrap();
    // A header of 32 bytes, the page size in its third word; each frame a header of 24 bytes, its page's number in
    // the first word, and the page.
    let word = |at: usize| u32::from_be_bytes(written[at..at + 4].try_into().unwrap());
    let frame = 24 + word(8) as usize;
    let cut = (32..written.len())
        .step_by(frame)
        .find(|&at| !kept(word(at)))
        .expect("the commit wrote a page that is to be cut off");
    let file = fs::OpenOptions::new().write(true).open(&wal).unwrap();
    file.set_len(cut as u64).unwrap();
    file.sync_all().unwrap();
    writer
}

/// SQLite's check says in three lines of its own that it could not read a page, and the check of a node's start takes
/// each as a failure to read and not as damage, for which a node would replace its database. Here the SQLite that
/// this program links writes each of them for a page that it really failed to read, so that a later SQLite that
/// words one differently fails this test rather than have a node take a failing medium for damage.
#[test]
fn a_page_that_could_not_be_read_is_not_taken_for_damage() {
    let folder = folder("unread");
    for (name, auto_vacuum, change, kept, said) in [
        // The page of the records' tree.
        (
            "tree",
            false,
            "UPDATE records SET value = x'0506'",
            1,
            "unable to get the page. error code=",
        ),
        // The first page of the overflow of a record too long for its page.
        (
            "overflow",
            false,
            "INSERT INTO records VALUES (zeroblob(20000))",
            2,
            "failed to get page 3",
        ),
        // The pointer-map page that says where the records' tree is.
        (
            "pointer-map",
            true,
            "INSERT INTO records VALUES (zeroblob(20000))",
            1,
            "Failed to read ptrmap key=3",
        ),
    ] {
        let path = folder.join(format!("{name}.db"));
        let _writer = cut_short(&path, auto_vacuum, change, |page| page <= kept);
        let checked = storage::damage(&path);
        assert!(
            matches!(&checked, Err(StoreError::Failed(reason)) if reason.contains(said)),
            "{name}: {checked:?}"
        );
    }
}
