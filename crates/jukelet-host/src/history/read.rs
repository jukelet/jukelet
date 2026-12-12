//! Reading a profile's history through the storage port: the plays of its journal, each start paired with its end by
//! their session, so that every host reads it alike, the browser's demo from memory too.
//!
//! A start's end comes later in the journal, after the starts of other sessions of the profile on other speakers. A
//! start without its end, as after a power cut, has lost it once the journal has a later start on the same speaker,
//! where one session plays at a time; the reading looks no further for it then. Since one answer runs on the node's
//! thread, where a press waits for it, it reads a bounded number of entries for starts and for ends, however long the
//! history is and wherever the period asked for begins in it; a period that begins on a date begins to read where the
//! day index ([`super::fold`]) says its plays can begin.

use jukelet_api::history::{End, Origin, Play};
use jukelet_core::history::{self as recorded, Entry, What};
use jukelet_core::storage::{Store, StoreError};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, RecordId};
use std::collections::BTreeMap;

/// How many plays one answer gives at most.
pub(crate) const PLAYS_AT_ONCE: usize = 100;

/// How many entries of the journal one answer reads at most for the starts of its plays. Past them it answers where
/// to read on, so that an answer holds the node's thread for a short time whatever the history and the period: the
/// position to read on from, and no play from further on.
pub(crate) const ENTRIES_AT_ONCE: u64 = 1_000;

/// How many entries past those it read for starts an answer reads at most for the ends of its plays. A play whose end
/// comes later, as one whose end was lost on a speaker the profile did not play on again, has none in the answer.
pub(crate) const ENDS_AHEAD: u64 = 500;

/// How many entries of the journal are read from the store at once.
const READ_AT_ONCE: u64 = 200;

/// The household dates a play must have started on, both ends in the period; none for any date.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Period {
    pub(crate) from: Option<Date>,
    pub(crate) to: Option<Date>,
}

/// Why two household dates as a query writes them are no period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotAPeriod<'a> {
    /// The field of this name is not a date: what it says.
    NotADate(&'static str, &'a str),
    /// `from` comes after `to`.
    Reversed { from: &'a str, to: &'a str },
}

impl Period {
    /// The period between two household dates as a query writes them (`2026-12-03`), either left out.
    pub(crate) fn of<'a>(
        from: Option<&'a str>,
        to: Option<&'a str>,
    ) -> Result<Self, NotAPeriod<'a>> {
        let date = |name, written: Option<&'a str>| match written {
            None => Ok(None),
            Some(written) => (written.parse())
                .map(Some)
                .map_err(|()| NotAPeriod::NotADate(name, written)),
        };
        let period = Self {
            from: date("from", from)?,
            to: date("to", to)?,
        };
        match (period.from, period.to, from, to) {
            (Some(first), Some(last), Some(from), Some(to)) if last < first => {
                Err(NotAPeriod::Reversed { from, to })
            }
            _ => Ok(period),
        }
    }

    /// Whether the period is of every date.
    pub(crate) fn every(&self) -> bool {
        self.from.is_none() && self.to.is_none()
    }

    /// Whether a play that started on `date` is in the period: any play for a period of every date; otherwise one
    /// whose date is in it, and never one without a date it can read.
    pub(crate) fn holds(&self, date: Option<&Date>) -> bool {
        if self.every() {
            return true;
        }
        let Some(date) = date else {
            return false;
        };
        self.from.is_none_or(|from| from <= *date) && self.to.is_none_or(|to| *date <= to)
    }
}

/// What a reading found.
#[derive(Debug, Default)]
pub(crate) struct Plays {
    pub(crate) plays: Vec<Play>,
    /// The position to read on after, where the history may have more.
    pub(crate) more_after: Option<u64>,
    /// How many plays without a date were left out of the period.
    pub(crate) undated: u64,
    /// The entries that could not be read, by their position, with why, for the node's log.
    pub(crate) unreadable: Vec<(u64, String)>,
}

/// Where a reading is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// For the starts of plays, with how many entries it has read for them.
    Starts(u64),
    /// Past the last of those, only for the ends of the plays found, with how many entries it has read for them.
    Ends(u64),
}

/// The plays of `profile` in `period` whose start comes after the position `after`, oldest first: at most
/// [`PLAYS_AT_ONCE`], of at most [`ENTRIES_AT_ONCE`] entries, with their ends of at most [`ENDS_AHEAD`] entries
/// further. `utc` writes a time of the time service as the API writes it.
pub(crate) fn plays(
    store: &dyn Store,
    profile: &ConfigKey,
    period: Period,
    after: Option<u64>,
    utc: impl Fn(u64) -> String,
) -> Result<Plays, StoreError> {
    let journal = recorded::journal(profile);
    let mut found = Plays::default();
    // The plays given whose end has not been read yet, by their session.
    let mut open: BTreeMap<RecordId, usize> = BTreeMap::new();
    let mut from = after.map_or(1, |after| after.saturating_add(1));
    // A period that begins on a date begins where the day index says its plays can begin, which finds what a reading
    // from the journal's first entry finds, with fewer entries read.
    if let Some(first) = period.from
        && let Some(begins) = super::fold::first_position(store, profile, first, after)?
    {
        from = from.max(begins);
    }
    let mut reading = Reading::Starts(0);
    'reading: loop {
        let left = match reading {
            Reading::Starts(read) => ENTRIES_AT_ONCE - read,
            Reading::Ends(read) => ENDS_AHEAD - read,
        };
        let limit = READ_AT_ONCE.min(left);
        let read = store.read(&journal, from, usize::try_from(limit).unwrap_or(usize::MAX))?;
        for stored in &read {
            from = stored.position.saturating_add(1);
            reading = match reading {
                Reading::Starts(read) => Reading::Starts(read + 1),
                Reading::Ends(read) => Reading::Ends(read + 1),
            };
            match serde_json::from_slice::<Entry>(&stored.entry) {
                Err(error) => found.unreadable.push((stored.position, error.to_string())),
                Ok(entry) => take(
                    &mut found,
                    &mut open,
                    entry,
                    stored.position,
                    reading,
                    period,
                    &utc,
                ),
            }
            if let Reading::Starts(read) = reading
                && (found.plays.len() == PLAYS_AT_ONCE || read == ENTRIES_AT_ONCE)
            {
                found.more_after = Some(stored.position);
                reading = Reading::Ends(0);
            }
            // An answer reads on only for the ends of its plays, and only so far.
            if let Reading::Ends(read) = reading
                && (open.is_empty() || read == ENDS_AHEAD)
            {
                break 'reading;
            }
        }
        if (read.len() as u64) < limit {
            break;
        }
    }
    // An answer that stopped at the history's last entry leaves nothing to read on for.
    if let Some(more_after) = found.more_after
        && more_after >= store.last(&journal)?
    {
        found.more_after = None;
    }
    Ok(found)
}

/// Takes the entry at `position` into what the reading found.
fn take(
    found: &mut Plays,
    open: &mut BTreeMap<RecordId, usize>,
    entry: Entry,
    position: u64,
    reading: Reading,
    period: Period,
    utc: &impl Fn(u64) -> String,
) {
    match entry.what {
        What::Started {
            item,
            title,
            output,
            station,
            origin,
            date,
            ..
        } => {
            // One session plays on a speaker at a time: one still open there has lost its end.
            open.retain(|_, index| found.plays[*index].output != output);
            // Past the starts it reads for, a start only says that an end was lost.
            if matches!(reading, Reading::Ends(_)) {
                return;
            }
            let dated = date.as_deref().and_then(|date| date.parse::<Date>().ok());
            if !period.holds(dated.as_ref()) {
                if dated.is_none() {
                    found.undated += 1;
                }
                return;
            }
            open.insert(entry.session, found.plays.len());
            found.plays.push(Play {
                position,
                session: entry.session.to_string(),
                item,
                title,
                output,
                station,
                origin: match origin {
                    recorded::Origin::Device => Origin::Device,
                    recorded::Origin::Remote => Origin::Remote,
                    recorded::Origin::Rule(rule) => Origin::Rule { rule },
                    recorded::Origin::Queue => Origin::Queue,
                },
                started: entry.at.map(utc),
                confidence: entry.confidence.map(confidence),
                date,
                end: None,
            });
        }
        What::Ended { heard_ms, finished } => {
            if let Some(index) = open.remove(&entry.session) {
                found.plays[index].end = Some(End {
                    at: entry.at.map(utc),
                    heard_ms,
                    finished,
                });
            }
        }
    }
}

fn confidence(confidence: jukelet_core::time::Confidence) -> jukelet_api::rules::Confidence {
    match confidence {
        jukelet_core::time::Confidence::Trusted => jukelet_api::rules::Confidence::Trusted,
        jukelet_core::time::Confidence::Uncertain => jukelet_api::rules::Confidence::Uncertain,
    }
}
