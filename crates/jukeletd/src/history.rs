//! `jukeletd history rebuild`: makes the totals of every profile's history (ADR 0017), its index by day and the record
//! of its fold again from the journals of a node's state folder, while no node runs on it.
//!
//! A node makes the totals as it runs, a part at a time, and goes on from where it kept them; the rebuild is for totals
//! that cannot be read, as of a form an older node did not know, and for what the node would make otherwise. It holds
//! the folder's lock ([`jukelet_host::storage::lock`]) as a restore does, so that no node writes the database
//! meanwhile, and makes each profile's in one batch: one that fails changes nothing, and one made again gives the same.

use crate::run::STATE_DATABASE;
use jukelet_domain::id::ConfigKey;
use jukelet_host::history::fold::{self, Rebuilt};
use jukelet_host::storage::lock::{NotHeld, hold};
use jukelet_host::storage::{Snapshot, SqliteStore};
use std::path::Path;

/// Makes the totals of the histories in the state folder `state` again: the lines that tell the person who asked
/// what was made, one a profile.
pub fn rebuild(state: &Path) -> Result<Vec<String>, String> {
    if !state.is_dir() {
        return Err(format!(
            "'{}' is no folder: give the node's state folder",
            state.display()
        ));
    }
    // Held until the end, so that no node starts on the database being written.
    let _held = match hold(state) {
        Ok(held) => held,
        Err(NotHeld::Taken) => {
            return Err(format!(
                "the state folder '{}' is held by another program: a node that runs on it, or a restore of it; \
                 stop the node first, as its totals are made again only while none runs",
                state.display()
            ));
        }
        Err(NotHeld::CannotLock(error)) => {
            return Err(format!(
                "the state folder '{}' cannot be locked here ({error}), so whether a node runs on it cannot be told; \
                 nothing is made",
                state.display()
            ));
        }
        Err(NotHeld::Failed(reason)) => return Err(reason),
    };
    let database = state.join(STATE_DATABASE);
    if !database.is_file() {
        return Err(format!(
            "'{}' has no state database: there is no history to make totals of",
            state.display()
        ));
    }
    let cannot = |error: &dyn std::fmt::Display| {
        format!(
            "the state database '{}' cannot be read: {error}",
            database.display()
        )
    };
    let profiles: Vec<ConfigKey> = (Snapshot::open(&database).and_then(|read| read.journals()))
        .map_err(|error| cannot(&error))?
        .into_iter()
        .filter_map(|(journal, _)| journal.strip_prefix("history/")?.parse().ok())
        .collect();
    if profiles.is_empty() {
        return Ok(vec![format!(
            "The state database of '{}' has no history: there are no totals to make.",
            state.display()
        )]);
    }
    let mut store = SqliteStore::open(&database).map_err(|error| cannot(&error))?;
    let mut said = Vec::new();
    for profile in profiles {
        let rebuilt = fold::rebuild(&mut store, &profile).map_err(|error| {
            let done = match said.is_empty() {
                true => String::new(),
                false => format!("{} Then ", said.join(" ")),
            };
            format!(
                "{done}the totals of {profile} cannot be made again: {error}; they are as they were"
            )
        })?;
        said.push(told(&profile, &rebuilt));
    }
    Ok(said)
}

/// What a rebuild of the totals of `profile` did, in words.
fn told(profile: &ConfigKey, rebuilt: &Rebuilt) -> String {
    let entries = match rebuilt.entries {
        1 => "1 entry".to_owned(),
        entries => format!("{entries} entries"),
    };
    let mut line = match rebuilt.from {
        Some(from) => format!(
            "The totals of {profile} were made again from its history of {entries}: {} from {from} on",
            days(rebuilt.made)
        ),
        None => format!("The history of {profile}, of {entries}, has no play with a date"),
    };
    if rebuilt.kept > 0 {
        let before = if rebuilt.from.is_some() {
            " before"
        } else {
            ""
        };
        line.push_str(&format!(
            "; those of {}{before} were kept as they were",
            days(rebuilt.kept)
        ));
    }
    if rebuilt.unreadable > 0 {
        line.push_str(&format!(
            "; {} could not be read and count to nothing",
            match rebuilt.unreadable {
                1 => "1 entry".to_owned(),
                entries => format!("{entries} entries"),
            }
        ));
    }
    line.push('.');
    line
}

fn days(count: usize) -> String {
    match count {
        1 => "1 day".to_owned(),
        count => format!("{count} days"),
    }
}
