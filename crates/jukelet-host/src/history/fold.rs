//! The totals of each profile's history and its day index (ADR 0017, F-STAT-3, NF-REL-2), made by the core's fold
//! through the storage port, so that every host makes them alike, the browser's demo in memory too.
//!
//! A fold reads a profile's journal after the position its record in [`FOLDED`] names, at most a bounded number of
//! entries, and keeps in one batch the totals of the days it changed ([`totals`], a record a day), the first position
//! of each date's starts and the positions of the starts without a date ([`days`]), and its record with the position of
//! the last entry it read. A batch the store does not take changes nothing, and the next fold reads the same entries
//! again: so an entry counts once in the totals, whatever stops the node, and an entry at or before the record's
//! position is in them.
//!
//! The day index lets `history.list` begin a period where it can begin: at the first position of the starts of a date
//! within it or after it, of a start without a date, or past what the fold has read. The first position of a date
//! stays one at or before every play of that date that the journal still holds, whatever is erased after it, so the
//! index is never wrong for a period, only less useful.

use super::trim::{TRIMMED, TRIMMED_KEY};
use jukelet_core::history::{
    self as recorded, Day, Entry, Folded, Interaction, TOTALS_VERSION, What,
};
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_core::time::Date;
use jukelet_domain::id::ConfigKey;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, SystemTime};

/// The collection of the records of the folds, by profile.
pub(crate) const FOLDED: &str = "history-folded";

/// How many entries of the histories a fold reads at most at one tick of the node, so that a press waits little for it
/// however far behind the totals are.
pub(crate) const FOLD_AT_ONCE: u64 = 1_000;

/// How many entries of a journal are read from the store at once.
const READ_AT_ONCE: u64 = 1_000;

/// The keys of the day index that name a start without a date, before its position.
pub(crate) const UNDATED: &str = "undated/";

/// How many records of the day index are scanned at once.
const SCAN_AT_ONCE: usize = 200;

/// The collection of the totals of `profile`'s history: a record a household date, keyed by the date as ISO 8601
/// writes it.
pub(crate) fn totals(profile: &ConfigKey) -> String {
    format!("history-totals/{profile}")
}

/// The collection of the day index of `profile`'s history: the first position of the starts of each household date,
/// keyed by the date, and a record keyed `undated/` and the position, in twenty digits, for each start without one.
pub(crate) fn days(profile: &ConfigKey) -> String {
    format!("history-days/{profile}")
}

/// The key of the day index for the start without a date at `position`.
pub(crate) fn undated(position: u64) -> String {
    format!("{UNDATED}{position:020}")
}

/// Why a profile's totals cannot be made now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotFolded {
    /// The store failed.
    Store(StoreError),
    /// A record of the fold or of the totals cannot be read, or is of a form this node does not know: the totals are
    /// not made on top of it, which would count again what it holds or lose it.
    Unreadable(String),
}

impl fmt::Display for NotFolded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "{error}"),
            Self::Unreadable(what) => write!(f, "{what}"),
        }
    }
}

impl From<StoreError> for NotFolded {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Reads the record of `profile`'s fold: none before the first fold.
pub(crate) fn folded(store: &dyn Store, profile: &ConfigKey) -> Result<Option<Folded>, NotFolded> {
    let Some(kept) = store.get(FOLDED, &profile.to_string())? else {
        return Ok(None);
    };
    match serde_json::from_slice::<Folded>(&kept) {
        Ok(folded) if folded.version <= TOTALS_VERSION => Ok(Some(folded)),
        Ok(folded) => Err(NotFolded::Unreadable(format!(
            "the record of the totals of {profile} is of version {}, which this node does not know",
            folded.version
        ))),
        Err(error) => Err(NotFolded::Unreadable(format!(
            "the record of the totals of {profile} cannot be read: {error}"
        ))),
    }
}

/// Reads the totals of `profile` on `date`: none where it has none.
fn day(store: &dyn Store, profile: &ConfigKey, date: Date) -> Result<Option<Day>, NotFolded> {
    let Some(kept) = store.get(&totals(profile), &date.to_string())? else {
        return Ok(None);
    };
    match serde_json::from_slice::<Day>(&kept) {
        Ok(day) if day.version <= TOTALS_VERSION => Ok(Some(day)),
        Ok(day) => Err(NotFolded::Unreadable(format!(
            "the totals of {profile} of {date} are of version {}, which this node does not know",
            day.version
        ))),
        Err(error) => Err(NotFolded::Unreadable(format!(
            "the totals of {profile} of {date} cannot be read: {error}"
        ))),
    }
}

/// One step of a fold of a profile's history.
#[derive(Debug, Default)]
pub(crate) struct Step {
    /// The batch: the totals of the days changed, the day index, and the record of the fold.
    pub(crate) writes: Vec<Write>,
    /// Whether it read to the end of the journal, as it was.
    pub(crate) caught_up: bool,
    /// The entries that could not be read, by their position, with why; they count to nothing.
    pub(crate) unreadable: Vec<(u64, String)>,
    /// The interaction records that could not be read, by their position, with why; they count to nothing.
    pub(crate) unreadable_records: Vec<(u64, String)>,
}

/// One step of the fold of `profile`'s history: at most `limit` entries after the record of the last fold, and while
/// fewer are left, as many of its interaction records, made into the batch that keeps them in the totals with the
/// record and erases the interaction records it read. Nothing to write where nothing follows the record and no
/// interaction record waits.
///
/// An interaction record lives only until it is counted: the journal of a profile's interaction records holds only those
/// no fold has counted, so the fold reads it from its beginning and needs no record of how far it got, and a batch the
/// store does not take leaves them to be read again.
pub(crate) fn step(store: &dyn Store, profile: &ConfigKey, limit: u64) -> Result<Step, NotFolded> {
    let journal = recorded::journal(profile);
    let mut folded = folded(store, profile)?.unwrap_or_default();
    let read = store.read(
        &journal,
        folded.position.saturating_add(1),
        usize::try_from(limit).unwrap_or(usize::MAX),
    )?;
    let through = read.last().map(|last| last.position);
    let mut step = Step {
        caught_up: (read.len() as u64) < limit,
        ..Step::default()
    };
    let mut entries = Vec::with_capacity(read.len());
    for stored in read {
        match serde_json::from_slice::<Entry>(&stored.entry) {
            Ok(entry) => entries.push((stored.position, entry)),
            Err(error) => step.unreadable.push((stored.position, error.to_string())),
        }
    }
    // The interaction records, with what is left of the step.
    let left = limit.saturating_sub(entries.len() as u64 + step.unreadable.len() as u64);
    let interactions = recorded::interactions(profile);
    let records_read = match step.caught_up && left > 0 {
        true => store.read(
            &interactions,
            0,
            usize::try_from(left).unwrap_or(usize::MAX),
        )?,
        false => Vec::new(),
    };
    step.caught_up &= (records_read.len() as u64) < left;
    let mut records = Vec::with_capacity(records_read.len());
    for stored in &records_read {
        match serde_json::from_slice::<Interaction>(&stored.entry) {
            Ok(record) => records.push((stored.position, record)),
            Err(error) => step
                .unreadable_records
                .push((stored.position, error.to_string())),
        }
    }
    if through.is_none() && records_read.is_empty() {
        return Ok(step);
    }
    let mut totals_of = BTreeMap::new();
    let wanted: BTreeSet<Date> = (recorded::dates(&folded, &entries).into_iter())
        .chain(recorded::interaction_dates(&records))
        .collect();
    for date in wanted {
        if let Some(day) = day(store, profile, date)? {
            totals_of.insert(date, day);
        }
    }
    let mut changed = BTreeSet::new();
    let mut first = BTreeMap::new();
    let mut undated_starts = Vec::new();
    if let Some(through) = through {
        let folding = recorded::fold(&mut folded, &mut totals_of, &entries, through);
        changed.extend(folding.changed);
        first = folding.first;
        undated_starts = folding.undated;
    }
    changed.extend(recorded::fold_interactions(&mut totals_of, &records));
    for date in &changed {
        if let Some(day) = totals_of.get(date) {
            step.writes.push(Write::Put {
                collection: totals(profile),
                key: date.to_string(),
                value: serde_json::to_vec(day).expect("totals are written as JSON"),
            });
        }
    }
    for (date, position) in &first {
        // A date the index has keeps its first position, which is before this one.
        if store.get(&days(profile), &date.to_string())?.is_none() {
            step.writes.push(Write::Put {
                collection: days(profile),
                key: date.to_string(),
                value: position.to_string().into_bytes(),
            });
        }
    }
    for position in &undated_starts {
        step.writes.push(Write::Put {
            collection: days(profile),
            key: undated(*position),
            value: Vec::new(),
        });
    }
    if through.is_some() {
        step.writes.push(Write::Put {
            collection: FOLDED.into(),
            key: profile.to_string(),
            value: serde_json::to_vec(&folded).expect("the record of a fold is written as JSON"),
        });
    }
    // Every interaction record read is counted, or cannot be read and counts to nothing: none is read again.
    if let (Some(first), Some(last)) = (records_read.first(), records_read.last()) {
        step.writes.push(Write::Erase {
            journal: interactions,
            from: first.position,
            before: last.position + 1,
        });
    }
    Ok(step)
}

/// The position from which a reading of `profile`'s history for a period beginning on `from` finds every play of the
/// period after `after`, and every start without a date after it, as one from the journal's first entry finds them:
/// the first position the day index has of a date on or after `from`, or of a start without a date after `after`, or
/// the first position the fold has not read. None where no fold has read the journal, or its record cannot be read.
pub(crate) fn first_position(
    store: &dyn Store,
    profile: &ConfigKey,
    from: Date,
    after: Option<u64>,
) -> Result<Option<u64>, StoreError> {
    let folded = match folded(store, profile) {
        Ok(Some(folded)) => folded,
        Ok(None) | Err(NotFolded::Unreadable(_)) => return Ok(None),
        Err(NotFolded::Store(error)) => return Err(error),
    };
    let collection = days(profile);
    let mut first = folded.position.saturating_add(1);
    let mut key = from.to_string();
    'dates: loop {
        let records = store.scan(&collection, &key, SCAN_AT_ONCE)?;
        for record in &records {
            if record.key.parse::<Date>().is_err() {
                break 'dates;
            }
            let position = (std::str::from_utf8(&record.value).ok())
                .and_then(|position| position.parse::<u64>().ok());
            match position {
                Some(position) => first = first.min(position),
                // A first position that cannot be read gives no bound: the reading begins where it would have.
                None => return Ok(None),
            }
        }
        match records.last() {
            Some(last) if records.len() == SCAN_AT_ONCE => key = format!("{}\0", last.key),
            _ => break,
        }
    }
    let after = after.map_or(1, |after| after.saturating_add(1));
    let next = store.scan(&collection, &undated(after), 1)?;
    if let Some(position) = (next.first())
        .and_then(|record| record.key.strip_prefix(UNDATED))
        .and_then(|position| position.parse::<u64>().ok())
    {
        first = first.min(position);
    }
    Ok(Some(first))
}

/// How many days' totals of a profile a step of trimming or a part of a deletion erases at most, and how many bytes of
/// them: the store reads each record and overwrites it with zeros as it erases it, while a press waits. A day's record
/// is some 100 bytes for a day of one item and up to some 20 KB for one that names the most a day names; the bytes
/// bound a step of the largest to a dozen of them, and the number one of the smallest.
pub(crate) const TOTALS_AT_ONCE: usize = 1_000;
pub(crate) const TOTALS_BYTES_AT_ONCE: usize = 256 * 1_024;

/// How many records of totals a scan reads at once: a few of the largest are already more than a step erases.
const TOTALS_SCANNED_AT_ONCE: usize = 16;

/// The keys of `profile`'s totals from the key `from` on, in their order, as long as `within` holds for each, at most
/// [`TOTALS_AT_ONCE`] of them, and no more than come to [`TOTALS_BYTES_AT_ONCE`] but at least one; and whether more of
/// them may follow.
pub(crate) fn totals_within(
    store: &dyn Store,
    profile: &ConfigKey,
    from: &str,
    within: impl Fn(&str) -> bool,
) -> Result<(Vec<String>, bool), StoreError> {
    let collection = totals(profile);
    let mut keys: Vec<String> = Vec::new();
    let mut bytes = 0;
    let mut next = from.to_owned();
    loop {
        let asked = (TOTALS_AT_ONCE - keys.len()).min(TOTALS_SCANNED_AT_ONCE);
        let piece = store.scan(&collection, &next, asked)?;
        let full = piece.len() == asked;
        for record in piece {
            if !within(&record.key) {
                return Ok((keys, false));
            }
            bytes += record.key.len() + record.value.len();
            if bytes > TOTALS_BYTES_AT_ONCE && !keys.is_empty() {
                return Ok((keys, true));
            }
            next = format!("{}\0", record.key);
            keys.push(record.key);
        }
        if !full {
            return Ok((keys, false));
        }
        if keys.len() == TOTALS_AT_ONCE {
            return Ok((keys, true));
        }
    }
}

/// A record of a profile's day index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Indexed {
    pub(crate) key: String,
    /// The date whose first start it gives; none for a start without a date.
    pub(crate) date: Option<Date>,
    /// The position it gives: the first start of its date, or the start without a date; none where it cannot be read.
    pub(crate) position: Option<u64>,
}

/// Every record of `profile`'s day index from the key `from` on, in their order, as long as `within` holds for its key.
/// The index has a record for each date with a start and each start without a date, so that it stays as small as the
/// totals the household keeps.
pub(crate) fn index_within(
    store: &dyn Store,
    profile: &ConfigKey,
    from: &str,
    within: impl Fn(&str) -> bool,
) -> Result<Vec<Indexed>, StoreError> {
    let collection = days(profile);
    let mut records = Vec::new();
    let mut next = from.to_owned();
    loop {
        let piece = store.scan(&collection, &next, SCAN_AT_ONCE)?;
        let full = piece.len() == SCAN_AT_ONCE;
        for record in piece {
            if !within(&record.key) {
                return Ok(records);
            }
            next = format!("{}\0", record.key);
            let indexed = match record.key.strip_prefix(UNDATED) {
                Some(position) => Indexed {
                    date: None,
                    position: position.parse().ok(),
                    key: record.key,
                },
                None => Indexed {
                    date: record.key.parse().ok(),
                    position: (std::str::from_utf8(&record.value).ok())
                        .and_then(|position| position.parse().ok()),
                    key: record.key,
                },
            };
            records.push(indexed);
        }
        if !full {
            return Ok(records);
        }
    }
}

/// What a rebuild of a profile's totals did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rebuild {
    /// Nothing of the history is left, no entry, no totals and no day index, as after the deletion of all of it:
    /// nothing was written.
    Empty,
    /// Every start with a date is dated after the present, as where the machine's clock is behind them all: nothing was
    /// written. Totals made then would hold none of those plays, and the record of the fold would put them behind it
    /// for good. The earliest date of those starts.
    Behind(Date),
    /// The totals were made again.
    Made(Rebuilt),
}

/// What a rebuild that made the totals of a profile again made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebuilt {
    /// How many entries of the journal it read.
    pub entries: u64,
    /// How many of them could not be read, which count to nothing.
    pub unreadable: u64,
    /// The latest date a play can have had: the present date the rebuild was given, or that of the household's last
    /// trim where it is later, as after a clock set back.
    pub present: Date,
    /// The first date whose totals it made again: that of the journal's first start, by position, dated no later than
    /// the present. None where the journal has no start with a date.
    pub from: Option<Date>,
    /// How many days' totals it made, each from the plays of it that the journal holds: those of every date from the
    /// first on that it holds a play of.
    pub made: usize,
    /// The days whose totals it kept as they were, as the retention may have erased plays of them: those before the
    /// first date, or every one where there is none, in their order.
    pub kept: Vec<String>,
    /// The days from the first date on whose totals it kept as they were, as the journal holds no play of them.
    pub unheld: Vec<String>,
}

/// The latest date a play can have had at `now`, in whatever time zone its household is: the day after the date of
/// `now` in UTC, as no zone is a day or more ahead of UTC.
pub fn present(now: SystemTime) -> Date {
    let since = (now.duration_since(SystemTime::UNIX_EPOCH)).unwrap_or_default();
    let days = i32::try_from(since.as_secs() / 86_400).unwrap_or(i32::MAX - 1);
    Date::from_days(days.saturating_add(1))
}

/// Makes the totals of `profile`'s history, its day index and the record of its fold again from its journal, as the
/// node's fold makes them, in a store that no node uses meanwhile, and names the profile among those with a history
/// where anything of it is left. Nothing is written where nothing of the history is left, or where every start with a
/// date is dated after the present ([`Rebuild`]).
///
/// The household's retention erases a beginning of the journal, up to its first start of a date the household keeps,
/// so that every play of a date from that start's on is still there, but plays of earlier dates may be gone. The
/// rebuild makes the totals of every date the journal holds a play of from the date of its first start on, and keeps
/// those of other days as they were. A start dated after `present`, the latest date a play can have had, is passed
/// over in finding that first start: a clock that ran ahead for a while dates its plays ahead, and the retention, which
/// erases no play of a date it keeps, leaves them at the journal's beginning, before plays of the days they hide. One
/// batch: a rebuild that fails changes nothing, and one made again changes nothing more.
///
/// The interaction records are erased as the fold counts them, so a rebuild cannot make their totals again: a day it
/// makes keeps what its totals counted of them, unless they cannot be read, and the records not counted yet stay for
/// the node's fold.
pub fn rebuild(
    store: &mut dyn Store,
    profile: &ConfigKey,
    present: Date,
) -> Result<Rebuild, StoreError> {
    let journal = recorded::journal(profile);
    let through = store.last(&journal)?;
    let trimmed = (store.get(TRIMMED, TRIMMED_KEY)?)
        .and_then(|date| String::from_utf8(date).ok()?.parse::<Date>().ok());
    let mut rebuilt = Rebuilt {
        entries: 0,
        unreadable: 0,
        present: present.max(trimmed.unwrap_or(present)),
        from: None,
        made: 0,
        kept: Vec::new(),
        unheld: Vec::new(),
    };
    let mut folded = Folded::default();
    let mut made: BTreeMap<Date, Day> = BTreeMap::new();
    let mut first: BTreeMap<Date, u64> = BTreeMap::new();
    let mut undated_starts = Vec::new();
    // The earliest date of the starts dated after the present.
    let mut ahead: Option<Date> = None;
    let mut from = 1;
    loop {
        let read = store.read(&journal, from, READ_AT_ONCE as usize)?;
        let Some(last) = read.last().map(|last| last.position) else {
            break;
        };
        from = last.saturating_add(1);
        rebuilt.entries += read.len() as u64;
        let done = (read.len() as u64) < READ_AT_ONCE;
        let mut entries = Vec::with_capacity(read.len());
        for stored in read {
            match serde_json::from_slice::<Entry>(&stored.entry) {
                Ok(entry) => entries.push((stored.position, entry)),
                Err(_) => rebuilt.unreadable += 1,
            }
        }
        for (_, entry) in &entries {
            let What::Started { date, .. } = &entry.what else {
                continue;
            };
            match (date.as_deref()).and_then(|date| date.parse::<Date>().ok()) {
                Some(date) if date <= rebuilt.present => {
                    rebuilt.from.get_or_insert(date);
                }
                Some(date) => ahead = Some(ahead.map_or(date, |ahead| ahead.min(date))),
                None => {}
            }
        }
        let folding = recorded::fold(&mut folded, &mut made, &entries, last);
        for (date, position) in folding.first {
            first.entry(date).or_insert(position);
        }
        undated_starts.extend(folding.undated);
        if done {
            break;
        }
    }
    let totals_kept = keys(store, &totals(profile))?;
    let index_kept = keys(store, &days(profile))?;
    if rebuilt.entries == 0 && totals_kept.is_empty() && index_kept.is_empty() {
        return Ok(Rebuild::Empty);
    }
    if let (None, Some(ahead)) = (rebuilt.from, ahead) {
        return Ok(Rebuild::Behind(ahead));
    }
    folded.version = TOTALS_VERSION;
    folded.position = folded.position.max(through);

    let mut batch = Vec::new();
    let made_from = |date: &Date| rebuilt.from.is_some_and(|from| *date >= from);
    for key in totals_kept {
        match key.parse::<Date>() {
            Ok(date) if made_from(&date) && made.contains_key(&date) => {}
            Ok(date) if made_from(&date) => rebuilt.unheld.push(key),
            _ => rebuilt.kept.push(key),
        }
    }
    for (date, day) in made.iter_mut().filter(|(date, _)| made_from(date)) {
        rebuilt.made += 1;
        // What the day's totals count of the interaction records stays: the records went as they were counted.
        match self::day(&*store, profile, *date) {
            Ok(Some(kept)) => day.take_interactions(kept),
            Ok(None) | Err(NotFolded::Unreadable(_)) => {}
            Err(NotFolded::Store(error)) => return Err(error),
        }
        batch.push(Write::Put {
            collection: totals(profile),
            key: date.to_string(),
            value: serde_json::to_vec(day).expect("totals are written as JSON"),
        });
    }
    let index: BTreeMap<String, Vec<u8>> = (first.iter())
        .map(|(date, position)| (date.to_string(), position.to_string().into_bytes()))
        .chain(
            undated_starts
                .iter()
                .map(|position| (undated(*position), Vec::new())),
        )
        .collect();
    for key in index_kept {
        if !index.contains_key(&key) {
            batch.push(Write::Delete {
                collection: days(profile),
                key,
            });
        }
    }
    for (key, value) in index {
        batch.push(Write::Put {
            collection: days(profile),
            key,
            value,
        });
    }
    batch.push(Write::Put {
        collection: FOLDED.into(),
        key: profile.to_string(),
        value: serde_json::to_vec(&folded).expect("the record of a fold is written as JSON"),
    });
    // A profile is named while anything of its history is left, so that the node folds and trims it.
    if rebuilt.entries > 0
        || rebuilt.made > 0
        || !rebuilt.kept.is_empty()
        || !rebuilt.unheld.is_empty()
    {
        batch.push(Write::Put {
            collection: recorded::PROFILES.into(),
            key: profile.to_string(),
            value: Vec::new(),
        });
    }
    store.apply(batch)?;
    Ok(Rebuild::Made(rebuilt))
}

/// The keys of every record of `collection`, in their order.
fn keys(store: &dyn Store, collection: &str) -> Result<Vec<String>, StoreError> {
    let mut keys: Vec<String> = Vec::new();
    loop {
        // Just after the last key read: the smallest key greater than it.
        let from = keys
            .last()
            .map_or_else(String::new, |last| format!("{last}\0"));
        let piece = store.scan(collection, &from, SCAN_AT_ONCE)?;
        let done = piece.len() < SCAN_AT_ONCE;
        keys.extend(piece.into_iter().map(|record| record.key));
        if done {
            return Ok(keys);
        }
    }
}

/// How often the node brings the totals up to date while it runs. A fold puts the whole record of each day it adds to,
/// up to some 20 KB, and the history of a child who skips from track to track has something new in every minute: a
/// fold each quarter of an hour keeps what the fold writes a small part of the state writes while playing, and the
/// totals lag the history by no more than that.
pub(crate) const FOLD_EVERY: Duration = Duration::from_secs(15 * 60);

/// How many steps the node takes at most to bring the totals up to date as it shuts down; what is left is folded at
/// the next start.
pub(crate) const STEPS_AT_SHUTDOWN: usize = 10;

/// When the node folds the histories, and what a fold under way has left.
#[derive(Debug, Default)]
pub(crate) struct Schedule {
    /// The running time at which every history is folded next.
    next: Duration,
    /// The histories that the fold under way has still to bring up to date, the next last.
    left: Vec<ConfigKey>,
    /// What the log last said of a history that could not be folded, so that it says it once until that changes.
    failed: BTreeMap<ConfigKey, String>,
    /// The histories whose fold waits for `jukeletd history rebuild`, as a record of their totals cannot be read.
    stopped: BTreeSet<ConfigKey>,
    /// What the log last said of the histories that could not be listed.
    unlisted: Option<String>,
}

impl Schedule {
    /// Begins to fold `histories` when the fold under way is done and a fold is due at the running time `running`: at
    /// the first call, and [`FOLD_EVERY`] after the last began.
    pub(crate) fn due(&mut self, running: Duration) -> bool {
        self.left.is_empty() && running >= self.next
    }

    /// Begins to fold `histories`, the profiles with a history as the store names them, at the running time `running`:
    /// the lines it has for the log, once for a store that cannot name them until it can again.
    pub(crate) fn begin(
        &mut self,
        histories: Result<Vec<ConfigKey>, StoreError>,
        running: Duration,
    ) -> Vec<String> {
        self.next = running + FOLD_EVERY;
        match histories {
            Ok(histories) => {
                self.left = histories;
                self.left.reverse();
                self.unlisted = None;
                Vec::new()
            }
            Err(error) => {
                let line = format!(
                    "the profiles with a history cannot be read: {error}; their totals are made at the next fold"
                );
                match self.unlisted.replace(line.clone()) == Some(line.clone()) {
                    true => Vec::new(),
                    false => vec![line],
                }
            }
        }
    }

    /// Whether a fold is under way: one that has histories left to bring up to date.
    pub(crate) fn under_way(&self) -> bool {
        !self.left.is_empty()
    }

    /// Whether the fold of `profile`'s history waits for `jukeletd history rebuild`, as a record of its totals cannot
    /// be read.
    pub(crate) fn stopped(&self, profile: &ConfigKey) -> bool {
        self.stopped.contains(profile)
    }

    /// One step of the fold under way, of at most [`FOLD_AT_ONCE`] entries of one history, kept in one batch: the
    /// lines it has for the log. The histories found up to date before it, which it only reads, are passed in the same
    /// step, so that a fold is under way only while it has entries to read. A history whose fold fails waits for the
    /// next fold, and the others go on.
    pub(crate) fn step(&mut self, store: &mut dyn Store) -> Vec<String> {
        self.step_taken(store).0
    }

    /// A step as [`step`](Self::step) makes it, and whether it took the tick: whether it wrote a batch, or failed, and
    /// did not only pass histories up to date.
    pub(crate) fn step_taken(&mut self, store: &mut dyn Store) -> (Vec<String>, bool) {
        let mut said = Vec::new();
        while !self.left.is_empty() {
            if self.step_one(store, &mut said) {
                return (said, true);
            }
        }
        (said, false)
    }

    /// A step of the fold of the history in hand; whether it wrote or failed.
    fn step_one(&mut self, store: &mut dyn Store, said: &mut Vec<String>) -> bool {
        let Some(profile) = self.left.last().cloned() else {
            return false;
        };
        let stepped = step(&*store, &profile, FOLD_AT_ONCE).and_then(|step| {
            if !step.writes.is_empty() {
                store.apply(step.writes.clone())?;
            }
            Ok(step)
        });
        match stepped {
            Ok(step) => {
                let wrote = !step.writes.is_empty();
                for (position, error) in step.unreadable {
                    said.push(format!(
                        "the entry {position} of the history of {profile} cannot be read: {error}; it counts to no \
                         total"
                    ));
                }
                for (position, error) in step.unreadable_records {
                    said.push(format!(
                        "the interaction record {position} of {profile} cannot be read: {error}; it counts to no \
                         total, and goes"
                    ));
                }
                if step.caught_up {
                    self.left.pop();
                }
                self.stopped.remove(&profile);
                if self.failed.remove(&profile).is_some() {
                    said.push(format!(
                        "the totals of the history of {profile} are made again"
                    ));
                }
                wrote
            }
            Err(not) => {
                self.left.pop();
                if matches!(not, NotFolded::Unreadable(_)) {
                    self.stopped.insert(profile.clone());
                }
                let line = match not {
                    NotFolded::Store(error) => format!(
                        "the totals of the history of {profile} cannot be made now: {error}; the node tries again at \
                         its next fold, within a quarter of an hour"
                    ),
                    NotFolded::Unreadable(what) => format!(
                        "{what}; the node makes no totals of the history of {profile} until `jukeletd history rebuild` \
                         makes them again"
                    ),
                };
                if self.failed.get(&profile) != Some(&line) {
                    said.push(line.clone());
                }
                self.failed.insert(profile, line);
                true
            }
        }
    }

    /// Folds `histories` up to their ends in at most `steps` steps, as the node shuts down: the lines for the log.
    pub(crate) fn finish(
        &mut self,
        store: &mut dyn Store,
        histories: Result<Vec<ConfigKey>, StoreError>,
        steps: usize,
    ) -> Vec<String> {
        let mut said = self.begin(histories, Duration::ZERO);

        for _ in 0..steps {
            if self.left.is_empty() {
                break;
            }
            said.extend(self.step(store));
        }
        said
    }
}
