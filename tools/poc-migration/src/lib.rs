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
use std::path::{Path, PathBuf};

fn failed(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// Reads a folder of documents as a node does, with the code of `jukelet config check`, and says what it refuses.
pub fn check(folder: &Path) -> Result<(), String> {
    let read = jukelet_host::config::Layers::read(folder, None).and_then(|layers| layers.config());
    read.map(|_| ()).map_err(|problems| {
        (problems.iter())
            .map(|problem| format!("\n  {problem}"))
            .collect()
    })
}

/// A folder beside the files to write, which is removed when the writing ends, however it ends.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes the files of a migration into a folder, which is made if it is not there. Without `replace`, nothing
/// is written if one of the files is already there: they are hand-written documents once a person has them.
///
/// Nothing is written through a link, and nothing is replaced before every file is written and read as a node
/// reads it: the files are made in a folder of their own and moved into place when `jukelet config check` would
/// accept them.
pub fn write(migration: &Migration, folder: &Path, replace: bool) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    let mut there = Vec::new();
    for (name, _) in &migration.files {
        let path = folder.join(name);
        match path.symlink_metadata() {
            Ok(found) if found.file_type().is_symlink() => {
                return Err(format!(
                    "nothing was written: {} is a link, and the migration writes through no link",
                    path.display()
                ));
            }
            Ok(found) if !found.is_file() => {
                return Err(format!(
                    "nothing was written: {} is there and is not a file",
                    path.display()
                ));
            }
            Ok(_) if !replace => there.push(path.display().to_string()),
            _ => {}
        }
    }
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

    let staging = Staging(folder.join(format!(".jukelet-poc-migration-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&staging.0);
    std::fs::create_dir(&staging.0).map_err(|error| failed(&staging.0, error))?;
    for (name, text) in &migration.files {
        let path = staging.0.join(name);
        let mut file = (OpenOptions::new().write(true).create_new(true))
            .open(&path)
            .map_err(|error| failed(&path, error))?;
        file.write_all(text.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|error| failed(&path, error))?;
    }
    check(&staging.0).map_err(|problems| {
        format!(
            "nothing was written: `jukelet config check` would refuse the documents (they are named here by \
             the folder they were made in):{problems}"
        )
    })?;
    for (name, _) in &migration.files {
        let path = folder.join(name);
        // Not over a file or a link that appeared since the look above.
        let appeared = match path.symlink_metadata() {
            Ok(found) => !replace || !found.is_file(),
            Err(_) => false,
        };
        if appeared {
            return Err(format!(
                "{} appeared while the files were made, and was kept",
                path.display()
            ));
        }
        std::fs::rename(staging.0.join(name), &path).map_err(|error| failed(&path, error))?;
    }
    Ok(())
}

/// Copies the pictures the migration names from the PoC's folder into the folder of the documents, each under the
/// path it has there. A picture that is already there is kept unless `replace`; one the PoC's folder does not
/// have is passed over. Returns a line for each picture that was not copied.
///
/// A file of the PoC is only read: a picture that is the PoC's own file under another name, as when both folders
/// are one or a link leads from one into the other, is left as it is, and so is every link. A copy is made
/// beside its place and moved there, so that a copy that fails leaves what was there.
pub fn copy_pictures(
    migration: &Migration,
    poc: &Path,
    folder: &Path,
    replace: bool,
) -> Result<Vec<String>, String> {
    let mut kept = Vec::new();
    for picture in (migration.pictures.iter()).chain(&migration.pictures_pending) {
        let (from, to) = (poc.join(picture), folder.join(picture));
        if !from.is_file() {
            kept.push(format!(
                "{} is not there, and {picture} was not copied",
                from.display()
            ));
            continue;
        }
        match to.symlink_metadata() {
            Ok(found) if found.file_type().is_symlink() => {
                kept.push(format!("{} is a link and was left as it is", to.display()));
                continue;
            }
            Ok(_) if same_file(&from, &to) => {
                kept.push(format!(
                    "{} is the PoC's own file and was left as it is",
                    to.display()
                ));
                continue;
            }
            Ok(found) if !found.is_file() => {
                kept.push(format!("{} is not a file and was kept", to.display()));
                continue;
            }
            Ok(_) if !replace => {
                kept.push(format!("{} is already there and was kept", to.display()));
                continue;
            }
            _ => {}
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|error| failed(parent, error))?;
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let staged = to.with_file_name(format!(".{name}.jukelet-{}", std::process::id()));
        let _ = std::fs::remove_file(&staged);
        let copied = std::fs::copy(&from, &staged)
            .and_then(|_| std::fs::rename(&staged, &to))
            .map_err(|error| failed(&to, error));
        if copied.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        copied?;
    }
    Ok(kept)
}

/// Whether two paths lead to one file, by any links on the way.
fn same_file(one: &Path, other: &Path) -> bool {
    match (std::fs::canonicalize(one), std::fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}
