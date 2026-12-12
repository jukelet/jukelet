//! The lock of a node's state folder: a node holds it for as long as it runs, and a restore of a backup while it puts
//! files back, so that no two programs write one file of the folder at once; a program that finds it held knows that
//! one of them runs. A lock of a single file guards in the same way what else no two programs may write at once. The
//! lock is the system's lock of an open file (`flock` on Linux and macOS, `LockFileEx` on Windows), which the system
//! lets go of when the program ends in any way.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// The name of the file in the node's state folder that a node, and a restore, lock while they use the folder.
pub const STATE_LOCK: &str = "state.lock";

/// What a lock stands for, the state folder or what a single file guards, held by this program until this is dropped,
/// or until the program ends in any way.
pub struct Held {
    _locked: File,
}

/// Why the state folder is not held.
pub enum NotHeld {
    /// Another program holds it: a node that runs on it, or a restore.
    Taken,
    /// The file cannot be locked here: the system has no such locks, or the file system refuses them.
    CannotLock(std::io::Error),
    /// The folder or the file cannot be made or opened.
    Failed(String),
}

/// Takes the lock of the state folder `folder`, without waiting, and makes the folder and the file if they are not
/// there.
pub fn hold(folder: &Path) -> Result<Held, NotHeld> {
    let failed = |error: std::io::Error| {
        NotHeld::Failed(format!(
            "the lock of the state folder '{}' cannot be taken: {error}",
            folder.display()
        ))
    };
    std::fs::create_dir_all(folder).map_err(failed)?;
    lock(&folder.join(STATE_LOCK), failed)
}

/// Takes the lock of the file `file`, without waiting, and makes the file if it is not there; its folder must be. A
/// program holds such a file while it writes what the file stands for, as an import holds one in the folder of packs.
pub fn hold_file(file: &Path) -> Result<Held, NotHeld> {
    lock(file, |error| {
        NotHeld::Failed(format!(
            "the lock '{}' cannot be taken: {error}",
            file.display()
        ))
    })
}

/// Opens `file`, made if it is not there, and locks it without waiting.
fn lock(file: &Path, failed: impl Fn(std::io::Error) -> NotHeld) -> Result<Held, NotHeld> {
    let mut options = OpenOptions::new();
    // Windows locks only a file that is open to be read or written.
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(file).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(Held { _locked: file }),
        Err(refused) => Err(not_held(refused)),
    }
}

/// Why the lock was refused: another program holds it, or the file cannot be locked here at all, whatever the system
/// says of why.
fn not_held(refused: TryLockError) -> NotHeld {
    match refused {
        TryLockError::WouldBlock => NotHeld::Taken,
        TryLockError::Error(error) => NotHeld::CannotLock(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock that another program holds is taken; one the system refuses for another reason cannot be had here.
    #[test]
    fn a_refused_lock_is_held_elsewhere_or_cannot_be_had() {
        assert!(matches!(not_held(TryLockError::WouldBlock), NotHeld::Taken));
        let error = std::io::Error::other("no locks");
        assert!(matches!(
            not_held(TryLockError::Error(error)),
            NotHeld::CannotLock(_)
        ));
    }

    /// The lock is the program's while it holds it: a second hold, as by a second program, is refused until the first
    /// lets go.
    #[test]
    fn a_held_folder_is_not_held_twice() {
        let folder = std::env::temp_dir().join(format!("jukelet-lock-{}", std::process::id()));
        let held = hold(&folder).ok().expect("the folder is held");
        assert!(matches!(hold(&folder), Err(NotHeld::Taken)));
        drop(held);
        assert!(hold(&folder).is_ok());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
