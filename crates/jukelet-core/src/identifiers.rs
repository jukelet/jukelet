//! The record identifiers this node makes (ADR 0020, F-NODE-3): a hybrid logical clock over the time service's time.
//!
//! Each identifier holds a time in milliseconds, a counter and the node ([`RecordId`]). The node makes each one after
//! the one it made before:
//!
//! - It takes the time service's time, with the counter at 0, when that is after the last identifier; otherwise the
//!   last identifier's time with the counter one more, which carries into the next millisecond when it is full.
//! - The time service's time is uncertain or trusted (ADR 0018); identifiers take it either way, as it never goes back.
//!   It goes back once when a trusted time replaces an uncertain one that was ahead of it (ADR 0033): identifiers then
//!   keep the time they had and count on, until the time service's time is after them again. An identifier's time is
//!   therefore never behind the time service's, but it may be ahead of it; it is not the record's time, which a record
//!   keeps beside it with its confidence.
//! - Before the time service's first reading, identifiers count on from the last one.
//! - Across a restart, also after a power cut: the store keeps a time up to which identifiers may have been made,
//!   [`RESERVE_MS`] after the time of the first identifier beyond the time kept before. The write that keeps it goes
//!   with the batch of the record that carries that identifier. On start, identifiers begin after the kept time, so
//!   they may be up to [`RESERVE_MS`] ahead of the time service's time until it catches up. When a batch is not kept,
//!   the time it may have carried is not known to be kept, and the next identifier keeps a new one.
//! - After a restore of a copy of the state ([`mark_restored`]), the node that the copy came from may have made
//!   identifiers after the copy was taken, which the kept time does not cover. The first identifier made with a time
//!   then begins [`RESERVE_MS`] after the time service's time. That node's identifiers were at most that far ahead of
//!   its clock while the clock ran on, but after a restart with a clock behind the kept time, as after a power cut
//!   with no network to set it, they can be about twice that far ahead, or more; such identifiers, and those of a node
//!   whose clock was ahead of this one, may be made again.
//!
//! Until the host tells the core the node's identifier, identifiers carry node 0.

use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{NodeId, RecordId, RecordKind};
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Store, StoreError, Write};

/// The collection that keeps how far identifiers may have gone, in the one record [`KEY`].
pub const COLLECTION: &str = "identifiers";

/// The key of the record of how far identifiers may have gone.
pub const KEY: &str = "reserved";

/// How far ahead of an identifier's time the store keeps the time up to which identifiers may have been made: at most
/// one write in this much of the identifiers' time.
pub const RESERVE_MS: u64 = 60_000;

/// The record of how far identifiers may have gone, as the store keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Reserved {
    /// No identifier of this node has a later time, in milliseconds since 1970.
    until_ms: u64,
    /// The state was put back from a copy, and no identifier with a time was made since ([`mark_restored`]).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    restored: bool,
}

/// Marks the state in `store`, a copy just put back in place of a node's state, as restored: the first identifier the
/// node makes with a time begins after the time service's time and [`RESERVE_MS`] more (see the module's
/// documentation). A kept time that cannot be read is replaced by none.
pub fn mark_restored(store: &mut dyn Store) -> Result<(), StoreError> {
    let until_ms = (store.get(COLLECTION, KEY)?)
        .and_then(|value| serde_json::from_slice::<Reserved>(&value).ok())
        .map_or(0, |kept| kept.until_ms);
    let marked = Reserved {
        until_ms,
        restored: true,
    };
    store.apply(alloc::vec![Write::Put {
        collection: COLLECTION.into(),
        key: KEY.into(),
        value: serde_json::to_vec(&marked).expect("a reservation is written as JSON"),
    }])?;
    Ok(())
}

/// The identifiers' clock.
#[derive(Debug, Clone, Default)]
pub(crate) struct Identifiers {
    node: NodeId,
    /// The time and the counter of the last identifier, as one number with the counter in its lowest 16 bits; nothing
    /// before the first, unless a time was kept.
    last: Option<u64>,
    /// The time up to which identifiers may have been made, as the store keeps it; nothing while no such time is
    /// known to be kept, so that the next identifier keeps one.
    reserved_ms: Option<u64>,
    /// The state was put back from a copy, and no identifier was made with a time since.
    restored: bool,
}

impl Identifiers {
    pub(crate) fn node(&self) -> NodeId {
        self.node
    }

    pub(crate) fn identify(&mut self, node: NodeId) {
        self.node = node;
    }

    /// Takes the record the store kept. A record that cannot be read is passed over and named in the result, and so is
    /// a time at the last one an identifier holds, after which no identifier could follow.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let reserved = (record.key == KEY)
                .then(|| serde_json::from_slice::<Reserved>(&record.value).ok())
                .flatten()
                .filter(|reserved| reserved.until_ms < RecordId::LAST_MS);
            let Some(Reserved { until_ms, restored }) = reserved else {
                unread.push(record.key);
                continue;
            };
            self.reserved_ms = Some(self.reserved_ms.map_or(until_ms, |kept| kept.max(until_ms)));
            self.restored |= restored;
            // The next identifier is after every one that may have the kept time.
            let kept = until_ms << 16 | u64::from(u16::MAX);
            self.last = Some(self.last.map_or(kept, |last| last.max(kept)));
        }
        unread
    }

    /// The batch that may have kept how far identifiers go was not kept: the next identifier keeps it again.
    pub(crate) fn not_kept(&mut self) {
        self.reserved_ms = None;
    }

    /// A new identifier of `kind` at the time service's time `now_ms`, none before its first reading, and the write
    /// that keeps how far identifiers may have gone, when this one goes beyond the time known to be kept.
    pub(crate) fn make(
        &mut self,
        kind: RecordKind,
        now_ms: Option<u64>,
    ) -> (RecordId, Option<Write>) {
        let now_ms = now_ms.map(|now| now.min(RecordId::LAST_MS));
        if let Some(now) = now_ms.filter(|_| self.restored) {
            // Past what the node the copy came from may have made after the copy.
            let past = now.saturating_add(RESERVE_MS).min(RecordId::LAST_MS - 1);
            let after = past << 16 | u64::from(u16::MAX);
            self.last = Some(self.last.map_or(after, |last| last.max(after)));
            self.restored = false;
            self.reserved_ms = None;
        }
        let at = now_ms.map_or(0, |now| now << 16);
        let stamp = match self.last {
            // At the last time there is, the counter stays full.
            Some(last) => at.max(last.saturating_add(1)),
            None => at,
        };
        self.last = Some(stamp);
        let time_ms = stamp >> 16;
        let id = RecordId::new(kind, time_ms, stamp as u16, self.node);
        let write = (self.reserved_ms.is_none_or(|kept| time_ms > kept)).then(|| {
            let until_ms = time_ms
                .saturating_add(RESERVE_MS)
                .min(RecordId::LAST_MS - 1);
            self.reserved_ms = Some(until_ms);
            // A restore that no identifier with a time has followed yet stays marked.
            let reserved = Reserved {
                until_ms,
                restored: self.restored,
            };
            Write::Put {
                collection: COLLECTION.into(),
                key: KEY.into(),
                value: serde_json::to_vec(&reserved).expect("a reservation is written as JSON"),
            }
        });
        (id, write)
    }
}
