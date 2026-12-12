//! The state store of the Full and Lite variants: one SQLite database file (ADR 0006).
//!
//! The database runs in write-ahead mode with synchronous commits, so a batch that `apply` has returned for
//! survives a loss of power, and one that was cut off half-way is not there at all (NF-REL-2).
//!
//! The free space that a deletion leaves is overwritten with zeros (`secure_delete`). That is not all of what was
//! deleted: when SQLite splits a page, it may leave a second copy of a row in the unused space of a page that is in
//! use, and the write-ahead log keeps copies of pages as they were until it is truncated. So a deletion that a
//! person asked for is followed by a purge (F-STAT-5, NF-PRIV-1), which writes the whole database again
//! (`VACUUM`) and truncates the log. Neither reaches what the file system or the storage medium keeps of blocks
//! the database once used.

use jukelet_core::storage::{Entry, Purge, Record, StoreError, validate};
/// The port, its writes and the store of tests and of a node that keeps nothing, for programs that start a node.
pub use jukelet_core::storage::{MemoryStore, Store, Write};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::Path;
use std::time::Duration;

pub mod lock;

/// The version of the tables below, kept in the database's `user_version`. A change to the tables raises it
/// and adds a migration.
pub const SCHEMA: i64 = 1;

/// The collection of the replacements of automatic snapshots that deletions owe (NF-PRIV-1). A deletion that a person
/// asked for puts a record here in its batch, under a key of its own, such as the deletion's record identifier; the
/// program that keeps the snapshots replaces those taken before with one taken after, and then deletes the record. So
/// a replacement owed when the program stopped is made when it runs again.
pub const SNAPSHOTS_OWED: &str = "snapshots-owed";

const TABLES: &str = "
    CREATE TABLE records (
        collection TEXT NOT NULL,
        key        BLOB NOT NULL,
        value      BLOB NOT NULL,
        PRIMARY KEY (collection, key)
    ) WITHOUT ROWID;

    CREATE TABLE journals (
        journal TEXT PRIMARY KEY,
        last    INTEGER NOT NULL
    ) WITHOUT ROWID;

    CREATE TABLE entries (
        journal  TEXT NOT NULL,
        position INTEGER NOT NULL,
        entry    BLOB NOT NULL,
        PRIMARY KEY (journal, position)
    ) WITHOUT ROWID;
";

/// How long a statement waits for a lock that another connection to the file holds before it fails.
const BUSY: Duration = Duration::from_secs(5);

/// A store in a SQLite database file.
///
/// Keys are stored as bytes, so that they order as the port says, by their bytes, whatever they contain.
/// `journals` keeps the last position of each journal apart from its entries, so that a journal emptied by
/// truncation or erasure does not start counting again.
pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    /// Opens the database at `path`, creating it if there is none. A database written by a newer Jukelet is
    /// refused and left as it is.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut connection = Connection::open(path).map_err(failed)?;
        // Write-ahead logging is a property of the file; synchronous commits are asked for by each connection.
        let mode: String = connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(failed)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Failed(format!(
                "the database is in journal mode '{mode}', not WAL"
            )));
        }
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(failed)?;
        // Like `synchronous`, these are settings of the connection, not of the file. Temporary files, among them
        // the copy of the database that a purge builds, are kept in memory, not written to the medium.
        connection
            .pragma_update(None, "secure_delete", true)
            .map_err(failed)?;
        connection
            .pragma_update(None, "temp_store", "MEMORY")
            .map_err(failed)?;
        connection.busy_timeout(BUSY).map_err(failed)?;

        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(failed)?;
        match version {
            0 => {
                let transaction = connection
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(failed)?;
                transaction.execute_batch(TABLES).map_err(failed)?;
                transaction
                    .pragma_update(None, "user_version", SCHEMA)
                    .map_err(failed)?;
                transaction.commit().map_err(failed)?;
            }
            SCHEMA => {}
            newer => {
                return Err(StoreError::Failed(format!(
                    "the database has schema {newer} and this program knows schema {SCHEMA}; it was written by a \
                     newer version"
                )));
            }
        }
        Ok(Self { connection })
    }

    /// Writes the database again from what it holds (`VACUUM`), then copies the write-ahead log into it and
    /// truncates the log. No step waits for another connection to the file.
    ///
    /// A reader that is reading when the purge begins is found before the database is written again, which would
    /// then be for nothing: one page goes into the log first, and the log cannot be truncated while any reader may
    /// still read the page it replaces. Without that page, a reader that began while the log was empty reads the
    /// database file alone, and the truncation of an empty log does not wait for it. A reader that begins while the
    /// database is written again cannot be told beforehand: the purge is then held with a log as large as the
    /// database.
    fn rewrite(&self) -> Result<Purge, StoreError> {
        if self.mark_log()? == Purge::Held || self.truncate_log()? == Purge::Held {
            return Ok(Purge::Held);
        }
        match self.connection.execute_batch("VACUUM") {
            Err(error) if busy(&error) => return Ok(Purge::Held),
            done => done.map_err(failed)?,
        }
        self.truncate_log()
    }

    /// Writes the first page of the database into the log, unchanged: the schema version is set to what it is.
    fn mark_log(&self) -> Result<Purge, StoreError> {
        let version: i64 = self
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(failed)?;
        match (self.connection).execute_batch(&format!("PRAGMA user_version = {version}")) {
            Err(error) if busy(&error) => Ok(Purge::Held),
            done => done.map(|()| Purge::Done).map_err(failed),
        }
    }

    /// Copies the write-ahead log into the database and truncates it, unless a reader still reads from it.
    fn truncate_log(&self) -> Result<Purge, StoreError> {
        let held: i64 = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(failed)?;
        Ok(if held == 0 { Purge::Done } else { Purge::Held })
    }
}

fn failed(error: rusqlite::Error) -> StoreError {
    StoreError::Failed(error.to_string())
}

/// Whether another connection to the file held a lock that the statement needed.
fn busy(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

fn named(name: &str) -> Result<(), StoreError> {
    if name.is_empty() {
        Err(StoreError::InvalidName)
    } else {
        Ok(())
    }
}

/// SQLite counts with signed 64-bit numbers. A position or a limit beyond them is beyond every entry.
fn signed(number: u64) -> i64 {
    i64::try_from(number).unwrap_or(i64::MAX)
}

impl Store for SqliteStore {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        named(collection)?;
        self.connection
            .prepare_cached("SELECT value FROM records WHERE collection = ?1 AND key = ?2")
            .and_then(|mut statement| {
                statement
                    .query_row(params![collection, key.as_bytes()], |row| row.get(0))
                    .optional()
            })
            .map_err(failed)
    }

    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        named(collection)?;
        let mut statement = self
            .connection
            .prepare_cached(
                "SELECT key, value FROM records WHERE collection = ?1 AND key >= ?2 ORDER BY key LIMIT ?3",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(
                params![collection, from.as_bytes(), signed(limit as u64)],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?)),
            )
            .map_err(failed)?;
        rows.map(|row| {
            let (key, value) = row.map_err(failed)?;
            // Only `apply` writes keys, and it writes text.
            let key = String::from_utf8(key)
                .map_err(|_| StoreError::Failed("a stored key is not text".into()))?;
            Ok(Record { key, value })
        })
        .collect()
    }

    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError> {
        named(journal)?;
        if i64::try_from(from).is_err() {
            return Ok(Vec::new());
        }
        let mut statement = self
            .connection
            .prepare_cached(
                "SELECT position, entry FROM entries WHERE journal = ?1 AND position >= ?2 ORDER BY position LIMIT ?3",
            )
            .map_err(failed)?;
        let rows = statement
            .query_map(
                params![journal, signed(from), signed(limit as u64)],
                |row| {
                    Ok(Entry {
                        position: row.get::<_, i64>(0)? as u64,
                        entry: row.get(1)?,
                    })
                },
            )
            .map_err(failed)?;
        rows.map(|row| row.map_err(failed)).collect()
    }

    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        named(journal)?;
        let last: Option<i64> = self
            .connection
            .prepare_cached("SELECT last FROM journals WHERE journal = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row(params![journal], |row| row.get(0))
                    .optional()
            })
            .map_err(failed)?;
        Ok(last.map_or(0, |last| last as u64))
    }

    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        validate(&batch)?;
        // If anything below fails, the transaction is dropped without a commit and nothing was written.
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        let mut positions = Vec::new();
        for write in &batch {
            match write {
                Write::Put {
                    collection,
                    key,
                    value,
                } => {
                    transaction
                        .prepare_cached(
                            "INSERT INTO records (collection, key, value) VALUES (?1, ?2, ?3)
                             ON CONFLICT (collection, key) DO UPDATE SET value = excluded.value",
                        )
                        .and_then(|mut statement| {
                            statement.execute(params![collection, key.as_bytes(), value])
                        })
                        .map_err(failed)?;
                }
                Write::Delete { collection, key } => {
                    transaction
                        .prepare_cached("DELETE FROM records WHERE collection = ?1 AND key = ?2")
                        .and_then(|mut statement| {
                            statement.execute(params![collection, key.as_bytes()])
                        })
                        .map_err(failed)?;
                }
                Write::Append { journal, entry } => {
                    let position: i64 = transaction
                        .prepare_cached(
                            "INSERT INTO journals (journal, last) VALUES (?1, 1)
                             ON CONFLICT (journal) DO UPDATE SET last = last + 1
                             RETURNING last",
                        )
                        .and_then(|mut statement| {
                            statement.query_row(params![journal], |row| row.get(0))
                        })
                        .map_err(failed)?;
                    transaction
                        .prepare_cached(
                            "INSERT INTO entries (journal, position, entry) VALUES (?1, ?2, ?3)",
                        )
                        .and_then(|mut statement| {
                            statement.execute(params![journal, position, entry])
                        })
                        .map_err(failed)?;
                    positions.push(position as u64);
                }
                Write::Truncate { journal, before } => {
                    // A position beyond SQLite's numbers is beyond every entry: everything goes.
                    let all = i64::try_from(*before).is_err();
                    transaction
                        .prepare_cached(
                            "DELETE FROM entries WHERE journal = ?1 AND (?3 OR position < ?2)",
                        )
                        .and_then(|mut statement| {
                            statement.execute(params![journal, signed(*before), all])
                        })
                        .map_err(failed)?;
                }
                Write::Erase {
                    journal,
                    from,
                    before,
                } => {
                    // From a position beyond SQLite's numbers nothing is erased; up to one, everything from
                    // `from` on is.
                    let Ok(from) = i64::try_from(*from) else {
                        continue;
                    };
                    let to_end = i64::try_from(*before).is_err();
                    transaction
                        .prepare_cached(
                            "DELETE FROM entries
                             WHERE journal = ?1 AND position >= ?2 AND (?4 OR position < ?3)",
                        )
                        .and_then(|mut statement| {
                            statement.execute(params![journal, from, signed(*before), to_end])
                        })
                        .map_err(failed)?;
                }
            }
        }
        transaction.commit().map_err(failed)?;
        Ok(positions)
    }

    /// Writes the whole database again, so that what was deleted is in none of its pages, and truncates the
    /// write-ahead log; the copy it builds is kept in memory. It needs free space on the medium for a second copy of
    /// the database, in the log, and takes time in proportion to the database's size.
    ///
    /// It does not wait: a reader that is still reading, such as a backup or an export being taken, keeps the log from
    /// being truncated, and another writer keeps the database from being written again; either is [`Purge::Held`]. A
    /// purge held by a reader that began while the database was written again leaves a log as large as the
    /// database, which holds nothing that was deleted, while the database file still holds what it held before.
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.connection
            .busy_timeout(Duration::ZERO)
            .map_err(failed)?;
        let purged = self.rewrite();
        // The statements of later batches wait for locks again.
        self.connection.busy_timeout(BUSY).map_err(failed)?;
        purged
    }

    /// The database's pages, those that a purge writes again; not its log.
    fn size(&self) -> Result<Option<u64>, StoreError> {
        let pragma = |name: &str| {
            self.connection
                .pragma_query_value(None, name, |row| row.get::<_, i64>(0))
                .map_err(failed)
        };
        let bytes = pragma("page_count")?.saturating_mul(pragma("page_size")?);
        Ok(Some(u64::try_from(bytes).unwrap_or_default()))
    }
}

/// Writes a copy of the database at `database` into the file `into`, which must not be there or be empty, while
/// other connections, the node's among them, go on reading and writing the database.
///
/// The copy is SQLite's `VACUUM INTO`. It reads the database in one read transaction, which in write-ahead mode
/// keeps the writers going, so the copy holds every batch committed before it began and none committed after. It
/// leaves out what deleted rows left behind in free pages. With synchronous commits, which this connection asks
/// for, SQLite syncs the copy to the disk before it returns; a copy cut off half-way may be incomplete, which is why
/// it is written under a name of its own and then renamed. The database is opened only to be read, so one that is
/// not there is an error and not made.
pub fn copy(database: &Path, into: &Path) -> Result<(), StoreError> {
    let connection = read_only(database)?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(failed)?;
    // An absolute path, so that a name starting with `file:` is not read as a URI.
    let into = std::path::absolute(into).map_err(|error| StoreError::Failed(error.to_string()))?;
    let into = into
        .to_str()
        .ok_or_else(|| StoreError::Failed(format!("'{}' is not Unicode text", into.display())))?;
    connection
        .execute("VACUUM INTO ?1", params![into])
        .map_err(failed)?;
    Ok(())
}

/// Checks that the file at `path` is a whole state database that this program can open: its schema is one this
/// program knows, its tables have every column this program reads, and SQLite's integrity check passes. The file is
/// opened only to be read.
pub fn check(path: &Path) -> Result<(), StoreError> {
    let connection = read_only(path)?;
    known(&connection)?;
    // The first problem the check finds, or "ok".
    let checked: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(failed)?;
    if checked != "ok" {
        return Err(StoreError::Failed(format!(
            "SQLite's integrity check says: {checked}"
        )));
    }
    Ok(())
}

/// What is wrong with the state database at `path`, as SQLite's quick check finds it, or nothing when it finds the
/// database whole; a file that is not a database at all is damaged too. It reads every page once, so it takes time in
/// proportion to the database's size. A database that cannot be looked at for another reason, as a file this program
/// may not read or a page that the storage medium fails to give, is an error and not damage: nothing need be wrong with
/// what it holds. The file is opened only to be read.
pub fn damage(path: &Path) -> Result<Option<String>, StoreError> {
    let connection = read_only(path)?;
    // Up to a hundred problems, so that a page the medium fails to give is seen beside damage found before it.
    let mut lines = Vec::new();
    let read = (|| -> rusqlite::Result<()> {
        let mut statement = connection.prepare("PRAGMA quick_check(100)")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for row in rows {
            lines.extend(row?.lines().map(|line| line.trim().to_owned()));
        }
        Ok(())
    })();
    match read {
        Ok(()) => {}
        // SQLite stops the check where it finds a file that is not a database, or a page it cannot make sense of; what
        // it found before stays first.
        Err(error)
            if matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
            ) =>
        {
            lines.push(error.to_string());
        }
        // SQLite stops the check with an error of the storage medium after the line that names the page it could not
        // read, which says more.
        Err(error) => {
            return Err(judged(&lines)
                .err()
                .map_or_else(|| failed(error), StoreError::Failed));
        }
    }
    judged(&lines).map_err(StoreError::Failed)
}

/// What the lines of SQLite's quick check say: nothing when it found the database whole, the first problem it found,
/// with how many more, when it found damage, and an error when one of the lines says that a page could not be read.
///
/// SQLite's check says that a page could not be read in three lines of its own (`checkTreePage`, `checkList` and
/// `checkPtrmap` in its `btree.c`): "unable to get the page. error code=N", "failed to get page N" and "Failed to read
/// ptrmap key=N". Each comes of a failure to get the page from the file, which for the first is damage only when its
/// code N is SQLite's code of damage (`SQLITE_CORRUPT`, in the lowest byte of an extended code). The other two give no
/// code; they are taken as failures to read, which leave the database as it is, rather than as damage, for which a
/// node would replace it. Every other line names damage, as a page or a record that is not as SQLite wrote it.
fn judged(lines: &[String]) -> Result<Option<String>, String> {
    let problems: Vec<&str> = (lines.iter().map(String::as_str))
        .filter(|line| !line.is_empty() && *line != "ok" && !line.starts_with("*** in database "))
        .collect();
    if let Some(unread) = problems.iter().find(|line| not_read(line)) {
        return Err(format!(
            "SQLite's check could not read a page of the database from its storage: {unread}"
        ));
    }
    Ok(match problems.as_slice() {
        [] => None,
        [one] => Some((*one).to_owned()),
        [first, more @ ..] => Some(format!("{first} (and {} more)", more.len())),
    })
}

/// Whether the line `line` of SQLite's check says that a page could not be read, as [`judged`] says.
fn not_read(line: &str) -> bool {
    if let Some((_, code)) = line.split_once("unable to get the page. error code=") {
        let corrupt = rusqlite::ffi::SQLITE_CORRUPT;
        return !matches!(code.trim().parse::<i32>(), Ok(code) if code & 0xff == corrupt);
    }
    line.contains("failed to get page ") || line.contains("Failed to read ptrmap key=")
}

/// How many bytes a [`copy`] of the database at `path` takes, about: its pages that hold something, as the database
/// is seen with what its log holds, without the free pages that a copy leaves out. The file is opened only to be read.
pub fn copied_size(path: &Path) -> Result<u64, StoreError> {
    let connection = read_only(path)?;
    let pragma = |name: &str| {
        connection
            .query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, i64>(0))
            .map_err(failed)
            .map(|count| u64::try_from(count).unwrap_or(0))
    };
    let (pages, free, size) = (
        pragma("page_count")?,
        pragma("freelist_count")?,
        pragma("page_size")?,
    );
    Ok(pages.saturating_sub(free).saturating_mul(size))
}

/// The version of the schema of the state database at `path`, which is there; 0 for a database without tables. The
/// file is opened only to be read.
pub fn schema(path: &Path) -> Result<i64, StoreError> {
    read_only(path)?
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)
}

/// Marks the state database at `path`, a copy that is to replace a node's, as put back from a copy, so that the node's
/// record identifiers begin past those its node may have made after the copy was taken
/// ([`jukelet_core::identifiers::mark_restored`]), and leaves the mark in the file itself, with no log beside it.
pub fn mark_restored(path: &Path) -> Result<(), StoreError> {
    let mut store = SqliteStore::open(path)?;
    jukelet_core::identifiers::mark_restored(&mut store)?;
    drop(store);
    checkpoint(path)
}

/// Moves every commit kept in the write-ahead log of the database at `path` into the database file and empties the
/// log, so that the file alone holds the database and the files beside it can be taken away without losing anything.
/// A hot rollback journal is rolled back first, as SQLite does when it reads. The database must be there; while
/// another connection reads from the log, SQLite waits for it up to its busy timeout and then this is an error.
pub fn checkpoint(path: &Path) -> Result<(), StoreError> {
    let path = std::path::absolute(path).map_err(|error| StoreError::Failed(error.to_string()))?;
    let connection = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(failed)?;
    connection
        .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(failed)?;
    // One row: whether the checkpoint was kept from finishing, the frames of the log, and those moved.
    let busy: i64 = connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .map_err(failed)?;
    if busy != 0 {
        return Err(StoreError::Failed(
            "another program reads it, and its log cannot be moved into it meanwhile".into(),
        ));
    }
    Ok(())
}

/// The schema of the database of `connection`, if it is a state database of a schema this program knows: its tables
/// have every column that `apply` and the reads name, as the schema has them.
fn known(connection: &Connection) -> Result<i64, StoreError> {
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)?;
    if version > SCHEMA {
        return Err(StoreError::Failed(format!(
            "it has schema {version} and this program knows schema {SCHEMA}; it was written by a newer version"
        )));
    }
    if version < 1 {
        return Err(StoreError::Failed(format!(
            "it is not a state database: its schema is {version}, which is none of Jukelet's"
        )));
    }
    // A statement that names a table or a column that is not there is not prepared. A schema that a later version
    // migrates from is checked here as that version reads it.
    for columns in [
        "SELECT collection, key, value FROM records",
        "SELECT journal, last FROM journals",
        "SELECT journal, position, entry FROM entries",
    ] {
        connection.prepare(columns).map_err(|error| {
            StoreError::Failed(format!(
                "it is not a state database of schema {version}: {error}"
            ))
        })?;
    }
    Ok(version)
}

/// A state database read as it was at one moment, also while a node writes it, and never changed: what every read of
/// it gives was committed before the moment, and nothing committed after it is seen. In write-ahead mode the readers
/// keep no writer waiting, but the log is not moved into the database past the moment until the snapshot is dropped,
/// so it grows meanwhile with what the node writes.
///
/// The records and the entries are handed on one at a time, as SQLite reads them, so a journal of any length is read in
/// little memory.
pub struct Snapshot {
    connection: Connection,
    schema: i64,
}

impl Snapshot {
    /// Reads the database at `path`, which must be there, from this moment on. A database of a schema this program does
    /// not know is refused.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let connection = read_only(path)?;
        // One read transaction for every read that follows; it takes its moment at the first of them, which reads the
        // schema.
        connection.execute_batch("BEGIN").map_err(failed)?;
        let schema = known(&connection)?;
        Ok(Self { connection, schema })
    }

    /// The version of the database's tables.
    pub fn schema(&self) -> i64 {
        self.schema
    }

    /// Hands every record to `each`, as its collection, its key and its value, in the order of their collections and,
    /// in each, of their keys, both by their bytes. Stops at the first error `each` returns.
    pub fn records<E: From<StoreError>>(
        &self,
        mut each: impl FnMut(&str, &str, &[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut statement = (self.connection)
            .prepare("SELECT collection, key, value FROM records ORDER BY collection, key")
            .map_err(failed)?;
        let mut rows = statement.query([]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let text = |column: usize| -> Result<&str, StoreError> {
                let bytes = row.get_ref(column).and_then(|value| Ok(value.as_bytes()?));
                std::str::from_utf8(bytes.map_err(failed)?)
                    .map_err(|_| StoreError::Failed("a stored name or key is not text".into()))
            };
            let value = (row.get_ref(2))
                .and_then(|value| Ok(value.as_bytes()?))
                .map_err(failed)?;
            each(text(0)?, text(1)?, value)?;
        }
        Ok(())
    }

    /// The journals, by their names in the order of their bytes, each with the position of the last entry ever
    /// appended to it, also one that was dropped since.
    pub fn journals(&self) -> Result<Vec<(String, u64)>, StoreError> {
        let mut statement = (self.connection)
            .prepare("SELECT journal, last FROM journals ORDER BY journal")
            .map_err(failed)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
            })
            .map_err(failed)?;
        rows.map(|row| row.map_err(failed)).collect()
    }

    /// Hands every entry of the journal `journal` to `each`, as its position and the entry, in order. Stops at the
    /// first error `each` returns.
    pub fn entries<E: From<StoreError>>(
        &self,
        journal: &str,
        mut each: impl FnMut(u64, &[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut statement = (self.connection)
            .prepare("SELECT position, entry FROM entries WHERE journal = ?1 ORDER BY position")
            .map_err(failed)?;
        let mut rows = statement.query(params![journal]).map_err(failed)?;
        while let Some(row) = rows.next().map_err(failed)? {
            let position = row.get::<_, i64>(0).map_err(failed)? as u64;
            let entry = (row.get_ref(1))
                .and_then(|entry| Ok(entry.as_bytes()?))
                .map_err(failed)?;
            each(position, entry)?;
        }
        Ok(())
    }
}

/// A connection that only reads the database at `path`, which must be there.
fn read_only(path: &Path) -> Result<Connection, StoreError> {
    let path = std::path::absolute(path).map_err(|error| StoreError::Failed(error.to_string()))?;
    Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    /// Lines as SQLite's check writes them, made up for each kind: damage, and a page the storage medium did not give.
    #[test]
    fn a_page_that_could_not_be_read_is_told_from_damage() {
        assert_eq!(judged(&lines(&["ok"])), Ok(None));
        let header = "*** in database main ***";
        for damage in [
            "Tree 2 page 21: btreeInitPage() returns error code 11",
            "Tree 3 page 7 cell 0: 2nd reference to page 9",
            "Tree 3 page 7: unable to get the page. error code=11",
            // SQLITE_CORRUPT_PAGE, an extended code of damage.
            "Tree 3 page 7: unable to get the page. error code=779",
            "Page 12: never used",
            "NULL value in records.key",
        ] {
            assert_eq!(
                judged(&lines(&[header, damage])),
                Ok(Some(damage.to_owned())),
                "{damage}"
            );
        }
        assert_eq!(
            judged(&lines(&[
                header,
                "Page 12: never used",
                "Page 13: never used"
            ])),
            Ok(Some("Page 12: never used (and 1 more)".into()))
        );
        for unread in [
            // SQLITE_IOERR_READ and SQLITE_IOERR.
            "Tree 3 page 7: unable to get the page. error code=266",
            "Tree 3 page 7: unable to get the page. error code=10",
            "Tree 3 page 7: unable to get the page. error code=",
            "Tree 3 page 7: failed to get page 9",
            "Failed to read ptrmap key=9",
        ] {
            // Also after damage found before it.
            let checked = judged(&lines(&[header, "Page 12: never used", unread]));
            assert!(
                checked.as_ref().is_err_and(|error| error.contains(unread)),
                "{unread}: {checked:?}"
            );
        }
    }
}
