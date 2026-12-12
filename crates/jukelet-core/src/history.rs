//! The history of what each profile listened to (ADR 0017, F-STAT-1, F-STAT-2, F-STAT-6): the recorder.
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

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, RecordId};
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
            if self.named.insert(seen.owner.clone()) {
                writes.push(Write::Put {
                    collection: PROFILES.into(),
                    key: alloc::format!("{}", seen.owner),
                    value: Vec::new(),
                });
            }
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
