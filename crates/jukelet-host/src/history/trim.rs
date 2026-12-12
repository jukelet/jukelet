//! Keeping each profile's history only as long as the household says (ADR 0017, F-STAT-5), through the storage port,
//! so that every host keeps it alike.
//!
//! A journal of history grows at its end, and its starts come in the order they were heard, with dates that need not
//! grow with them: a clock corrected backwards, or plays from before the node read a clock, which have none. Trimming
//! erases the journal's beginning up to the first play it keeps: the first dated within the period kept, whatever the
//! time's confidence, with the plays without a date just before it. An end after it whose start went stays until a
//! later trim, and a reader passes it over.
//!
//! Trimming runs on the node's thread, where a press waits for it, so each step reads and erases a bounded part of a
//! journal, and the trim goes on at the next step.

use super::read::ENTRIES_AT_ONCE;
use jukelet_core::history::{self as recorded, Entry, What};
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_core::time::Date;
use jukelet_domain::id::ConfigKey;
use std::time::Duration;

/// How many records of [`recorded::PROFILES`] are read at once.
const PROFILES_AT_ONCE: usize = 500;

/// How often, in the time the node runs, a trim begins after the one at the start.
pub(crate) const TRIM_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// What the node keeps of trimming history between its steps.
#[derive(Debug, Default)]
pub(crate) struct Keeping {
    /// The time the node had run when the last trim began; none before the first.
    pub(crate) trimmed_at: Option<Duration>,
    /// The trim under way: the first household date it keeps, and the profiles whose histories it has yet to trim,
    /// the one in hand last.
    pub(crate) trimming: Option<(Date, Vec<ConfigKey>)>,
    /// What the trim under way erased so far, in entries.
    pub(crate) trimmed: u64,
}

/// The profiles whose histories the store holds, as the recorder named them; a record whose key names no profile is
/// passed over.
pub(crate) fn profiles(store: &dyn Store) -> Result<Vec<ConfigKey>, StoreError> {
    let mut profiles = Vec::new();
    let mut from = String::new();
    loop {
        let records = store.scan(recorded::PROFILES, &from, PROFILES_AT_ONCE)?;
        let Some(last) = records.last() else {
            return Ok(profiles);
        };
        // The next scan starts just after the last key, which is the key with a byte of zero after it.
        from = format!("{}\0", last.key);
        let full = records.len() == PROFILES_AT_ONCE;
        profiles.extend((records.iter()).filter_map(|record| record.key.parse().ok()));
        if !full {
            return Ok(profiles);
        }
    }
}

/// One step of trimming a profile's history.
#[derive(Debug, Default)]
pub(crate) struct Trimmed {
    /// What to write: the erasure, and the record naming the profile taken away where the journal is left empty and
    /// the configuration has the profile no more.
    pub(crate) writes: Vec<Write>,
    /// How many entries the erasure takes away.
    pub(crate) entries: u64,
    /// Whether the journal is trimmed: a further step would erase nothing.
    pub(crate) done: bool,
    /// Whether the record naming the profile is among the writes.
    pub(crate) gone: bool,
}

/// One step of trimming the history of `profile` to the plays that started on `first_kept` or later: it reads at most
/// [`ENTRIES_AT_ONCE`] entries from the journal's beginning and erases those before the first play it keeps.
///
/// A play without a date, noted before the node read its clock, goes with the next play that has one: it is kept where
/// that play is, and where no play with a date follows it in the journal. Where the entries read end in such plays and
/// the journal goes on, the step erases up to them, and the next step, which reads from them, decides. Where all it
/// reads is plays without a date, with the journal going on, they go as old, so that the trim goes on; a node reads its
/// clock as it starts, so that a thousand entries without a date do not come one after another.
///
/// `configured` says whether the configuration has the profile; a journal left empty of a profile it does not have
/// takes the record naming it away too.
pub(crate) fn trim(
    store: &dyn Store,
    profile: &ConfigKey,
    first_kept: Date,
    configured: bool,
) -> Result<Trimmed, StoreError> {
    let journal = recorded::journal(profile);
    let entries = store.read(&journal, 0, ENTRIES_AT_ONCE as usize)?;
    let Some(first) = entries.first() else {
        return Ok(gone(profile, configured));
    };
    // The position and the date of each start read; an end, or an entry that cannot be read, is none.
    let starts: Vec<(u64, Option<Date>)> = (entries.iter())
        .filter_map(
            |entry| match serde_json::from_slice::<Entry>(&entry.entry) {
                Ok(Entry {
                    what: What::Started { date, .. },
                    ..
                }) => Some((
                    entry.position,
                    date.and_then(|date| date.parse::<Date>().ok()),
                )),
                _ => None,
            },
        )
        .collect();
    let to_end = entries.len() < ENTRIES_AT_ONCE as usize;
    // The plays without a date after the last play with one read, whose fate the next play with a date decides.
    let undecided = match starts.iter().rposition(|(_, date)| date.is_some()) {
        Some(last) => starts.get(last + 1),
        None if to_end => starts.first(),
        None => None,
    };
    let kept =
        match (starts.iter()).position(|(_, date)| date.is_some_and(|date| date >= first_kept)) {
            // The plays without a date just before the first play kept go with it.
            Some(at) => {
                let run = (starts[..at].iter())
                    .rposition(|(_, date)| date.is_some())
                    .map_or(0, |last| last + 1);
                Some(starts[run].0)
            }
            None => undecided.filter(|_| to_end).map(|(position, _)| *position),
        };
    let before = match (kept, undecided) {
        (Some(kept), _) => kept,
        (None, Some((undecided, _))) => *undecided,
        (None, None) => entries
            .last()
            .map_or(first.position, |last| last.position + 1),
    };
    let mut trimmed = match before > first.position {
        true => Trimmed {
            writes: vec![Write::Erase {
                journal,
                from: first.position,
                before,
            }],
            entries: (entries.iter())
                .filter(|entry| entry.position < before)
                .count() as u64,
            ..Trimmed::default()
        },
        false => Trimmed::default(),
    };
    trimmed.done = kept.is_some() || to_end;
    if kept.is_none() && to_end {
        let left = gone(profile, configured);
        trimmed.writes.extend(left.writes);
        trimmed.gone = left.gone;
    }
    Ok(trimmed)
}

/// A step of trimming an empty journal: the record naming the profile goes where the configuration has it no more.
fn gone(profile: &ConfigKey, configured: bool) -> Trimmed {
    Trimmed {
        writes: match configured {
            true => Vec::new(),
            false => vec![Write::Delete {
                collection: recorded::PROFILES.into(),
                key: profile.to_string(),
            }],
        },
        entries: 0,
        done: true,
        gone: !configured,
    }
}
