//! The automatic snapshots of a node's state (ADR 0006, F-CFG-7): copies of its state database that the node takes
//! itself, into the folder [`FOLDER`] of its state folder, each as `jukeletd backup --to` takes one, readable by its
//! owner only. `jukeletd restore --from` puts one back.
//!
//! - A running node takes one when there is none, and then once a day: when the newest was taken a day or more
//!   before, by the system's clock, and the database or its log was written after it. A running node keeps its clock
//!   in its state every few minutes, so it takes one a day; a stopped node takes none.
//! - Before a node opens a database of an older schema, which it then migrates, it takes one.
//! - A deletion that a person asked for owes a replacement ([`storage::SNAPSHOTS_OWED`]): within [`LOOK`], the node
//!   takes a new snapshot and deletes those taken before, which hold what was deleted (NF-PRIV-1). What the file
//!   system or the storage medium keeps of the blocks of a deleted file is beyond its reach.
//! - [`KEPT`] are kept: a new one and the newest before it; it deletes the older ones. Other files in the folder are
//!   left alone.
//! - When SQLite's quick check finds the state database damaged as the node starts, the node keeps the damaged
//!   database in the state folder under another name, and starts from the newest snapshot that passes the integrity
//!   check, or from a new state when none does, and says so in its log and in `node.overview`.
//!
//! A snapshot is named `state-<moment>.db` after the moment it was taken, in UTC by the system's clock, so that the
//! names sort in the order that clock gave. A snapshot named after a moment still to come, taken while the clock was
//! ahead, does not count as the newest until the clock passes it.

use crate::backup::{self, PARTIAL};
use crate::run::STATE_DATABASE;
use jukelet_api::node::StateReplaced;
use jukelet_host::storage::{self, SqliteStore, Store, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// The name of the folder of the automatic snapshots in a node's state folder.
pub const FOLDER: &str = "backups";

/// How many automatic snapshots are kept.
pub const KEPT: usize = 7;

/// How often a running node looks whether a snapshot is due.
pub const LOOK: Duration = Duration::from_secs(10);

/// How long after its newest snapshot a running node takes the next.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a node waits before it tries again a snapshot that it could not take.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// How many owed replacements a node reads at one look; more are read at the next.
const OWED_AT_ONCE: usize = 1000;

/// How the name of a snapshot begins, and how it ends.
const NAMED: &str = "state-";
const ENDS: &str = ".db";

/// How the moment of a snapshot is written in its name, followed by `Z` for UTC.
const MOMENT: &str = "%Y-%m-%dT%H-%M-%S";

/// The name of a snapshot taken at `at`, with `why` after the moment when it is said why it was taken.
fn name(at: SystemTime, why: Option<&str>) -> String {
    let moment = jiff::Timestamp::try_from(at).map_or_else(
        |_| "0000-00-00T00-00-00".into(),
        |at| at.strftime(MOMENT).to_string(),
    );
    match why {
        Some(why) => format!("{NAMED}{moment}Z-{why}{ENDS}"),
        None => format!("{NAMED}{moment}Z{ENDS}"),
    }
}

/// The moment the snapshot named `name` was taken, if `name` is the name of a snapshot.
fn moment(name: &str) -> Option<SystemTime> {
    let rest = name.strip_prefix(NAMED)?.strip_suffix(ENDS)?;
    let (moment, after) = rest.split_at_checked("0000-00-00T00-00-00".len())?;
    let after = after.strip_prefix('Z')?;
    if !(after.is_empty() || after.starts_with('-')) {
        return None;
    }
    let at = (jiff::civil::DateTime::strptime(MOMENT, moment).ok())?
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()?
        .timestamp();
    SystemTime::try_from(at).ok()
}

/// The snapshots in the folder `folder`, oldest first, each with the moment it was taken. Of two taken within one
/// second, the one with the count after its moment, which was taken later, comes later.
fn taken(folder: &Path) -> std::io::Result<Vec<(SystemTime, PathBuf)>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut taken = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Some(at) = entry.file_name().to_str().and_then(moment) {
            taken.push((at, entry.path()));
        }
    }
    taken.sort_by(|(one, first), (other, second)| {
        (one.cmp(other))
            .then(first.as_os_str().len().cmp(&second.as_os_str().len()))
            .then(first.cmp(second))
    });
    Ok(taken)
}

/// A name for a new file in the folder `folder`, as `named` gives it, with a count after it when that name is taken:
/// two snapshots may be taken within one second.
fn unused(folder: &Path, named: impl Fn(Option<u32>) -> String) -> PathBuf {
    let mut path = folder.join(named(None));
    let mut count = 1;
    while std::fs::symlink_metadata(&path).is_ok() {
        count += 1;
        path = folder.join(named(Some(count)));
    }
    path
}

/// Takes a snapshot of the state database `database` into the folder `folder`, which is made when it is not there,
/// at the moment `at`, and deletes the snapshots there but it and the newest [`KEPT`] - 1 before it. Returns its path.
///
/// The new one is never deleted, also when it is not the newest by name: a snapshot taken while the clock was ahead
/// is named after a moment still to come, and deleting the new one would leave none taken since.
pub fn take(
    database: &Path,
    folder: &Path,
    at: SystemTime,
    why: Option<&str>,
) -> Result<PathBuf, String> {
    let cannot = |reason: String| {
        format!(
            "a snapshot of the state cannot be taken into '{}': {reason}",
            folder.display()
        )
    };
    let mut made = std::fs::DirBuilder::new();
    made.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
    made.create(folder)
        .map_err(|error| cannot(error.to_string()))?;
    // What a snapshot that stopped half-way left behind: only a node writes here, and one node at a time.
    for entry in std::fs::read_dir(folder).map_err(|error| cannot(error.to_string()))? {
        let entry = entry.map_err(|error| cannot(error.to_string()))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(NAMED) && name.ends_with(PARTIAL) {
            backup::remove(&entry.path()).map_err(|error| cannot(error.to_string()))?;
        }
    }
    let path = unused(folder, |count| {
        let why = match (why, count) {
            (why, None) => why.map(str::to_owned),
            (None, Some(count)) => Some(count.to_string()),
            (Some(why), Some(count)) => Some(format!("{why}-{count}")),
        };
        name(at, why.as_deref())
    });
    backup::write_new(&path, |partial| {
        storage::copy(database, partial).map_err(|error| error.to_string())
    })
    .map_err(cannot)?;
    let taken = taken(folder).map_err(|error| cannot(error.to_string()))?;
    let before = taken.iter().filter(|(_, other)| *other != path);
    for (_, old) in before.rev().skip(KEPT - 1) {
        backup::remove(old).map_err(|error| {
            format!(
                "a snapshot of the state was taken, but '{}' cannot be deleted: {error}",
                old.display()
            )
        })?;
    }
    Ok(path)
}

/// Takes a snapshot of the state database `database` into the folder `folder` at the moment `at`, and deletes every
/// snapshot that was there before, so that none holds what a deletion took away.
pub fn replace(database: &Path, folder: &Path, at: SystemTime) -> Result<PathBuf, String> {
    let before = taken(folder).map_err(|error| {
        format!(
            "the snapshots in '{}' cannot be listed: {error}",
            folder.display()
        )
    })?;
    let new = take(database, folder, at, None)?;
    for (_, old) in before {
        backup::remove(&old).map_err(|error| {
            format!(
                "a snapshot of the state was taken after a deletion, but '{}', taken before it, cannot be deleted: \
                 {error}",
                old.display()
            )
        })?;
    }
    Ok(new)
}

/// Whether a daily snapshot is due at the moment `now`, when the newest was taken at `newest`, if one was, and the
/// database was last written at `written`.
fn due(newest: Option<SystemTime>, written: Option<SystemTime>, now: SystemTime) -> bool {
    match newest {
        None => true,
        Some(newest) => {
            now.duration_since(newest).is_ok_and(|age| age >= DAY)
                && written.is_some_and(|written| written > newest)
        }
    }
}

/// When the state database `database` or its log was last written, as the file system says.
fn written(database: &Path) -> Option<SystemTime> {
    [database.to_owned(), backup::beside(database, "-wal")]
        .iter()
        .filter_map(|path| {
            std::fs::metadata(path)
                .and_then(|file| file.modified())
                .ok()
        })
        .max()
}

/// Whether a database of the schema `found` is migrated by a program that knows the schema `known`: a database without
/// tables is made, not migrated, and a newer one is refused.
fn migrates(found: i64, known: i64) -> bool {
    0 < found && found < known
}

/// Looks at the state database of the state folder `state` before a node opens it, at the moment `now`. When SQLite's
/// quick check finds it damaged, it is kept under another name and replaced, as this module says, and how it was
/// replaced is returned. When it is of an older schema, a snapshot is taken first. A database that cannot be looked at
/// keeps the node from starting.
pub fn at_start(state: &Path, now: SystemTime) -> Result<Option<StateReplaced>, String> {
    let database = state.join(STATE_DATABASE);
    if std::fs::symlink_metadata(&database).is_err() {
        return Ok(None);
    }
    let folder = state.join(FOLDER);
    let damage = storage::damage(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be checked: {error}",
            database.display()
        )
    })?;
    if let Some(damage) = damage {
        return replace_damaged(state, &database, &folder, damage, now).map(Some);
    }
    let schema = storage::schema(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be read: {error}",
            database.display()
        )
    })?;
    if migrates(schema, storage::SCHEMA) {
        let why = format!("before-schema-{}", storage::SCHEMA);
        let taken = take(&database, &folder, now, Some(&why)).map_err(|reason| {
            format!(
                "the state database '{}' is of schema {schema} and is not migrated to schema {}, as {reason}",
                database.display(),
                storage::SCHEMA
            )
        })?;
        crate::say(&format!(
            "The state database is of schema {schema}; before it is migrated to schema {}, a snapshot of it was \
             taken: '{}'.",
            storage::SCHEMA,
            taken.display()
        ));
    }
    Ok(None)
}

/// Replaces the damaged state database `database` of the state folder `state`, as SQLite's check found it with
/// `damage`: with a copy of the newest snapshot of the folder `folder` that passes the integrity check, or with none,
/// so that the node starts from a new state. The damaged database is kept in the state folder, with its log.
///
/// The copy is made whole and durable beside the database first. The damaged database then gets a second name, and its
/// log and journal go with that name; then the copy is renamed into place. So a power cut at any step leaves the
/// damaged database or the copy as the state database, never neither.
fn replace_damaged(
    state: &Path,
    database: &Path,
    folder: &Path,
    damage: String,
    now: SystemTime,
) -> Result<StateReplaced, String> {
    let cannot = |reason: String| {
        format!(
            "the state database '{}' is damaged ({damage}) and cannot be replaced: {reason}",
            database.display()
        )
    };
    let snapshots = taken(folder).map_err(|error| cannot(error.to_string()))?;
    let snapshot = snapshots
        .into_iter()
        .rev()
        .map(|(_, path)| path)
        .find(|path| storage::check(path).is_ok());
    let kept = unused(state, |count| {
        let moment = name(now, count.map(|count| count.to_string()).as_deref());
        moment.replacen(NAMED, "state-damaged-", 1)
    });
    let copy = backup::beside(database, ".restored");
    if let Some(snapshot) = &snapshot {
        backup::remove(&copy).map_err(|error| cannot(error.to_string()))?;
        let made = (|| {
            storage::copy(snapshot, &copy).map_err(|error| error.to_string())?;
            storage::mark_restored(&copy)
                .map_err(|error| format!("the copy cannot be marked as restored: {error}"))
        })();
        if let Err(reason) = made {
            let _ = std::fs::remove_file(&copy);
            return Err(cannot(format!(
                "'{}' cannot be copied: {reason}",
                snapshot.display()
            )));
        }
    }
    let moved = (|| -> std::io::Result<()> {
        match &snapshot {
            // Where the file system has no second names, the damaged database is copied instead.
            Some(_) => std::fs::hard_link(database, &kept)
                .or_else(|_| std::fs::copy(database, &kept).map(drop))?,
            None => std::fs::rename(database, &kept)?,
        }
        for beside in ["-wal", "-journal"] {
            let from = backup::beside(database, beside);
            if std::fs::symlink_metadata(&from).is_ok() {
                std::fs::rename(&from, backup::beside(&kept, beside))?;
            }
        }
        backup::remove(&backup::beside(database, "-shm"))?;
        if snapshot.is_some() {
            std::fs::rename(&copy, database)?;
        }
        backup::sync_folder(database)
    })();
    if let Err(error) = moved {
        let _ = std::fs::remove_file(&copy);
        return Err(cannot(error.to_string()));
    }
    let name_of = |path: &Path| {
        path.file_name()
            .map_or(String::new(), |name| name.to_string_lossy().into_owned())
    };
    let replaced = StateReplaced {
        damage,
        kept_as: name_of(&kept),
        snapshot: snapshot.as_deref().map(name_of),
    };
    crate::say(&match &replaced.snapshot {
        Some(snapshot) => format!(
            "The state database '{}' is damaged (SQLite's check says: {}). The node starts from the snapshot '{}' and \
             keeps the damaged database as '{}'.",
            database.display(),
            replaced.damage,
            folder.join(snapshot).display(),
            kept.display()
        ),
        None => format!(
            "The state database '{}' is damaged (SQLite's check says: {}), and no snapshot in '{}' passes the check. \
             The node starts from a new state and keeps the damaged database as '{}'.",
            database.display(),
            replaced.damage,
            folder.display(),
            kept.display()
        ),
    });
    Ok(replaced)
}

/// Takes the snapshots of a running node, those due once a day and those that deletions owe, looking every [`LOOK`] on
/// a thread of its own. It stops when it is dropped, after a snapshot it is taking.
pub struct Keeper {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    /// Starts to keep the snapshots of the state folder `state`, whose database the node has opened.
    pub fn start(state: &Path) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let mut keeping = Keeping {
            database: state.join(STATE_DATABASE),
            folder: state.join(FOLDER),
            store: None,
            failed: None,
            again: None,
        };
        let thread = std::thread::Builder::new()
            .name("snapshots".into())
            .spawn(move || {
                loop {
                    keeping.look(SystemTime::now());
                    match stopped.recv_timeout(LOOK) {
                        Err(RecvTimeoutError::Timeout) => {}
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        let thread = thread
            .inspect_err(|error| {
                crate::say(&format!(
                    "the node takes no snapshots of its state, as their thread cannot be started: {error}"
                ));
            })
            .ok();
        Self {
            stop: Some(stop),
            thread,
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the thread of a [`Keeper`] keeps.
struct Keeping {
    database: PathBuf,
    folder: PathBuf,
    /// The node's state, opened at the first look, to read the replacements owed and to delete those made.
    store: Option<SqliteStore>,
    /// What went wrong at the last look, which is said when it is new.
    failed: Option<String>,
    /// When the node tries again after a look that went wrong, by a clock that nobody sets.
    again: Option<Instant>,
}

impl Keeping {
    /// Takes the snapshots due at the moment `now`. What goes wrong is said when it differs from the last time, and
    /// tried again after [`AGAIN`], so that a full disk is not written to again and again.
    fn look(&mut self, now: SystemTime) {
        if self.again.is_some_and(|again| Instant::now() < again) {
            return;
        }
        match self.take_due(now) {
            Ok(()) => {
                self.failed = None;
                self.again = None;
            }
            Err(reason) => {
                if self.failed.as_ref() != Some(&reason) {
                    crate::say(&format!("{reason}; the node tries again in an hour"));
                }
                self.failed = Some(reason);
                self.again = Some(Instant::now() + AGAIN);
            }
        }
    }

    fn take_due(&mut self, now: SystemTime) -> Result<(), String> {
        let store = match &mut self.store {
            Some(store) => store,
            None => self
                .store
                .insert(SqliteStore::open(&self.database).map_err(|error| {
                    format!(
                        "the state database '{}' cannot be opened for its snapshots: {error}",
                        self.database.display()
                    )
                })?),
        };
        let owed = store
            .scan(storage::SNAPSHOTS_OWED, "", OWED_AT_ONCE)
            .map_err(|error| format!("the snapshots that deletions owe cannot be read: {error}"))?;
        if !owed.is_empty() {
            replace(&self.database, &self.folder, now)?;
            let made = (owed.into_iter())
                .map(|record| Write::Delete {
                    collection: storage::SNAPSHOTS_OWED.into(),
                    key: record.key,
                })
                .collect();
            store.apply(made).map_err(|error| {
                format!("the snapshots taken before a deletion were replaced, but that cannot be kept: {error}")
            })?;
            crate::say(
                "The snapshots of the state taken before a deletion were replaced with one taken after it.",
            );
            return Ok(());
        }
        let taken = taken(&self.folder).map_err(|error| {
            format!(
                "the snapshots in '{}' cannot be listed: {error}",
                self.folder.display()
            )
        })?;
        let newest = (taken.into_iter())
            .map(|(at, _)| at)
            .filter(|at| *at <= now)
            .max();
        if due(newest, written(&self.database), now) {
            take(&self.database, &self.folder, now, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of one test, made empty.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir()
            .join(format!("jukeletd-snapshots-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The moment `seconds` after 2026-12-01 00:00:00 UTC.
    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_083_200 + seconds)
    }

    #[test]
    fn a_snapshot_is_named_after_the_moment_it_was_taken() {
        assert_eq!(name(at(3_723), None), "state-2026-12-01T01-02-03Z.db");
        assert_eq!(
            name(at(0), Some("before-schema-2")),
            "state-2026-12-01T00-00-00Z-before-schema-2.db"
        );
        assert_eq!(moment("state-2026-12-01T01-02-03Z.db"), Some(at(3_723)));
        assert_eq!(
            moment("state-2026-12-01T00-00-00Z-before-schema-2.db"),
            Some(at(0))
        );
        for other in [
            "state-2026-12-01T01-02-03Z.db.partial",
            "state-2026-12-01T01-02-03.db",
            "state-2026-12-01T01-02-03Zx.db",
            "state-damaged-2026-12-01T01-02-03Z.db",
            "copy-2026-12-01T01-02-03Z.db",
            "state.db",
        ] {
            assert_eq!(moment(other), None, "{other}");
        }
    }

    #[test]
    fn a_daily_snapshot_is_due_a_day_after_the_newest_when_the_state_was_written_since() {
        assert!(due(None, None, at(0)));
        let written = Some(at(60));
        assert!(!due(Some(at(0)), written, at(DAY.as_secs() - 1)));
        assert!(due(Some(at(0)), written, at(DAY.as_secs())));
        // Nothing written since the newest.
        assert!(!due(Some(at(60)), Some(at(0)), at(3 * DAY.as_secs())));
        assert!(!due(Some(at(0)), None, at(3 * DAY.as_secs())));
    }

    #[test]
    fn only_a_database_of_an_older_schema_is_migrated() {
        assert!(migrates(1, 2));
        assert!(!migrates(0, 2));
        assert!(!migrates(2, 2));
        assert!(!migrates(3, 2));
        assert!(!migrates(-1, 2));
    }

    /// A state database with the record `marker`.
    fn database(path: &Path, marker: &[u8]) {
        SqliteStore::open(path)
            .unwrap()
            .apply(vec![Write::Put {
                collection: "made-up".into(),
                key: "marker".into(),
                value: marker.into(),
            }])
            .unwrap();
    }

    #[test]
    fn the_newest_snapshots_are_kept_and_other_files_are_left_alone() {
        let folder = folder("kept");
        let database_path = folder.join("state.db");
        database(&database_path, b"one");
        let snapshots = folder.join(FOLDER);
        std::fs::create_dir_all(&snapshots).unwrap();
        std::fs::write(snapshots.join("by-hand.db"), "kept").unwrap();
        std::fs::write(
            snapshots.join("state-2026-11-01T00-00-00Z.db.partial"),
            "left",
        )
        .unwrap();
        for day in 0..10 {
            take(&database_path, &snapshots, at(day * DAY.as_secs()), None).unwrap();
        }
        // Two within one second.
        let again = take(&database_path, &snapshots, at(9 * DAY.as_secs()), None).unwrap();
        assert_eq!(
            again.file_name().unwrap(),
            "state-2026-12-10T00-00-00Z-2.db"
        );
        let mut names: Vec<String> = std::fs::read_dir(&snapshots)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "by-hand.db",
                "state-2026-12-05T00-00-00Z.db",
                "state-2026-12-06T00-00-00Z.db",
                "state-2026-12-07T00-00-00Z.db",
                "state-2026-12-08T00-00-00Z.db",
                "state-2026-12-09T00-00-00Z.db",
                "state-2026-12-10T00-00-00Z-2.db",
                "state-2026-12-10T00-00-00Z.db",
            ]
        );
        storage::check(&again).unwrap();
    }

    #[test]
    fn a_new_snapshot_is_kept_beside_those_named_after_a_moment_still_to_come() {
        let folder = folder("ahead");
        let database_path = folder.join("state.db");
        database(&database_path, b"one");
        let snapshots = folder.join(FOLDER);
        let ahead = 400 * DAY.as_secs();
        for day in 0..KEPT as u64 {
            take(
                &database_path,
                &snapshots,
                at(ahead + day * DAY.as_secs()),
                None,
            )
            .unwrap();
        }
        let new = take(&database_path, &snapshots, at(0), None).unwrap();
        let left: Vec<_> = taken(&snapshots)
            .unwrap()
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        assert_eq!(left.len(), KEPT);
        assert_eq!(left[0], new);
        // The next day's deletes the one before it, not one of those still to come.
        let next = take(&database_path, &snapshots, at(DAY.as_secs()), None).unwrap();
        let left: Vec<_> = taken(&snapshots)
            .unwrap()
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        assert_eq!(left.len(), KEPT);
        assert_eq!(left[0], next);
        assert!(!new.exists());
    }

    #[test]
    fn a_replacement_deletes_every_snapshot_taken_before() {
        let folder = folder("replaced");
        let database_path = folder.join("state.db");
        database(&database_path, b"before");
        let snapshots = folder.join(FOLDER);
        for day in 0..3 {
            take(&database_path, &snapshots, at(day * DAY.as_secs()), None).unwrap();
        }
        database(&database_path, b"after");
        // Within the second of the newest.
        let new = replace(&database_path, &snapshots, at(2 * DAY.as_secs())).unwrap();
        let left: Vec<_> = taken(&snapshots)
            .unwrap()
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        assert_eq!(left, std::slice::from_ref(&new));
        let marker = SqliteStore::open(&new)
            .unwrap()
            .get("made-up", "marker")
            .unwrap();
        assert_eq!(marker.as_deref(), Some(&b"after"[..]));
        // The folder that a snapshot made, and the snapshot, are readable by their owner only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&new), 0o600);
            assert_eq!(mode(&snapshots), 0o700);
        }
    }
}
