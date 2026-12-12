//! Deletions of history made again in a state database put back from a copy (F-STAT-5, NF-PRIV-1, F-CFG-10).
//!
//! A copy of the state taken before a person deleted a history holds what was deleted, and putting the copy back would
//! bring it back. So `jukeletd restore` reads, from the state database it replaces, every deletion of history that the
//! audit trail there notes, and makes again in the copy each one that the copy's own trail does not note: part after
//! part, with the erasures of `history.delete`, the record that owes a purge of the database (ADR 0040) and the record
//! that owes a replacement of the snapshots. The first part of each writes an entry `history-deleted` into the copy's
//! trail, as done by this machine, so that a later restore of an older copy finds the deletion in its turn.
//!
//! Which deletions the copy does not note is told by the two trails, not by a clock, which may be wrong on a board
//! without a clock of its own. An entry of a trail has a position, and a database that descends from the copy has each
//! entry the copy had at the same position and with the same bytes, but for those it dropped as old, which the copy
//! had then dropped already. So a deletion noted at a position where the copy has no entry, or another one, was made
//! after the copy was taken. The position alone does not tell: a copy put back, or a snapshot that a node starts from
//! in place of a damaged database, gives a journal's next positions anew from its own, so that the database replaced
//! may hold, at a position the copy has, an entry made after the copy, on another line of the state.
//!
//! Positions are those of one node's state: a copy of another node is not compared, and nothing is made again in it;
//! nor where the database replaced or the copy names no node. A trail keeps the entries of the last 90 days, and older
//! ones only while it has no more than a thousand: a deletion it no longer notes is not found.

use super::read::Period;
use super::trim;
use crate::audit::{self, Journaled};
use crate::node::{IDENTIFIER, NODE};
use crate::storage::Snapshot;
use jukelet_api::audit::Audited;
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_domain::id::{ConfigKey, NodeId};
use std::path::Path;

/// The key under which a deletion made again owes a replacement of the snapshots. One key serves every deletion of a
/// restore: no node runs meanwhile, so no replacement under way can take it away before the deletions after it.
const SNAPSHOTS_KEY: &str = "restored";

/// A deletion of history as the audit trail notes it: the profile, and the household dates of the plays deleted, from
/// `from` to `to`, written as `2026-12-03`, either open; all of the history without either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    pub profile: ConfigKey,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// The deletions of history that the audit trail of a state database notes, read before a copy replaces it, and the
/// node that database is of.
#[derive(Debug, Clone, Default)]
pub struct Noted {
    node: Option<NodeId>,
    /// In the order of the trail.
    deletions: Vec<Entry>,
}

/// A deletion as one entry of a trail notes it.
#[derive(Debug, Clone)]
struct Entry {
    position: u64,
    /// The entry as the trail keeps it.
    bytes: Vec<u8>,
    deletion: Deletion,
    period: Period,
}

/// What became of the deletions noted, in a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redone {
    /// Each deletion noted that the copy's trail does not note, made again once, with how many entries of the history
    /// it erased in the copy; none where none was noted or the copy notes every one.
    Made(Vec<(Deletion, u64)>),
    /// The copy is of another node than the database the deletions were noted in, or one of the two names no node:
    /// none was made again. How many deletions were noted, each profile and period once.
    OtherNode(usize),
}

impl Noted {
    /// Reads the deletions from the audit trail of the state database at `path`, which must be there and is only read.
    /// An entry that is no deletion, or that this program cannot read, is passed over.
    pub fn read(path: &Path) -> Result<Self, StoreError> {
        let snapshot = Snapshot::open(path)?;
        let node = node(snapshot.get(NODE, IDENTIFIER)?);
        let mut deletions = Vec::new();
        snapshot.entries(audit::JOURNAL, |position, bytes| {
            let noted = serde_json::from_slice::<Journaled>(bytes).ok();
            if let Some(Audited::HistoryDeleted { profile, from, to }) =
                noted.map(|noted| noted.what)
                && let Ok(period) = Period::of(from.as_deref(), to.as_deref())
            {
                deletions.push(Entry {
                    position,
                    bytes: bytes.to_vec(),
                    deletion: Deletion { profile, from, to },
                    period,
                });
            }
            Ok::<_, StoreError>(())
        })?;
        Ok(Self { node, deletions })
    }

    /// Makes again in `copy`, a state database that is to replace the one the deletions were read from, each deletion
    /// noted whose entry the copy's audit trail does not have at its position, once for each profile and period, in
    /// the order of the trail. Each deletion is made in parts, each part in a batch of its own: a deletion cut off
    /// half-way leaves the copy with its entry in the trail and part of the history erased, and the caller does not put
    /// such a copy in place.
    pub fn redo(&self, copy: &mut dyn Store) -> Result<Redone, StoreError> {
        if self.deletions.is_empty() {
            return Ok(Redone::Made(Vec::new()));
        }
        let copy_node = node(copy.get(NODE, IDENTIFIER)?);
        if self.node.is_none() || copy_node != self.node {
            return Ok(Redone::OtherNode(once_each(self.deletions.iter()).len()));
        }
        let mut lacking = Vec::new();
        for noted in &self.deletions {
            let kept = copy.read(audit::JOURNAL, noted.position, 1)?;
            let known = (kept.first())
                .is_some_and(|kept| kept.position == noted.position && kept.entry == noted.bytes);
            if !known {
                lacking.push(noted);
            }
        }
        let mut made = Vec::new();
        for noted in once_each(lacking) {
            let erased = delete(copy, noted)?;
            made.push((noted.deletion.clone(), erased));
        }
        Ok(Redone::Made(made))
    }
}

/// The node a record of its identifier names; none for no record, one that cannot be read, or node 0, which is none.
fn node(record: Option<Vec<u8>>) -> Option<NodeId> {
    record
        .and_then(|value| serde_json::from_slice::<NodeId>(&value).ok())
        .filter(|node| *node != NodeId::default())
}

/// The deletions, each profile and period once, in their order.
fn once_each<'a>(deletions: impl IntoIterator<Item = &'a Entry>) -> Vec<&'a Entry> {
    let mut once: Vec<&Entry> = Vec::new();
    for noted in deletions {
        if !once.iter().any(|seen| seen.deletion == noted.deletion) {
            once.push(noted);
        }
    }
    once
}

/// Makes the deletion `noted` in `store` as `history.delete` makes it, part after part until nothing of it is left:
/// the first part's batch with the deletion's entry in the audit trail, as done by this machine, and the batch of each
/// part that erases something with what it owes. Returns how many entries it erased.
fn delete(store: &mut dyn Store, noted: &Entry) -> Result<u64, StoreError> {
    let Deletion { profile, from, to } = &noted.deletion;
    let mut entry = Some(audit::local(Audited::HistoryDeleted {
        profile: profile.clone(),
        from: from.clone(),
        to: to.clone(),
    }));
    let mut after = None;
    let mut erased = 0;
    loop {
        let part = trim::delete(&*store, profile, noted.period, after)?;
        let mut batch: Vec<Write> = entry.take().into_iter().collect();
        batch.extend(part.writes);
        if part.entries > 0 {
            batch.extend(super::owed(SNAPSHOTS_KEY.into()));
        }
        store.apply(batch)?;
        erased += part.entries;
        match part.more_after {
            // Each part reads on past the one before; one that did not would be made again for ever.
            Some(more) if after.is_some_and(|after| more <= after) => {
                return Err(StoreError::Failed(format!(
                    "the deletion of the history of '{profile}' did not read on past position {more}"
                )));
            }
            Some(more) => after = Some(more),
            None => return Ok(erased),
        }
    }
}
