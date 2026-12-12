//! The automatic snapshots of a node's state (ADR 0006, F-CFG-7): copies of its state database that the node takes
//! itself, into the folder [`FOLDER`] of its state folder, each as `jukeletd backup --to` takes one, readable by its
//! owner only. `jukeletd restore --from` puts one back.
//!
//! - A running node takes one when there is none, at once after it replaced a damaged state database, and then once a
//!   day: when the moment in the name of the newest is a day or more before the present one, by the system's clock,
//!   and the database or its log was written after it, or when that moment is a day or more after the present one, as
//!   the clock went back since. A running node keeps its clock in its state every few minutes, so it takes one a day; a
//!   stopped node takes none.
//! - Before a node opens a database of an older schema, which it then migrates, it takes one.
//! - A deletion that a person asked for owes a replacement ([`storage::SNAPSHOTS_OWED`]): within [`LOOK`], the node
//!   takes a new snapshot and deletes those taken before, which hold what was deleted (NF-PRIV-1). What the file
//!   system or the storage medium keeps of the blocks of a deleted file is beyond its reach.
//! - [`KEPT`] are kept: a new one and the newest of the others, as below. Other files in the folder are left alone.
//! - When SQLite's quick check finds the state database damaged as the node starts, the node keeps the damaged
//!   database and its log in the state folder under another name, the newest [`KEPT_DAMAGED`] of them, and starts from
//!   the newest snapshot that passes the integrity check, or from a new state when none does. A snapshot that does not
//!   pass is passed over and left for the count of [`KEPT`] to delete in its turn: a check that fails says nothing
//!   certain of the file, and the node deletes nothing on its word. The node says so in its log, and writes how it
//!   replaced the database into [`REPLACED`] in the state folder, which `node.overview` shows until someone clears it
//!   with `node.clear-state-replaced` or deletes it.
//!
//! A snapshot is named `state-<number>-<moment>Z.db`. The number is one past the highest of the snapshots and the
//! damaged databases kept, so that it gives the order in which they were made, and the node orders them by it alone:
//! the newest is the one with the highest number. The moment, in UTC by the system's clock, is for the person who
//! reads the name, and for the daily rule. A clock can go back, as on a board without a clock of its own after a power
//! cut, or be ahead, and the order of the snapshots does not follow it. A name without a number, as builds made before
//! the first release gave, counts as the oldest.

use crate::backup::{self, PARTIAL};
use crate::run::STATE_DATABASE;
use jukelet_api::node::{SnapshotFailed, SnapshotKind, StateReplaced};
use jukelet_host::node::SnapshotsFailed;
use jukelet_host::storage::{self, SqliteStore, Store, Write};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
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
pub(crate) const REPLACING: &str = "state-replacing.json";

/// How often a running node looks whether a snapshot is due.
pub const LOOK: Duration = Duration::from_secs(10);

/// How long after its newest snapshot a running node takes the next.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a node waits before it tries again a daily snapshot that it could not take, so that a full disk is not
/// written to again and again; and the longest it waits before it tries again a replacement that a deletion owes.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// How long a node waits before it tries again a replacement that a deletion owes and that it could not make the first
/// time: sooner than a daily snapshot, since what was deleted stays in the older snapshots until then. Each time it
/// fails again, the node waits twice as long, up to [`AGAIN`], so that a disk that stays full is not copied to every
/// minute.
const OWED_AGAIN: Duration = Duration::from_secs(60);

/// How many owed replacements a node reads at one look; more are read at the next.
const OWED_AT_ONCE: usize = 1000;

/// How the name of a snapshot begins, and how it ends.
const NAMED: &str = "state-";
const ENDS: &str = ".db";

/// How the name of a damaged state database that the node keeps begins.
const DAMAGED: &str = "state-damaged-";

/// The highest number that a node gives a snapshot or a damaged database it keeps, and that it trusts in a name. A node
/// that took one every second would reach it in thirty thousand years: a file with a higher number was not numbered by
/// a node, and its number leaves too little room above it for the numbers of those that come after it.
const HIGHEST: u64 = 999_999_999_999;

/// What a copy asks for on the disk beyond its own size, so that the node's own writes still find room once it is
/// made: a share of its size in percent, and a number of bytes.
const SPARE: (u64, u64) = (5, 10_000_000);

/// What marking a copy as restored writes beside it and adds to it, at most: a log of a few pages and its index.
const MARKING: u64 = 1_000_000;

/// How many digits the number in a name has at least, with zeros before it, so that a list of the names sorts by their
/// numbers as long as none has more.
const DIGITS: usize = 6;

/// How the moment of a snapshot is written in its name, followed by `Z` for UTC.
const MOMENT: &str = "%Y-%m-%dT%H-%M-%S";

/// How many characters a moment written as [`MOMENT`] has.
const MOMENT_LENGTH: usize = "2026-12-01T00-00-00".len();

/// What SQLite keeps beside a database, named as the database with these after: its log, the index of its log, and
/// its journal.
const BESIDE: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The name of the snapshot numbered `number` and taken at `at`, with `why` after the moment when it is said why it
/// was taken. A moment the calendar cannot write is written as the start of 1970.
fn name(number: u64, at: SystemTime, why: Option<&str>) -> String {
    let at = jiff::Timestamp::try_from(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let moment = at.strftime(MOMENT);
    let why = why.map_or_else(String::new, |why| format!("-{why}"));
    format!("{NAMED}{number:0DIGITS$}-{moment}Z{why}{ENDS}")
}

/// What the name of a snapshot or of a damaged database kept says: its number, 0 for a name without one, and the
/// moment written in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Named {
    number: u64,
    at: SystemTime,
}

/// What the name `name` says, if it begins with `begins` and is that of a snapshot or of a damaged database kept, in
/// either form: with a number before the moment, or without one.
fn named(name: &str, begins: &str) -> Option<Named> {
    let rest = name.strip_prefix(begins)?.strip_suffix(ENDS)?;
    let (number, rest) = match rest.split_once('-') {
        Some((digits, after))
            if digits.len() >= DIGITS && digits.bytes().all(|digit| digit.is_ascii_digit()) =>
        {
            (digits.parse().ok()?, after)
        }
        _ => (0, rest),
    };
    let (moment, after) = rest.split_at_checked(MOMENT_LENGTH)?;
    let after = after.strip_prefix('Z')?;
    if !(after.is_empty() || after.starts_with('-')) {
        return None;
    }
    let at = (jiff::civil::DateTime::strptime(MOMENT, moment).ok())?
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()?
        .timestamp();
    let at = SystemTime::try_from(at).ok()?;
    Some(Named { number, at })
}

/// The files in the folder `folder` whose names begin with `begins` and are those of snapshots or of damaged databases
/// kept, oldest first: in the order of their numbers, and of their names where they have none. A folder that is not
/// there has none. A file numbered past [`HIGHEST`] is not one of them: it is left as it is, never chosen, and said
/// once.
fn listed(folder: &Path, begins: &str) -> std::io::Result<Vec<(Named, PathBuf)>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut listed = Vec::new();
    for entry in entries {
        let entry = entry?;
        let found = entry
            .file_name()
            .to_str()
            .and_then(|name| named(name, begins));
        match found {
            Some(found) if found.number > HIGHEST => passed_over(&entry.path()),
            Some(found) => listed.push((found, entry.path())),
            None => {}
        }
    }
    listed.sort_by(|(one, first), (other, second)| {
        one.number.cmp(&other.number).then(first.cmp(second))
    });
    Ok(listed)
}

/// Says once of the file at `path`, whose number is past [`HIGHEST`], that it is passed over and left as it is.
fn passed_over(path: &Path) {
    static SAID: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    if (SAID.lock().unwrap_or_else(PoisonError::into_inner)).insert(path.to_owned()) {
        crate::say(&format!(
            "'{}' has a number higher than a node gives, and is not trusted: it is passed over and left as it is",
            path.display()
        ));
    }
}

/// The snapshots in the folder `folder`, oldest first.
fn taken(folder: &Path) -> std::io::Result<Vec<(Named, PathBuf)>> {
    listed(folder, NAMED)
}

/// The paths of the files `listed`, which are oldest first, newest first.
fn newest_first(listed: &[(Named, PathBuf)]) -> impl Iterator<Item = &Path> {
    listed.iter().rev().map(|(_, path)| path.as_path())
}

/// The number of the next snapshot or damaged database kept of the state folder `state`: one past the highest of
/// those in its folder of snapshots and of those kept in it, or, when that is [`HIGHEST`], the file that has it.
fn next_number(state: &Path) -> std::io::Result<Result<u64, PathBuf>> {
    let snapshots = taken(&state.join(FOLDER))?;
    let damaged = listed(state, DAMAGED)?;
    let highest = (snapshots.iter().chain(&damaged)).max_by_key(|(named, _)| named.number);
    Ok(match highest {
        None => Ok(1),
        Some((highest, path)) if highest.number >= HIGHEST => Err(path.clone()),
        Some((highest, _)) => Ok(highest.number + 1),
    })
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

/// Takes a snapshot of the state database of the state folder `state` into its folder [`FOLDER`], which is made when
/// it is not there, at the moment `at`, numbered past the others, and deletes the snapshots there but it and the
/// newest [`KEPT`] - 1 of the others. Returns its path.
///
/// No snapshot is taken while the disk has less space free than the copy takes, the pages of the database that hold
/// something, and [`SPARE`] more: the copy would fill it, and the node, which writes to the same disk, could then keep
/// nothing.
pub fn take(state: &Path, at: SystemTime, why: Option<&str>) -> Result<PathBuf, String> {
    let database = state.join(STATE_DATABASE);
    let folder = state.join(FOLDER);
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
    made.create(&folder)
        .map_err(|error| cannot(error.to_string()))?;
    // What a snapshot that stopped half-way left behind: only a node writes here, and one node at a time.
    for entry in std::fs::read_dir(&folder).map_err(|error| cannot(error.to_string()))? {
        let entry = entry.map_err(|error| cannot(error.to_string()))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(NAMED) && name.ends_with(PARTIAL) {
            backup::remove(&entry.path()).map_err(|error| cannot(error.to_string()))?;
        }
    }
    let needed = storage::copied_size(&database).map_err(|error| cannot(error.to_string()))?;
    room(free_space(&folder), needed).map_err(|reason| {
        format!(
            "a snapshot of the state is not taken into '{}': {reason}",
            folder.display()
        )
    })?;
    let number = (next_number(state).map_err(|error| cannot(error.to_string()))?).map_err(|highest| {
        cannot(format!(
            "'{}' has the highest number that a node gives, and leaves none for a new one; rename it without its \
             number, or delete it",
            highest.display()
        ))
    })?;
    let path = folder.join(name(number, at, why));
    backup::write_new(&path, |partial| {
        storage::copy(&database, partial).map_err(|error| error.to_string())
    })
    .map_err(cannot)?;
    let taken = taken(&folder).map_err(|error| cannot(error.to_string()))?;
    let others = newest_first(&taken).filter(|other| *other != path);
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

/// Whether a disk with `free` bytes free, when the system says how many, has room for a copy of about `needed` bytes
/// and [`SPARE`] more, and how much it lacks when it has not. Where the system does not say, the copy is tried.
fn room(free: Option<u64>, needed: u64) -> Result<(), String> {
    let (percent, bytes) = SPARE;
    let asked = asked(needed);
    match free {
        Some(free) if free < asked => Err(format!(
            "the disk has {} free, and the copy needs {}: about {}, and {percent} % of that and {} more for the \
             node's own writes",
            megabytes(free),
            megabytes(asked),
            megabytes(needed),
            megabytes(bytes)
        )),
        _ => Ok(()),
    }
}

/// The room on the disk that a copy of about `needed` bytes asks for: that, and [`SPARE`] more.
fn asked(needed: u64) -> u64 {
    let (percent, bytes) = SPARE;
    (needed.saturating_mul(percent) / 100)
        .saturating_add(bytes)
        .saturating_add(needed)
}

/// What [`second_names`] adds to the name of the state database for the second name it tries.
const SECOND_NAME: &str = ".second-name";

/// Whether the file system of the state folder `state` gives a file a second name, as [`keep`] gives the damaged
/// database one: tried on the state database itself, under a name that is taken away at once, and at the next start
/// ([`at_start`]) where a power cut came first.
fn second_names(state: &Path) -> bool {
    let database = state.join(STATE_DATABASE);
    let tried = backup::beside(&database, SECOND_NAME);
    let _ = std::fs::remove_file(&tried);
    let given = std::fs::hard_link(&database, &tried).is_ok();
    let _ = std::fs::remove_file(&tried);
    given
}

/// How many bytes the files at `paths` take, of those that are there.
fn sizes<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> u64 {
    (paths.into_iter())
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|file| file.len())
        .sum()
}

/// `bytes` in megabytes of a million bytes, rounded up to a tenth, for the log.
fn megabytes(bytes: u64) -> String {
    let tenths = bytes.div_ceil(100_000);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// How many bytes are free for this program on the disk of the folder `folder`, as the system says, or as a test of
/// this thread says in [`tests::FREE`].
fn free_space(folder: &Path) -> Option<u64> {
    #[cfg(test)]
    if let Some(free) = tests::FREE.get() {
        return Some(free);
    }
    system_free_space(folder)
}

/// How many bytes are free for this program on the disk of the folder `folder`, as the system says, where it says.
fn system_free_space(folder: &Path) -> Option<u64> {
    storage::free_space(folder)
}

/// Takes a snapshot of the state database of the state folder `state` at the moment `at`, and deletes every snapshot
/// that was there before, so that none holds what a deletion took away.
pub fn replace(state: &Path, at: SystemTime) -> Result<PathBuf, String> {
    let folder = state.join(FOLDER);
    let before = taken(&folder).map_err(|error| {
        format!(
            "the snapshots in '{}' cannot be listed: {error}",
            folder.display()
        )
    })?;
    let new = take(state, at, None)?;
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

/// Whether a daily snapshot is due at the moment `now`, when the newest snapshot has the moment `newest` in its name,
/// if there is one, and the database was last written at `written`: when `now` is a day or more after that moment and
/// the database was written since, or a day or more before it, as the clock went back since. The snapshot then taken is
/// named by the clock as it is, and is the newest.
fn due(newest: Option<SystemTime>, written: Option<SystemTime>, now: SystemTime) -> bool {
    let Some(newest) = newest else {
        return true;
    };
    match now.duration_since(newest) {
        Ok(age) => age >= DAY && written.is_some_and(|written| written > newest),
        Err(ahead) => ahead.duration() >= DAY,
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

/// Looks at the state database of the state folder `state` before a node opens it, at the moment `now`, and returns
/// how it replaced it, if it did.
///
/// 1. What a start that a power cut stopped left is cleared first: the second name it tried for the database
///    ([`second_names`]), which holds the household's state as the database does, is taken away, and a replacement
///    under way is finished. With none under way, the copy that a restore cut off was writing beside the database is
///    taken away too: it holds a state that was never put in place, as history that the restore was to delete again.
/// 2. When SQLite's quick check finds the database damaged, it is kept under another name and replaced, as this module
///    says. A database that a replacement put in place is checked too, unless the snapshot it was copied from passed
///    the integrity check just before.
/// 3. When the database is of an older schema, a snapshot is taken first.
///
/// A database that cannot be looked at keeps the node from starting, and nothing is changed: an error that is not
/// damage, as a page that the storage medium fails to give, says nothing of what the database holds.
pub fn at_start(state: &Path, now: SystemTime) -> Result<Option<StateReplaced>, String> {
    let mut replaced = None;
    let tried = backup::beside(&state.join(STATE_DATABASE), SECOND_NAME);
    if let Err(error) = backup::remove(&tried) {
        crate::say(&format!(
            "'{}', a second name of the state database that a start which stopped half-way left, cannot be deleted: \
             {error}. It holds the household's state: delete it",
            tried.display()
        ));
    }
    let replacing = state.join(REPLACING);
    if exists(&replacing) {
        let decided = read_replaced(&replacing).map_err(|reason| {
            format!(
                "a replacement of the damaged state database was under way, but '{}', which names it, cannot be read \
                 ({reason}), and the node does not start. To start from a snapshot in '{}' or a backup, delete that \
                 file and put one back with `jukeletd restore --from`",
                replacing.display(),
                state.join(FOLDER).display()
            )
        })?;
        finish(state, &decided, Step::Done)?;
        crate::say(&format!(
            "A replacement of the damaged state database that stopped half-way is finished. {}.",
            told(state, &decided)
        ));
        replaced = Some(decided);
    } else {
        // No restore runs while a node does, and a replacement writes the copy before it decides, so that a copy is
        // left by one that was cut off; the database it was to replace is as it was.
        let copy = backup::beside(&state.join(STATE_DATABASE), ".restored");
        for leftover in
            ["", "-wal", "-shm", "-journal", PARTIAL].map(|suffix| backup::beside(&copy, suffix))
        {
            if let Err(error) = backup::remove(&leftover) {
                crate::say(&format!(
                    "'{}', left by a restore or a replacement of the state database that stopped half-way, cannot \
                     be deleted: {error}. It is not the state the node runs on: delete it",
                    leftover.display()
                ));
            }
        }
    }
    let database = state.join(STATE_DATABASE);
    if !exists(&database) {
        return Ok(replaced);
    }
    let damage = storage::damage(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be checked, and the node does not start; nothing was changed: {error}",
            database.display()
        )
    })?;
    if let Some(damage) = damage {
        replaced = Some(replace_damaged(state, damage, now, Step::Done)?);
        if !exists(&database) {
            return Ok(replaced);
        }
    }
    let schema = storage::schema(&database).map_err(|error| {
        format!(
            "the state database '{}' cannot be read: {error}",
            database.display()
        )
    })?;
    if migrates(schema, storage::SCHEMA) {
        let why = format!("before-schema-{}", storage::SCHEMA);
        let taken = take(state, now, Some(&why)).map_err(|reason| {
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
    Ok(replaced)
}

/// Deletes [`REPLACED`] of the state folder `state`, and nothing else, once whoever looks after the node read what it
/// says (`node.clear-state-replaced`): one that is gone already is no error. Anything else under its name, as a folder,
/// is left as it is and refused. The damaged database the node kept stays where it is.
pub fn clear_replaced(state: &Path) -> std::io::Result<()> {
    let path = state.join(REPLACED);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(found) if found.is_dir() => {
            return Err(std::io::Error::other(format!(
                "'{REPLACED}' in the state folder is a folder, not the file the node wrote, and is left as it is"
            )));
        }
        Ok(_) => {}
    }
    backup::remove(&path)?;
    backup::sync_folder(&path)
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
/// moment `now`, with a copy of the newest snapshot of its folder [`FOLDER`] that passes the integrity check, or with
/// none, so that the node starts from a new state. The steps up to `until` are made: all of them, but in tests of a
/// replacement that stops.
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
    let snapshot = passing(&state.join(FOLDER)).map_err(cannot)?;
    // A damaged database is kept also when no number is left above the highest, under that one: its moment tells it
    // from the others.
    let number =
        (next_number(state).map_err(|error| cannot(error.to_string()))?).unwrap_or(HIGHEST);
    let kept = free_name(state, number, now).ok_or_else(|| {
        cannot(format!(
            "each name under which it would be kept, numbered {number} at this moment, is taken"
        ))
    })?;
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
    // What needs room: the copy of the snapshot, with what marking it as restored writes, and the damaged database with
    // its log and journal where the file system gives them their other names as copies. Renamed, they need none.
    let copied = match &snapshot {
        Some(snapshot) => {
            let copied = storage::copied_size(snapshot);
            tidy(snapshot);
            let copied = copied.map_err(|error| {
                cannot(format!("'{}' cannot be read: {error}", snapshot.display()))
            })?;
            copied.saturating_add(MARKING)
        }
        None => 0,
    };
    let aside = match second_names(state) {
        true => 0,
        false => sizes(&[
            database.clone(),
            backup::beside(&database, "-wal"),
            backup::beside(&database, "-journal"),
        ]),
    };
    let needed = copied.saturating_add(aside);
    if needed > 0 {
        room(free_space(state), needed).map_err(|reason| {
            cannot(format!(
                "the node does not start, and nothing was changed, as the replacement needs more room than the disk \
                 of '{}' has ({}): {reason}. Once it has that much free, the node replaces the database at its next \
                 start",
                state.display(),
                match (snapshot.as_deref(), aside) {
                    (Some(snapshot), 0) => format!("a copy of the snapshot '{}'", snapshot.display()),
                    (Some(snapshot), _) => format!(
                        "a copy of the snapshot '{}', and of the damaged database, as this file system gives no file \
                         a second name",
                        snapshot.display()
                    ),
                    (None, _) => {
                        "a copy of the damaged database, as this file system gives no file a second name".to_owned()
                    }
                }
            ))
        })?;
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
        undone: snapshot
            .as_deref()
            .map(|snapshot| undone(&name_of(snapshot))),
    };
    let decided = backup::write_new(&replacing, |partial| {
        let text = serde_json::to_vec_pretty(&replaced).expect("a replacement is written as JSON");
        std::fs::write(partial, text).map_err(|error| error.to_string())
    });
    if let Err(reason) = decided {
        let _ = std::fs::remove_file(&copy);
        return Err(cannot(reason));
    }
    finish(state, &replaced, until)?;
    crate::say(&format!(
        "The state database '{}' is damaged (SQLite's check says: {damage}). {}.",
        database.display(),
        told(state, &replaced)
    ));
    Ok(replaced)
}

/// What starting from the snapshot named `snapshot` undoes, as `node.overview` says it: what the state database kept
/// since the snapshot was taken, named by the moment in its name, which is what the node's clock read then and may
/// have been wrong. A deletion of history is undone too, as the snapshots taken before it are replaced only once one is
/// taken after it, and the record of what a deletion owes was in the database that is replaced. The configuration is
/// not in the database, and what was changed of it stays.
fn undone(snapshot: &str) -> String {
    let taken = (named(snapshot, NAMED)).map_or_else(
        || "this snapshot was taken".to_owned(),
        |named| {
            format!(
                "this snapshot was taken (the node's clock then read {})",
                utc(named.at)
            )
        },
    );
    format!(
        "What the state database kept since {taken} is undone, among it the plays recorded, progress and places in \
         series, favourites, counts of limits, active modes and how far schedules ran, the rule log and the audit \
         trail, and the deletions of history made since, whose plays are back: delete those histories again. \
         Changes of the configuration, as those made in the WebUI, are not in the database and stay"
    )
}

/// What the node did with a damaged state database of the state folder `state`, as `replaced` says it, for its log.
fn told(state: &Path, replaced: &StateReplaced) -> String {
    let kept = state.join(&replaced.kept_as);
    match &replaced.snapshot {
        Some(snapshot) => format!(
            "The node starts from the snapshot '{}' and keeps the damaged database as '{}'. {}",
            state.join(FOLDER).join(snapshot).display(),
            kept.display(),
            replaced.undone.clone().unwrap_or_else(|| undone(snapshot))
        ),
        None => format!(
            "No snapshot in '{}' passes the check: the node starts from a new state and keeps the damaged database as \
             '{}'",
            state.join(FOLDER).display(),
            kept.display()
        ),
    }
}

/// The newest snapshot of the folder `folder` that passes the integrity check, if one does. One that does not, as
/// SQLite's quick check finds it damaged or cannot read it, is passed over, left as it is, and said: a check that fails
/// says nothing certain of the file, as a storage medium that failed once may read it the next time, and the snapshots
/// that are not the newest go in their turn.
fn passing(folder: &Path) -> Result<Option<PathBuf>, String> {
    let taken = taken(folder).map_err(|error| {
        format!(
            "the snapshots in '{}' cannot be listed: {error}",
            folder.display()
        )
    })?;
    for snapshot in newest_first(&taken) {
        let checked = match storage::damage(snapshot) {
            Ok(None) => storage::check(snapshot).map_err(|error| error.to_string()),
            Ok(Some(damage)) => Err(format!("it is damaged (SQLite's check says: {damage})")),
            Err(error) => Err(error.to_string()),
        };
        tidy(snapshot);
        match checked {
            Ok(()) => return Ok(Some(snapshot.to_owned())),
            Err(reason) => crate::say(&format!(
                "The snapshot '{}' does not pass the check, and is passed over: {reason}.",
                snapshot.display()
            )),
        }
    }
    Ok(None)
}

/// How many names [`free_name`] tries before it gives up.
const NAMES_TRIED: u32 = 100;

/// The path in the state folder `state` under which a damaged database numbered `number` is kept at the moment `now`:
/// its name, or the first of it with `-2`, `-3`… after the moment, that no file has, neither as itself nor with
/// what SQLite keeps beside a database after it. A name is taken where the number is the highest, which every damaged
/// database kept once no number is left has, or where a file of an earlier replacement was left with it; the damaged
/// database is never given a name that is taken, which would keep the other file in its place and lose it. None when
/// all [`NAMES_TRIED`] are taken.
fn free_name(state: &Path, number: u64, now: SystemTime) -> Option<PathBuf> {
    (1..=NAMES_TRIED)
        .map(|tried| {
            let after = (tried > 1).then(|| tried.to_string());
            state.join(name(number, now, after.as_deref()).replacen(NAMED, DAMAGED, 1))
        })
        .find(|kept| {
            !exists(kept)
                && !BESIDE
                    .iter()
                    .any(|beside| exists(&backup::beside(kept, beside)))
        })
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

/// Makes the decided replacement `replaced` of the damaged state database of the state folder `state` in its steps up
/// to `until`. Each step is made so that it can be made again, and a step that was made is passed over, so that a node
/// finishes a replacement that a power cut stopped, from where it stopped, before it opens its state.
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
fn finish(state: &Path, replaced: &StateReplaced, until: Step) -> Result<(), String> {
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
        keep_the_newest_damaged(state);
    }
    Ok(())
}

/// Deletes the damaged state databases kept in the state folder `state` but the newest [`KEPT_DAMAGED`], each with what
/// SQLite keeps beside it, and says so. What cannot be deleted is said, and does not keep the node from starting.
fn keep_the_newest_damaged(state: &Path) {
    let listed = match listed(state, DAMAGED) {
        Ok(listed) => listed,
        Err(error) => {
            crate::say(&format!(
                "the damaged state databases kept in '{}' cannot be listed: {error}",
                state.display()
            ));
            return;
        }
    };
    for old in newest_first(&listed).skip(KEPT_DAMAGED) {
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
    /// after a damaged database was replaced, it takes one at its first look. What it could not take it says in
    /// `failed`, for the node, besides the log.
    pub fn start(state: &Path, at_once: bool, failed: SnapshotsFailed) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let mut keeping = Keeping {
            told: failed,
            ..Keeping::new(state, at_once)
        };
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

/// What the log says in `said`, with the paths in it that are in the state folder `state` given from that folder, as
/// `backups`, and the folder itself as `.`, for `node.overview`, which any caller reads: the path of the state folder
/// may hold the name of the account that runs the node. The log keeps them whole. The paths are found as text, so the
/// paths in `said` are made from `state` as it is given: by its parts, as [`Keeping::new`] keeps it.
fn within(state: &Path, said: &str) -> String {
    let folder = state.display().to_string();
    let inside = format!("'{folder}{}", std::path::MAIN_SEPARATOR);
    said.replace(&inside, "'")
        .replace(&format!("'{folder}'"), "'.'")
}

/// The moment `at` as RFC 3339 writes it in UTC, to the second.
fn utc(at: SystemTime) -> String {
    let at = jiff::Timestamp::try_from(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    (jiff::Timestamp::from_second(at.as_second()))
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_string()
}

/// What the thread of a [`Keeper`] keeps.
struct Keeping {
    state: PathBuf,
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
    /// The snapshots that could not be taken the last time they were tried, for the node.
    told: SnapshotsFailed,
}

/// What went wrong the last time something was tried, and when it is tried again.
#[derive(Default)]
struct Retry {
    failed: Option<String>,
    again: Option<Instant>,
    /// How long it waited the last time, until it is done.
    waited: Option<Duration>,
}

impl Retry {
    /// Whether it is tried at `instant`, by a clock that nobody sets.
    fn due(&self, instant: Instant) -> bool {
        self.again.is_none_or(|again| instant >= again)
    }

    /// Notes how it went at `instant`. What went wrong is tried again after `first`, and after twice as long as the last
    /// time each time it goes wrong again, up to `most`. It is said, with `waiting`, which says how long the node waits,
    /// when it differs from what went wrong the last time.
    fn after(
        &mut self,
        done: Result<(), String>,
        instant: Instant,
        (first, most): (Duration, Duration),
        waiting: &str,
    ) {
        match done {
            Ok(()) => *self = Self::default(),
            Err(reason) => {
                if self.failed.as_ref() != Some(&reason) {
                    crate::say(&format!("{reason}; the node tries again {waiting}"));
                }
                let wait = self.waited.map_or(first, |waited| (waited * 2).min(most));
                self.failed = Some(reason);
                self.again = Some(instant + wait);
                self.waited = Some(wait);
            }
        }
    }
}

impl Keeping {
    fn new(state: &Path, at_once: bool) -> Self {
        // As its parts, without a separator at the end or a `.` within: the paths made from it are then written as it
        // is, which [`within`] looks for in what the log says.
        let state: PathBuf = state.components().collect();
        Self {
            state: state.clone(),
            database: state.join(STATE_DATABASE),
            folder: state.join(FOLDER),
            store: None,
            at_once,
            owed: Retry::default(),
            daily: Retry::default(),
            told: SnapshotsFailed::default(),
        }
    }

    /// Makes the replacements owed and takes the snapshot due at the moment `now`, which is `instant` by a clock that
    /// nobody sets.
    fn look(&mut self, now: SystemTime, instant: Instant) {
        if self.owed.due(instant) {
            let done = self.replace_owed(now);
            self.tell(SnapshotKind::AfterDeletion, done.as_ref().err(), now);
            let waiting = "in a minute, and then less often, at least once an hour";
            self.owed.after(done, instant, (OWED_AGAIN, AGAIN), waiting);
        }
        if self.daily.due(instant) {
            let done = self.take_due(now);
            self.tell(SnapshotKind::Daily, done.as_ref().err(), now);
            self.daily
                .after(done, instant, (AGAIN, AGAIN), "in an hour");
        }
    }

    /// Says for the node whether the snapshot of the kind `kind`, tried at the moment `now`, could not be taken, and
    /// why: since when it could not, as the first time after one was taken, and what went wrong the last time.
    fn tell(&self, kind: SnapshotKind, failed: Option<&String>, now: SystemTime) {
        let mut told = (self.told.lock()).unwrap_or_else(PoisonError::into_inner);
        let before = told.iter().position(|said| said.kind == kind);
        match (failed, before) {
            (None, Some(at)) => {
                told.remove(at);
            }
            (None, None) => {}
            (Some(reason), Some(at)) => told[at].reason = within(&self.state, reason),
            (Some(reason), None) => {
                told.push(SnapshotFailed {
                    kind,
                    reason: within(&self.state, reason),
                    since: utc(now),
                });
                told.sort_by_key(|said| said.kind);
            }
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
        replace(&self.state, now)?;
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
        let newest = taken.last().map(|(named, _)| named.at);
        if self.at_once || due(newest, written(&self.database), now) {
            take(&self.state, now, None)?;
            self.at_once = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The bytes free on every disk, as the tests of this thread make it, in place of what the system says.
        pub(super) static FREE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    }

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
    fn a_snapshot_is_named_with_its_number_and_the_moment_it_was_taken() {
        assert_eq!(
            name(42, at(3_723), None),
            "state-000042-2026-12-01T01-02-03Z.db"
        );
        assert_eq!(
            name(7, at(0), Some("before-schema-2")),
            "state-000007-2026-12-01T00-00-00Z-before-schema-2.db"
        );
        assert_eq!(
            name(1, SystemTime::UNIX_EPOCH, None),
            "state-000001-1970-01-01T00-00-00Z.db"
        );
        let numbered = |number, at| Some(Named { number, at });
        for (name, expected) in [
            (
                "state-000042-2026-12-01T01-02-03Z.db",
                numbered(42, at(3_723)),
            ),
            (
                "state-000007-2026-12-01T00-00-00Z-before-schema-2.db",
                numbered(7, at(0)),
            ),
            (
                "state-1234567-2026-12-01T00-00-00Z.db",
                numbered(1_234_567, at(0)),
            ),
            // Without a number, as builds before the first release named them: the oldest.
            ("state-2026-12-01T01-02-03Z.db", numbered(0, at(3_723))),
            ("state-2026-12-01T01-02-03Z-2.db", numbered(0, at(3_723))),
        ] {
            assert_eq!(named(name, NAMED), expected, "{name}");
        }
        for other in [
            "state-000042-2026-12-01T01-02-03Z.db.partial",
            "state-000042-2026-12-01T01-02-03Z.db-wal",
            "state-000042-2026-12-01T01-02-03.db",
            "state-000042-2026-12-01T01-02-03Zx.db",
            "state-0042-2026-12-01T01-02-03Z.db",
            "state-damaged-000042-2026-12-01T01-02-03Z.db",
            "copy-000042-2026-12-01T01-02-03Z.db",
            "state.db",
        ] {
            assert_eq!(named(other, NAMED), None, "{other}");
        }
        assert_eq!(
            named("state-damaged-000003-2026-12-01T01-02-03Z.db", DAMAGED),
            numbered(3, at(3_723))
        );
        assert_eq!(
            named("state-damaged-000003-2026-12-01T01-02-03Z.db-wal", DAMAGED),
            None
        );
        assert_eq!(named("state-000003-2026-12-01T01-02-03Z.db", DAMAGED), None);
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
        // The clock went back since the newest was taken: by less than a day, and by a day or more.
        assert!(!due(Some(day(3)), written, day(3) - DAY + LOOK));
        assert!(due(Some(day(3)), None, day(2)));
        assert!(due(Some(day(3)), None, SystemTime::UNIX_EPOCH));
    }

    #[test]
    fn only_a_database_of_an_older_schema_is_migrated() {
        assert!(migrates(1, 2));
        assert!(!migrates(0, 2));
        assert!(!migrates(2, 2));
        assert!(!migrates(3, 2));
        assert!(!migrates(-1, 2));
    }

    /// The snapshots are in the order of their numbers, whatever the moments in their names; those without a number
    /// come first. The next number is past those of the snapshots and of the damaged databases kept.
    #[test]
    fn the_snapshots_are_in_the_order_of_their_numbers() {
        let state = folder("order");
        let snapshots = state.join(FOLDER);
        std::fs::create_dir_all(&snapshots).unwrap();
        for name in [
            name(3, day(0), None),
            name(1, day(400), None),
            "state-2027-01-01T00-00-00Z.db".into(),
            name(2, day(5), None),
        ] {
            std::fs::write(snapshots.join(name), "").unwrap();
        }
        let taken = taken(&snapshots).unwrap();
        let names: Vec<String> = (newest_first(&taken))
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "state-000003-2026-12-01T00-00-00Z.db",
                "state-000002-2026-12-06T00-00-00Z.db",
                "state-000001-2028-01-05T00-00-00Z.db",
                "state-2027-01-01T00-00-00Z.db",
            ]
        );
        assert_eq!(next_number(&state).unwrap(), Ok(4));
        let damaged = name(9, day(0), None).replacen(NAMED, DAMAGED, 1);
        std::fs::write(state.join(damaged), "").unwrap();
        assert_eq!(next_number(&state).unwrap(), Ok(10));
        assert_eq!(next_number(&folder("order-none")).unwrap(), Ok(1));
    }

    /// A file numbered past the highest number that a node gives is not trusted: it is passed over and left as it is,
    /// never chosen and never deleted, and the numbers go on from the highest of the others.
    #[test]
    fn a_number_past_the_highest_is_passed_over() {
        let state = folder("past-the-highest");
        damaged_with_log(&state);
        let trusted = snapshot(&state, 2, day(1), b"trusted");
        let planted = snapshot(&state, u64::MAX, day(2), b"planted");
        let planted_damaged =
            state.join(name(HIGHEST + 1, day(2), None).replacen(NAMED, DAMAGED, 1));
        std::fs::write(&planted_damaged, "made up").unwrap();
        assert_eq!(next_number(&state).unwrap(), Ok(3));

        let replaced = at_start(&state, day(3)).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            trusted.file_name().and_then(|name| name.to_str())
        );
        assert_eq!(
            replaced.undone.as_deref(),
            Some(
                "What the state database kept since this snapshot was taken (the node's clock then read \
                 2026-12-02T00:00:00Z) is undone, among it the plays recorded, progress and places in series, \
                 favourites, counts of limits, active modes and how far schedules ran, the rule log and the audit \
                 trail, and the deletions of history made since, whose plays are back: delete those histories again. \
                 Changes of the configuration, as those made in the WebUI, are not in the database and stay"
            )
        );
        assert_eq!(
            marker(&state.join(STATE_DATABASE)).as_deref(),
            Some(&b"trusted"[..])
        );
        assert_eq!(
            replaced.kept_as,
            "state-damaged-000003-2026-12-04T00-00-00Z.db"
        );
        for days in 4..14 {
            take(&state, day(days), None).unwrap();
        }
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), KEPT);
        assert!(
            (taken(&state.join(FOLDER)).unwrap().last())
                .is_some_and(|(named, _)| named.number == 13)
        );
        assert!(planted.exists() && planted_damaged.exists());
    }

    /// A file numbered with the highest number that a node gives leaves no number for a new snapshot, which is refused
    /// and said; a damaged database is still replaced, and kept under that number.
    #[test]
    fn a_damaged_database_is_kept_when_no_number_is_left() {
        let state = folder("no-number-left");
        let (damaged, _) = damaged_with_log(&state);
        let snapshot = snapshot(&state, 1, day(1), b"the snapshot");
        let highest = state.join(name(HIGHEST, day(0), None).replacen(NAMED, DAMAGED, 1));
        std::fs::write(&highest, "made up").unwrap();
        let refused = take(&state, day(2), None).unwrap_err();
        assert!(refused.contains("has the highest number"), "{refused}");
        assert!(
            refused.contains(&highest.display().to_string()),
            "{refused}"
        );
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 1);

        let replaced = at_start(&state, day(3)).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            snapshot.file_name().and_then(|name| name.to_str())
        );
        assert_eq!(
            replaced.kept_as,
            "state-damaged-999999999999-2026-12-04T00-00-00Z.db"
        );
        assert_eq!(
            std::fs::read(state.join(&replaced.kept_as)).unwrap(),
            damaged
        );
        assert!(highest.exists());
    }

    /// A damaged database is kept under a name that no file has: one numbered the highest at the same moment, or a log
    /// left without its database under the name it would take, is left as it is.
    #[test]
    fn a_damaged_database_is_never_kept_under_a_name_that_is_taken() {
        let state = folder("name-taken");
        let (damaged, _) = damaged_with_log(&state);
        snapshot(&state, 1, day(1), b"the snapshot");
        let first = state.join(name(HIGHEST, day(3), None).replacen(NAMED, DAMAGED, 1));
        std::fs::write(&first, "made up").unwrap();
        let second = state.join(name(HIGHEST, day(3), Some("2")).replacen(NAMED, DAMAGED, 1));
        let left = backup::beside(&second, "-wal");
        std::fs::write(&left, "a log left alone").unwrap();

        let replaced = at_start(&state, day(3)).unwrap().unwrap();
        assert_eq!(
            replaced.kept_as,
            "state-damaged-999999999999-2026-12-04T00-00-00Z-3.db"
        );
        assert_eq!(
            std::fs::read(state.join(&replaced.kept_as)).unwrap(),
            damaged
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"made up");
        assert_eq!(std::fs::read(&left).unwrap(), b"a log left alone");
        assert!(!second.exists());
        assert_eq!(
            free_name(&state, HIGHEST, day(3)),
            Some(state.join(name(HIGHEST, day(3), Some("4")).replacen(NAMED, DAMAGED, 1)))
        );
    }

    /// Clearing what says how a damaged database was replaced deletes that file alone: one that is gone already is no
    /// error, and a folder under its name is left as it is and refused.
    #[test]
    fn clearing_a_replacement_deletes_its_record_alone() {
        let state = folder("cleared");
        let (damaged, _) = damaged_with_log(&state);
        snapshot(&state, 1, day(1), b"the snapshot");
        let made = at_start(&state, day(2)).unwrap().unwrap();
        let mut before = names(&state);
        assert!(state.join(REPLACED).exists());

        clear_replaced(&state).unwrap();
        before.retain(|name| name != REPLACED);
        assert_eq!(names(&state), before);
        assert_eq!(replaced(&state), None);
        assert_eq!(std::fs::read(state.join(&made.kept_as)).unwrap(), damaged);
        clear_replaced(&state).unwrap();

        std::fs::create_dir(state.join(REPLACED)).unwrap();
        std::fs::write(state.join(REPLACED).join("inside"), "kept").unwrap();
        let refused = clear_replaced(&state).unwrap_err();
        assert!(refused.to_string().contains("is a folder"), "{refused}");
        assert!(state.join(REPLACED).join("inside").exists());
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
        let state = folder("kept");
        database(&state.join(STATE_DATABASE), b"one");
        let snapshots = state.join(FOLDER);
        std::fs::create_dir_all(&snapshots).unwrap();
        std::fs::write(snapshots.join("by-hand.db"), "kept").unwrap();
        std::fs::write(
            snapshots.join("state-000001-2026-11-01T00-00-00Z.db.partial"),
            "left",
        )
        .unwrap();
        for days in 0..10 {
            take(&state, day(days), None).unwrap();
        }
        // What SQLite left beside one that was read goes with it.
        std::fs::write(
            snapshots.join("state-000004-2026-12-04T00-00-00Z.db-wal"),
            "",
        )
        .unwrap();
        // Two within one second.
        let again = take(&state, day(9), None).unwrap();
        assert_eq!(
            again.file_name().unwrap(),
            "state-000011-2026-12-10T00-00-00Z.db"
        );
        assert_eq!(
            names(&snapshots),
            [
                "by-hand.db",
                "state-000005-2026-12-05T00-00-00Z.db",
                "state-000006-2026-12-06T00-00-00Z.db",
                "state-000007-2026-12-07T00-00-00Z.db",
                "state-000008-2026-12-08T00-00-00Z.db",
                "state-000009-2026-12-09T00-00-00Z.db",
                "state-000010-2026-12-10T00-00-00Z.db",
                "state-000011-2026-12-10T00-00-00Z.db",
            ]
        );
        storage::check(&again).unwrap();
    }

    /// A disk with less space free than a copy of the state database takes gets no snapshot, and the log says how much
    /// it has and needs; where the system does not say how much is free, the snapshot is tried.
    #[test]
    fn a_snapshot_needs_room_for_its_copy() {
        let state = folder("room");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"one");
        let needed = storage::copied_size(&database_path).unwrap();
        assert!(needed > 0);
        let asked = asked(needed);
        assert_eq!(asked, needed + needed * 5 / 100 + 10_000_000);
        assert_eq!(
            room(Some(asked - 1), needed),
            Err(format!(
                "the disk has {} free, and the copy needs {}: about {}, and 5 % of that and 10.0 MB more for the \
                 node's own writes",
                megabytes(asked - 1),
                megabytes(asked),
                megabytes(needed)
            ))
        );
        assert_eq!(room(Some(asked), needed), Ok(()));
        assert_eq!(room(None, needed), Ok(()));
        assert_eq!(megabytes(0), "0.0 MB");
        assert_eq!(megabytes(1), "0.1 MB");
        assert_eq!(megabytes(12_300_000), "12.3 MB");
        assert_eq!(megabytes(12_300_001), "12.4 MB");
        #[cfg(unix)]
        assert!(free_space(&state).is_some_and(|free| free > 0));

        FREE.set(Some(asked - 1));
        let refused = take(&state, day(1), None);
        FREE.set(Some(asked));
        let taken_with_room = take(&state, day(1), None);
        FREE.set(None);
        assert!(
            refused
                .as_ref()
                .is_err_and(|reason| reason.contains(&megabytes(asked))),
            "{refused:?}"
        );
        assert!(taken_with_room.is_ok(), "{taken_with_room:?}");
        assert_eq!(names(&state.join(FOLDER)).len(), 1);
    }

    #[test]
    fn a_replacement_deletes_every_snapshot_taken_before() {
        let state = folder("replaced");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"before");
        let snapshots = state.join(FOLDER);
        for days in 0..3 {
            take(&state, day(days), None).unwrap();
        }
        database(&database_path, b"after");
        // Within the second of the newest.
        let new = replace(&state, day(2)).unwrap();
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

    /// A snapshot numbered `number` and named after the moment `at` in the folder of the snapshots of `state`, with the
    /// marker `marker`.
    fn snapshot(state: &Path, number: u64, at: SystemTime, marker: &[u8]) -> PathBuf {
        let folder = state.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name(number, at, None));
        database(&path, marker);
        path
    }

    /// A snapshot of many pages, numbered `number` and named after the moment `at`, in the folder of the snapshots of
    /// `state`, with the marker `marker`, and the size of its pages.
    fn snapshot_of_pages(
        state: &Path,
        number: u64,
        at: SystemTime,
        marker: &[u8],
    ) -> (PathBuf, u64) {
        let folder = state.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name(number, at, None));
        let size = with_pages(&path, marker);
        (path, size)
    }

    /// A damaged state database is replaced with the newest snapshot that passes the check. A newer one that does not
    /// pass is passed over and left as it is, and checking a snapshot leaves nothing beside it.
    #[test]
    fn a_damaged_state_is_replaced_with_the_newest_snapshot_that_passes() {
        let state = folder("recovered");
        damaged_with_log(&state);
        snapshot(&state, 1, day(10), b"the older");
        let (damaged, size) = snapshot_of_pages(&state, 2, day(11), b"the newer");
        damage_page(&damaged, size);
        let replaced = at_start(&state, day(12)).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-000001-2026-12-11T00-00-00Z.db")
        );
        assert_eq!(
            marker(&state.join(STATE_DATABASE)).as_deref(),
            Some(&b"the older"[..])
        );
        assert_eq!(
            names(&state.join(FOLDER)),
            [
                "state-000001-2026-12-11T00-00-00Z.db",
                "state-000002-2026-12-12T00-00-00Z.db",
            ]
        );
        assert_eq!(
            replaced.kept_as,
            "state-damaged-000003-2026-12-13T00-00-00Z.db"
        );
    }

    /// A damaged state database is not replaced while the disk has less room than the copy of the snapshot takes: the
    /// node does not start, the log says how much it lacks, and nothing is changed. With the room, it is replaced.
    #[test]
    fn a_damaged_state_is_not_replaced_without_room_for_the_copy() {
        let state = folder("replaced-room");
        let (database, log) = damaged_with_log(&state);
        let (snapshot, _) = snapshot_of_pages(&state, 1, day(10), b"the snapshot");
        // The damaged database is given its other names as second names on the file systems of the tests.
        assert!(second_names(&state));
        let asked = asked(storage::copied_size(&snapshot).unwrap() + MARKING);
        tidy(&snapshot);
        let before = names(&state);
        FREE.set(Some(asked - 1));
        let refused = at_start(&state, day(12)).unwrap_err();
        FREE.set(Some(asked));
        assert!(refused.contains(&state.display().to_string()), "{refused}");
        // SQLite's check leaves its index of the log beside the database, which holds nothing of its own.
        let index = format!("{STATE_DATABASE}-shm");
        assert_eq!(
            (names(&state).into_iter())
                .filter(|name| *name != index)
                .collect::<Vec<_>>(),
            before
        );
        assert_eq!(std::fs::read(state.join(STATE_DATABASE)).unwrap(), database);
        let beside = backup::beside(&state.join(STATE_DATABASE), "-wal");
        assert_eq!(std::fs::read(beside).unwrap(), log);

        let replaced = at_start(&state, day(12));
        FREE.set(None);
        assert!(refused.contains("the node does not start"), "{refused}");
        assert!(refused.contains(&megabytes(asked)), "{refused}");
        assert_eq!(
            replaced.unwrap().unwrap().snapshot.as_deref(),
            Some("state-000001-2026-12-11T00-00-00Z.db")
        );
    }

    /// The snapshots of a node taken daily, numbered 1 to `count`, the newest at `newest`, each a day after the one
    /// before, each with its number as its marker.
    fn daily(state: &Path, count: u64, newest: SystemTime) -> Vec<PathBuf> {
        (1..=count)
            .map(|number| {
                let at = newest - DAY * u32::try_from(count - number).unwrap();
                snapshot(state, number, at, number.to_string().as_bytes())
            })
            .collect()
    }

    /// A board without a clock of its own starts after a power cut from the time it last kept, which can be before the
    /// newest snapshot was taken. That snapshot is the newest still: the node starts from it, and the snapshot it takes
    /// at once keeps it.
    #[test]
    fn a_snapshot_taken_before_the_clock_went_back_is_the_newest() {
        let state = folder("clock-back");
        let taken = daily(
            &state,
            KEPT as u64,
            day(7) + Duration::from_secs(3 * 60 * 60),
        );
        damaged_with_log(&state);
        // The clock resumes two hours before the newest snapshot was taken.
        let now = day(7) + Duration::from_secs(60 * 60);
        let replaced = at_start(&state, now).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-000007-2026-12-08T03-00-00Z.db")
        );
        assert_eq!(
            marker(&state.join(STATE_DATABASE)).as_deref(),
            Some(&b"7"[..])
        );
        let mut keeping = Keeping::new(&state, true);
        keeping.look(now + LOOK, Instant::now());
        assert!(taken[KEPT - 1].exists(), "the newest is kept");
        assert!(!taken[0].exists(), "the oldest goes");
        assert_eq!(super::taken(&state.join(FOLDER)).unwrap().len(), KEPT);
    }

    /// A clock that reads 1970, as on a board that never kept the time, changes neither the snapshot the node starts
    /// from nor those it keeps; it takes one at once, and the next a day later by that clock.
    #[test]
    fn the_snapshots_keep_their_order_with_the_clock_at_1970() {
        let state = folder("clock-1970");
        let taken = daily(&state, 3, day(3));
        damaged_with_log(&state);
        let now = SystemTime::UNIX_EPOCH;
        let replaced = at_start(&state, now).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-000003-2026-12-04T00-00-00Z.db")
        );
        let mut keeping = Keeping::new(&state, true);
        let instant = Instant::now();
        keeping.look(now + LOOK, instant);
        keeping.look(now + LOOK * 2, instant + LOOK);
        assert!(keeping.daily.failed.is_none());
        let folder = state.join(FOLDER);
        let listed = super::taken(&folder).unwrap();
        let newest = newest_first(&listed).next().unwrap();
        assert_eq!(
            newest.file_name().unwrap(),
            "state-000005-1970-01-01T00-00-10Z.db"
        );
        assert_eq!(listed.len(), 4);
        assert!(taken.iter().all(|path| path.exists()));
    }

    /// Snapshots taken while the clock was a year ahead are the newest still once it is right: the node takes one at
    /// once named by the right clock, deletes the oldest by number, and starts from the newest.
    #[test]
    fn the_snapshots_keep_their_order_with_the_clock_a_year_ahead() {
        let state = folder("clock-ahead");
        database(&state.join(STATE_DATABASE), b"the state");
        let ahead = daily(&state, KEPT as u64, day(372));
        let mut keeping = Keeping::new(&state, false);
        let now = day(8);
        keeping.look(now, Instant::now());
        let folder = state.join(FOLDER);
        let listed = super::taken(&folder).unwrap();
        assert_eq!(listed.len(), KEPT);
        assert_eq!(
            newest_first(&listed).next().unwrap().file_name().unwrap(),
            "state-000008-2026-12-09T00-00-00Z.db"
        );
        assert!(!ahead[0].exists() && ahead[1..].iter().all(|path| path.exists()));
        // At the next look the new one is the newest, and ten seconds old: none is due.
        keeping.look(now + LOOK, Instant::now());
        assert_eq!(super::taken(&folder).unwrap().len(), KEPT);

        drop(keeping);
        damaged_with_log(&state);
        let replaced = at_start(&state, now + DAY).unwrap().unwrap();
        assert_eq!(
            replaced.snapshot.as_deref(),
            Some("state-000008-2026-12-09T00-00-00Z.db")
        );
    }

    /// The copy put in place of a damaged database is marked as restored, so that the node's record identifiers do not
    /// repeat those it made after the snapshot was taken.
    #[test]
    fn a_damaged_state_is_replaced_with_a_copy_marked_as_restored() {
        use jukelet_core::identifiers::{COLLECTION, KEY};
        let state = folder("recovered-marked");
        damaged_with_log(&state);
        let snapshot = snapshot(&state, 1, day(10), b"of the tenth");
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
                    snapshot(&state, 1, day(10), b"of the tenth");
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
                // The damaged log is not beside the database in place: at most the empty one that the check of it
                // made, as SQLite makes one for a reader of a database that keeps a log.
                let beside = std::fs::read(backup::beside(&in_place, "-wal")).unwrap_or_default();
                assert!(beside.is_empty(), "{until:?}");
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

    /// The second name of the state database that a start tried, and that a power cut left, goes at the next start:
    /// it holds the household's state. The database stays as it was.
    #[test]
    fn a_second_name_left_by_a_power_cut_goes_at_the_next_start() {
        let state = folder("second-name");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"the household's");
        let tried = backup::beside(&database_path, SECOND_NAME);
        std::fs::hard_link(&database_path, &tried).unwrap();
        assert_eq!(at_start(&state, day(1)).unwrap(), None);
        assert!(!tried.exists());
        assert_eq!(
            marker(&database_path).as_deref(),
            Some(&b"the household's"[..])
        );
        // With none left, the start goes as before.
        assert_eq!(at_start(&state, day(1)).unwrap(), None);
    }

    /// The copy that a restore, or a replacement before it was decided, was writing when a power cut stopped it goes at
    /// the next start, with the files SQLite keeps beside it: it holds a state that was never put in place. The
    /// database stays as it was.
    #[test]
    fn a_copy_left_by_a_restore_cut_off_goes_at_the_next_start() {
        let state = folder("restore-cut-off");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"the household's");
        let copy = backup::beside(&database_path, ".restored");
        database(&copy, b"put back");
        let leftovers = ["", "-wal", "-shm", PARTIAL].map(|suffix| backup::beside(&copy, suffix));
        for leftover in &leftovers[1..] {
            std::fs::write(leftover, "left").unwrap();
        }
        assert_eq!(at_start(&state, day(1)).unwrap(), None);
        for leftover in &leftovers {
            assert!(!leftover.exists(), "{}", leftover.display());
        }
        assert_eq!(
            marker(&database_path).as_deref(),
            Some(&b"the household's"[..])
        );
    }

    /// A replacement that a power cut stopped is finished at the next start, and the database it put in place is
    /// checked: one that is damaged too is replaced in turn.
    #[test]
    fn a_replacement_finished_at_the_start_is_checked_too() {
        let state = folder("finished-checked");
        damaged_with_log(&state);
        snapshot_of_pages(&state, 1, day(10), b"of the tenth");
        let in_place = state.join(STATE_DATABASE);
        let damage = storage::damage(&in_place).unwrap().unwrap();
        let decided = replace_damaged(&state, damage, day(11), Step::Decided).unwrap();
        // The copy, whole when it was decided, is damaged by the time the node starts again.
        let copy = backup::beside(&in_place, ".restored");
        let page: i64 = rusqlite::Connection::open(&copy)
            .unwrap()
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap();
        damage_page(&copy, page.try_into().unwrap());

        let again = at_start(&state, day(12)).unwrap().unwrap();
        assert_ne!(again.kept_as, decided.kept_as);
        assert_eq!(again.snapshot, decided.snapshot);
        assert!(state.join(&decided.kept_as).exists());
        assert!(state.join(&again.kept_as).exists());
        assert_eq!(storage::damage(&in_place).unwrap(), None);
        assert_eq!(marker(&in_place).as_deref(), Some(&b"of the tenth"[..]));
        assert_eq!(replaced(&state), Some(again));
    }

    /// The node keeps the newest damaged databases by their numbers, whatever the moments in their names, each with its
    /// log, and deletes older ones as it keeps a new one.
    #[test]
    fn the_newest_damaged_databases_are_kept() {
        let state = folder("damaged-kept");
        for number in 1..=KEPT_DAMAGED as u64 {
            // Named after moments still to come.
            let older =
                state.join(name(number, day(30 + number), None).replacen(NAMED, DAMAGED, 1));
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
                "state-damaged-000002-2027-01-02T00-00-00Z.db",
                "state-damaged-000002-2027-01-02T00-00-00Z.db-wal",
                "state-damaged-000003-2027-01-03T00-00-00Z.db",
                "state-damaged-000003-2027-01-03T00-00-00Z.db-wal",
                "state-damaged-000004-2026-12-11T00-00-00Z.db",
                "state-damaged-000004-2026-12-11T00-00-00Z.db-wal",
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
        snapshot(&state, 1, day(1), b"one");
        let mut keeping = Keeping::new(&state, true);
        keeping.look(day(1) + LOOK, Instant::now());
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 2);
        keeping.look(day(1) + LOOK + LOOK, Instant::now());
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 2);
    }

    /// A snapshot that cannot be taken is said for the node with why and since when, each kind once, and no longer once
    /// one is taken.
    #[test]
    fn a_snapshot_that_cannot_be_taken_is_said_until_one_is() {
        let state = folder("told");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"before");
        (SqliteStore::open(&database_path).unwrap())
            .apply(vec![Write::Put {
                collection: storage::SNAPSHOTS_OWED.into(),
                key: "made-up-deletion".into(),
                value: Vec::new(),
            }])
            .unwrap();
        // A file where the folder of the snapshots would be.
        std::fs::write(state.join(FOLDER), "in the way").unwrap();
        // The state folder as a person may give it, with a separator at the end and a `.` within.
        let given = state
            .parent()
            .unwrap()
            .join(".")
            .join(state.file_name().unwrap())
            .join("");
        assert!(
            given
                .display()
                .to_string()
                .ends_with(std::path::MAIN_SEPARATOR)
        );
        let mut keeping = Keeping::new(&given, false);
        let told = keeping.told.clone();
        let instant = Instant::now();
        keeping.look(day(1), instant);
        let said = told.lock().unwrap().clone();
        assert_eq!(
            said.iter().map(|said| said.kind).collect::<Vec<_>>(),
            [SnapshotKind::Daily, SnapshotKind::AfterDeletion]
        );
        assert!(said.iter().all(|said| said.since == "2026-12-02T00:00:00Z"));
        assert!(
            said.iter()
                .all(|said| said.reason.contains("cannot be listed")),
            "{said:?}"
        );
        // The paths are given from the state folder, which may name the account.
        assert!(
            said.iter().all(|said| said.reason.contains("'backups'")
                && !said.reason.contains(&state.display().to_string())),
            "{said:?}"
        );

        keeping.look(day(1) + AGAIN, instant + AGAIN);
        assert_eq!(*told.lock().unwrap(), said, "since the first time");

        std::fs::remove_file(state.join(FOLDER)).unwrap();
        keeping.look(day(1) + AGAIN + AGAIN, instant + AGAIN + AGAIN);
        assert_eq!(*told.lock().unwrap(), []);
        assert_eq!(utc(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    /// A replacement that a deletion owes and that cannot be made is tried again after a minute, and then after twice as
    /// long each time, up to an hour; a replacement made starts again from a minute.
    #[test]
    fn an_owed_replacement_that_cannot_be_made_is_tried_less_and_less_often() {
        let state = folder("owed-less-often");
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, b"before");
        (SqliteStore::open(&database_path).unwrap())
            .apply(vec![Write::Put {
                collection: storage::SNAPSHOTS_OWED.into(),
                key: "made-up-deletion".into(),
                value: Vec::new(),
            }])
            .unwrap();
        // A file where the folder of the snapshots would be.
        std::fs::write(state.join(FOLDER), "in the way").unwrap();
        let mut keeping = Keeping::new(&state, false);
        let mut instant = Instant::now();
        let mut waits = Vec::new();
        for _ in 0..8 {
            keeping.look(day(1), instant);
            let again = keeping.owed.again.unwrap();
            waits.push((again - instant).as_secs() / 60);
            assert!(!keeping.owed.due(again - LOOK));
            instant = again;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);

        std::fs::remove_file(state.join(FOLDER)).unwrap();
        keeping.look(day(1), instant);
        assert!(keeping.owed.failed.is_none() && keeping.owed.due(instant));
        assert_eq!(taken(&state.join(FOLDER)).unwrap().len(), 1);
    }
}
