//! Listening progress (ADR 0012; F-PRG-1, F-PRG-4, F-PRG-6): how far each profile got in each item, and whether it
//! finished it.
//!
//! A record is kept per profile and item: the last position, the item's length if the output said it, and the mark of
//! a finished item. Only what Jukelet started counts: the position comes from the output's reports about the request
//! the core gave it, and a request the output stopped for someone else is left where it was last seen (F-PRG-6). A live
//! stream has no progress. A record is written when its session pauses, ends or is replaced, when the node shuts
//! down, and otherwise each time the position has moved [`WRITE_EVERY`] since it was last written, so that a power
//! cut loses at most that much (NF-REL-2).
//!
//! Finished is decided when playback of the item ends or is left: by the household's rule, a share of the item
//! listened to, or all but its last seconds. An item whose length is unknown is never finished by the rule. An item
//! that the output stopped by itself within [`END_SEEN`] of its end came to its end and is finished: otherwise it
//! would start again a moment before its end, and end, and never be finished (found by the review of D2). Of an item
//! whose length is unknown the core cannot tell an end from a failure or a takeover (contract 0.4 does not tell them
//! apart), so its position is kept; it is finished when, started again from there, it stops by itself within
//! [`END_SEEN`]: it was at its end (found by the second review of D2). Once finished, an item stays finished, also when it is played again (a user steps back with the commands of row D4).
//! The time and node of an update and the reset generation of ADR 0012 come with what needs them (merging between
//! nodes, the restart of a series).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps progress records, under the key `<profile>/<item>`.
pub const COLLECTION: &str = "progress";

/// How far the position moves between two writes while an item plays (ADR 0012: "at most once per configured
/// interval (default 30 s)"). The interval is not configured yet.
pub const WRITE_EVERY: u64 = 30_000;

/// How far before its end an item that the output stopped by itself may have been last seen and still count as
/// having come to its end: outputs report the position every second or so, and a speaker asked now and then a little
/// later. One stopped by itself further from its end was taken over by someone else (F-PRG-6).
pub const END_SEEN: u64 = 10_000;

/// How far a profile got in an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Progress {
    /// Where the listener left it, in milliseconds from its start.
    pub position_ms: u64,
    /// How long it is, if the output said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub finished: bool,
    /// When the profile last played the item, as a count the node raises with every record it changes: the larger,
    /// the later. The core has no clock; "continue series" in mode `resume` takes the unfinished entry played last.
    #[serde(default)]
    pub played: u64,
    /// How many times the record was reset by a restart of a series (ADR 0012, F-PRG-5): when nodes merge their
    /// records, the higher generation wins, so that a late update from another node does not bring old progress back.
    #[serde(default)]
    pub generation: u32,
}

/// When an item counts as finished (F-PRG-4): the household's `finished-rule`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishedRule {
    /// At least this many thousandths of it were listened to.
    ListenedShare { permille: u16 },
    /// At most this many milliseconds of it are left.
    Remaining { ms: u64 },
}

impl Default for FinishedRule {
    /// Nine tenths listened to, as the draft's example has it.
    fn default() -> Self {
        FinishedRule::ListenedShare { permille: 900 }
    }
}

impl FinishedRule {
    /// Whether an item left at `position_ms` of `duration_ms` is finished; one of unknown length is not.
    pub fn finished(&self, position_ms: u64, duration_ms: Option<u64>) -> bool {
        let Some(duration) = duration_ms.filter(|duration| *duration > 0) else {
            return false;
        };
        match *self {
            FinishedRule::ListenedShare { permille } => {
                u128::from(position_ms) * 1000 >= u128::from(duration) * u128::from(permille)
            }
            FinishedRule::Remaining { ms } => position_ms.saturating_add(ms) >= duration,
        }
    }
}

/// The progress records the node keeps, for every profile and item.
#[derive(Debug, Clone, Default)]
pub(crate) struct Progresses {
    records: BTreeMap<(ConfigKey, ItemId), Progress>,
    pub(crate) rule: FinishedRule,
    /// The count of the next record that changes, above every [`Progress::played`] kept.
    played: u64,
}

impl Progresses {
    pub(crate) fn new(rule: FinishedRule) -> Self {
        Self {
            records: BTreeMap::new(),
            rule,
            played: 1,
        }
    }

    pub(crate) fn get(&self, profile: &ConfigKey, item: ItemId) -> Option<&Progress> {
        self.records.get(&(profile.clone(), item))
    }

    /// Where `profile` left `item`, for a play that goes on from there: unless it finished it or never began, then from
    /// its start. Whether a play goes on from there is `core.resume`'s (D234).
    pub(crate) fn start(&self, profile: &ConfigKey, item: ItemId) -> u64 {
        match self.get(profile, item) {
            Some(progress) if !progress.finished => progress.position_ms,
            _ => 0,
        }
    }

    /// Records where `profile` is in `item`; `left` when playback ends or is left there, which is when the rule
    /// decides whether it is finished. Returns the write that keeps it, if it changed.
    /// `ended` when the output stopped it by itself, and `from_ms` where its session was asked to start.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        position_ms: u64,
        duration_ms: Option<u64>,
        left: bool,
        ended: bool,
        from_ms: u64,
    ) -> Option<Write> {
        let finishes = self.finishes(
            profile,
            item,
            position_ms,
            duration_ms,
            left,
            ended,
            from_ms,
        );
        let entry = self.records.entry((profile.clone(), item)).or_default();
        let before = *entry;
        entry.position_ms = position_ms;
        entry.duration_ms = duration_ms.or(entry.duration_ms);
        entry.finished |= finishes;
        if *entry == before {
            return None;
        }
        entry.played = self.played;
        self.played += 1;
        Some(Write::Put {
            collection: COLLECTION.into(),
            key: key(profile, item),
            value: serde_json::to_vec(entry).expect("a progress record is written as JSON"),
        })
    }

    /// Whether playback of `item` that `profile` left at `position_ms` finishes it, as [`record`](Self::record) takes it:
    /// where it was left past the household's rule, or where it ended by itself at its end.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finishes(
        &self,
        profile: &ConfigKey,
        item: ItemId,
        position_ms: u64,
        duration_ms: Option<u64>,
        left: bool,
        ended: bool,
        from_ms: u64,
    ) -> bool {
        let duration_ms = duration_ms.or_else(|| {
            (self.records.get(&(profile.clone(), item))).and_then(|kept| kept.duration_ms)
        });
        let at_end = match duration_ms {
            Some(duration) => position_ms.saturating_add(END_SEEN) >= duration,
            None => from_ms > 0 && position_ms.saturating_sub(from_ms) < END_SEEN,
        };
        left && (self.rule.finished(position_ms, duration_ms) || (ended && at_end))
    }

    /// Corrects how far `profile` got in `item`, as the API's commands of F-PRG-5 do: `change` is applied to its record,
    /// or to an empty one. Returns the write that keeps it, if it changed. A correction is no playing: it leaves when the
    /// item was played as it was.
    pub(crate) fn correct(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        change: impl FnOnce(&mut Progress),
    ) -> Option<Write> {
        let record = (profile.clone(), item);
        let mut entry = self.records.get(&record).copied().unwrap_or_default();
        let before = entry;
        change(&mut entry);
        if entry == before {
            return None;
        }
        self.records.insert(record, entry);
        Some(Write::Put {
            collection: COLLECTION.into(),
            key: key(profile, item),
            value: serde_json::to_vec(&entry).expect("a progress record is written as JSON"),
        })
    }

    /// Puts back the record `profile` had of `item`, or none, as "oops" does (D72). Returns the write that keeps it,
    /// if it changed.
    pub(crate) fn put_back(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        record: Option<Progress>,
    ) -> Option<Write> {
        let at = (profile.clone(), item);
        match record {
            Some(record) => (self.records.insert(at, record) != Some(record)).then(|| Write::Put {
                collection: COLLECTION.into(),
                key: key(profile, item),
                value: serde_json::to_vec(&record).expect("a progress record is written as JSON"),
            }),
            None => self.records.remove(&at).map(|_| Write::Delete {
                collection: COLLECTION.into(),
                key: key(profile, item),
            }),
        }
    }

    /// Whether `profile` has a record of `item`.
    pub(crate) fn has(&self, profile: &ConfigKey, item: ItemId) -> bool {
        self.records.contains_key(&(profile.clone(), item))
    }

    /// Takes the records the store kept. A record whose key or value cannot be read is passed over and named in the
    /// result, so that one damaged record does not cost the others.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let read = parse_key(&record.key).zip(serde_json::from_slice(&record.value).ok());
            match read {
                Some(((profile, item), progress)) => {
                    let progress: Progress = progress;
                    self.played = self.played.max(progress.played + 1);
                    self.records.insert((profile, item), progress);
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn key(profile: &ConfigKey, item: ItemId) -> String {
    format!("{profile}/{item}")
}

fn parse_key(key: &str) -> Option<(ConfigKey, ItemId)> {
    let (profile, item) = key.rsplit_once('/')?;
    Some((profile.parse().ok()?, item.parse().ok()?))
}
