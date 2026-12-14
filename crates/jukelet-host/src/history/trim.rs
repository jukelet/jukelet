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
//! Both take the totals of the history with its plays (ADR 0017): a trim erases no play the fold has not read, so that
//! each counts in the totals before its detail goes, and erases the totals of the days before those the household
//! keeps; a deletion erases the totals of the days it deletes, so that the totals never hold more than the history
//! does.
//!
//! Both run on the node's thread, where a press waits for them, so each reads and erases a bounded part of a journal
//! at a time: trimming goes on at the next step, a deletion at the next call.

use super::fold::{self, NotFolded};
use super::read::{ENDS_AHEAD, ENTRIES_AT_ONCE, Period};
use jukelet_core::history::{self as recorded, Entry, Interaction, What};
use jukelet_core::storage::{Entry as Stored, Record, Store, StoreError, Write};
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
    /// The household date of the trim due for which the node began a fold, which the trim waits for: it so erases the
    /// plays recorded since the fold before, which a trim erases only once the totals hold them.
    pub(crate) folded_for: Option<Date>,
    /// A date that jumped ahead, while the clock confirms it.
    pub(crate) waiting: Option<Waiting>,
    /// Whether the last reading of the clock was synchronised and more than [`DATE_DRIFT_MS`] behind the node's
    /// trusted time, which the node then holds: the date it counted towards was wrong.
    pub(crate) held_back: bool,
    /// The trim under way: what it keeps so far, and the profiles whose histories it has yet to trim, the one in hand
    /// last.
    pub(crate) trimming: Option<(Keeps, Vec<ConfigKey>)>,
    /// What the trim under way erased so far: entries, and days' totals.
    pub(crate) trimmed: u64,
    pub(crate) trimmed_days: u64,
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
    /// What to write: the erasure, what it takes of the totals and the day index, and the records naming the profile
    /// and its fold taken away where nothing of its history is left and the configuration has the profile no more.
    pub(crate) writes: Vec<Write>,
    /// How many entries the erasure takes away.
    pub(crate) entries: u64,
    /// How many days' totals it takes away.
    pub(crate) days: u64,
    /// Whether the history is trimmed: a further step would erase nothing.
    pub(crate) done: bool,
    /// Whether the record naming the profile is among the writes.
    pub(crate) gone: bool,
}

/// What the household keeps of a history on the household date `today`: the plays that started on `detail` or later,
/// and the totals of `totals` and later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Keeps {
    pub(crate) today: Date,
    pub(crate) detail: Date,
    pub(crate) totals: Date,
}

/// One step of trimming the history of `profile` to what the household `keeps`: it reads at most [`ENTRIES_AT_ONCE`]
/// entries from the journal's beginning and erases those before the first play it keeps, and erases the totals of the
/// days before those it keeps, at most [`TOTALS_AT_ONCE`](fold::TOTALS_AT_ONCE) of them and no more than come to
/// [`TOTALS_BYTES_AT_ONCE`](fold::TOTALS_BYTES_AT_ONCE).
///
/// A play without a date, noted before the node read its clock, goes with the next play that has one: it is kept where
/// that play is, and where no play with a date follows it in the journal. So does a play dated after today, noted
/// while the clock was ahead. Where the entries read end in such plays and the journal goes on, the step erases up to
/// them, and the next step, which reads from them, decides. Where all it reads is such plays, with the journal going
/// on, those without a date go as old, so that the trim goes on; a node reads its clock as it starts, so that a
/// thousand entries without a date do not come one after another. A play dated ahead never goes as old: the trim stops
/// at the first one, which it keeps, and the plays after it, until its date is past and it is judged by it.
///
/// No entry after the last one the fold read goes (ADR 0017): a play counts in the totals before its detail is erased.
/// Where the fold cannot go on until the totals are made again, as its record or a day's totals cannot be read
/// (`fold_stopped`), the history is trimmed as the household says all the same, as its retention is a promise to the
/// household. The step erases also the records of the day index of the starts without a date it erases, the fold's
/// open plays of the days before the totals kept, and the index of those days, once no play of them is left before the
/// first play the journal keeps: until then the index still bounds where their plays begin.
///
/// `configured` says whether the configuration has the profile; a profile it does not have whose journal, totals and
/// index the trim leaves empty has the record naming it and the record of its fold taken away too.
pub(crate) fn trim(
    store: &dyn Store,
    profile: &ConfigKey,
    keeps: Keeps,
    configured: bool,
    fold_stopped: bool,
) -> Result<Trimmed, StoreError> {
    let journal = recorded::journal(profile);
    let record = match fold::folded(store, profile) {
        Ok(record) => Some(record),
        Err(NotFolded::Unreadable(_)) => None,
        Err(NotFolded::Store(error)) => return Err(error),
    };
    // The first position the fold has not read, which the erasure stops at; none where the fold cannot go on.
    let unfolded = match (&record, fold_stopped) {
        (Some(record), false) => Some(record.as_ref().map_or(0, |folded| folded.position) + 1),
        _ => None,
    };
    let entries = store.read(&journal, 0, ENTRIES_AT_ONCE as usize)?;
    let mut trimmed = Trimmed::default();
    let cut = cut(&entries, keeps, unfolded);
    if let Some(first) = entries.first()
        && cut.before > first.position
    {
        trimmed.writes.push(Write::Erase {
            journal,
            from: first.position,
            before: cut.before,
        });
        trimmed.entries = (entries.iter())
            .filter(|entry| entry.position < cut.before)
            .count() as u64;
    }
    trimmed.done = cut.done;

    // The interaction records live until the fold counts them, so that only those of a history whose fold waits for a
    // rebuild grow old: those dated before the detail the household keeps go, and those without a date, which count to
    // no day, with them.
    let records_left = if unfolded.is_none() {
        let interactions = recorded::interactions(profile);
        let records = store.read(&interactions, 0, ENTRIES_AT_ONCE as usize)?;
        let kept = (records.iter()).position(|stored| {
            serde_json::from_slice::<Interaction>(&stored.entry)
                .ok()
                .and_then(|record| record.date?.parse::<Date>().ok())
                .is_some_and(|date| date >= keeps.detail)
        });
        let erased = kept.unwrap_or(records.len());
        if let (Some(first), Some(last)) = (records.first(), records[..erased].last()) {
            trimmed.writes.push(Write::Erase {
                journal: interactions,
                from: first.position,
                before: last.position + 1,
            });
            trimmed.entries += erased as u64;
        }
        let more = records.len() == ENTRIES_AT_ONCE as usize;
        trimmed.done &= kept.is_some() || !more;
        kept.is_some() || more
    } else {
        !store
            .read(&recorded::interactions(profile), 0, 1)?
            .is_empty()
    };

    // What the erasure took of the day index: the starts without a date before where it cut.
    let undated = fold::index_within(store, profile, &fold::undated(0), |key| {
        (key.strip_prefix(fold::UNDATED))
            .and_then(|position| position.parse::<u64>().ok())
            .is_some_and(|position| position < cut.before)
    })?;
    // The totals of the days the household no longer keeps, and, once no play of them is left before the first play
    // kept, their index.
    let old = |key: &str| key.parse::<Date>().is_ok_and(|date| date < keeps.totals);
    let (totals, more) = fold::totals_within(store, profile, "", old)?;
    let dates = match cut.clean {
        true => fold::index_within(store, profile, "", old)?,
        false => Vec::new(),
    };
    trimmed.days = totals.len() as u64;
    trimmed.done &= !more;
    for key in totals {
        trimmed.writes.push(Write::Delete {
            collection: fold::totals(profile),
            key,
        });
    }
    for indexed in undated.into_iter().chain(dates) {
        trimmed.writes.push(Write::Delete {
            collection: fold::days(profile),
            key: indexed.key,
        });
    }
    // The fold's plays whose ends it waits for, of those days: an end that comes after counts no time.
    if let Some(Some(mut folded)) = record {
        let open = folded.open.len();
        (folded.open).retain(|opened| opened.date().is_none_or(|date| date >= keeps.totals));
        if folded.open.len() < open {
            trimmed.writes.push(Write::Put {
                collection: fold::FOLDED.into(),
                key: profile.to_string(),
                value: serde_json::to_vec(&folded)
                    .expect("the record of a fold is written as JSON"),
            });
        }
    }
    // Only a history the trim leaves empty, of its plays, its totals and its index, takes the records naming the
    // profile and its fold away: a profile no longer named is trimmed no more.
    if cut.emptied
        && !more
        && !configured
        && !records_left
        && !left(store, profile, keeps.totals, cut.before)?
    {
        trimmed.writes.extend([
            Write::Delete {
                collection: fold::FOLDED.into(),
                key: profile.to_string(),
            },
            Write::Delete {
                collection: recorded::PROFILES.into(),
                key: profile.to_string(),
            },
        ]);
        trimmed.gone = true;
    }
    Ok(trimmed)
}

/// Whether `profile` has totals or a record of its day index left once those of the days before `first_totals`, and
/// those of the starts without a date before `before`, are erased.
fn left(
    store: &dyn Store,
    profile: &ConfigKey,
    first_totals: Date,
    before: u64,
) -> Result<bool, StoreError> {
    let from = first_totals.to_string();
    let totals = store.scan(&fold::totals(profile), &from, 1)?;
    let dates = store.scan(&fold::days(profile), &from, 1)?;
    let undated = store.scan(&fold::days(profile), &fold::undated(before), 1)?;
    let dated = |record: &Record| !record.key.starts_with(fold::UNDATED);
    Ok(!totals.is_empty() || dates.iter().any(dated) || !undated.is_empty())
}

/// Where a step of trimming cuts a journal.
#[derive(Debug, Clone, Copy)]
struct Cut {
    /// The position before which it erases.
    before: u64,
    /// Whether the journal is trimmed: a further step would erase nothing of it.
    done: bool,
    /// Whether the erasure leaves no play dated before those kept before the first play kept, nor at the journal's end.
    clean: bool,
    /// Whether the erasure leaves the journal empty.
    emptied: bool,
}

/// Where a step of trimming that read `entries` from the journal's beginning cuts it, as [`trim`] says, stopping at the
/// first position the fold has not read, `unfolded`, where it has one.
fn cut(entries: &[Stored], keeps: Keeps, unfolded: Option<u64>) -> Cut {
    // An empty journal: every start the index names is gone.
    let Some(first) = entries.first() else {
        return Cut {
            before: u64::MAX,
            done: true,
            clean: true,
            emptied: true,
        };
    };
    let today = keeps.today;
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
        match (starts.iter()).position(|(_, date)| date.is_some_and(|date| date >= keeps.detail)) {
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
    let wanted = match (kept, undecided) {
        (Some(kept), _) => kept,
        (None, Some((undecided, _))) => *undecided,
        (None, None) => ahead
            .unwrap_or_else(|| (entries.last()).map_or(first.position, |last| last.position + 1)),
    };
    // Nothing the fold has not read goes: the rest waits for the next trim.
    let before = unfolded.map_or(wanted, |unfolded| wanted.min(unfolded));
    let held = before < wanted;
    // A trim that stops at a play dated ahead waits for its date to be past.
    let stopped = kept.is_none() && undecided.is_none() && ahead.is_some();
    let emptied = to_end && (entries.last()).is_some_and(|last| before > last.position);
    Cut {
        before,
        done: held || kept.is_some() || to_end || stopped,
        clean: !held && (kept.is_some() || to_end),
        emptied,
    }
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

/// One part of a deletion of a profile's history.
#[derive(Debug, Default)]
pub(crate) struct Deletion {
    /// The erasures, of the plays and of their totals, and the records naming the profile and its fold taken away
    /// where the whole history is gone.
    pub(crate) writes: Vec<Write>,
    /// How many entries the erasures take away.
    pub(crate) entries: u64,
    /// How many days' totals they take away.
    pub(crate) days: u64,
    /// How many other records they take away or write again: of the day index, and of the fold's plays whose ends it
    /// waits for.
    pub(crate) records: u64,
    /// The position to go on after, when the history may hold more of what is deleted.
    pub(crate) more_after: Option<u64>,
    /// Whether the history is gone whole, with the record naming the profile.
    pub(crate) gone: bool,
}

impl Deletion {
    /// Whether the part erased anything, which a purge then owes the household (ADR 0040).
    pub(crate) fn erased(&self) -> bool {
        self.entries > 0 || self.days > 0 || self.records > 0
    }
}

/// What a part of a deletion erases of a journal.
struct Part {
    writes: Vec<Write>,
    entries: u64,
    /// The position to go on after, when the journal may hold more of what is deleted.
    more_after: Option<u64>,
    /// The positions the part went through: the first it may have erased and the last it read.
    from: u64,
    through: u64,
}

/// One part of the deletion of `profile`'s history: of the plays that started in `period`, starts and ends, or of all
/// of it for a period of every date, after the position `after` an earlier part gave, and of their totals (ADR 0017). A
/// part reads at most [`ENTRIES_AT_ONCE`] entries, and for a period at most [`ENDS_AHEAD`] more for the ends of the
/// plays it deletes. A play whose end comes later keeps it, which a reader passes over. A play without a date is in no
/// period: only the deletion of every date takes it.
///
/// Every part erases the totals of the period's days, at most [`TOTALS_AT_ONCE`](fold::TOTALS_AT_ONCE) of them and no
/// more than come to [`TOTALS_BYTES_AT_ONCE`](fold::TOTALS_BYTES_AT_ONCE), and the fold's plays of those days whose
/// ends it waits for, so that the totals never hold more than the history still does, also where the fold runs between
/// two parts or the deletion stops half-way. A part that leaves totals to erase answers a position to go on after: the
/// last it read, or the one it was asked to go on after where it read none, which then does not grow. The day index of
/// the dates whose first plays a part erased goes once the deletion has read the journal to its end; until then a
/// single record of them, of the latest date, begins where the next part reads, so that the index bounds where their
/// plays that are left begin and names one date of them alone. The last part of a whole history takes away every record
/// of its totals and index, then the record of its fold, and the record naming the profile last.
pub(crate) fn delete(
    store: &dyn Store,
    profile: &ConfigKey,
    period: Period,
    after: Option<u64>,
) -> Result<Deletion, StoreError> {
    let journal = recorded::journal(profile);
    let every = period.every();
    let part = match every {
        true => whole_part(store, &journal)?,
        false => period_part(store, &journal, period, after)?,
    };
    let journal_done = part.more_after.is_none();
    let mut deletion = Deletion {
        writes: part.writes,
        entries: part.entries,
        ..Deletion::default()
    };

    // The interaction records that no fold has counted yet, which are few, as the fold counts them within a quarter of
    // an hour and erases them: all of them for every date, and those of the period's dates among the first
    // [`ENTRIES_AT_ONCE`] otherwise. What the fold counted goes with the totals below.
    let interactions = recorded::interactions(profile);
    let records = store.read(&interactions, 0, ENTRIES_AT_ONCE as usize)?;
    match every {
        true if !records.is_empty() => {
            // As many as were read: a part of a whole deletion says that it erased some, not how many.
            deletion.records += records.len() as u64;
            deletion.writes.push(Write::Erase {
                journal: interactions.clone(),
                from: 0,
                before: store.last(&interactions)? + 1,
            });
        }
        true => {}
        false => {
            let held: BTreeSet<u64> = (records.iter())
                .filter(|stored| {
                    let date = serde_json::from_slice::<Interaction>(&stored.entry)
                        .ok()
                        .and_then(|record| record.date?.parse::<Date>().ok());
                    date.is_some_and(|date| period.holds(Some(&date)))
                })
                .map(|stored| stored.position)
                .collect();
            deletion.records += held.len() as u64;
            for (from, before) in ranges(&held) {
                deletion.writes.push(Write::Erase {
                    journal: interactions.clone(),
                    from,
                    before,
                });
            }
        }
    }

    // The totals of the period's days.
    let first = period
        .from
        .map_or_else(String::new, |from| from.to_string());
    let held = |key: &str| {
        every
            || key
                .parse::<Date>()
                .is_ok_and(|date| period.holds(Some(&date)))
    };
    let (totals, more_totals) = fold::totals_within(store, profile, &first, held)?;
    deletion.days = totals.len() as u64;
    for key in totals {
        deletion.writes.push(Write::Delete {
            collection: fold::totals(profile),
            key,
        });
    }

    // The day index of the dates and of the starts without a date that the part went through.
    let mut latest: Option<Date> = None;
    for indexed in fold::index_within(store, profile, &first, held)? {
        let through = indexed.position.is_none_or(|position| {
            position >= part.from && (journal_done || position <= part.through)
        });
        if !through {
            continue;
        }
        if !journal_done && let Some(date) = indexed.date {
            latest = latest.max(Some(date));
        }
        deletion.records += 1;
        deletion.writes.push(Write::Delete {
            collection: fold::days(profile),
            key: indexed.key,
        });
    }
    if let (Some(more_after), Some(latest)) = (part.more_after, latest) {
        deletion.writes.push(Write::Put {
            collection: fold::days(profile),
            key: latest.to_string(),
            value: (more_after + 1).to_string().into_bytes(),
        });
    }

    // The fold's plays of the period whose ends it waits for: an end that comes after counts no time.
    let gone = every && journal_done && !more_totals;
    match fold::folded(store, profile) {
        Ok(Some(mut folded)) if !gone => {
            let open = folded.open.len();
            (folded.open).retain(|opened| !period.holds(opened.date().as_ref()));
            if folded.open.len() < open {
                deletion.records += (open - folded.open.len()) as u64;
                deletion.writes.push(Write::Put {
                    collection: fold::FOLDED.into(),
                    key: profile.to_string(),
                    value: serde_json::to_vec(&folded)
                        .expect("the record of a fold is written as JSON"),
                });
            }
        }
        Ok(_) | Err(NotFolded::Unreadable(_)) => {}
        Err(NotFolded::Store(error)) => return Err(error),
    }
    if gone {
        deletion.writes.extend([
            Write::Delete {
                collection: fold::FOLDED.into(),
                key: profile.to_string(),
            },
            Write::Delete {
                collection: recorded::PROFILES.into(),
                key: profile.to_string(),
            },
        ]);
        deletion.gone = true;
    }
    // Totals left to erase: the next part goes on after what this one read, or after the position it was asked for
    // where it read nothing, so that a start written meanwhile is read; the totals it erased are its progress.
    deletion.more_after = part
        .more_after
        .or_else(|| more_totals.then(|| part.through.max(after.unwrap_or(0))));
    Ok(deletion)
}

/// A part of the deletion of a whole history: the first [`ENTRIES_AT_ONCE`] entries left, read from its beginning, as
/// what came before an earlier part is gone already.
fn whole_part(store: &dyn Store, journal: &str) -> Result<Part, StoreError> {
    let entries = store.read(journal, 0, ENTRIES_AT_ONCE as usize)?;
    let entries_read = entries.len() as u64;
    let whole = entries_read < ENTRIES_AT_ONCE;
    let before = match whole {
        true => store.last(journal)? + 1,
        false => entries.last().map_or(0, |last| last.position + 1),
    };
    Ok(Part {
        writes: vec![Write::Erase {
            journal: journal.into(),
            from: 0,
            before,
        }],
        entries: entries_read,
        more_after: (!whole).then(|| before - 1),
        from: 0,
        through: before - 1,
    })
}

/// A part of the deletion of the plays of `period`: the starts in it among [`ENTRIES_AT_ONCE`] entries after `after`,
/// with their ends among them or among the [`ENDS_AHEAD`] entries after them.
fn period_part(
    store: &dyn Store,
    journal: &str,
    period: Period,
    after: Option<u64>,
) -> Result<Part, StoreError> {
    let from = after.map_or(0, |after| after + 1);
    let entries = store.read(journal, from, ENTRIES_AT_ONCE as usize)?;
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
    let through = entries
        .last()
        .map_or(after.unwrap_or(0), |last| last.position);
    let more_after = (entries.len() as u64 == ENTRIES_AT_ONCE).then_some(through);
    // The ends of the plays deleted that come after what was read.
    if let Some(last) = more_after {
        let ahead = store.read(journal, last + 1, ENDS_AHEAD as usize)?;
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
    Ok(Part {
        entries: erased.len() as u64,
        writes: ranges(&erased)
            .into_iter()
            .map(|(from, before)| Write::Erase {
                journal: journal.into(),
                from,
                before,
            })
            .collect(),
        more_after,
        from,
        through,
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
    use jukelet_core::storage::MemoryStore;
    use serde_json::{Value as Json, json};

    #[test]
    fn positions_that_follow_each_other_are_one_range() {
        let positions = BTreeSet::from([3, 4, 5, 9, 11, 12]);
        assert_eq!(ranges(&positions), [(3, 6), (9, 10), (11, 13)]);
        assert!(ranges(&BTreeSet::new()).is_empty());
    }

    fn mia() -> ConfigKey {
        "mia".parse().unwrap()
    }

    fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    fn started(number: u64, output: &str, date: Option<&str>) -> Json {
        let mut entry = json!({
            "version": 1,
            "session": format!("ses_{number:0>26}"),
            "at": 1_796_299_200_000_u64 + number * 1_000,
            "confidence": "trusted",
            "entry": "started",
            "item": "itm_00000000000000000000000002",
            "title": format!("Song {number}"),
            "owner": "mia",
            "output": output,
            "station": "hall",
            "origin": "device",
        });
        if let Some(date) = date {
            entry["date"] = json!(date);
        }
        entry
    }

    fn ended(number: u64) -> Json {
        json!({
            "version": 1,
            "session": format!("ses_{number:0>26}"),
            "entry": "ended",
            "heard-ms": 1_000,
            "finished": false,
        })
    }

    /// The plays `from` to `to` on `date`, each its start and its end.
    fn plays(from: u64, to: u64, date: &str) -> Vec<Json> {
        (from..=to)
            .flat_map(|number| [started(number, "tab", Some(date)), ended(number)])
            .collect()
    }

    fn append(store: &mut MemoryStore, entries: &[Json]) {
        let batch = (entries.iter())
            .map(|entry| Write::Append {
                journal: recorded::journal(&mia()),
                entry: serde_json::to_vec(entry).unwrap(),
            })
            .collect();
        store.apply(batch).unwrap();
    }

    fn name(store: &mut MemoryStore) {
        let put = Write::Put {
            collection: recorded::PROFILES.into(),
            key: "mia".into(),
            value: Vec::new(),
        };
        store.apply(vec![put]).unwrap();
    }

    /// The fold of Mia's history, in steps of at most `limit` entries, until it is up to date or has taken `steps`.
    fn fold(store: &mut MemoryStore, limit: u64, steps: usize) {
        for _ in 0..steps {
            let step = fold::step(store, &mia(), limit).unwrap();
            store.apply(step.writes).unwrap();
            if step.caught_up {
                return;
            }
        }
    }

    fn positions(store: &MemoryStore) -> Vec<u64> {
        let read = store.read(&recorded::journal(&mia()), 0, 100_000).unwrap();
        read.iter().map(|entry| entry.position).collect()
    }

    fn keys(store: &MemoryStore, collection: &str) -> Vec<String> {
        let records = store.scan(collection, "", 100_000).unwrap();
        records.into_iter().map(|record| record.key).collect()
    }

    fn open(store: &MemoryStore) -> Vec<String> {
        let folded = fold::folded(store, &mia()).unwrap().unwrap();
        folded.open.into_iter().map(|opened| opened.date).collect()
    }

    /// 2026-12-03, keeping detail from 2026-12-01 and totals from 2026-11-01.
    fn keeps() -> Keeps {
        Keeps {
            today: date("2026-12-03"),
            detail: date("2026-12-01"),
            totals: date("2026-11-01"),
        }
    }

    fn trimmed(store: &mut MemoryStore, stopped: bool) -> Trimmed {
        let step = trim(store, &mia(), keeps(), true, stopped).unwrap();
        store.apply(step.writes.clone()).unwrap();
        step
    }

    fn deleted(store: &mut MemoryStore, period: Period, after: Option<u64>) -> Deletion {
        let part = delete(store, &mia(), period, after).unwrap();
        store.apply(part.writes.clone()).unwrap();
        part
    }

    fn period(from: &str, to: &str) -> Period {
        Period {
            from: Some(date(from)),
            to: Some(date(to)),
        }
    }

    /// The trim erases no entry the fold has not read, so that every play counts in the totals before it goes; where
    /// the fold waits for a rebuild, or its record cannot be read, it trims as the household says.
    #[test]
    fn a_trim_erases_nothing_the_fold_has_not_read() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 4, "2026-10-20"));
        append(&mut store, &plays(5, 5, "2026-12-02"));
        fold(&mut store, 3, 1);

        let step = trimmed(&mut store, false);
        assert_eq!((step.entries, step.done), (3, true));
        assert_eq!(positions(&store), (4..=10).collect::<Vec<_>>());
        assert_eq!(
            keys(&store, &fold::days(&mia())),
            ["2026-10-20"],
            "the index bounds the plays of the day left"
        );

        let step = trimmed(&mut store, true);
        assert_eq!((step.entries, step.done), (5, true));
        assert_eq!(positions(&store), [9, 10]);

        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 4, "2026-10-20"));
        append(&mut store, &plays(5, 5, "2026-12-02"));
        store
            .apply(vec![Write::Put {
                collection: fold::FOLDED.into(),
                key: "mia".into(),
                value: b"not a record".to_vec(),
            }])
            .unwrap();
        trimmed(&mut store, false);
        assert_eq!(positions(&store), [9, 10]);
    }

    /// The trim takes away the totals, the day index and the fold's open plays of the days before the totals kept,
    /// and the index of the starts without a date it erases; the totals of later days stay after their detail goes.
    #[test]
    fn a_trim_erases_the_totals_older_than_those_kept() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 2, "2026-10-01"));
        append(&mut store, &[started(3, "kitchen", Some("2026-10-01"))]);
        append(&mut store, &[started(4, "tab", None), ended(4)]);
        append(&mut store, &plays(5, 6, "2026-11-20"));
        append(&mut store, &[started(7, "hall", Some("2026-11-20"))]);
        append(&mut store, &plays(8, 8, "2026-12-02"));
        fold(&mut store, 1_000, 1);
        assert_eq!(open(&store), ["2026-10-01", "2026-11-20"]);

        let step = trimmed(&mut store, false);
        assert_eq!((step.entries, step.days, step.done), (12, 1, true));
        assert_eq!(
            keys(&store, &fold::totals(&mia())),
            ["2026-11-20", "2026-12-02"]
        );
        assert_eq!(
            keys(&store, &fold::days(&mia())),
            ["2026-11-20", "2026-12-02"]
        );
        assert_eq!(open(&store), ["2026-11-20"]);
    }

    /// A step erases at most a thousand days' totals; the trim of the history goes on until none older is left.
    #[test]
    fn a_trim_erases_a_bounded_number_of_days_a_step() {
        let mut store = MemoryStore::default();
        let first = date("2020-01-01").days();
        let old: Vec<Write> = (0..1_500)
            .map(|day| Write::Put {
                collection: fold::totals(&mia()),
                key: Date::from_days(first + day).to_string(),
                value: b"{}".to_vec(),
            })
            .collect();
        store.apply(old).unwrap();
        let step = trimmed(&mut store, false);
        assert_eq!((step.days, step.done), (1_000, false));
        let step = trimmed(&mut store, false);
        assert_eq!((step.days, step.done), (500, true));
        assert!(keys(&store, &fold::totals(&mia())).is_empty());
    }

    /// A step erases no more days' totals than come to its bound of bytes, and at least one, however large: of days
    /// of 100 kB, two, and of one larger than the bound, that one alone.
    #[test]
    fn a_trim_erases_a_bounded_number_of_bytes_of_totals_a_step() {
        let mut store = MemoryStore::default();
        let first = date("2020-01-01").days();
        let mut old: Vec<Write> = (0..5)
            .map(|day| Write::Put {
                collection: fold::totals(&mia()),
                key: Date::from_days(first + day).to_string(),
                value: vec![b' '; 100_000],
            })
            .collect();
        old.push(Write::Put {
            collection: fold::totals(&mia()),
            key: Date::from_days(first + 5).to_string(),
            value: vec![b' '; fold::TOTALS_BYTES_AT_ONCE * 2],
        });
        store.apply(old).unwrap();
        let days: Vec<u64> = (0..4).map(|_| trimmed(&mut store, false).days).collect();
        assert_eq!(days, [2, 2, 1, 1]);
        assert!(keys(&store, &fold::totals(&mia())).is_empty());
    }

    /// A profile the configuration no longer has keeps its name while its history has totals, and loses it with the
    /// record of its fold once the trim leaves nothing of it.
    #[test]
    fn a_trim_takes_the_name_away_with_the_last_totals() {
        let mut store = MemoryStore::default();
        name(&mut store);
        append(&mut store, &plays(1, 1, "2026-11-10"));
        fold(&mut store, 1_000, 1);
        let step = trim(&store, &mia(), keeps(), false, false).unwrap();
        store.apply(step.writes).unwrap();
        assert!(!step.gone);
        assert_eq!(keys(&store, recorded::PROFILES), ["mia"]);

        let later = Keeps {
            totals: date("2026-11-11"),
            ..keeps()
        };
        let step = trim(&store, &mia(), later, false, false).unwrap();
        store.apply(step.writes).unwrap();
        assert!(step.gone);
        assert!(keys(&store, recorded::PROFILES).is_empty());
        assert!(keys(&store, fold::FOLDED).is_empty());
        assert!(keys(&store, &fold::days(&mia())).is_empty());
    }

    /// A deletion of a period takes its totals, its day index and the fold's open plays of its days with its plays,
    /// and leaves those of other days.
    #[test]
    fn a_deletion_of_a_period_takes_its_totals() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 2, "2026-12-01"));
        append(&mut store, &plays(3, 4, "2026-12-02"));
        append(&mut store, &[started(5, "kitchen", Some("2026-12-02"))]);
        append(&mut store, &plays(6, 6, "2026-12-03"));
        fold(&mut store, 1_000, 1);

        let part = deleted(&mut store, period("2026-12-02", "2026-12-02"), None);
        assert_eq!((part.entries, part.days, part.records), (5, 1, 2));
        assert!(part.erased() && part.more_after.is_none() && !part.gone);
        assert_eq!(
            keys(&store, &fold::totals(&mia())),
            ["2026-12-01", "2026-12-03"]
        );
        assert_eq!(
            keys(&store, &fold::days(&mia())),
            ["2026-12-01", "2026-12-03"]
        );
        assert!(open(&store).is_empty());
    }

    /// A deletion in parts erases the period's totals in every part, also those the fold makes between them, and keeps
    /// the day index a bound of where the period's plays that are left begin, until the last part takes it.
    #[test]
    fn a_deletion_in_parts_keeps_the_totals_no_more_than_the_history() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 300, "2026-12-01"));
        append(&mut store, &plays(301, 700, "2026-12-02"));
        append(&mut store, &plays(701, 800, "2026-12-03"));
        fold(&mut store, 1_000, 1);

        let part = deleted(&mut store, period("2026-12-01", "2026-12-02"), None);
        assert_eq!(
            (part.entries, part.days, part.more_after),
            (1_000, 2, Some(1_000))
        );
        assert!(keys(&store, &fold::totals(&mia())).is_empty());
        assert_eq!(keys(&store, &fold::days(&mia())), ["2026-12-02"]);
        let bound = store.get(&fold::days(&mia()), "2026-12-02").unwrap();
        assert_eq!(bound.as_deref(), Some(&b"1001"[..]));

        // The fold goes on between the parts, and counts the period's plays left again.
        fold(&mut store, 1_000, 2);
        assert_eq!(
            keys(&store, &fold::totals(&mia())),
            ["2026-12-02", "2026-12-03"]
        );
        let part = deleted(
            &mut store,
            period("2026-12-01", "2026-12-02"),
            part.more_after,
        );
        assert_eq!((part.entries, part.days, part.more_after), (400, 1, None));
        assert_eq!(keys(&store, &fold::totals(&mia())), ["2026-12-03"]);
        assert_eq!(keys(&store, &fold::days(&mia())), ["2026-12-03"]);
        assert_eq!(positions(&store), (1_401..=1_600).collect::<Vec<_>>());
    }

    /// A period whose plays the trim erased still has its totals: a part takes at most a thousand days of them, owes a
    /// purge for them alone, and answers a position to go on after that grows from part to part.
    #[test]
    fn a_deletion_of_totals_alone_goes_on_in_parts() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 1, "2026-12-03"));
        fold(&mut store, 1_000, 1);
        let first = date("2020-01-01").days();
        let old: Vec<Write> = (0..1_500)
            .map(|day| Write::Put {
                collection: fold::totals(&mia()),
                key: Date::from_days(first + day).to_string(),
                value: b"{}".to_vec(),
            })
            .collect();
        store.apply(old).unwrap();
        let years = Period {
            from: None,
            to: Some(date("2024-12-31")),
        };

        let part = deleted(&mut store, years, None);
        assert_eq!((part.entries, part.days), (0, 1_000));
        assert!(part.erased());
        let after = part.more_after.expect("totals are left");
        let part = deleted(&mut store, years, Some(after));
        assert_eq!((part.entries, part.days, part.more_after), (0, 500, None));
        assert_eq!(keys(&store, &fold::totals(&mia())), ["2026-12-03"]);

        let part = deleted(&mut store, years, None);
        assert!(!part.erased(), "nothing is left to delete: {part:?}");
    }

    /// A part that reads no entry and leaves totals to erase answers the position it was asked to go on after, so that
    /// the next part reads a start the household writes in between at the position after it.
    #[test]
    fn a_deletion_of_totals_alone_reads_a_start_written_between_its_parts() {
        let mut store = MemoryStore::default();
        append(&mut store, &plays(1, 1, "2026-12-03"));
        fold(&mut store, 1_000, 1);
        let first = date("2020-01-01").days();
        let old: Vec<Write> = (0..fold::TOTALS_AT_ONCE as i32 * 2)
            .map(|day| Write::Put {
                collection: fold::totals(&mia()),
                key: Date::from_days(first + day).to_string(),
                value: b"{}".to_vec(),
            })
            .collect();
        store.apply(old).unwrap();
        let since = Period {
            from: Some(date("2020-01-01")),
            to: None,
        };

        let part = deleted(&mut store, since, None);
        assert_eq!(part.more_after, Some(2), "the part read the play there is");
        let part = deleted(&mut store, since, Some(2));
        assert_eq!(part.entries, 0);
        assert_eq!(
            part.more_after,
            Some(2),
            "a part that read nothing stays where it was asked"
        );

        append(&mut store, &plays(2, 2, "2026-12-03"));
        assert_eq!(positions(&store), [3, 4]);
        let mut entries = 0;
        let mut after = part.more_after;
        while let Some(more) = after {
            let part = deleted(&mut store, since, Some(more));
            entries += part.entries;
            after = part.more_after;
        }
        assert_eq!(entries, 2, "the play written in between is deleted");
        assert!(positions(&store).is_empty());
        assert!(keys(&store, &fold::totals(&mia())).is_empty());
    }

    /// A whole history goes with all its totals and its index, and the records of its fold and its name go with the
    /// last part, also where the record of the fold cannot be read.
    #[test]
    fn a_whole_history_goes_with_its_totals_and_then_its_name() {
        let mut store = MemoryStore::default();
        name(&mut store);
        append(&mut store, &plays(1, 600, "2026-12-01"));
        append(&mut store, &[started(601, "tab", None), ended(601)]);
        fold(&mut store, 1_000, 2);
        store
            .apply(vec![Write::Put {
                collection: fold::FOLDED.into(),
                key: "mia".into(),
                value: b"not a record".to_vec(),
            }])
            .unwrap();

        let part = deleted(&mut store, Period::default(), None);
        assert_eq!(
            (part.entries, part.days, part.more_after),
            (1_000, 1, Some(1_000))
        );
        assert!(!part.gone);
        assert_eq!(keys(&store, recorded::PROFILES), ["mia"]);
        assert_eq!(keys(&store, fold::FOLDED), ["mia"]);
        let part = deleted(&mut store, Period::default(), part.more_after);
        assert_eq!((part.entries, part.more_after), (202, None));
        assert!(part.gone);
        for collection in [fold::totals(&mia()), fold::days(&mia())] {
            assert!(keys(&store, &collection).is_empty(), "{collection}");
        }
        assert!(keys(&store, fold::FOLDED).is_empty());
        assert!(keys(&store, recorded::PROFILES).is_empty());
    }

    /// Appends to Mia's interaction records a press dated `date`, as the node keeps them.
    fn interact(store: &mut MemoryStore, dates: &[Option<&str>]) {
        let batch = (dates.iter())
            .map(|date| {
                let mut record = json!({
                    "version": 1,
                    "interaction": "pressed",
                    "station": "hall",
                    "screen": "stories",
                    "placement": "sam",
                });
                if let Some(date) = date {
                    record["date"] = json!(date);
                }
                Write::Append {
                    journal: recorded::interactions(&mia()),
                    entry: serde_json::to_vec(&record).unwrap(),
                }
            })
            .collect();
        store.apply(batch).unwrap();
    }

    fn records(store: &MemoryStore) -> Vec<u64> {
        let read = store
            .read(&recorded::interactions(&mia()), 0, 100_000)
            .unwrap();
        read.iter().map(|entry| entry.position).collect()
    }

    /// The interaction records no fold has counted yet go with the deletion: all of them with a whole history, which is
    /// gone only with them, and those of the period's dates with a period.
    #[test]
    fn a_deletion_takes_the_interaction_records_not_counted_yet() {
        let mut store = MemoryStore::default();
        name(&mut store);
        append(&mut store, &plays(1, 2, "2026-12-02"));
        interact(
            &mut store,
            &[
                Some("2026-12-01"),
                Some("2026-12-02"),
                None,
                Some("2026-12-02"),
            ],
        );
        let part = deleted(&mut store, period("2026-12-02", "2026-12-02"), None);
        assert!(part.erased());
        assert_eq!(
            records(&store),
            [1, 3],
            "the other date's, and the one without a date, stay"
        );

        let part = deleted(&mut store, Period::default(), None);
        assert!(part.gone);
        assert!(records(&store).is_empty());
        assert!(keys(&store, recorded::PROFILES).is_empty());

        // A history of interaction records alone is deleted too.
        let mut store = MemoryStore::default();
        name(&mut store);
        interact(&mut store, &[Some("2026-12-02")]);
        let part = deleted(&mut store, Period::default(), None);
        assert!((part.erased(), part.gone) == (true, true));
        assert!(records(&store).is_empty());
    }

    /// The fold counts the interaction records and erases them, so a trim meets none but where the fold waits for a
    /// rebuild: then those dated before the detail kept go, with those without a date, and a profile taken out of the
    /// configuration stays named while any is left.
    #[test]
    fn a_trim_takes_the_old_interaction_records_where_the_fold_waits() {
        let mut store = MemoryStore::default();
        name(&mut store);
        interact(
            &mut store,
            &[
                Some("2026-11-20"),
                None,
                Some("2026-12-02"),
                Some("2026-11-20"),
            ],
        );
        let step = trim(&store, &mia(), keeps(), false, false).unwrap();
        assert_eq!(step.entries, 0, "the fold takes them");
        store.apply(step.writes).unwrap();
        assert_eq!(records(&store), [1, 2, 3, 4]);

        let step = trim(&store, &mia(), keeps(), false, true).unwrap();
        assert_eq!((step.entries, step.done, step.gone), (2, true, false));
        store.apply(step.writes).unwrap();
        assert_eq!(records(&store), [3, 4], "a trim cuts the beginning");
        assert_eq!(keys(&store, recorded::PROFILES), ["mia"]);

        fold(&mut store, 1_000, 1);
        assert!(
            records(&store).is_empty(),
            "the fold counts them and erases them"
        );
        assert_eq!(
            keys(&store, &fold::totals(&mia())),
            ["2026-11-20", "2026-12-02"]
        );
        let step = trim(&store, &mia(), keeps(), false, false).unwrap();
        assert!(!step.gone, "its totals are left");
    }
}
