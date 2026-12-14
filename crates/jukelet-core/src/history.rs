//! The history of what each profile listened to (ADR 0017, F-STAT-1, F-STAT-2, F-STAT-3, F-STAT-6): the recorder,
//! and the fold that makes totals of what it recorded.
//!
//! The recorder follows the sessions of Jukelet's outputs after each step, as the counters do. A session's owner whose
//! history is kept ([`Profile::history`](crate::profile::Profile::history)) gets two entries in its journal,
//! [`journal`]: one when the session's item is first heard, and one when the session ends, is replaced or the node
//! shuts down. Both name the session by a record identifier (ADR 0020) and go into the step's batch, so that a
//! power cut loses at most the end of what was playing; whoever reads the journal pairs them by the session.
//!
//! Nothing is recorded for a profile whose history is off, for a session that ended before it was heard (one only
//! ever paused too), for Jukelet's own announcements, which play no session, or for what an output plays that Jukelet
//! did not start. Where the owner's history is switched off while its session plays, the session ends in the history
//! at that step, with the time heard until then, and nothing after it is recorded; what was recorded before stays.
//! Where it is switched on while a session plays, that session is not recorded: recording starts with the next one.
//! A start that the store did not keep is written again at the next step, so that no end is written without it; one
//! that it kept is not, whatever else the store did not take, so that no session has two starts.
//! Progress and the counters of limits are kept apart, also where history is off (C-06).
//!
//! The first start written for a profile also names the profile in [`PROFILES`], so that the host finds every history,
//! also that of a profile the configuration no longer has, to keep it only as long as the household says and to
//! delete it (F-STAT-5). A history the host erased ([`Recorder::erased`]) is not written again: a session of it that
//! plays on is recorded no further, not even its end.
//!
//! The totals ([`Day`]) count, for each profile and household date, the plays that started on it and the time they
//! were heard, of all of them and of each item, artist and series. [`fold`] makes them of a journal's entries in their
//! order, from where the record [`Folded`] says the last fold stopped; it reads and writes nothing itself, so that the
//! host folds a part at a time, keeps the totals with that record in one batch, and makes them again from the
//! journal.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, RecordId, Slug};
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};
use crate::time::{Confidence, Date, Now};

/// The version of the entries this recorder writes.
pub const VERSION: u32 = 1;

/// What the name of every journal of history begins with: [`journal`] adds the profile's key.
pub const JOURNALS: &str = "history/";

/// The collection that names each profile with a history: a record under the profile's key, with nothing in it. The
/// recorder writes it in the batch of the first start it writes for a profile it does not know to be named, and the
/// host takes it away with the profile's whole history.
pub const PROFILES: &str = "history-profiles";

/// The journal of the history of `profile`.
pub fn journal(profile: &ConfigKey) -> String {
    alloc::format!("{JOURNALS}{profile}")
}

/// An entry of a profile's history, as its journal keeps it: JSON with a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Entry {
    /// The form of the entry: [`VERSION`].
    pub version: u32,
    /// The session the entry belongs to: its start and its end carry the same one.
    pub session: RecordId,
    /// The time service's time when it happened, in milliseconds since 1970, and its confidence (ADR 0018); none
    /// before the time service's first reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    #[serde(flatten)]
    pub what: What,
}

/// What an entry says.
// A start is larger than an end; an entry lives only while it is written or read, so its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "entry")]
pub enum What {
    /// The session's item was first heard.
    #[serde(rename_all = "kebab-case")]
    Started {
        item: ItemId,
        /// The item's title as it was asked for.
        title: String,
        /// The profile that owns the session.
        owner: ConfigKey,
        /// The output that plays it.
        output: ConfigKey,
        /// The station whose press, or whose output, played it; none for an output no station plays on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        station: Option<ConfigKey>,
        origin: Origin,
        /// The household date it started on, as ISO 8601 writes it: the date its time counts to. None before the
        /// time service's first reading.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
        /// The nearest container of the item that its source describes as an artist, which its totals count to;
        /// none for an item inside no artist, and in entries written before totals were kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artist: Option<ItemId>,
        /// The series whose list has the item, the first in the order of the configuration's keys, which its totals
        /// count to; none for an item of no series, and in entries written before totals were kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        series: Option<ConfigKey>,
    },
    /// The session ended, was replaced, or the node shut down while it played.
    #[serde(rename_all = "kebab-case")]
    Ended {
        /// How long it was heard: playing, not paused and not interrupted by an announcement, in milliseconds.
        heard_ms: u64,
        /// Whether its owner finished the item with it (F-PRG-4); never for a live stream.
        finished: bool,
    },
}

/// What started a session (F-STAT-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// A press on a surface of a station.
    Device,
    /// A user of the remote.
    Remote,
    /// The action of the rule.
    Rule(ConfigKey),
    /// A queue that went on by itself after the item before.
    Queue,
}

/// A session as the recorder sees it after a step.
pub(crate) struct Seen<'a> {
    pub(crate) output: &'a ConfigKey,
    /// Which session it is: another number is another session.
    pub(crate) session: u64,
    pub(crate) item: ItemId,
    pub(crate) title: &'a str,
    pub(crate) owner: &'a ConfigKey,
    pub(crate) station: Option<&'a ConfigKey>,
    pub(crate) origin: Origin,
    /// Whether it is heard now: playing, not paused or interrupted.
    pub(crate) heard: bool,
    /// Whether its owner keeps history.
    pub(crate) recorded: bool,
}

/// What a play's totals count to besides its item, as the recorder writes it in the play's start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Keys {
    pub(crate) artist: Option<ItemId>,
    pub(crate) series: Option<ConfigKey>,
}

/// A session whose start is in its owner's history.
#[derive(Debug, Clone)]
struct Open {
    session: u64,
    id: RecordId,
    owner: ConfigKey,
    item: ItemId,
    /// The household date it started on; none before the time service's first reading.
    date: Option<Date>,
    heard: bool,
    heard_ms: u64,
}

/// The recorder: the sessions whose start it wrote and whose end it has not, by their outputs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Recorder {
    open: BTreeMap<ConfigKey, Open>,
    /// The items that the step's ends of sessions finished, by their owners (F-PRG-4).
    finished: Vec<(ConfigKey, ItemId)>,
    /// The node shut down: what played is ended in the history, and nothing more is recorded.
    shut: bool,
    /// The sessions that played while their owner's history was off, or whose history was erased while they played,
    /// by their outputs: they are not recorded, also once the history is switched on.
    passed_over: BTreeMap<ConfigKey, u64>,
    /// The profiles that [`PROFILES`] names, as far as the store is known to have kept them.
    named: BTreeSet<ConfigKey>,
}

impl Recorder {
    /// Counts `millis` of heard time for the sessions heard now.
    pub(crate) fn pass(&mut self, millis: u32) {
        for open in (self.open.values_mut()).filter(|open| open.heard) {
            open.heard_ms = open.heard_ms.saturating_add(u64::from(millis));
        }
    }

    /// `owner` finished `item` with the end of a session.
    pub(crate) fn finished(&mut self, owner: &ConfigKey, item: ItemId) {
        self.finished.push((owner.clone(), item));
    }

    /// Ends every session in the history at the next settling, and records nothing after it.
    pub(crate) fn shut_down(&mut self) {
        self.shut = true;
    }

    /// The profiles that [`PROFILES`] names, as the store kept them; the keys of the records that name none.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            match record.key.parse::<ConfigKey>() {
                Ok(profile) => {
                    self.named.insert(profile);
                }
                Err(_) => unread.push(record.key),
            }
        }
        unread
    }

    /// The host erased the history of `profile`: of the plays that started on the household dates from `from` to
    /// `to`, both in it and either open, or all of it without either. Its sessions that play now and that the erasure
    /// holds are recorded no further, not even their ends, so that nothing of what was erased is written again; a
    /// session without a date is held only by an erasure of every date. `gone` says that the profile's record in
    /// [`PROFILES`] went in the same batch, so that its next start writes it again.
    pub(crate) fn erased(
        &mut self,
        profile: &ConfigKey,
        from: Option<Date>,
        to: Option<Date>,
        gone: bool,
    ) {
        let every = from.is_none() && to.is_none();
        let held = |open: &Open| {
            open.owner == *profile
                && (every
                    || open.date.is_some_and(|date| {
                        from.is_none_or(|from| from <= date) && to.is_none_or(|to| date <= to)
                    }))
        };
        let forgotten: Vec<ConfigKey> = (self.open.iter())
            .filter(|(_, open)| held(open))
            .map(|(output, _)| output.clone())
            .collect();
        for output in forgotten {
            if let Some(open) = self.open.remove(&output) {
                self.passed_over.insert(output, open.session);
            }
        }
        if gone {
            self.named.remove(profile);
        }
    }

    /// The store did not take `writes`: the sessions whose starts were among them are written again at the next
    /// settling, so that no end is written for a start the history does not have. A start that is not among them was
    /// kept, by this batch's settling or another's, and is not written again, so that no session has two starts in the
    /// history. The ends among them are lost, as to a power cut.
    pub(crate) fn not_kept(&mut self, writes: &[Write]) {
        // Only the journals of history: an entry of another journal is never read as one of history, whatever it
        // holds.
        let lost: Vec<RecordId> = (writes.iter())
            .filter_map(|write| match write {
                Write::Append { journal, entry } if journal.starts_with(JOURNALS) => {
                    serde_json::from_slice::<Entry>(entry).ok()
                }
                _ => None,
            })
            .filter(|entry| matches!(entry.what, What::Started { .. }))
            .map(|entry| entry.session)
            .collect();
        self.open.retain(|_, open| !lost.contains(&open.id));
        // A record naming a profile that was not kept is written again with its next start.
        for write in writes {
            if let Write::Put {
                collection, key, ..
            } = write
                && collection == PROFILES
                && let Ok(profile) = key.parse::<ConfigKey>()
            {
                self.named.remove(&profile);
            }
        }
    }

    /// Follows the sessions as they are after a step, at `now`: the writes that add the entries of the sessions first
    /// heard, and of those that ended. `id` makes the identifier of a session, with the write that keeps how
    /// far identifiers go; `keys` says what an item's totals count to besides the item.
    pub(crate) fn settle(
        &mut self,
        now: Option<&Now>,
        seen: &[Seen<'_>],
        mut id: impl FnMut() -> (RecordId, Option<Write>),
        keys: impl Fn(ItemId) -> Keys,
    ) -> Vec<Write> {
        let finished = core::mem::take(&mut self.finished);
        let mut writes = Vec::new();
        // A session ends in the history when it is gone, when its owner's history is switched off, and at shutdown.
        let gone: Vec<ConfigKey> = (self.open.iter())
            .filter(|(output, open)| {
                self.shut
                    || !(seen.iter()).any(|seen| {
                        seen.output == *output && seen.session == open.session && seen.recorded
                    })
            })
            .map(|(output, _)| output.clone())
            .collect();
        for output in gone {
            let Some(open) = self.open.remove(&output) else {
                continue;
            };
            let finished = finished.contains(&(open.owner.clone(), open.item));
            writes.push(append(
                &open.owner,
                open.id,
                now,
                What::Ended {
                    heard_ms: open.heard_ms,
                    finished,
                },
            ));
        }
        if self.shut {
            return writes;
        }
        (self.passed_over).retain(|output, session| {
            (seen.iter()).any(|seen| seen.output == output && seen.session == *session)
        });
        for seen in seen {
            if let Some(open) = self.open.get_mut(seen.output) {
                open.heard = seen.heard;
                continue;
            }
            if !seen.recorded {
                self.passed_over.insert(seen.output.clone(), seen.session);
            }
            let passed_over = self.passed_over.get(seen.output) == Some(&seen.session);
            if passed_over || !seen.heard {
                continue;
            }
            let (session, reserved) = id();
            writes.extend(reserved);
            writes.extend(self.name(seen.owner));
            let Keys { artist, series } = keys(seen.item);
            writes.push(append(
                seen.owner,
                session,
                now,
                What::Started {
                    item: seen.item,
                    title: seen.title.into(),
                    owner: seen.owner.clone(),
                    output: seen.output.clone(),
                    station: seen.station.cloned(),
                    origin: seen.origin.clone(),
                    date: now.map(|now| alloc::format!("{}", now.date)),
                    artist,
                    series,
                },
            ));
            self.open.insert(
                seen.output.clone(),
                Open {
                    session: seen.session,
                    id: session,
                    owner: seen.owner.clone(),
                    item: seen.item,
                    date: now.map(|now| now.date),
                    heard: seen.heard,
                    heard_ms: 0,
                },
            );
        }
        writes
    }
}

/// The write that appends to `owner`'s history the entry of `session` that says `what`, at `now`.
fn append(owner: &ConfigKey, session: RecordId, now: Option<&Now>, what: What) -> Write {
    let entry = Entry {
        version: VERSION,
        session,
        at: now.map(|now| now.unix_ms),
        confidence: now.map(|now| now.confidence),
        what,
    };
    Write::Append {
        journal: journal(owner),
        entry: serde_json::to_vec(&entry).expect("an entry of history is written as JSON"),
    }
}

// The interactions.

/// The version of the interaction records this recorder writes.
pub const INTERACTIONS_VERSION: u32 = 1;

/// What the name of every journal of interaction records begins with: [`interactions`] adds the profile's key.
pub const INTERACTIONS: &str = "interactions/";

/// The journal of the interaction records of `profile`.
pub fn interactions(profile: &ConfigKey) -> String {
    alloc::format!("{INTERACTIONS}{profile}")
}

/// An interaction record of a profile (ADR 0017, F-STAT-2), as its journal keeps it: JSON with a version. It is written
/// only for a profile whose statistics are kept ([`Profile::statistics`](crate::profile::Profile::statistics)), and it
/// lives only until [`fold_interactions`] has counted it in the profile's totals, which keep nothing of it but counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Interaction {
    /// The form of the record: [`INTERACTIONS_VERSION`].
    pub version: u32,
    /// The time service's time when it happened, in milliseconds since 1970, and its confidence (ADR 0018); none
    /// before the time service's first reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    /// The household date it counts to, as ISO 8601 writes it: the date it happened on, and for a count the date
    /// counted. None before the time service's first reading, which counts to no day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(flatten)]
    pub what: Did,
}

/// What an interaction record says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "interaction")]
pub enum Did {
    /// A key of the station showing this placement of a screen of the configuration was pressed while the profile was
    /// active there.
    #[serde(rename_all = "kebab-case")]
    Pressed {
        station: ConfigKey,
        screen: ConfigKey,
        placement: Slug,
    },
    /// A press on the station asked for what the rule restricts for the profile.
    #[serde(rename_all = "kebab-case")]
    Blocked {
        station: ConfigKey,
        rule: ConfigKey,
        asked: Asked,
    },
    /// Wrong PINs entered while the profile was active locked the station's switching to profiles with a PIN.
    #[serde(rename_all = "kebab-case")]
    Locked { station: ConfigKey },
    /// A press asked for a profile with a PIN while that switching was locked; which profile is not said.
    #[serde(rename_all = "kebab-case")]
    SwitchRefused { station: ConfigKey },
    /// The count of a counter of limits for the profile when its date ended: items, or whole minutes for a counter of
    /// time, and the least count a rule compared it with then (the limit), if one did.
    #[serde(rename_all = "kebab-case")]
    Counted {
        counter: Slug,
        count: u32,
        #[serde(default, skip_serializing_if = "core::ops::Not::not")]
        minutes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
}

/// What a press asked for that a rule restricted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asked {
    Play,
    Volume,
    Explore,
    Open,
    Resume,
}

/// The write that appends to `profile`'s interaction records what it `did` at `now`, counted to `date`.
pub(crate) fn interacted(
    profile: &ConfigKey,
    now: Option<&Now>,
    date: Option<Date>,
    what: Did,
) -> Write {
    let record = Interaction {
        version: INTERACTIONS_VERSION,
        at: now.map(|now| now.unix_ms),
        confidence: now.map(|now| now.confidence),
        date: date.map(|date| alloc::format!("{date}")),
        what,
    };
    Write::Append {
        journal: interactions(profile),
        entry: serde_json::to_vec(&record).expect("an interaction record is written as JSON"),
    }
}

impl Recorder {
    /// The write that names `profile` in [`PROFILES`], where the store is not known to have it: the host folds and
    /// keeps only the histories named there.
    pub(crate) fn name(&mut self, profile: &ConfigKey) -> Option<Write> {
        self.named.insert(profile.clone()).then(|| Write::Put {
            collection: PROFILES.into(),
            key: alloc::format!("{profile}"),
            value: Vec::new(),
        })
    }
}

// The totals.

/// The version of the totals of a day and of the record of a fold that [`fold`] writes.
pub const TOTALS_VERSION: u32 = 1;

/// How many items, artists and series each the totals of one profile's day name at most. A play of one more counts to
/// the day's [`Other`] of its kind, so that a day's record stays small however much is played; a row stays whole, as
/// what counts to it after the limit is reached still counts to it.
pub const NAMED_A_DAY: usize = 100;

/// Plays and the time they were heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Count {
    /// The plays that started.
    #[serde(default)]
    pub plays: u64,
    /// How long they were heard, in milliseconds, as the ends of the plays say; a play whose end was lost counts none.
    #[serde(default)]
    pub heard_ms: u64,
}

/// The totals of the plays of a profile that started on one household date (ADR 0017's rollup of a day): all of
/// them, and those of each item, artist and series.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Day {
    /// The form of the record: [`TOTALS_VERSION`].
    pub version: u32,
    /// Every play of the day.
    #[serde(flatten)]
    pub all: Count,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<ItemId, Count>,
    /// The plays of an item inside an artist, by the artist.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub artists: BTreeMap<ItemId, Count>,
    /// The plays of an entry of a series, by the series.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub series: BTreeMap<ConfigKey, Count>,
    /// The plays of the items, artists and series that the day met after it had named [`NAMED_A_DAY`] of their kind,
    /// and the presses and refusals past [`PLACEMENTS_A_DAY`] and [`NAMED_A_DAY`].
    #[serde(default)]
    pub other: Other,
    /// The presses on placements while the profile was active, by screen and placement; at most [`PLACEMENTS_A_DAY`]
    /// placements a day.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presses: BTreeMap<ConfigKey, BTreeMap<Slug, u64>>,
    /// The presses a rule refused, by the rule.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blocked: BTreeMap<ConfigKey, u64>,
    /// The switching that wrong PINs locked.
    #[serde(default, skip_serializing_if = "Switching::is_empty")]
    pub switching: Switching,
    /// Each counter of limits as it was when the day ended, by the counter.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits: BTreeMap<Slug, Limit>,
}

impl Day {
    /// Whether the day's totals count nothing of the interaction records: no press, refusal, lock or count.
    pub fn no_interactions(&self) -> bool {
        self.presses.is_empty()
            && self.blocked.is_empty()
            && self.switching.is_empty()
            && self.limits.is_empty()
            && self.other.presses == 0
            && self.other.blocked == 0
    }

    /// Takes from `day` what its totals count of the interaction records, in place of this day's.
    pub fn take_interactions(&mut self, day: Day) {
        self.presses = day.presses;
        self.blocked = day.blocked;
        self.switching = day.switching;
        self.limits = day.limits;
        self.other.presses = day.other.presses;
        self.other.blocked = day.other.blocked;
    }
}

/// How many placements the totals of one profile's day count presses of at most. Presses of one more count to the day's
/// [`Other::presses`]: a placement among them may look unpressed, which whoever reads them is told by that count. A
/// household has fewer placements than this on the screens a profile uses in a day.
pub const PLACEMENTS_A_DAY: usize = 500;

/// How often wrong PINs locked the switching of a station while the profile was active, and how often a press asked
/// for a profile with a PIN while it was locked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Switching {
    #[serde(default)]
    pub locked: u64,
    #[serde(default)]
    pub refused: u64,
}

impl Switching {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A counter of limits at the end of a day: its count, whether it counts minutes, and the least count a rule compared
/// it with then.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Limit {
    pub count: u32,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub minutes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The plays that count to no row of their kind in a day's totals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Other {
    #[serde(default)]
    pub items: Count,
    #[serde(default)]
    pub artists: Count,
    #[serde(default)]
    pub series: Count,
    /// The presses on placements past [`PLACEMENTS_A_DAY`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub presses: u64,
    /// The refused presses of rules past [`NAMED_A_DAY`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blocked: u64,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// How far the totals of a profile's history are made: the position of the last entry folded into them, and the plays
/// whose start was folded and whose end was not yet. It is kept in the batch of the totals it made, so that each entry
/// counts once whatever stops the node, and nothing before it is needed again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Folded {
    /// The form of the record: [`TOTALS_VERSION`].
    pub version: u32,
    /// The position of the last entry folded; 0 before the first.
    pub position: u64,
    /// The plays whose start was folded and whose end was not, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<Opened>,
}

/// A play whose start was folded, with what its end counts to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Opened {
    pub session: RecordId,
    pub output: ConfigKey,
    /// The household date it started on, as ISO 8601 writes it.
    pub date: String,
    pub item: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<ItemId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<ConfigKey>,
}

impl Opened {
    /// The household date it started on.
    pub fn date(&self) -> Option<Date> {
        self.date.parse().ok()
    }
}

/// What a fold met besides the totals: the days whose totals it changed, and for the day index the first position of
/// the starts of each date and the positions of the starts without a date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folding {
    pub changed: BTreeSet<Date>,
    pub first: BTreeMap<Date, u64>,
    pub undated: Vec<u64>,
}

/// The dates whose totals a fold of `entries` after `folded` changes, which the caller reads before it folds: those of
/// the starts among them, and those of the plays whose end they may hold.
pub fn dates(folded: &Folded, entries: &[(u64, Entry)]) -> BTreeSet<Date> {
    let started = (entries.iter()).filter_map(|(_, entry)| match &entry.what {
        What::Started { date, .. } => date.as_deref().and_then(|date| date.parse().ok()),
        What::Ended { .. } => None,
    });
    (folded.open.iter())
        .filter_map(Opened::date)
        .chain(started)
        .collect()
}

/// Folds `entries`, which follow `folded`'s position in a profile's journal, in their order, into the totals `days`,
/// which hold every date [`dates`] gives that has totals already; `through` is the position of the last entry read,
/// which may be one that could not be read and is not among them.
///
/// A play counts to the household date it started on, with its item, artist and series, when its start is folded, and
/// its heard time when its end is, on whatever date that comes. Its end is found by its session, as `history.list`
/// pairs them, wherever it comes: but one session plays on a speaker at a time, so a play still open when a later start
/// comes on the same speaker has lost its end, as after a power cut, and counts no heard time. A play without a date,
/// from before the node read its clock, counts to no day, as no period of `history.list` has it.
pub fn fold(
    folded: &mut Folded,
    days: &mut BTreeMap<Date, Day>,
    entries: &[(u64, Entry)],
    through: u64,
) -> Folding {
    let mut folding = Folding::default();
    for (position, entry) in entries {
        match &entry.what {
            What::Started {
                item,
                output,
                date,
                artist,
                series,
                ..
            } => {
                (folded.open).retain(|open| open.output != *output);
                let Some(date) = date.as_deref().and_then(|date| date.parse::<Date>().ok()) else {
                    folding.undated.push(*position);
                    continue;
                };
                folding.first.entry(date).or_insert(*position);
                folding.changed.insert(date);
                let day = days.entry(date).or_default();
                count(day, *item, *artist, series.as_ref(), true, |count| {
                    count.plays = count.plays.saturating_add(1);
                });
                folded.open.push(Opened {
                    session: entry.session,
                    output: output.clone(),
                    date: alloc::format!("{date}"),
                    item: *item,
                    artist: *artist,
                    series: series.clone(),
                });
            }
            What::Ended { heard_ms, .. } => {
                let Some(at) = (folded.open.iter()).position(|open| open.session == entry.session)
                else {
                    continue;
                };
                let open = folded.open.remove(at);
                let Some(date) = open.date() else {
                    continue;
                };
                folding.changed.insert(date);
                let day = days.entry(date).or_default();
                count(
                    day,
                    open.item,
                    open.artist,
                    open.series.as_ref(),
                    false,
                    |count| count.heard_ms = count.heard_ms.saturating_add(*heard_ms),
                );
            }
        }
    }
    folded.version = TOTALS_VERSION;
    folded.position = folded.position.max(through);
    for date in &folding.changed {
        if let Some(day) = days.get_mut(date) {
            day.version = TOTALS_VERSION;
        }
    }
    folding
}

/// Adds to the day's totals with `add`: to all of them, and to the rows of the item, its artist and its series. A start
/// (`starting`) gives a row to one the day has not named while it names fewer than [`NAMED_A_DAY`] of its kind; past
/// that, and for an end whose start found no row, it adds to the day's other plays of the kind.
fn count(
    day: &mut Day,
    item: ItemId,
    artist: Option<ItemId>,
    series: Option<&ConfigKey>,
    starting: bool,
    add: impl Fn(&mut Count),
) {
    add(&mut day.all);
    add(row(&mut day.items, &mut day.other.items, &item, starting));
    if let Some(artist) = artist {
        add(row(
            &mut day.artists,
            &mut day.other.artists,
            &artist,
            starting,
        ));
    }
    if let Some(series) = series {
        add(row(
            &mut day.series,
            &mut day.other.series,
            series,
            starting,
        ));
    }
}

/// The row of `key` among `named`, made by a start while there is room, or else `other`.
fn row<'a, K: Ord + Clone>(
    named: &'a mut BTreeMap<K, Count>,
    other: &'a mut Count,
    key: &K,
    starting: bool,
) -> &'a mut Count {
    let room = starting && named.len() < NAMED_A_DAY;
    if named.contains_key(key) || room {
        return named.entry(key.clone()).or_default();
    }
    other
}

/// The dates whose totals a fold of the interaction records `records` changes, which the caller reads before it folds.
pub fn interaction_dates(records: &[(u64, Interaction)]) -> BTreeSet<Date> {
    (records.iter())
        .filter_map(|(_, record)| record.date.as_deref()?.parse().ok())
        .collect()
}

/// Folds the interaction records `records` of a profile into the totals `days`, which hold every date
/// [`interaction_dates`] gives that has totals already, and returns the dates whose totals it changed. A record counts
/// to the household date it names; one without a date, from before the node read its clock, counts to no day. A count
/// of a counter keeps the largest count the day's records name, so that a count recorded twice counts once.
///
/// The records live only until they are folded: the caller erases those it folded in the batch that keeps the totals,
/// so that each counts once whatever stops the node, and the journal holds only what is not counted yet.
pub fn fold_interactions(
    days: &mut BTreeMap<Date, Day>,
    records: &[(u64, Interaction)],
) -> BTreeSet<Date> {
    let mut changed = BTreeSet::new();
    for (_, record) in records {
        let Some(date) = (record.date.as_deref()).and_then(|date| date.parse::<Date>().ok()) else {
            continue;
        };
        let day = days.entry(date).or_default();
        match &record.what {
            Did::Pressed {
                screen, placement, ..
            } => {
                let named: usize = day.presses.values().map(BTreeMap::len).sum();
                let known = (day.presses.get(screen))
                    .is_some_and(|placements| placements.contains_key(placement));
                match known || named < PLACEMENTS_A_DAY {
                    true => {
                        let count = (day.presses.entry(screen.clone()).or_default())
                            .entry(placement.clone())
                            .or_default();
                        *count = count.saturating_add(1);
                    }
                    false => day.other.presses = day.other.presses.saturating_add(1),
                }
            }
            Did::Blocked { rule, .. } => {
                match day.blocked.contains_key(rule) || day.blocked.len() < NAMED_A_DAY {
                    true => {
                        let count = day.blocked.entry(rule.clone()).or_default();
                        *count = count.saturating_add(1);
                    }
                    false => day.other.blocked = day.other.blocked.saturating_add(1),
                }
            }
            Did::Locked { .. } => {
                day.switching.locked = day.switching.locked.saturating_add(1);
            }
            Did::SwitchRefused { .. } => {
                day.switching.refused = day.switching.refused.saturating_add(1);
            }
            Did::Counted {
                counter,
                count,
                minutes,
                limit,
            } => {
                if !day.limits.contains_key(counter) && day.limits.len() >= NAMED_A_DAY {
                    continue;
                }
                let kept = day.limits.entry(counter.clone()).or_default();
                if *count >= kept.count {
                    *kept = Limit {
                        count: *count,
                        minutes: *minutes,
                        limit: *limit,
                    };
                }
            }
        }
        day.version = TOTALS_VERSION;
        changed.insert(date);
    }
    changed
}
