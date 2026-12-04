//! Turns the configuration of the proof of concept (PoC) into documents of Jukelet's layer `files`.
//!
//! The PoC is the program the reference household ran before Jukelet. This tool is used on that one household
//! during 0.x and is not part of the product (C-16, D92 of `docs/plan-0.4.md`); `docs/config-schema.md`, section 9,
//! says what becomes what.

pub mod migrate;
pub mod poc;
pub mod report;
pub mod yaml;

pub use migrate::{
    HOUSEHOLD, Migration, Options, PENDING, Pending, REPORT, SCREENS, Spotify, migrate,
};

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;

/// Writes the files of a migration into a folder, which is made if it is not there. Without `replace`, nothing
/// is written if one of the files is already there: they are hand-written documents once a person has them.
pub fn write(migration: &Migration, folder: &Path, replace: bool) -> Result<(), String> {
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    if !replace {
        let there: Vec<String> = (migration.files.iter())
            .map(|(name, _)| folder.join(name))
            .filter(|path| path.symlink_metadata().is_ok())
            .map(|path| path.display().to_string())
            .collect();
        if !there.is_empty() {
            return Err(format!(
                "nothing was written: {} already there, and --force replaces {}",
                match there.as_slice() {
                    [one] => format!("{one} is"),
                    many => format!("{} are", many.join(", ")),
                },
                if there.len() == 1 { "it" } else { "them" }
            ));
        }
    }
    for (name, text) in &migration.files {
        let path = folder.join(name);
        let mut options = OpenOptions::new();
        options.write(true);
        if replace {
            options.create(true).truncate(true);
        } else {
            // Not through a file that appeared since the look above.
            options.create_new(true);
        }
        let mut file = options.open(&path).map_err(|error| failed(&path, error))?;
        file.write_all(text.as_bytes())
            .map_err(|error| failed(&path, error))?;
    }
    Ok(())
}

/// Copies the pictures the documents name from the PoC's folder into the folder of the documents, each under the
/// path it has there. A picture that is already there is kept unless `replace`; one the PoC's folder does not
/// have is passed over. Returns a line for each picture that was not copied.
pub fn copy_pictures(
    migration: &Migration,
    poc: &Path,
    folder: &Path,
    replace: bool,
) -> Result<Vec<String>, String> {
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let mut kept = Vec::new();
    for picture in &migration.pictures {
        let (from, to) = (poc.join(picture), folder.join(picture));
        if !from.is_file() {
            kept.push(format!(
                "{} is not there, and {picture} was not copied",
                from.display()
            ));
            continue;
        }
        if to.symlink_metadata().is_ok() && !replace {
            kept.push(format!("{} is already there and was kept", to.display()));
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
        }
        std::fs::copy(&from, &to).map_err(|error| failed(&to, error))?;
    }
    Ok(kept)
}
