//! Reading a profile's history through the storage port: the plays of its journal, each start paired with its end by
//! their session, so that every host reads it alike, the browser's demo from memory too.
//!
//! A start's end comes later in the journal, after the starts of other sessions of the profile on other speakers. A
//! start without its end, as after a power cut, has lost it once the journal has a later start on the same speaker,
//! where one session plays at a time; the reading looks no further for it then. Since one answer runs on the node's
//! thread, where a press waits for it, it reads a bounded number of entries for starts and for ends, however long the
//! history is and wherever the period asked for begins in it; a period that begins on a date begins to read where the
//! day index ([`super::fold`]) says its plays can begin.
//!
//! The statistics of a period are read from the totals the fold keeps, a record a profile and household date, not
//! from the plays: a period of a year reads at most a record a day.

use jukelet_api::history::RankBy;
use jukelet_api::history::{End, Origin, Play};
use jukelet_core::history::{self as recorded, Count, Day, Entry, TOTALS_VERSION, What};
use jukelet_core::storage::{Store, StoreError};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, ItemId, RecordId};
use serde::Deserialize;
use serde::de::DeserializeOwned;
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

/// How many household dates a period of `statistics.listening` has at most: a year, a leap year's too.
pub(crate) const DAYS_AT_ONCE: i32 = 366;

/// How many household dates a period of `statistics.top` has at most: a month. It reads each day's whole record, some
/// 20 KB for a day that names the most a day names, and its answer needs every day of the period, so that its period,
/// not a budget, bounds what it reads.
pub(crate) const TOP_DAYS_AT_ONCE: i32 = 31;

/// How many bytes of records of totals an answer of `statistics.listening` reads at most, past which it answers the
/// days it read and where to go on: an answer runs on the node's thread, where a press waits for it. A year of days of
/// a few kilobytes each is one answer; a year of the largest records takes some seven.
pub(crate) const LISTENING_BYTES_AT_ONCE: usize = 1_024 * 1_024;

/// How many records of totals are read from the store at once: a day's is up to some 20 KB.
const TOTALS_READ_AT_ONCE: usize = 16;

/// A record of a day's totals as far as a chart of listening needs it: the fields it does not name are passed over as
/// they are parsed, not kept. The day's plays in all are its fields `plays` and `heard-ms` ([`Day::all`]).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct Listened {
    version: u32,
    #[serde(default)]
    plays: u64,
    #[serde(default)]
    heard_ms: u64,
}

impl Listened {
    /// The day's plays in all.
    pub(crate) fn all(&self) -> Count {
        Count {
            plays: self.plays,
            heard_ms: self.heard_ms,
        }
    }
}

/// What a record of totals says of its form.
pub(crate) trait Versioned {
    fn version(&self) -> u32;
}

impl Versioned for Listened {
    fn version(&self) -> u32 {
        self.version
    }
}

impl Versioned for Day {
    fn version(&self) -> u32 {
        self.version
    }
}

/// What a reading of totals found.
#[derive(Debug)]
pub(crate) struct Totals<T> {
    /// The records of the dates that have them, oldest first.
    pub(crate) found: Vec<(Date, T)>,
    /// The dates whose records could not be read or are of a form this node does not know.
    pub(crate) unreadable: Vec<Date>,
    /// The last date read, where the reading stopped at its budget of bytes before the period's last date: the dates
    /// up to it are read whole.
    pub(crate) stopped_at: Option<Date>,
}

/// The totals of `profile` on the dates from `first` to `last`, read as `T`, of at most `budget` bytes of records but
/// at least one record.
pub(crate) fn totals<T: DeserializeOwned + Versioned>(
    store: &dyn Store,
    profile: &ConfigKey,
    first: Date,
    last: Date,
    budget: usize,
) -> Result<Totals<T>, StoreError> {
    let collection = super::fold::totals(profile);
    let mut read = Totals {
        found: Vec::new(),
        unreadable: Vec::new(),
        stopped_at: None,
    };
    let mut bytes = 0_usize;
    let mut next = first.to_string();
    loop {
        let piece = store.scan(&collection, &next, TOTALS_READ_AT_ONCE)?;
        let full = piece.len() == TOTALS_READ_AT_ONCE;
        for record in piece {
            next = format!("{}\0", record.key);
            // The keys are dates as ISO 8601 writes them, which sort as the dates do.
            let Ok(date) = record.key.parse::<Date>() else {
                continue;
            };
            if date > last {
                return Ok(read);
            }
            match serde_json::from_slice::<T>(&record.value) {
                Ok(day) if day.version() <= TOTALS_VERSION => read.found.push((date, day)),
                _ => read.unreadable.push(date),
            }
            bytes = bytes.saturating_add(record.key.len() + record.value.len());
            if bytes >= budget && date < last {
                read.stopped_at = Some(date);
                return Ok(read);
            }
        }
        if !full {
            return Ok(read);
        }
    }
}

/// What the totals of a period count, summed over its days.
#[derive(Debug, Default)]
pub(crate) struct Summed {
    pub(crate) all: Count,
    pub(crate) items: BTreeMap<ItemId, Count>,
    pub(crate) artists: BTreeMap<ItemId, Count>,
    pub(crate) series: BTreeMap<ConfigKey, Count>,
    pub(crate) other_items: Count,
    pub(crate) other_artists: Count,
    pub(crate) other_series: Count,
}

/// Adds `more` to `count`.
fn add(count: &mut Count, more: Count) {
    count.plays = count.plays.saturating_add(more.plays);
    count.heard_ms = count.heard_ms.saturating_add(more.heard_ms);
}

impl Summed {
    /// The sum of the totals of `days`.
    pub(crate) fn of<'a>(days: impl IntoIterator<Item = &'a Day>) -> Self {
        let mut summed = Self::default();
        for day in days {
            add(&mut summed.all, day.all);
            for (item, count) in &day.items {
                add(summed.items.entry(*item).or_default(), *count);
            }
            for (artist, count) in &day.artists {
                add(summed.artists.entry(*artist).or_default(), *count);
            }
            for (series, count) in &day.series {
                add(summed.series.entry(series.clone()).or_default(), *count);
            }
            add(&mut summed.other_items, day.other.items);
            add(&mut summed.other_artists, day.other.artists);
            add(&mut summed.other_series, day.other.series);
        }
        summed
    }
}

/// The `limit` rows of `counts` that rank first `by` plays or time heard, the other of the two and then the key
/// deciding a tie, and the sum of the rows past them.
pub(crate) fn rank<K: Ord>(
    counts: BTreeMap<K, Count>,
    limit: usize,
    by: RankBy,
) -> (Vec<(K, Count)>, Count) {
    let mut rows: Vec<(K, Count)> = counts.into_iter().collect();
    let order = |count: &Count| match by {
        RankBy::Plays => (count.plays, count.heard_ms),
        RankBy::Heard => (count.heard_ms, count.plays),
    };
    // A stable sort keeps the order of the keys among rows that tie.
    rows.sort_by_key(|(_, count)| std::cmp::Reverse(order(count)));
    let mut rest = Count::default();
    for (_, count) in rows.iter().skip(limit) {
        add(&mut rest, *count);
    }
    rows.truncate(limit);
    (rows, rest)
}

/// The household date of the oldest play that `profile`'s history keeps: that of the first start with a date among
/// its first [`ENTRIES_AT_ONCE`] entries, which a trim leaves at the journal's beginning; none where they hold none.
pub(crate) fn oldest_play(
    store: &dyn Store,
    profile: &ConfigKey,
) -> Result<Option<Date>, StoreError> {
    let journal = recorded::journal(profile);
    let mut from = 1;
    let mut read = 0;
    while read < ENTRIES_AT_ONCE {
        let entries = store.read(&journal, from, READ_AT_ONCE as usize)?;
        for stored in &entries {
            from = stored.position.saturating_add(1);
            if let Ok(Entry {
                what: What::Started {
                    date: Some(date), ..
                },
                ..
            }) = serde_json::from_slice::<Entry>(&stored.entry)
                && let Ok(date) = date.parse()
            {
                return Ok(Some(date));
            }
        }
        if (entries.len() as u64) < READ_AT_ONCE {
            return Ok(None);
        }
        read += READ_AT_ONCE;
    }
    Ok(None)
}

/// The oldest household date with totals of `profile`.
pub(crate) fn oldest_totals(
    store: &dyn Store,
    profile: &ConfigKey,
) -> Result<Option<Date>, StoreError> {
    let collection = super::fold::totals(profile);
    let mut next = String::new();
    loop {
        let piece = store.scan(&collection, &next, TOTALS_READ_AT_ONCE)?;
        let full = piece.len() == TOTALS_READ_AT_ONCE;
        for record in piece {
            if let Ok(date) = record.key.parse() {
                return Ok(Some(date));
            }
            next = format!("{}\0", record.key);
        }
        if !full {
            return Ok(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_core::history::Other;

    fn count(plays: u64, heard_ms: u64) -> Count {
        Count { plays, heard_ms }
    }

    fn item(number: u64) -> ItemId {
        format!("itm_{number:0>26}").parse().unwrap()
    }

    /// The days' `other` is summed apart from the rows, so that the rows, what is past the limit and `other` count
    /// every play of the kind.
    #[test]
    fn a_ranking_keeps_what_the_days_did_not_name_apart() {
        let one = Day {
            all: count(4, 40),
            items: [(item(1), count(1, 10)), (item(2), count(2, 20))].into(),
            other: Other {
                items: count(1, 10),
                ..Other::default()
            },
            ..Day::default()
        };
        let two = Day {
            all: count(2, 25),
            items: [(item(2), count(1, 5)), (item(3), count(1, 20))].into(),
            ..Day::default()
        };
        let summed = Summed::of([&one, &two]);
        assert_eq!(summed.all, count(6, 65));
        assert_eq!(summed.other_items, count(1, 10));
        let (rows, rest) = rank(summed.items, 1, RankBy::Plays);
        assert_eq!(rows, [(item(2), count(3, 25))]);
        assert_eq!(rest, count(2, 30));
    }

    /// A tie of the one decides by the other, and then by the key.
    #[test]
    fn a_tie_decides_by_the_other_count_and_then_the_key() {
        let counts = [
            (item(3), count(2, 10)),
            (item(1), count(2, 10)),
            (item(2), count(2, 30)),
            (item(4), count(1, 90)),
        ]
        .into();
        let (rows, _) = rank(counts, 10, RankBy::Plays);
        let order: Vec<ItemId> = rows.iter().map(|(item, _)| *item).collect();
        assert_eq!(order, [item(2), item(1), item(3), item(4)]);
        let counts = [(item(1), count(5, 10)), (item(2), count(1, 90))].into();
        let (rows, _) = rank(counts, 10, RankBy::Heard);
        assert_eq!(rows[0].0, item(2));
    }
}
