//! The automatic snapshots of a node's state (ADR 0006, F-CFG-7): copies of its state database that the node takes
//! itself, into the folder [`FOLDER`] of its state folder, each as `jukeletd backup --to` takes one, readable by its
//! owner only. `jukeletd restore --from` puts one back.
//!
//! - A running node takes one when there is none, at once after it replaced a damaged state database, and then once a
//!   day: when the newest was taken a day or more before, by the system's clock, and the database or its log was
//!   written after it. A running node keeps its clock in its state every few minutes, so it takes one a day; a stopped
//!   node takes none.
//! - Before a node opens a database of an older schema, which it then migrates, it takes one.
//! - A deletion that a person asked for owes a replacement ([`storage::SNAPSHOTS_OWED`]): within [`LOOK`], the node
//!   takes a new snapshot and deletes those taken before, which hold what was deleted (NF-PRIV-1). What the file
//!   system or the storage medium keeps of the blocks of a deleted file is beyond its reach.
//! - [`KEPT`] are kept: a new one and those the node prefers of the others, as below. Other files in the folder are
//!   left alone.
//! - When SQLite's quick check finds the state database damaged as the node starts, the node keeps the damaged
//!   database and its log in the state folder under another name, the newest [`KEPT_DAMAGED`] of them, and starts from
//!   the snapshot that it prefers of those that pass the integrity check, or from a new state when none does. A
//!   snapshot that the check finds damaged is deleted: it could not be put back, and it would take the place of one
//!   that can. The node says so in its log, and writes how it replaced the database into [`REPLACED`] in the state
//!   folder, which `node.overview` shows until someone deletes it.
//!
//! A snapshot is named `state-<moment>.db` after the moment it was taken, in UTC by the system's clock, so that the
//! names sort in the order that clock gave. A clock that is ahead names snapshots after a moment still to come. The
//! node prefers the snapshots named at or before the present moment, newest first, and only then those named after
//! it: these are never the newest of the daily rule, the node starts from one only when no other passes the check,
//! and they are the first to be deleted.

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

/// How many damaged state databases a node keeps in its state folder: the newest. Each is as large as the state, and
/// the newest says most of what went wrong.
pub const KEPT_DAMAGED: usize = 3;

/// The file in the state folder that says how the node last replaced a damaged state database, until someone deletes
/// it.
pub const REPLACED: &str = "state-replaced.json";

/// The file in the state folder that names the replacement of a damaged state database that is under way: written once
/// the replacement is ready, deleted once it is made.
const REPLACING: &str = "state-replacing.json";

/// How often a running node looks whether a snapshot is due.
pub const LOOK: Duration = Duration::from_secs(10);

/// How long after its newest snapshot a running node takes the next.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a node waits before it tries again a daily snapshot that it could not take, so that a full disk is not
/// written to again and again.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// How long a node waits before it tries again a replacement that a deletion owes and that it could not make: sooner
/// than a daily snapshot, since what was deleted stays in the older snapshots until then.
const OWED_AGAIN: Duration = Duration::from_secs(60);

/// How many owed replacements a node reads at one look; more are read at the next.
const OWED_AT_ONCE: usize = 1000;

/// How the name of a snapshot begins, and how it ends.
const NAMED: &str = "state-";
const ENDS: &str = ".db";

/// How the name of a damaged state database that the node keeps begins.
const DAMAGED: &str = "state-damaged-";

/// How the moment of a snapshot is written in its name, followed by `Z` for UTC.
const MOMENT: &str = "%Y-%m-%dT%H-%M-%S";

/// What SQLite keeps beside a database, named as the database with these after: its log, the index of its log, and
/// its journal.
const BESIDE: [&str; 3] = ["-wal", "-shm", "-journal"];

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

/// The moment the damaged state database named `name` was kept, if `name` is the name of one.
fn damaged_moment(name: &str) -> Option<SystemTime> {
    moment(&format!("{NAMED}{}", name.strip_prefix(DAMAGED)?))
}

/// The files in the folder `folder` whose names `moment_of` gives a moment, oldest first, each with its moment. Of two
/// of one second, the one with a count after its moment, which was made later, comes later.
fn listed(
    folder: &Path,
    moment_of: fn(&str) -> Option<SystemTime>,
) -> std::io::Result<Vec<(SystemTime, PathBuf)>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut listed = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Some(at) = entry.file_name().to_str().and_then(moment_of) {
            listed.push((at, entry.path()));
        }
    }
    listed.sort_by(|(one, first), (other, second)| {
        (one.cmp(other))
            .then(first.as_os_str().len().cmp(&second.as_os_str().len()))
            .then(first.cmp(second))
    });
    Ok(listed)
}

/// The snapshots in the folder `folder`, oldest first, each with the moment it was taken.
fn taken(folder: &Path) -> std::io::Result<Vec<(SystemTime, PathBuf)>> {
    listed(folder, moment)
}

/// The files `listed`, oldest first, in the order the node prefers them at the moment `now`: those named at or before
/// it, newest first, and then those named after it, which a clock that was ahead named, newest first.
fn preferred(listed: &[(SystemTime, PathBuf)], now: SystemTime) -> Vec<&Path> {
    let (before, after): (Vec<_>, Vec<_>) = listed.iter().rev().partition(|(at, _)| *at <= now);
    (before.into_iter().chain(after))
        .map(|(_, path)| path.as_path())
        .collect()
}

/// A name for a new file in the folder `folder`, as `named` gives it, with a count after it when that name is taken:
/// two snapshots may be taken within one second.
fn unused(folder: &Path, named: impl Fn(Option<u32>) -> String) -> PathBuf {
    let mut path = folder.join(named(None));
    let mut count = 1;
    while exists(&path) {
        count += 1;
        path = folder.join(named(Some(count)));
    }
    path
}

/// Whether there is a file, a folder or a link at `path`.
fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Deletes the database at `path` and what SQLite keeps beside it, that first, so that nothing named after a database
/// is left without it.
fn remove_with_beside(path: &Path) -> std::io::Result<()> {
    for beside in BESIDE {
        backup::remove(&backup::beside(path, beside))?;
    }
    backup::remove(path)
}

/// Takes away the log and its index that SQLite leaves beside the snapshot at `path` when it reads it: nothing writes
/// a snapshot, so they hold nothing. What cannot be taken away is harmless, and goes with its snapshot.
fn tidy(path: &Path) {
    for beside in ["-wal", "-shm"] {
        let _ = backup::remove(&backup::beside(path, beside));
    }
}

/// Takes a snapshot of the state database `database` into the folder `folder`, which is made when it is not there,
/// at the moment `at`, and deletes the snapshots there but it and the [`KEPT`] - 1 that the node prefers of the
/// others at that moment. Returns its path.
///
/// The new one is never deleted, also when it is not the newest by name. Those named after a moment still to come go
/// first, so that once the clock is right they make room for those taken since.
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
    let others = preferred(&taken, at)
        .into_iter()
        .filter(|other| *other != path);
    for old in others.skip(KEPT - 1) {
        remove_with_beside(old).map_err(|error| {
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
        remove_with_beside(&old).map_err(|error| {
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

/// Looks at the state database of the state folder `state` before a node opens it, at the moment `now`. A replacement
/// that a power cut stopped is finished first. When SQLite's quick check finds the database damaged, it is kept under
/// another name and replaced, as this module says. Either way, how it was replaced is returned. When the database is
/// of an older schema, a snapshot is taken first. A database that cannot be looked at keeps the node from starting:
/// an error that is not damage, as one of the disk, says nothing of what the database holds.
pub fn at_start(state: &Path, now: SystemTime) -> Result<Option<StateReplaced>, String> {
    let replacing = state.join(REPLACING);
    if exists(&replacing) {
        let replaced = read_replaced(&replacing).map_err(|reason| {
            format!(
                "a replacement of the damaged state database was under way, but '{}', which names it, cannot be read: \
                 {reason}",
                replacing.display()
            )
        })?;
        finish(state, &replaced, now, Step::Done)?;
        crate::say(&format!(
            "A replacement of the damaged state database that stopped half-way is finished. {}.",
            told(state, &replaced)
        ));
        return Ok(Some(replaced));
    }
    let database = state.join(STATE_DATABASE);
    if !exists(&database) {
        return Ok(None);
    }
    let damage = storage::damage(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be checked: {error}",
            database.display()
        )
    })?;
    if let Some(damage) = damage {
        return replace_damaged(state, damage, now, Step::Done).map(Some);
    }
    let schema = storage::schema(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be read: {error}",
            database.display()
        )
    })?;
    if migrates(schema, storage::SCHEMA) {
        let why = format!("before-schema-{}", storage::SCHEMA);
        let taken = take(&database, &state.join(FOLDER), now, Some(&why)).map_err(|reason| {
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

/// How the node last replaced the damaged state database of the state folder `state`, as [`REPLACED`] says, until
/// someone deletes that file. A file that cannot be read is said, and names no replacement.
pub fn replaced(state: &Path) -> Option<StateReplaced> {
    let path = state.join(REPLACED);
    if !exists(&path) {
        return None;
    }
    (read_replaced(&path))
        .inspect_err(|reason| {
            crate::say(&format!(
                "'{}', which says how the node replaced a damaged state database, cannot be read: {reason}",
                path.display()
            ));
        })
        .ok()
}

/// The replacement written as JSON in the file at `path`.
fn read_replaced(path: &Path) -> Result<StateReplaced, String> {
    let text = std::fs::read(path).map_err(|error| error.to_string())?;
    serde_json::from_slice(&text).map_err(|error| error.to_string())
}

/// Writes `replaced` as JSON into the file at `path`, in place of what it holds: beside it first, made durable, and
/// then renamed, so that the file is whole.
fn write_over(path: &Path, replaced: &StateReplaced) -> Result<(), String> {
    let partial = backup::beside(path, PARTIAL);
    let written = (|| {
        backup::remove(&partial)?;
        let text = serde_json::to_vec_pretty(replaced).expect("a replacement is written as JSON");
        let mut file = std::fs::File::create(&partial)?;
        std::io::Write::write_all(&mut file, &text)?;
        file.sync_all()?;
        std::fs::rename(&partial, path)?;
        backup::sync_folder(path)
    })();
    written.map_err(|error| format!("'{}' cannot be written: {error}", path.display()))
}

/// The steps of the replacement of a damaged state database, in their order; one names those made up to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// The replacement is decided: its copy is whole beside the database, and [`REPLACING`] names it. Only tests stop
    /// a replacement here, as a power cut may.
    #[cfg_attr(not(test), allow(dead_code))]
    Decided,
    /// The damaged database and its log have their other names too.
    Kept,
    /// What SQLite keeps beside the state database is taken away.
    Cleared,
    /// The copy is in place, or, without one, the damaged database is taken away.
    Replaced,
    /// [`REPLACED`] says how, and [`REPLACING`] is taken away.
    Said,
    /// The oldest damaged databases kept beyond [`KEPT_DAMAGED`] are deleted.
    Done,
}

/// Replaces the damaged state database of the state folder `state`, as SQLite's check found it with `damage` at the
/// moment `now`, with a copy of the snapshot of its folder [`FOLDER`] that the node prefers of those that pass the
/// integrity check, or with none, so that the node starts from a new state. The steps up to `until` are made: all of
/// them, but in tests of a replacement that stops.
///
/// The copy is made whole, marked as restored as `jukeletd restore` marks one, and durable beside the database first,
/// under the name `state.db.restored`. Then [`REPLACING`] says that the replacement is decided, and [`finish`] makes
/// it. A power cut before that leaves the damaged database as it was, which the node finds again at its next start.
fn replace_damaged(
    state: &Path,
    damage: String,
    now: SystemTime,
    until: Step,
) -> Result<StateReplaced, String> {
    let database = state.join(STATE_DATABASE);
    let cannot = |reason: String| {
        format!(
            "the state database '{}' is damaged ({damage}) and cannot be replaced: {reason}",
            database.display()
        )
    };
    let snapshot = passing(&state.join(FOLDER), now).map_err(cannot)?;
    let kept = unused(state, |count| {
        let named = name(now, count.map(|count| count.to_string()).as_deref());
        named.replacen(NAMED, DAMAGED, 1)
    });
    let copy = backup::beside(&database, ".restored");
    let replacing = state.join(REPLACING);
    // What a replacement that stopped before it was decided left behind.
    for leftover in [
        copy.clone(),
        backup::beside(&copy, PARTIAL),
        backup::beside(&replacing, PARTIAL),
    ] {
        backup::remove(&leftover).map_err(|error| cannot(error.to_string()))?;
    }
    if let Some(snapshot) = &snapshot {
        let made = backup::write_new(&copy, |partial| {
            storage::copy(snapshot, partial).map_err(|error| error.to_string())?;
            storage::mark_restored(partial)
                .map_err(|error| format!("the copy cannot be marked as restored: {error}"))
        });
        tidy(snapshot);
        made.map_err(|reason| {
            cannot(format!(
                "'{}' cannot be copied: {reason}",
                snapshot.display()
            ))
        })?;
    }
    let name_of = |path: &Path| {
        path.file_name()
            .map_or(String::new(), |name| name.to_string_lossy().into_owned())
    };
    let replaced = StateReplaced {
        damage: damage.clone(),
        kept_as: name_of(&kept),
        snapshot: snapshot.as_deref().map(name_of),
    };
    let decided = backup::write_new(&replacing, |partial| {
        let text = serde_json::to_vec_pretty(&replaced).expect("a replacement is written as JSON");
        std::fs::write(partial, text).map_err(|error| error.to_string())
    });
    if let Err(reason) = decided {
        let _ = std::fs::remove_file(&copy);
        return Err(cannot(reason));
    }
    finish(state, &replaced, now, until)?;
    crate::say(&format!(
        "The state database '{}' is damaged (SQLite's check says: {damage}). {}.",
        database.display(),
        told(state, &replaced)
    ));
    Ok(replaced)
}

/// What the node did with a damaged state database of the state folder `state`, as `replaced` says it, for its log.
fn told(state: &Path, replaced: &StateReplaced) -> String {
    let kept = state.join(&replaced.kept_as);
    match &replaced.snapshot {
        Some(snapshot) => format!(
            "The node starts from the snapshot '{}' and keeps the damaged database as '{}'",
            state.join(FOLDER).join(snapshot).display(),
            kept.display()
        ),
        None => format!(
            "No snapshot in '{}' passes the check: the node starts from a new state and keeps the damaged database as \
             '{}'",
            state.join(FOLDER).display(),
            kept.display()
        ),
    }
}

/// The snapshot of the folder `folder` that the node prefers at the moment `now` of those that pass the integrity
/// check, if one does. A snapshot that SQLite's quick check finds damaged is deleted, with what SQLite keeps beside
/// it: it could not be put back, and it would take the place of one that can. One that cannot be checked for another
/// reason, as an error of the disk, is passed over and left as it is. Each is said.
fn passing(folder: &Path, now: SystemTime) -> Result<Option<PathBuf>, String> {
    let taken = taken(folder).map_err(|error| {
        format!(
            "the snapshots in '{}' cannot be listed: {error}",
            folder.display()
        )
    })?;
    for snapshot in preferred(&taken, now) {
        let found = storage::damage(snapshot);
        let checked = match &found {
            Ok(None) => storage::check(snapshot).map_err(|error| error.to_string()),
            Ok(Some(damage)) => Err(damage.clone()),
            Err(error) => Err(error.to_string()),
        };
        tidy(snapshot);
        match (found, checked) {
            (_, Ok(())) => return Ok(Some(snapshot.to_owned())),
            (Ok(Some(damage)), _) => crate::say(&match remove_with_beside(snapshot) {
                Ok(()) => format!(
                    "The snapshot '{}' is damaged too (SQLite's check says: {damage}), and is deleted.",
                    snapshot.display()
                ),
                Err(error) => format!(
                    "The snapshot '{}' is damaged too (SQLite's check says: {damage}), and cannot be deleted: \
                     {error}.",
                    snapshot.display()
                ),
            }),
            (_, Err(reason)) => crate::say(&format!(
                "The snapshot '{}' cannot be checked, and is passed over: {reason}.",
                snapshot.display()
            )),
        }
    }
    Ok(None)
}

/// Gives the file `from` the second name `to`, unless it is not there or `to` is: as a second name of the same file
/// where the file system has them, or else as a copy, written beside `to`, made durable and then renamed, so that a
/// file named `to` is whole.
fn keep(from: &Path, to: &Path) -> std::io::Result<()> {
    if !exists(from) || exists(to) {
        return Ok(());
    }
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    let partial = backup::beside(to, PARTIAL);
    std::fs::copy(from, &partial)?;
    // Windows makes durable only a file that is open to be written.
    (std::fs::OpenOptions::new().write(true).open(&partial))?.sync_all()?;
    std::fs::rename(&partial, to)
}

/// Makes the decided replacement `replaced` of the damaged state database of the state folder `state`, at the moment
/// `now`, in its steps up to `until`. Each step is made so that it can be made again, and a step that was made is
/// passed over, so that a node finishes a replacement that a power cut stopped, from where it stopped, before it opens
/// its state.
///
/// What holds at every moment: the files named after the state database are either the damaged database with its
/// log, or, once the damaged database and its log are kept under their other names, the copy alone. The steps:
///
/// 1. The damaged database's log and journal get their other names, and then the database, made durable.
/// 2. The log, its index and the journal of the state database are taken away, and that is made durable: SQLite would
///    play a log left there into the copy, which is another database. From here to the next step the damaged database
///    is in place without its log, which no node reads: [`REPLACING`] is still there, and a node finishes the
///    replacement first.
/// 3. The copy is renamed into place, or, without one, the damaged database is taken away, made durable.
/// 4. [`REPLACED`] says how the database was replaced, and [`REPLACING`] is taken away.
/// 5. The oldest damaged databases kept beyond [`KEPT_DAMAGED`] are deleted, each with its log, and that is said.
fn finish(
    state: &Path,
    replaced: &StateReplaced,
    now: SystemTime,
    until: Step,
) -> Result<(), String> {
    let database = state.join(STATE_DATABASE);
    let kept = state.join(&replaced.kept_as);
    let copy = backup::beside(&database, ".restored");
    let cannot = |error: std::io::Error| {
        format!(
            "the damaged state database '{}' cannot be replaced: {error}",
            database.display()
        )
    };
    // Until the third step the damaged database is in place: the copy is beside it, or, without one, it is there.
    let in_place = match replaced.snapshot {
        Some(_) => exists(&copy),
        None => exists(&database),
    };
    if in_place && until >= Step::Kept {
        for beside in ["-wal", "-journal"] {
            keep(
                &backup::beside(&database, beside),
                &backup::beside(&kept, beside),
            )
            .map_err(cannot)?;
        }
        keep(&database, &kept).map_err(cannot)?;
        backup::sync_folder(&database).map_err(cannot)?;
    }
    if in_place && until >= Step::Cleared {
        for beside in BESIDE {
            backup::remove(&backup::beside(&database, beside)).map_err(cannot)?;
        }
        backup::sync_folder(&database).map_err(cannot)?;
    }
    if in_place && until >= Step::Replaced {
        match replaced.snapshot {
            Some(_) => std::fs::rename(&copy, &database),
            None => backup::remove(&database),
        }
        .map_err(cannot)?;
        backup::sync_folder(&database).map_err(cannot)?;
    }
    if until >= Step::Said {
        write_over(&state.join(REPLACED), replaced)?;
        backup::remove(&state.join(REPLACING)).map_err(cannot)?;
        backup::sync_folder(&database).map_err(cannot)?;
    }
    if until >= Step::Done {
        keep_the_newest_damaged(state, now);
    }
    Ok(())
}

/// Deletes the damaged state databases kept in the state folder `state` but the [`KEPT_DAMAGED`] that the node
/// prefers at the moment `now`, each with what SQLite keeps beside it, and says so. What cannot be deleted is said,
/// and does not keep the node from starting.
fn keep_the_newest_damaged(state: &Path, now: SystemTime) {
    let listed = match listed(state, damaged_moment) {
        Ok(listed) => listed,
        Err(error) => {
            crate::say(&format!(
                "the damaged state databases kept in '{}' cannot be listed: {error}",
                state.display()
            ));
            return;
        }
    };
    for old in preferred(&listed, now).into_iter().skip(KEPT_DAMAGED) {
        crate::say(&match remove_with_beside(old) {
            Ok(()) => format!(
                "The damaged state database '{}' is deleted: the node keeps the newest {KEPT_DAMAGED}.",
                old.display()
            ),
            Err(error) => format!(
                "The damaged state database '{}' cannot be deleted: {error}.",
                old.display()
            ),
        });
    }
}

/// Takes the snapshots of a running node, those due once a day and those that deletions owe, looking every [`LOOK`] on
/// a thread of its own. It stops when it is dropped, after a snapshot it is taking.
pub struct Keeper {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    /// Starts to keep the snapshots of the state folder `state`, whose database the node has opened. With `at_once`, as
    /// after a damaged database was replaced, it takes one at its first look.
    pub fn start(state: &Path, at_once: bool) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let mut keeping = Keeping::new(state, at_once);
        let thread = std::thread::Builder::new()
            .name("snapshots".into())
            .spawn(move || {
                loop {
                    keeping.look(SystemTime::now(), Instant::now());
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
    /// Whether a snapshot is taken at the next look, whatever the daily rule says.
    at_once: bool,
    /// The replacements that deletions owe, and the daily snapshot, each tried again on its own: a daily snapshot that
    /// cannot be taken does not hold back a replacement, which is looked for at every look.
    owed: Retry,
    daily: Retry,
}

/// What went wrong the last time something was tried, and when it is tried again.
#[derive(Default)]
struct Retry {
    failed: Option<String>,
    again: Option<Instant>,
}

impl Retry {
    /// Whether it is tried at `instant`, by a clock that nobody sets.
    fn due(&self, instant: Instant) -> bool {
        self.again.is_none_or(|again| instant >= again)
    }

    /// Notes how it went at `instant`. What went wrong is said when it differs from the last time, and tried again
    /// after `wait`, which `waiting` says.
    fn after(&mut self, done: Result<(), String>, instant: Instant, wait: Duration, waiting: &str) {
        match done {
            Ok(()) => *self = Self::default(),
            Err(reason) => {
                if self.failed.as_ref() != Some(&reason) {
                    crate::say(&format!("{reason}; the node tries again in {waiting}"));
                }
                self.failed = Some(reason);
                self.again = Some(instant + wait);
            }
        }
    }
}

impl Keeping {
    fn new(state: &Path, at_once: bool) -> Self {
        Self {
            database: state.join(STATE_DATABASE),
            folder: state.join(FOLDER),
            store: None,
            at_once,
            owed: Retry::default(),
            daily: Retry::default(),
        }
    }

    /// Makes the replacements owed and takes the snapshot due at the moment `now`, which is `instant` by a clock that
    /// nobody sets.
    fn look(&mut self, now: SystemTime, instant: Instant) {
        if self.owed.due(instant) {
            let done = self.replace_owed(now);
            self.owed.after(done, instant, OWED_AGAIN, "a minute");
        }
        if self.daily.due(instant) {
            let done = self.take_due(now);
            self.daily.after(done, instant, AGAIN, "an hour");
        }
    }

    fn replace_owed(&mut self, now: SystemTime) -> Result<(), String> {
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
        if owed.is_empty() {
            return Ok(());
        }
        replace(&self.database, &self.folder, now)?;
        self.at_once = false;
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
        Ok(())
    }

    fn take_due(&mut self, now: SystemTime) -> Result<(), String> {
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
        if self.at_once || due(newest, written(&self.database), now) {
            take(&self.database, &self.folder, now, None)?;
            self.at_once = false;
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

    /// The moment `days` days after 2026-12-01 00:00:00 UTC.
    fn day(days: u64) -> SystemTime {
        at(days * DAY.as_secs())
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
            "state-2026-12-01T01-02-03Z.db-wal",
            "state-2026-12-01T01-02-03.db",
            "state-2026-12-01T01-02-03Zx.db",
            "state-damaged-2026-12-01T01-02-03Z.db",
            "copy-2026-12-01T01-02-03Z.db",
            "state.db",
        ] {
            assert_eq!(moment(other), None, "{other}");
        }
        assert_eq!(
            damaged_moment("state-damaged-2026-12-01T01-02-03Z-2.db"),
            Some(at(3_723))
        );
        assert_eq!(
            damaged_moment("state-damaged-2026-12-01T01-02-03Z.db-wal"),
            None
        );
        assert_eq!(damaged_moment("state-2026-12-01T01-02-03Z.db"), None);
    }

    #[test]
    fn a_daily_snapshot_is_due_a_day_after_the_newest_when_the_state_was_written_since() {
        assert!(due(None, None, at(0)));
        let written = Some(at(60));
        assert!(!due(Some(at(0)), written, at(DAY.as_secs() - 1)));
        assert!(due(Some(at(0)), written, at(DAY.as_secs())));
        // Nothing written since the newest.
        assert!(!due(Some(at(60)), Some(at(0)), day(3)));
        assert!(!due(Some(at(0)), None, day(3)));
    }

    #[test]
    fn only_a_database_of_an_older_schema_is_migrated() {
        assert!(migrates(1, 2));
        assert!(!migrates(0, 2));
        assert!(!migrates(2, 2));
        assert!(!migrates(3, 2));
        assert!(!migrates(-1, 2));
    }

    #[test]
    fn the_snapshots_named_after_the_present_moment_come_last() {
        let listed: Vec<_> = [day(1), day(3), day(400), day(401)]
            .into_iter()
            .map(|at| (at, PathBuf::from(name(at, None))))
            .collect();
        let names = |now| -> Vec<String> {
            (preferred(&listed, now).into_iter())
                .map(|path| path.display().to_string())
                .collect()
        };
        assert_eq!(
            names(day(11)),
            [
                "state-2026-12-04T00-00-00Z.db",
                "state-2026-12-02T00-00-00Z.db",
                "state-2028-01-06T00-00-00Z.db",
                "state-2028-01-05T00-00-00Z.db",
            ]
        );
        assert_eq!(
            names(day(500)),
            [
                "state-2028-01-06T00-00-00Z.db",
                "state-2028-01-05T00-00-00Z.db",
                "state-2026-12-04T00-00-00Z.db",
                "state-2026-12-02T00-00-00Z.db",
            ]
        );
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

    /// The marker of these tests in the state database at `path`.
    fn marker(path: &Path) -> Option<Vec<u8>> {
        SqliteStore::open(path)
            .unwrap()
            .get("made-up", "marker")
            .unwrap()
    }

    /// The names of the files in the folder `folder`, sorted.
    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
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
        for days in 0..10 {
            take(&database_path, &snapshots, day(days), None).unwrap();
        }
        // What SQLite left beside one that was read goes with it.
        std::fs::write(snapshots.join("state-2026-12-04T00-00-00Z.db-wal"), "").unwrap();
        // Two within one second.
        let again = take(&database_path, &snapshots, day(9), None).unwrap();
        assert_eq!(
            again.file_name().unwrap(),
            "state-2026-12-10T00-00-00Z-2.db"
        );
        assert_eq!(
            names(&snapshots),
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

    /// Snapshots named after a moment still to come, which a clock that was ahead named, make room for those taken
    /// once it is right, and are the first to go.
    #[test]
    fn the_snapshots_named_after_the_present_moment_are_deleted_first() {
        let folder = folder("ahead");
        let database_path = folder.join("state.db");
        database(&database_path, b"one");
        let snapshots = folder.join(FOLDER);
        for days in 0..KEPT as u64 {
            take(&database_path, &snapshots, day(400 + days), None).unwrap();
        }
        let ahead = |snapshots: &Path| {
            (taken(snapshots).unwrap().into_iter())
                .filter(|(at, _)| *at >= day(400))
                .count()
        };
        let mut real = Vec::new();
        for days in 0..KEPT as u64 {
            real.push(take(&database_path, &snapshots, day(days), None).unwrap());
            assert_eq!(taken(&snapshots).unwrap().len(), KEPT);
            assert!(real.iter().all(|taken| taken.exists()), "{real:?}");
            assert_eq!(ahead(&snapshots), KEPT - 1 - days as usize);
        }
        // Once only those taken since are left, the oldest of them goes.
        let next = take(&database_path, &snapshots, day(KEPT as u64), None).unwrap();
        assert!(next.exists() && !real[0].exists());
        assert_eq!(ahead(&snapshots), 0);
    }

    #[test]
    fn a_replacement_deletes_every_snapshot_taken_before() {
        let folder = folder("replaced");
        let database_path = folder.join("state.db");
        database(&database_path, b"before");
        let snapshots = folder.join(FOLDER);
        for days in 0..3 {
            take(&database_path, &snapshots, day(days), None).unwrap();
        }
        database(&database_path, b"after");
        // Within the second of the newest.
        let new = replace(&database_path, &snapshots, day(2)).unwrap();
        let left: Vec<_> = taken(&snapshots)
            .unwrap()
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        assert_eq!(left, std::slice::from_ref(&new));
        assert_eq!(marker(&new).as_deref(), Some(&b"after"[..]));
        // The folder that a snapshot made, and the snapshot, are readable by their owner only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&new), 0o600);
            assert_eq!(mode(&snapshots), 0o700);
        }
    }

    /// A state database of many pages with the marker `value`, closed, and the size of its pages.
    fn with_pages(path: &Path, value: &[u8]) -> u64 {
        let mut store = SqliteStore::open(path).unwrap();
        let pages = (0..400).map(|number| Write::Put {
            collection: "made-up-pages".into(),
            key: format!("{number:04}"),
            value: vec![b'x'; 900],
        });
        let marker = Write::Put {
            collection: "made-up".into(),
            key: "marker".into(),
            value: value.into(),
        };
        store.apply(pages.chain([marker]).collect()).unwrap();
        drop(store);
        let size: i64 = rusqlite::Connection::open(path)
            .unwrap()
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap();
        size.try_into().unwrap()
    }

    /// Writes over a page in the middle of the database at `path`, whose pages are of `size` bytes.
    fn damage_page(path: &Path, size: u64) {
        use std::io::{Seek, SeekFrom, Write as _};
        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.seek(SeekFrom::Start(20 * size)).unwrap();
        file.write_all(&vec![0x5a; size as usize]).unwrap();
    }

    /// A damaged state database in the state folder `state`, with a log that holds a commit, as a node that a power cut
    /// stopped leaves it. Returns what its file and its log hold.
    fn damaged_with_log(state: &Path) -> (Vec<u8>, Vec<u8>) {
        let made = state.join("made.db");
        let size = with_pages(&made, b"the damaged state");
        let mut store = SqliteStore::open(&made).unwrap();
        (store.apply(vec![Write::Put {
            collection: "made-up".into(),
            key: "logged".into(),
            value: b"in the log".to_vec(),
        }]))
        .unwrap();
        let database = state.join(STATE_DATABASE);
        std::fs::copy(&made, &database).unwrap();
        std::fs::copy(
            backup::beside(&made, "-wal"),
            backup::beside(&database, "-wal"),
        )
        .unwrap();
        drop(store);
        remove_with_beside(&made).unwrap();
        damage_page(&database, size);
        (
            std::fs::read(&database).unwrap(),
            std::fs::read(backup::beside(&database, "-wal")).unwrap(),
        )
    }

    /// A snapshot named after the moment `at` in the folder of the snapshots of `state`, with the marker `marker`.
    fn snapshot(state: &Path, at: SystemTime, marker: &[u8]) -> PathBuf {
        let folder = state.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name(at, None));
        database(&path, marker);
        path
    }

    /// A node whose clock was once ahead starts from the newest snapshot named at or before the present moment, and
    /// from one named after it only when no other passes the check; one that the check finds damaged is deleted.
    #[test]
    fn a_damaged_state_is_replaced_with_a_snapshot_named_before_the_present_moment() {
        let state = folder("recovered-ahead");
        damaged_with_log(&state);
        snapshot(&state, day(10), b"of the tenth");
        let ahead = snapshot(&state, day(200), b"ahead");
        let replaced = at_start(&state, day(11)).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-2026-12-11T00-00-00Z.db")
        );
        assert_eq!(
            marker(&state.join(STATE_DATABASE)).as_deref(),
            Some(&b"of the tenth"[..])
        );
        assert!(ahead.exists());

        let state = folder("recovered-only-ahead");
        damaged_with_log(&state);
        let damaged = snapshot(&state, day(10), b"of the tenth");
        let size = with_pages(&damaged, b"of the tenth");
        damage_page(&damaged, size);
        snapshot(&state, day(200), b"ahead");
        let replaced = at_start(&state, day(11)).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-2027-06-19T00-00-00Z.db")
        );
        assert!(!damaged.exists(), "a damaged snapshot is deleted");
        // Checking a snapshot leaves nothing beside it.
        assert_eq!(
            names(&state.join(FOLDER)),
            ["state-2027-06-19T00-00-00Z.db"]
        );
    }

    /// The copy put in place of a damaged database is marked as restored, so that the node's record identifiers do not
    /// repeat those it made after the snapshot was taken.
    #[test]
    fn a_damaged_state_is_replaced_with_a_copy_marked_as_restored() {
        use jukelet_core::identifiers::{COLLECTION, KEY};
        let state = folder("recovered-marked");
        damaged_with_log(&state);
        let snapshot = snapshot(&state, day(10), b"of the tenth");
        at_start(&state, day(11)).unwrap().unwrap();
        let reserved = SqliteStore::open(state.join(STATE_DATABASE))
            .unwrap()
            .get(COLLECTION, KEY)
            .unwrap()
            .unwrap();
        let reserved: serde_json::Value = serde_json::from_slice(&reserved).unwrap();
        assert_eq!(reserved["restored"], true, "{reserved}");
        // The snapshot itself is as it was.
        let kept = SqliteStore::open(&snapshot)
            .unwrap()
            .get(COLLECTION, KEY)
            .unwrap();
        assert_eq!(kept, None);
    }

    /// A replacement stopped after any of the steps that change the files named after the state database is finished
    /// at the next start: the copy, or a new state, is in place, and the damaged database and its log are kept, as
    /// they were. Until the copy is in place, the damaged database is, with its log until it is kept.
    #[test]
    fn a_replacement_that_stopped_is_finished_at_the_next_start() {
        for with_snapshot in [true, false] {
            for until in [Step::Decided, Step::Kept, Step::Cleared, Step::Replaced] {
                let state = folder(&format!("stopped-{with_snapshot}-{until:?}"));
                let (database, log) = damaged_with_log(&state);
                if with_snapshot {
                    snapshot(&state, day(10), b"of the tenth");
                }
                let in_place = state.join(STATE_DATABASE);
                let damage = storage::damage(&in_place).unwrap().unwrap();
                let decided = replace_damaged(&state, damage, day(11), until).unwrap();
                if until < Step::Replaced {
                    assert_eq!(std::fs::read(&in_place).unwrap(), database, "{until:?}");
                }
                if until < Step::Cleared {
                    let beside = backup::beside(&in_place, "-wal");
                    assert_eq!(std::fs::read(beside).unwrap(), log, "{until:?}");
                }

                let finished = at_start(&state, day(12)).unwrap().unwrap();
                assert_eq!(finished, decided, "{until:?}");
                let kept = state.join(&decided.kept_as);
                assert_eq!(std::fs::read(&kept).unwrap(), database, "{until:?}");
                let kept_log = std::fs::read(backup::beside(&kept, "-wal")).unwrap();
                assert_eq!(kept_log, log, "{until:?}");
                assert!(!backup::beside(&in_place, "-wal").exists(), "{until:?}");
                match with_snapshot {
                    true => assert_eq!(
                        marker(&in_place).as_deref(),
                        Some(&b"of the tenth"[..]),
                        "{until:?}"
                    ),
                    false => assert!(!in_place.exists(), "{until:?}"),
                }
                assert!(!state.join(REPLACING).exists());
                assert_eq!(replaced(&state), Some(decided));
                // The next start finds nothing to finish.
                assert_eq!(at_start(&state, day(13)).unwrap(), None);
            }
        }
    }

    /// The node keeps the newest damaged databases, each with its log, and deletes older ones as it keeps a new one.
    #[test]
    fn the_newest_damaged_databases_are_kept() {
        let state = folder("damaged-kept");
        for days in 1..=KEPT_DAMAGED as u64 {
            let older = state.join(name(day(days), None).replacen(NAMED, DAMAGED, 1));
            std::fs::write(&older, "damaged").unwrap();
            std::fs::write(backup::beside(&older, "-wal"), "its log").unwrap();
        }
        damaged_with_log(&state);
        at_start(&state, day(10)).unwrap().unwrap();
        let kept: Vec<String> = (names(&state).into_iter())
            .filter(|name| name.starts_with(DAMAGED))
            .collect();
        assert_eq!(
            kept,
            [
                "state-damaged-2026-12-03T00-00-00Z.db",
                "state-damaged-2026-12-03T00-00-00Z.db-wal",
                "state-damaged-2026-12-04T00-00-00Z.db",
                "state-damaged-2026-12-04T00-00-00Z.db-wal",
                "state-damaged-2026-12-11T00-00-00Z.db",
                "state-damaged-2026-12-11T00-00-00Z.db-wal",
            ]
        );
    }

    /// A daily snapshot that cannot be taken does not hold back a replacement that a deletion owes: that is looked for
    /// at the next look.
    #[test]
    fn a_replacement_owed_is_made_while_a_daily_snapshot_waits() {
        let state = folder("owed-apart");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"before");
        // A file where the folder of the snapshots would be.
        std::fs::write(state.join(FOLDER), "in the way").unwrap();
        let mut keeping = Keeping::new(&state, false);
        let start = Instant::now();
        keeping.look(day(1), start);
        assert!(keeping.daily.failed.is_some());

        std::fs::remove_file(state.join(FOLDER)).unwrap();
        (SqliteStore::open(&database_path).unwrap())
            .apply(vec![Write::Put {
                collection: storage::SNAPSHOTS_OWED.into(),
                key: "made-up-deletion".into(),
                value: Vec::new(),
            }])
            .unwrap();
        keeping.look(day(1) + LOOK, start + LOOK);
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 1);
        let owed = SqliteStore::open(&database_path)
            .unwrap()
            .scan(storage::SNAPSHOTS_OWED, "", 10)
            .unwrap();
        assert!(owed.is_empty());
        // The daily snapshot still waits for its hour.
        assert!(!keeping.daily.due(start + LOOK));
        assert!(keeping.daily.due(start + AGAIN));
    }

    /// After a damaged database was replaced, a snapshot is taken at once, though the newest is less than a day old.
    #[test]
    fn a_snapshot_is_taken_at_once_after_a_replacement() {
        let state = folder("at-once");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"one");
        snapshot(&state, day(1), b"one");
        let mut keeping = Keeping::new(&state, true);
        keeping.look(day(1) + LOOK, Instant::now());
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 2);
        keeping.look(day(1) + LOOK + LOOK, Instant::now());
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 2);
    }
}
