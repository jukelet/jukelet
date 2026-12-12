//! Keeping each profile's history only as long as the household says, and deleting it when a person asks (ADR 0017,
//! F-STAT-5, NF-PRIV-1), through the storage port, so that every host keeps it alike.
//!
//! A journal of history grows at its end, and its starts come in the order they were heard, with dates that need not
//! grow with them: a clock corrected backwards, or plays from before the node read a clock, which have none. Trimming
//! erases the journal's beginning up to the first play it keeps: the first dated within the period kept, whatever the
//! time's confidence, with the plays without a date just before it. A play dated after the present date, noted while
//! the clock was ahead, goes with the next play dated by then, so that it does not keep the plays after it; it is
//! never erased as old, and where a step reads no such play after it, the trim stops at it until its date is past. An
//! end after the first play kept whose start went stays until a later trim, and a reader passes it over.
//!
//! A trim begins at the first tick at which the node knows the household date, and again at each tick whose date is
//! another. A clock that jumps ahead would have one trim erase every play older than the wrong date, so a date more
//! than a day past the last trim's, beyond the days the node ran since, is used only once the node has run with a
//! trusted time that moves on for [`DATE_CONFIRMED_AFTER`], counted across starts and across the step forward with
//! which a time that was uncertain becomes trusted. A trusted time that steps forward begins the count again, and so
//! do a synchronised clock behind the node's time and a trusted date earlier than the latest one counted, which is
//! how a wrong clock put right looks.
//! A store keeps the last trim's date ([`TRIMMED`]) for the next start, and the running time counted ([`WAITING_KEY`]),
//! written every [`WAITING_KEPT_EVERY`] and when the node stops, so that a node switched off every night, or used at
//! weekends only, confirms the date over some days. The first trim of a store, which has no date kept, is not held
//! back.
//!
//! Both run on the node's thread, where a press waits for them, so each reads and erases a bounded part of a journal
//! at a time: trimming goes on at the next step, a deletion at the next call.

use super::read::{ENDS_AHEAD, ENTRIES_AT_ONCE, Period};
use jukelet_core::history::{self as recorded, Entry, What};
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, RecordId};
use std::collections::BTreeSet;
use std::time::Duration;

/// The collection that says a purge is owed: a record [`PURGE_KEY`] while one is. The batch of each deletion a person
/// asked for writes it, and a purge that is done takes it away (ADR 0040).
pub(crate) const PURGE_OWED: &str = "purge-owed";
pub(crate) const PURGE_KEY: &str = "history";

/// The record of [`PURGE_OWED`] that is there while a purge is under way, written before it begins and taken away once
/// it returns: one that a start finds says that a purge stopped before it ended, as when the system stopped the node
/// for want of memory, or the power was cut.
pub(crate) const PURGE_UNFINISHED: &str = "unfinished";

/// How many records of [`recorded::PROFILES`] are read at once.
const PROFILES_AT_ONCE: usize = 500;

/// The collection that keeps the household date of the last trim that began, under the key [`TRIMMED_KEY`].
pub(crate) const TRIMMED: &str = "history-trimmed";
pub(crate) const TRIMMED_KEY: &str = "date";

/// The record of [`TRIMMED`] that keeps a date that jumped ahead, while the node waits to confirm it, with the running
/// time counted towards it: `<date> <seconds>`. None while the node waits for no date, or has counted too little of
/// one to keep.
pub(crate) const WAITING_KEY: &str = "waiting";

/// How long the node must run with a trusted time that moves on, past a date that jumped ahead, before a trim uses it:
/// a day of running, counted across starts, so that a time server that is wrong for hours erases nothing. A node that
/// was off for longer trims a day after it starts, or over some days of running for some hours each.
pub(crate) const DATE_CONFIRMED_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// How much running time goes by between two looks at whether the time moved on with it while the node waits for a
/// date: the time is read every few seconds, so a shorter look could not tell a time held from one read late.
pub(crate) const WAITING_LOOKS_EVERY: Duration = Duration::from_secs(10 * 60);

/// How often the running time counted towards a date that jumped ahead is written to the store, besides when the node
/// stops: a power cut loses less than this of it. One write an hour stays within the budget of writes to the medium.
pub(crate) const WAITING_KEPT_EVERY: Duration = Duration::from_secs(60 * 60);

/// How much less than the running time a trusted time may move on in [`WAITING_LOOKS_EVERY`] and still count: the
/// corrections of a clock that is synchronised, and the time between two readings of it.
pub(crate) const DATE_DRIFT_MS: u64 = 60_000;

/// How long no key moved and nothing sounded before the node purges: a purge holds the node's thread for a time that
/// grows with the database, so it waits for the node to be idle.
pub(crate) const QUIET_BEFORE_PURGE: Duration = Duration::from_secs(30);

/// How long after a purge that was held, or failed, the node tries again: not at once, as a held purge may have
/// written the whole database again.
pub(crate) const PURGE_AGAIN: Duration = Duration::from_secs(60 * 60);

/// The largest database the node purges while it runs, in bytes: a larger one is purged at the next start, before the
/// node takes presses, as a purge takes about the database's size in memory and a time that grows with it. A first
/// figure, until it is measured on a Raspberry Pi.
pub(crate) const PURGE_WHILE_RUNNING: u64 = 256 * 1024 * 1024;

/// What the node keeps of trimming and purging history between its steps.
#[derive(Debug, Default)]
pub(crate) struct Keeping {
    /// The household date of the last trim that began, and the time the node had run then: from the store at the
    /// start, with no time run; none before the first trim of the store.
    pub(crate) trimmed_on: Option<(Date, Duration)>,
    /// Whether a trim began in this run.
    pub(crate) trimmed_in_this_run: bool,
    /// A date that jumped ahead, while the clock confirms it.
    pub(crate) waiting: Option<Waiting>,
    /// Whether the last reading of the clock was synchronised and more than [`DATE_DRIFT_MS`] behind the node's
    /// trusted time, which the node then holds: the date it counted towards was wrong.
    pub(crate) held_back: bool,
    /// The trim under way: its present date, the first household date it keeps so far, and the profiles whose
    /// histories it has yet to trim, the one in hand last.
    pub(crate) trimming: Option<(Date, Date, Vec<ConfigKey>)>,
    /// What the trim under way erased so far, in entries.
    pub(crate) trimmed: u64,
    /// The purge owed, if one is.
    pub(crate) owed: Option<Owed>,
    /// The time the node had run when a key last moved.
    pub(crate) key_moved_at: Duration,
    /// The deletion that a further part may go on from without a new entry in the audit trail: the last one the node
    /// made in this run, if it answered that more may follow.
    pub(crate) deleting: Option<Deleting>,
}

/// A household date that jumped ahead of the last trim's, while the node counts the running time in which its time is
/// trusted and moves on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Waiting {
    /// The latest household date of a trusted time that counted; a trusted date earlier than it begins the count again.
    pub(crate) date: Date,
    /// The running time counted, in earlier runs among it.
    pub(crate) counted: Duration,
    /// Where the stretch not looked at yet began: the node's running time, its time then, and whether that time was
    /// trusted. None for a record the start read, until the first tick of the run that waits.
    pub(crate) from: Option<(Duration, u64, bool)>,
    /// The running time counted that the store keeps: none when it keeps none.
    pub(crate) kept: Option<Duration>,
    /// The node's running time when it last tried to write the record, or when it began to wait in this run.
    pub(crate) tried: Duration,
}

impl Waiting {
    /// What the store keeps of a date waited for: `<date> <seconds counted>`.
    pub(crate) fn record(date: Date, counted: Duration) -> Vec<u8> {
        format!("{date} {}", counted.as_secs()).into_bytes()
    }

    /// The date and the running time counted that a record of [`WAITING_KEY`] keeps; none for one that says neither.
    pub(crate) fn read(record: &[u8]) -> Option<(Date, Duration)> {
        let (date, seconds) = std::str::from_utf8(record).ok()?.split_once(' ')?;
        Some((
            date.parse().ok()?,
            Duration::from_secs(seconds.parse().ok()?),
        ))
    }
}

/// A deletion of history that the audit trail has, and that a further part goes on from: who asked for it, what it
/// deletes, the position the node answered to go on after, and when, in the node's running time. A part that asks for
/// anything else, or more than [`GOES_ON_WITHIN`] later, is audited anew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Deleting {
    pub(crate) caller: crate::caller::Caller,
    pub(crate) profile: ConfigKey,
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    pub(crate) after: u64,
    pub(crate) answered: Duration,
}

/// How long after a part of a deletion the next part may go on from it without an entry of its own in the audit trail.
/// A client asks for the parts one after another; a part asked later is audited anew, so that a deletion left half-way
/// and taken up hours later is said again, with what was recorded since.
pub(crate) const GOES_ON_WITHIN: Duration = Duration::from_secs(60);

/// A purge that the node owes.
#[derive(Debug, Default)]
pub(crate) struct Owed {
    /// The time the node must have run before it tries, and why, as `node.overview` says it.
    pub(crate) not_before: Duration,
    pub(crate) delayed: Option<String>,
    /// The database's size in MiB, once it was too large for a purge while the node runs.
    pub(crate) large: Option<u64>,
    /// What the log was told once: that a purge was held, and that one failed.
    pub(crate) held_said: bool,
    pub(crate) failed_said: bool,
}

impl Owed {
    /// What the purge waits for now, as `node.overview` says it: the node's time of running is `running`.
    pub(crate) fn waiting(&self, running: Duration) -> String {
        match (&self.delayed, self.large) {
            (Some(delayed), _) if running < self.not_before => delayed.clone(),
            (_, Some(large)) => format!(
                "the next start, as the state database is {large} MiB, larger than the node purges while it runs"
            ),
            _ => "nothing playing and no key pressed for 30 s".into(),
        }
    }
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

/// One step of trimming the history of `profile` to the plays that started on `first_kept` or later, on the household
/// date `today`: it reads at most [`ENTRIES_AT_ONCE`] entries from the journal's beginning and erases those before the
/// first play it keeps.
///
/// A play without a date, noted before the node read its clock, goes with the next play that has one: it is kept where
/// that play is, and where no play with a date follows it in the journal. So does a play dated after `today`, noted
/// while the clock was ahead. Where the entries read end in such plays and the journal goes on, the step erases up to
/// them, and the next step, which reads from them, decides. Where all it reads is such plays, with the journal going
/// on, those without a date go as old, so that the trim goes on; a node reads its clock as it starts, so that a
/// thousand entries without a date do not come one after another. A play dated ahead never goes as old: the trim stops
/// at the first one, which it keeps, and the plays after it, until its date is past and it is judged by it.
///
/// `configured` says whether the configuration has the profile; a journal left empty of a profile it does not have
/// takes the record naming it away too.
pub(crate) fn trim(
    store: &dyn Store,
    profile: &ConfigKey,
    first_kept: Date,
    today: Date,
    configured: bool,
) -> Result<Trimmed, StoreError> {
    let journal = recorded::journal(profile);
    let entries = store.read(&journal, 0, ENTRIES_AT_ONCE as usize)?;
    let Some(first) = entries.first() else {
        return Ok(gone(profile, configured));
    };
    // The position and the day of each start read; an end, or an entry that cannot be read, is none.
    let days: Vec<(u64, Day)> = (entries.iter())
        .filter_map(
            |entry| match serde_json::from_slice::<Entry>(&entry.entry) {
                Ok(Entry {
                    what: What::Started { date, .. },
                    ..
                }) => Some((
                    entry.position,
                    match date.and_then(|date| date.parse::<Date>().ok()) {
                        None => Day::Undated,
                        Some(date) if date > today => Day::Ahead,
                        Some(date) => Day::On(date),
                    },
                )),
                _ => None,
            },
        )
        .collect();
    // The plays that decide: those dated by today. The others go with the next of them.
    let starts: Vec<(u64, Option<Date>)> = (days.iter())
        .map(|(position, day)| match day {
            Day::On(date) => (*position, Some(*date)),
            Day::Undated | Day::Ahead => (*position, None),
        })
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
    // Where nothing read decides, with the journal going on: the first play dated ahead, which is not taken as old. A
    // play dated ahead that a play dated by today follows goes with that play, as old as it is.
    let dated = starts.iter().any(|(_, date)| date.is_some());
    let ahead = (days.iter())
        .find(|(_, day)| *day == Day::Ahead)
        .map(|(position, _)| *position)
        .filter(|_| !dated);
    let before = match (kept, undecided) {
        (Some(kept), _) => kept,
        (None, Some((undecided, _))) => *undecided,
        (None, None) => ahead
            .unwrap_or_else(|| (entries.last()).map_or(first.position, |last| last.position + 1)),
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
    // A trim that stops at a play dated ahead waits for its date to be past.
    let stopped = kept.is_none() && undecided.is_none() && ahead.is_some();
    trimmed.done = kept.is_some() || to_end || stopped;
    // Only a journal the erasure leaves empty takes the record naming the profile away: a profile no longer named is
    // trimmed no more.
    let emptied = to_end && (entries.last()).is_some_and(|last| before > last.position);
    if emptied {
        let left = gone(profile, configured);
        trimmed.writes.extend(left.writes);
        trimmed.gone = left.gone;
    }
    Ok(trimmed)
}

/// The day a play started on, as a trim judges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    /// Noted before the node read its clock.
    Undated,
    /// After the present date: noted while the clock was ahead.
    Ahead,
    On(Date),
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

/// One part of a deletion of a profile's history.
#[derive(Debug, Default)]
pub(crate) struct Deletion {
    /// The erasures, and the record naming the profile taken away where the whole history is gone.
    pub(crate) writes: Vec<Write>,
    /// How many entries the erasures take away.
    pub(crate) entries: u64,
    /// The position to go on after, when the history may hold more of what is deleted.
    pub(crate) more_after: Option<u64>,
    /// Whether the history is gone whole, with the record naming the profile.
    pub(crate) gone: bool,
}

/// One part of the deletion of `profile`'s history: of the plays that started in `period`, starts and ends, or of
/// all of it for a period of every date, after the position `after` an earlier part gave. A part reads at most
/// [`ENTRIES_AT_ONCE`] entries, and for a period at most [`ENDS_AHEAD`] more for the ends of the plays it deletes. A
/// play whose end comes later keeps it, which a reader passes over. A play without a date is in no period: only the
/// deletion of every date takes it.
pub(crate) fn delete(
    store: &dyn Store,
    profile: &ConfigKey,
    period: Period,
    after: Option<u64>,
) -> Result<Deletion, StoreError> {
    let journal = recorded::journal(profile);
    if period.every() {
        // What came before an earlier part is gone already: the history is read from its beginning.
        let entries = store.read(&journal, 0, ENTRIES_AT_ONCE as usize)?;
        let entries_read = entries.len() as u64;
        let whole = entries_read < ENTRIES_AT_ONCE;
        let before = match whole {
            true => store.last(&journal)? + 1,
            false => entries.last().map_or(0, |last| last.position + 1),
        };
        let mut writes = vec![Write::Erase {
            journal,
            from: 0,
            before,
        }];
        if whole {
            writes.push(Write::Delete {
                collection: recorded::PROFILES.into(),
                key: profile.to_string(),
            });
        }
        return Ok(Deletion {
            writes,
            entries: entries_read,
            more_after: (!whole).then(|| before - 1),
            gone: whole,
        });
    }
    let from = after.map_or(0, |after| after + 1);
    let entries = store.read(&journal, from, ENTRIES_AT_ONCE as usize)?;
    let mut erased = BTreeSet::new();
    let mut open: BTreeSet<RecordId> = BTreeSet::new();
    for entry in &entries {
        let Ok(read) = serde_json::from_slice::<Entry>(&entry.entry) else {
            continue;
        };
        match read.what {
            What::Started { date, .. } => {
                let date = date.and_then(|date| date.parse::<Date>().ok());
                if period.holds(date.as_ref()) {
                    erased.insert(entry.position);
                    open.insert(read.session);
                }
            }
            What::Ended { .. } => {
                if open.remove(&read.session) {
                    erased.insert(entry.position);
                }
            }
        }
    }
    let more_after = match entries.len() as u64 == ENTRIES_AT_ONCE {
        true => entries.last().map(|last| last.position),
        false => None,
    };
    // The ends of the plays deleted that come after what was read.
    if let Some(last) = more_after {
        let ahead = store.read(&journal, last + 1, ENDS_AHEAD as usize)?;
        for entry in ahead {
            if open.is_empty() {
                break;
            }
            if let Ok(Entry {
                session,
                what: What::Ended { .. },
                ..
            }) = serde_json::from_slice::<Entry>(&entry.entry)
                && open.remove(&session)
            {
                erased.insert(entry.position);
            }
        }
    }
    Ok(Deletion {
        entries: erased.len() as u64,
        writes: ranges(&erased)
            .into_iter()
            .map(|(from, before)| Write::Erase {
                journal: journal.clone(),
                from,
                before,
            })
            .collect(),
        more_after,
        gone: false,
    })
}

/// The positions as ranges of positions that follow each other, each from its first to the one after its last.
fn ranges(positions: &BTreeSet<u64>) -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for &position in positions {
        match ranges.last_mut() {
            Some((_, before)) if *before == position => *before = position + 1,
            _ => ranges.push((position, position + 1)),
        }
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_that_follow_each_other_are_one_range() {
        let positions = BTreeSet::from([3, 4, 5, 9, 11, 12]);
        assert_eq!(ranges(&positions), [(3, 6), (9, 10), (11, 13)]);
        assert!(ranges(&BTreeSet::new()).is_empty());
    }
}
