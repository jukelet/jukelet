//! `jukeletd backup` and `jukeletd restore`: copies of the state and the identity data that a node keeps in its state
//! folder (ADR 0028), taken while it runs and put back while none does (F-CFG-7, F-CFG-10, ADR 0006).
//!
//! The state database is copied by SQLite in one read transaction ([`storage::copy`]), so the copy is whole whatever
//! the node writes meanwhile. The identity data are copied apart from it, into a file readable by its owner only; the
//! state database never holds them (F-CFG-6). The rest of the folder is not copied: the folder `packs` is configuration
//! (ADR 0005), as the household's documents and their history are (ADR 0044), which a plain copy of the files keeps
//! whole; the cache and the sounds of speech are made again.
//!
//! A node holds the lock of its state folder ([`jukelet_host::storage::lock`]) for as long as it runs, and a restore
//! holds it while it puts files back: a restore is refused while a node runs, and a node does not start while a restore
//! or another node holds the folder. The lock is the system's lock of an open file (`flock` on Linux and macOS,
//! `LockFileEx` on Windows). The system lets go of it when the file is closed, and closes every file of a program that
//! ends, also one that crashed or was killed: on Linux and macOS at once, on Windows once the system has got to it. The
//! file itself stays and means nothing on its own. Where the file cannot be locked at all, because the system has no
//! such locks or the file system refuses them (NFS without its lock manager answers so), a node runs without the lock,
//! as it did before there was one, and says so; a restore is refused there, since it cannot tell whether a node runs.
//!
//! The state database holds the node's identifier (F-NODE-3) and how far the record identifiers the node made may have
//! gone (ADR 0020), so a restore puts back the node the copy was taken of, with its identifier. That node may have made
//! record identifiers after the copy was taken, which the copy does not know of: the restore marks the copy, and the
//! first record identifier the node makes after its clock is read begins a minute past that time. That is past what the
//! node made after the copy while its identifiers were at most a minute ahead of its clock, as they are while its clock
//! runs on. After a restart they begin past the time kept before, so after a power cut with a clock that no network
//! set, which resumes where it stopped, they can be about two minutes ahead, and more where the clock came back further
//! behind; identifiers made so close before a restore, and those of a node whose clock was ahead of this machine's, may
//! be made again. A copy put back on a second machine while the node it was taken of still runs gives two nodes one
//! identifier, which F-NODE-3 does not allow: records of both may then have the same identifier. Neither the restore
//! nor the node can tell; giving a restored node a new identifier is not built.
//!
//! A copy taken before a person deleted a history holds what was deleted. Before a restore replaces the state database,
//! it reads the deletions of history that the audit trail there notes, and makes again in the copy those its own trail
//! does not, before the copy is put in place ([`jukelet_host::history::redo`]); where that database cannot be read, as
//! one that is not there or is of a schema this program does not know, the copy is put back all the same and the
//! restore says that deletions could not be looked for, since a restore is the way back from a lost or damaged
//! database. One whose log cannot be moved into its file is left as it is, and nothing is put back, as below. A restore
//! that cannot make a deletion again puts nothing back.
//!
//! A backup takes no lock, so it may run while a restore does. The restore first moves every commit of the old
//! database's log into its file ([`storage::checkpoint`]), which waits for a copy that reads the log, so a backup
//! copies the old database or the restored one, whole either way. On Windows a file that a backup holds open cannot be
//! taken away or replaced, and the restore stops with the old database whole.

use crate::run::STATE_DATABASE;
use jukelet_host::history::redo::{Deletion, Noted, Redone};
use jukelet_host::identity::{IDENTITY, Identity};
use jukelet_host::storage::lock::{Held, NotHeld, hold};
use jukelet_host::storage::{self, SqliteStore};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// Holds the state folder `folder` for a node, for as long as it runs. Another node on the folder, or a restore of it,
/// keeps the node from starting, since two programs would write one database. Where the system cannot lock files the
/// node runs without the lock, as before there was one, and says so.
pub fn hold_for_a_node(folder: &Path) -> Result<Option<Held>, String> {
    for_a_node(folder, hold(folder))
}

/// What a node does with what came of holding its state folder `folder`.
fn for_a_node(folder: &Path, held: Result<Held, NotHeld>) -> Result<Option<Held>, String> {
    match held {
        Ok(held) => Ok(Some(held)),
        Err(NotHeld::Taken) => Err(format!(
            "the state folder '{}' is held by another program: a node that runs on it, or a restore of it; a node \
             keeps its state folder to itself while it runs",
            folder.display()
        )),
        Err(NotHeld::CannotLock(error)) => {
            crate::say(&format!(
                "the state folder '{}' cannot be locked here ({error}); nothing keeps another node or a restore \
                 from it while this node runs",
                folder.display()
            ));
            Ok(None)
        }
        Err(NotHeld::Failed(reason)) => Err(reason),
    }
}

/// Copies what the state folder `state` keeps: its state database into the new file `to`, its identity data into the
/// new file `identity`, either or both. A file that is there is never replaced, and what both copies need is looked at
/// before either is written. Returns what to tell the person who asked.
pub fn back_up(
    state: &Path,
    to: Option<&Path>,
    identity: Option<&Path>,
) -> Result<Vec<String>, String> {
    let database = state.join(STATE_DATABASE);
    let identity_data = state.join(IDENTITY);
    if let (Some(to), Some(identity)) = (to, identity) {
        // Each copy is written under its name and under that name with `.partial` after, so the four must differ.
        // Names are compared as the system finds their folders, without case and in one Unicode form, as some file
        // systems compare them: macOS takes an accented letter written as one character or as a letter and its accent
        // for one name.
        let names = |path: &Path| -> Result<[String; 2], String> {
            let resolved = resolved(path)?;
            Ok([&resolved, &beside(&resolved, PARTIAL)]
                .map(|name| (name.to_string_lossy().to_lowercase().nfc()).collect::<String>()))
        };
        let (database_names, identity_names) = (names(to)?, names(identity)?);
        if database_names
            .iter()
            .any(|name| identity_names.contains(name))
        {
            return Err(format!(
                "'{}' and '{}' name one file, or the file the other is written to first; the state database and the \
                 identity data are copied into two files",
                to.display(),
                identity.display()
            ));
        }
    }
    for target in to.iter().chain(identity.iter()) {
        free(target, "a backup", "back up")?;
    }
    if to.is_some() && !database.is_file() {
        return Err(format!(
            "there is no state database '{}': a node keeps its state there when it runs with --state",
            database.display()
        ));
    }
    let kept = match identity {
        Some(_) => Some(std::fs::read(&identity_data).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::NotFound => format!(
                    "there are no identity data '{}' to copy: no PIN, secret, webhook or sign-in was kept there",
                    identity_data.display()
                ),
                _ => format!(
                    "the identity data '{}' cannot be read: {error}",
                    identity_data.display()
                ),
            }
        })?),
        None => None,
    };

    let mut said = Vec::new();
    if let Some(to) = to {
        write_new(to, |partial| {
            storage::copy(&database, partial).map_err(|error| error.to_string())
        })?;
        said.push(format!(
            "The state database of '{}' is copied to '{}'.",
            state.display(),
            to.display()
        ));
    }
    if let (Some(identity), Some(kept)) = (identity, kept) {
        write_new(identity, |partial| {
            std::fs::write(partial, &kept).map_err(|error| error.to_string())
        })
        .map_err(|reason| {
            // The copy of the state database written before is said too, so that it is not taken for missing.
            let done = said.first().map_or(String::new(), |done: &String| {
                format!("{}, but ", done.trim_end_matches('.'))
            });
            format!("{done}{reason}")
        })?;
        said.push(format!(
            "The identity data of '{}' are copied to '{}', readable only by the user who ran this. Keep the file as \
             a password: it holds the hashes of the PINs, the secrets, the tokens of the webhooks and the sign-ins \
             of the accounts.",
            state.display(),
            identity.display()
        ));
    }
    Ok(said)
}

/// Puts back into the state folder `state` what [`back_up`] copied: the state database from the file `from`, the
/// identity data from the file `identity`, either or both, each replacing what the folder has. Refused while a node
/// runs on the folder, and while a replacement of a damaged state database that a node began is not finished, as its
/// copy has the name that a restore writes its own to; both copies are checked before anything is replaced. The
/// deletions of history that the state database replaced notes and the copy does not are made again in the copy.
/// Returns what to tell the person who asked.
pub fn restore(
    state: &Path,
    from: Option<&Path>,
    identity: Option<&Path>,
) -> Result<Vec<String>, String> {
    // Held until the end, so that no node starts on what is being put back.
    let _held = match hold(state) {
        Ok(held) => held,
        Err(NotHeld::Taken) => {
            return Err(format!(
                "the state folder '{}' is held by another program: a node that runs on it, or a restore of it; \
                 stop the node first, as nothing is put back while it runs",
                state.display()
            ));
        }
        Err(NotHeld::CannotLock(error)) => {
            return Err(format!(
                "the state folder '{}' cannot be locked here ({error}), so whether a node runs on it cannot be told; \
                 nothing is put back",
                state.display()
            ));
        }
        Err(NotHeld::Failed(reason)) => return Err(reason),
    };
    let replacing = state.join(crate::snapshots::REPLACING);
    if std::fs::symlink_metadata(&replacing).is_ok() {
        return Err(format!(
            "a node began to replace the damaged state database of '{}' and did not finish, as '{}' says; nothing is \
             put back. Start the node once, which finishes it, and restore again; or, if the node cannot finish it, \
             delete that file and restore again",
            state.display(),
            replacing.display()
        ));
    }
    if let Some(from) = from {
        storage::check(from)
            .map_err(|error| format!("'{}' cannot be restored: {error}", from.display()))?;
    }
    let copy = identity
        .map(|identity| {
            Identity::read_copy(identity)
                .map_err(|reason| format!("'{}' cannot be restored: {reason}", identity.display()))
        })
        .transpose()?;
    // Read before anything is replaced.
    let noted = from.map(|_| noted(&state.join(STATE_DATABASE)));

    let mut said = Vec::new();
    if let (Some(from), Some(noted)) = (from, noted) {
        // Where they could not be read, none is made again, and that is said.
        let none = Noted::default();
        let redone = put_back_database(
            state,
            from,
            noted.as_ref().unwrap_or(&none),
            |copy, database| std::fs::rename(copy, database),
        )?;
        said.push(format!(
            "The state database of '{}' is now that of '{}'.",
            state.display(),
            from.display()
        ));
        said.extend(deletions_told(noted.map(|_| redone)));
    }
    if let (Some(identity), Some(copy)) = (identity, copy) {
        let tokens = Identity::put_back(state, copy).map_err(|reason| {
            // What was put back before is said first, with the deletions made again in it: the folder is not as it
            // was.
            match said.is_empty() {
                true => format!("the identity data cannot be put back: {reason}"),
                false => format!(
                    "{} The identity data cannot be put back: {reason}",
                    said.join(" ")
                ),
            }
        })?;
        said.push(format!(
            "The identity data of '{}' are now those of '{}'.",
            state.display(),
            identity.display()
        ));
        // A copy may be older than the tokens revoked since: none is put back, and the users make them again.
        let copied = match tokens {
            0 => None,
            1 => Some("The token of a program in the copy was".to_string()),
            _ => Some(format!("The {tokens} tokens of programs in the copy were")),
        };
        if let Some(copied) = copied {
            said.push(format!(
                "{copied} not put back: each user makes its programs' tokens again."
            ));
        }
    }
    Ok(said)
}

/// The deletions of history that the state database at `database` notes, or why they cannot be read.
fn noted(database: &Path) -> Result<Noted, String> {
    match std::fs::symlink_metadata(database) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("there was no state database in the folder".into());
        }
        _ => {}
    }
    Noted::read(database)
        .map_err(|error| format!("the state database it replaced could not be read: {error}"))
}

/// What to tell of the deletions of history noted in the state database replaced: what became of them, or why they
/// could not be read.
fn deletions_told(redone: Result<Redone, String>) -> Vec<String> {
    let deletions = |count: usize| match count {
        1 => "the deletion of history noted in that database's audit trail was".to_owned(),
        count => {
            format!("the {count} deletions of history noted in that database's audit trail were")
        }
    };
    match redone {
        Err(reason) => vec![format!(
            "Deletions of history made after the copy was taken could not be looked for: {reason}. Delete again any \
             history deleted since."
        )],
        Ok(Redone::OtherNode(count)) => vec![format!(
            "The copy was taken of another node than the state database it replaced, so {} not made again in it.",
            deletions(count)
        )],
        Ok(Redone::NoNode(count)) => vec![format!(
            "The copy, or the state database it replaced, does not say which node it is of, as one taken before nodes \
             were named does not, so {} not made again in it. Delete again any history deleted since the copy was \
             taken.",
            deletions(count)
        )],
        Ok(Redone::Made(made)) if made.is_empty() => vec![
            "No history was deleted after the copy was taken, as far as the audit trail of the state database it \
             replaced tells; the trail keeps the last 90 days."
                .to_owned(),
        ],
        Ok(Redone::Made(made)) => {
            let mut told: Vec<String> = (made.iter())
                .map(|(deletion, erased)| {
                    let history = history_of(deletion);
                    match (erased.entries, erased.days) {
                        (0, 0) => format!(
                            "{history}, deleted after the copy was taken, had nothing left to delete in it."
                        ),
                        (entries, 0) => format!(
                            "{history}, deleted after the copy was taken, is deleted again: {entries} entries."
                        ),
                        (0, days) => format!(
                            "{history}, deleted after the copy was taken, had no plays left in it: the totals of {} \
                             are deleted again.",
                            count_of_days(days)
                        ),
                        (entries, days) => format!(
                            "{history}, deleted after the copy was taken, is deleted again: {entries} entries, and \
                             the totals of {}.",
                            count_of_days(days)
                        ),
                    }
                })
                .collect();
            if (made.iter()).any(|(_, erased)| erased.entries > 0 || erased.days > 0) {
                told.push(
                    "The node wipes what was deleted from the state database, and replaces its own snapshots, when \
                     it starts."
                        .to_owned(),
                );
            }
            told
        }
    }
}

/// A number of days, in words.
fn count_of_days(days: u64) -> String {
    match days {
        1 => "1 day".into(),
        days => format!("{days} days"),
    }
}

/// The history a deletion deleted, as a sentence names it.
fn history_of(deletion: &Deletion) -> String {
    let profile = &deletion.profile;
    match (&deletion.from, &deletion.to) {
        (None, None) => format!("The whole history of {profile}"),
        (Some(from), None) => format!("The history of {profile} from {from} on"),
        (None, Some(to)) => format!("The history of {profile} up to {to}"),
        (Some(from), Some(to)) => format!("The history of {profile} from {from} to {to}"),
    }
}

/// Replaces the state database of the folder `state` with a copy of the database `from`, while no node runs on it;
/// `rename` puts the copy in place, as the system renames files. The deletions `noted` in the database replaced are made
/// again in the copy first, as [`Noted::redo`] says; what became of them is returned.
///
/// The copy is written beside the database, the deletions are made in it, and it is made durable first. Then every
/// commit of the old database's log is moved into its file, so that the file alone is the old database. Then the log
/// and the other files SQLite keeps beside the database are taken away, since SQLite would play a log left there into
/// the copy, which is another database, and then the copy is renamed into place. A failure or a power cut at any step
/// leaves the old database whole or the copy, with the deletions made, in its place. An old database that cannot be
/// read, so that its log cannot be moved into it, is left as it is: what its log holds is not thrown away without being
/// asked.
fn put_back_database(
    state: &Path,
    from: &Path,
    noted: &Noted,
    rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<Redone, String> {
    let database = state.join(STATE_DATABASE);
    let cannot = |reason: String| {
        format!(
            "the state database '{}' cannot be put back: {reason}",
            database.display()
        )
    };
    let copy = beside(&database, ".restored");
    remove(&copy).map_err(|error| cannot(error.to_string()))?;
    let replaced = (|| {
        storage::copy(from, &copy).map_err(|error| error.to_string())?;
        let redone = SqliteStore::open(&copy)
            .and_then(|mut store| noted.redo(&mut store))
            .map_err(|error| {
                format!(
                    "the deletions of history made after the copy was taken cannot be made again in it: {error}"
                )
            })?;
        storage::mark_restored(&copy)
            .map_err(|error| format!("the copy cannot be marked as restored: {error}"))?;
        if database.exists() {
            storage::checkpoint(&database).map_err(|error| {
                format!(
                    "the database there cannot be made whole in its file first ({error}); nothing was changed. If \
                     it is damaged, move it and the files beside it named as it is away, and restore again"
                )
            })?;
        }
        for kept_beside in ["-wal", "-shm", "-journal"] {
            remove(&beside(&database, kept_beside)).map_err(|error| error.to_string())?;
        }
        rename(&copy, &database).map_err(|error| error.to_string())?;
        sync_folder(&database).map_err(|error| error.to_string())?;
        Ok(redone)
    })();
    if replaced.is_err() {
        let _ = std::fs::remove_file(&copy);
    }
    replaced.map_err(cannot)
}

/// Writes the new file `to` with `write`: beside it first, under its name with [`PARTIAL`] after, readable by its owner
/// only and made durable, and then renamed into place, so that a file of that name is whole. A file that is there under
/// either name is left as it is.
pub(crate) fn write_new(
    to: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let partial = beside(to, PARTIAL);
    let cannot = |reason: String| format!("'{}' cannot be written: {reason}", to.display());
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    drop(
        (options.open(&partial))
            .map_err(|error| cannot(format!("'{}': {error}", partial.display())))?,
    );
    let written = (|| {
        write(&partial)?;
        // Windows makes durable only a file that is open to be written.
        (OpenOptions::new().write(true).open(&partial))
            .and_then(|file| file.sync_all())
            .map_err(|error| error.to_string())?;
        if std::fs::symlink_metadata(to).is_ok() {
            return Err("a file of that name was made meanwhile".to_owned());
        }
        std::fs::rename(&partial, to).map_err(|error| error.to_string())?;
        sync_folder(to).map_err(|error| error.to_string())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written.map_err(cannot)
}

/// Whether [`write_new`] can write the new file `target`: neither it nor the file it is first written to is there.
/// `what` names what is written, as "a backup", and `again` how to write it again, as "back up".
pub(crate) fn free(target: &Path, what: &str, again: &str) -> Result<(), String> {
    if std::fs::symlink_metadata(target).is_ok() {
        return Err(format!(
            "'{}' is there already; {what} is written to a file that is not there yet",
            target.display()
        ));
    }
    let partial = beside(target, PARTIAL);
    if std::fs::symlink_metadata(&partial).is_ok() {
        return Err(format!(
            "'{}' is there, where {what} writes first, and {what} that stopped may have left it; take it away and \
             {again} again",
            partial.display()
        ));
    }
    Ok(())
}

/// What is put after the name of a copy while it is written.
pub(crate) const PARTIAL: &str = ".partial";

/// The path `path` names, with its folder as the system finds it, following links: two paths that name one file in one
/// folder become the same. The folder must be there.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let name = (path.file_name()).ok_or_else(|| format!("'{}' names no file", path.display()))?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let folder = std::fs::canonicalize(folder).map_err(|error| {
        format!(
            "the folder of '{}' cannot be found: {error}",
            path.display()
        )
    })?;
    Ok(folder.join(name))
}

/// The path of a file beside `path`, named as it is with `suffix` after.
pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Takes away the file at `path`, if it is there.
pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Makes durable that the folder of `path` now names it, where the system does that by syncing the folder.
pub(crate) fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let folder = match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder,
            _ => Path::new("."),
        };
        File::open(folder)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of one test, made empty.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir()
            .join(format!("jukeletd-backup-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A state database at `path` whose marker says `value`.
    fn database(path: &Path, value: &str) {
        drop(SqliteStore::open(path).unwrap());
        let connection = rusqlite::Connection::open(path).unwrap();
        connection
            .execute(
                "INSERT INTO records (collection, key, value) VALUES ('test', 'marker', ?1)",
                [value.as_bytes()],
            )
            .unwrap();
    }

    fn marker(path: &Path) -> String {
        let connection = rusqlite::Connection::open(path).unwrap();
        let value: Vec<u8> = connection
            .query_row(
                "SELECT value FROM records WHERE collection = 'test'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        String::from_utf8(value).unwrap()
    }

    /// When the copy cannot be put in place, the old database is whole, with what its log held, which the restore
    /// takes away from beside it.
    #[test]
    fn a_restore_that_fails_leaves_the_old_database_whole() {
        let folder = folder("fails");
        let state = folder.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let old = state.join(STATE_DATABASE);
        database(&old, "old");
        // A commit that is only in the log, as a node killed before its log was moved into the file leaves it.
        {
            let connection = rusqlite::Connection::open(&old).unwrap();
            connection
                .set_db_config(
                    rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
                    true,
                )
                .unwrap();
            connection
                .execute("UPDATE records SET value = CAST('in-the-log' AS BLOB)", [])
                .unwrap();
        }
        assert!(std::fs::metadata(beside(&old, "-wal")).unwrap().len() > 0);
        let copy = folder.join("copy.db");
        database(&copy, "copy");

        let failed = put_back_database(&state, &copy, &Noted::default(), |_, _| {
            Err(std::io::Error::other("refused by the test"))
        });
        assert!(failed.unwrap_err().contains("refused by the test"));
        assert!(!beside(&old, ".restored").exists());
        assert_eq!(marker(&old), "in-the-log");

        put_back_database(&state, &copy, &Noted::default(), |copy, database| {
            std::fs::rename(copy, database)
        })
        .unwrap();
        assert_eq!(marker(&old), "copy");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The database put back says it was restored, in its file, and the copy it came from is as it was.
    #[test]
    fn a_restored_database_is_marked_as_restored() {
        let folder = folder("marked");
        let state = folder.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let copy = folder.join("copy.db");
        database(&copy, "copy");
        put_back_database(&state, &copy, &Noted::default(), |copy, database| {
            std::fs::rename(copy, database)
        })
        .unwrap();

        let restored = state.join(STATE_DATABASE);
        assert!(!beside(&restored, "-wal").exists());
        let kept = |path: &Path| -> Option<serde_json::Value> {
            let connection = rusqlite::Connection::open(path).unwrap();
            connection
                .query_row(
                    // Keys are kept as bytes.
                    "SELECT value FROM records WHERE collection = ?1 AND key = CAST(?2 AS BLOB)",
                    [
                        jukelet_core::identifiers::COLLECTION,
                        jukelet_core::identifiers::KEY,
                    ],
                    |row| row.get::<_, Vec<u8>>(0),
                )
                .ok()
                .map(|value| serde_json::from_slice(&value).unwrap())
        };
        assert_eq!(
            kept(&restored),
            Some(serde_json::json!({ "until-ms": 0, "restored": true }))
        );
        assert_eq!(kept(&copy), None);
        assert_eq!(marker(&restored), "copy");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A replacement of a damaged state database that a node began and did not finish keeps its copy under the name a
    /// restore writes to: a restore is refused until the node finishes it, and changes nothing.
    #[test]
    fn a_restore_waits_for_a_replacement_a_node_did_not_finish() {
        let folder = folder("replacing");
        let state = folder.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let database_path = state.join(STATE_DATABASE);
        database(&database_path, "in place");
        let copy = beside(&database_path, ".restored");
        database(&copy, "the replacement's copy");
        let replacing = state.join(crate::snapshots::REPLACING);
        std::fs::write(&replacing, "{}").unwrap();
        let from = folder.join("from.db");
        database(&from, "from a backup");

        let refused = restore(&state, Some(&from), None).unwrap_err();
        assert!(refused.contains("Start the node once"), "{refused}");
        assert_eq!(marker(&database_path), "in place");
        assert_eq!(marker(&copy), "the replacement's copy");
        assert!(replacing.exists());

        std::fs::remove_file(&replacing).unwrap();
        restore(&state, Some(&from), None).unwrap();
        assert_eq!(marker(&database_path), "from a backup");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A file system that refuses locks, as NFS without its lock manager does, does not keep a node from running where
    /// it ran before there was a lock; it is said.
    #[test]
    fn a_node_runs_where_the_state_folder_cannot_be_locked() {
        // ENOLCK, "No locks available".
        let no_locks = if cfg!(target_os = "linux") { 37 } else { 77 };
        let refused = NotHeld::CannotLock(std::io::Error::from_raw_os_error(no_locks));
        assert!(matches!(
            for_a_node(Path::new("state"), Err(refused)),
            Ok(None)
        ));
        let taken = for_a_node(Path::new("state"), Err(NotHeld::Taken));
        assert!(matches!(taken, Err(reason) if reason.contains("is held by another program")));
    }
}
