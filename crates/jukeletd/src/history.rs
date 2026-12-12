//! `jukeletd history rebuild`: makes the totals of every profile's history (ADR 0017), its index by day and the record
//! of its fold again from the journals of a node's state folder, while no node runs on it.
//!
//! A node makes the totals as it runs, a part at a time, and goes on from where it kept them; the rebuild is for totals
//! that cannot be read, as of a form an older node did not know, and for what the node would make otherwise. It holds
//! the folder's lock ([`jukelet_host::storage::lock`]) as a restore does, so that no node writes the database
//! meanwhile, and makes each profile's in one batch: one that fails changes nothing, and one made again gives the same.

use crate::run::STATE_DATABASE;
use jukelet_domain::id::ConfigKey;
use jukelet_host::history::fold::{self, Rebuild, Rebuilt};
use jukelet_host::storage::lock::{NotHeld, hold};
use jukelet_host::storage::{Snapshot, SqliteStore};
use std::path::Path;
use std::time::SystemTime;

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
    let present = fold::present(SystemTime::now());
    let mut said = Vec::new();
    for profile in profiles {
        let cannot = |said: &[String], why: String| {
            let done = match said.is_empty() {
                true => String::new(),
                false => format!("{} Then ", said.join(" ")),
            };
            format!("{done}the totals of {profile} cannot be made again: {why}")
        };
        let rebuilt = fold::rebuild(&mut store, &profile, present)
            .map_err(|error| cannot(&said, format!("{error}; they are as they were")))?;
        said.push(match rebuilt {
            Rebuild::Made(rebuilt) => told(&profile, &rebuilt),
            Rebuild::Empty => {
                format!("The history of {profile} holds nothing: there are no totals to make.")
            }
            Rebuild::Behind(earliest) => {
                return Err(cannot(
                    &said,
                    format!(
                        "the clock of this machine is before every play of its history, the earliest of them dated \
                         {earliest}, so no play would count; they are as they were. Set the clock right, then \
                         rebuild again"
                    ),
                ));
            }
        });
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
        None => format!(
            "The history of {profile}, of {entries}, has no play with a date: no totals were made"
        ),
    };
    if let (Some(first), Some(last)) = (rebuilt.kept.first(), rebuilt.kept.last()) {
        let span = match (rebuilt.kept.len(), rebuilt.from.is_some()) {
            (1, true) => format!("{first}, before it,"),
            (1, false) => first.clone(),
            (count, true) => format!("{count} days before it, {first} to {last},"),
            (count, false) => format!("{count} days, {first} to {last},"),
        };
        line.push_str(&format!(
            "; those of {span} were kept as they were, as the history may no longer hold all their plays"
        ));
    }
    if !rebuilt.unheld.is_empty() {
        line.push_str(&format!(
            "; those of {}, of which the history holds no play, were kept as they were",
            listed(&rebuilt.unheld)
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

/// Days, named: at most [`NAMED`] of them, and how many more.
fn listed(days: &[String]) -> String {
    const NAMED: usize = 10;
    let named = &days[..days.len().min(NAMED)];
    let more = days.len() - named.len();
    match (named, more) {
        ([], _) => String::new(),
        ([one], 0) => one.clone(),
        ([first @ .., last], 0) => format!("{} and {last}", first.join(", ")),
        (named, more) => format!("{} and {more} more", named.join(", ")),
    }
}

fn days(count: usize) -> String {
    match count {
        1 => "1 day".to_owned(),
        count => format!("{count} days"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dates(from: u32, count: u32) -> Vec<String> {
        (from..from + count)
            .map(|day| format!("2026-10-{day:02}"))
            .collect()
    }

    /// The rebuild says which days' totals it kept as they were: those before the first date it made, as a span, and
    /// those after it that the history holds no play of, named.
    #[test]
    fn a_rebuild_says_which_days_it_kept() {
        let rebuilt = Rebuilt {
            entries: 1,
            unreadable: 2,
            present: "2026-12-13".parse().unwrap(),
            from: Some("2026-10-02".parse().unwrap()),
            made: 1,
            kept: dates(1, 1),
            unheld: dates(3, 2),
        };
        let mia = "mia".parse().unwrap();
        assert_eq!(
            told(&mia, &rebuilt),
            "The totals of mia were made again from its history of 1 entry: 1 day from 2026-10-02 on; those of \
             2026-10-01, before it, were kept as they were, as the history may no longer hold all their plays; those \
             of 2026-10-03 and 2026-10-04, of which the history holds no play, were kept as they were; 2 entries \
             could not be read and count to nothing."
        );
        let rebuilt = Rebuilt {
            from: None,
            unreadable: 0,
            made: 0,
            kept: dates(1, 12),
            unheld: Vec::new(),
            ..rebuilt
        };
        assert_eq!(
            told(&mia, &rebuilt),
            "The history of mia, of 1 entry, has no play with a date: no totals were made; those of 12 days, \
             2026-10-01 to 2026-10-12, were kept as they were, as the history may no longer hold all their plays."
        );
        assert_eq!(
            listed(&dates(1, 12)),
            "2026-10-01, 2026-10-02, 2026-10-03, 2026-10-04, 2026-10-05, 2026-10-06, 2026-10-07, 2026-10-08, \
             2026-10-09, 2026-10-10 and 2 more"
        );
        assert_eq!(
            listed(&dates(1, 3)),
            "2026-10-01, 2026-10-02 and 2026-10-03"
        );
    }
}
