//! Deletions of history made again in a state database put back from a copy (F-STAT-5, NF-PRIV-1, F-CFG-10).
//!
//! A copy of the state taken before a person deleted a history holds what was deleted, and putting the copy back would
//! bring it back. So `jukeletd restore` reads, from the state database it replaces, every deletion of history that the
//! audit trail there notes, and makes again in the copy each one whose entry the copy's own trail does not hold: part
//! after part, with the erasures of `history.delete`, the plays' totals among them, the record that owes a purge of the
//! database (ADR 0040) and the record that owes a replacement of the snapshots. The first part of each puts into the
//! copy's trail the entries that noted it, as they are, with the time of the deletion and who asked for it: a later
//! restore finds in them that the deletion was made, whichever copy it puts back.
//!
//! Which deletions the copy lacks is told by the entries of the two trails, not by a clock, which may be wrong on a
//! board without a clock of its own, nor by their positions. An entry holds the moment of the deletion and who asked,
//! so two deletions, also two of one history and the same days, have two entries; and one entry, at whatever position,
//! is the same deletion wherever it is found. A copy whose trail holds the entry was taken after the deletion was made,
//! or was put back with it made again: the plays it holds of that history and those days were recorded after the
//! deletion, and stay. A copy whose trail does not hold it was taken before, as far as the trail tells. Positions alone
//! do not tell: a copy put back, or a snapshot that a node starts from in place of a damaged database, gives a
//! journal's next positions anew from its own, so that two lines of the state may hold other entries at one position,
//! and an entry put into a copy takes the copy's next position.
//!
//! The entries are those of one node's state: a copy of another node is not compared, and nothing is made again in it;
//! nor where the database replaced or the copy names no node, as a copy taken before nodes were named does not. A trail
//! keeps the entries of the last 90 days, and older ones only while it has no more than a thousand: a deletion it no
//! longer notes is not found. A copy taken between two parts of a deletion holds its entry and only the parts before:
//! unless a later part has an entry of its own, which it has when it was asked more than a minute after the one before,
//! the plays the later parts deleted come back.

use super::read::Period;
use super::trim;
use crate::audit::{self, Journaled};
use crate::node::{IDENTIFIER, NODE};
use crate::storage::Snapshot;
use jukelet_api::audit::Audited;
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_domain::id::{ConfigKey, NodeId};
use std::collections::HashSet;
use std::path::Path;

/// The key under which a deletion made again owes a replacement of the snapshots. One key serves every deletion of a
/// restore: no node runs meanwhile, so no replacement under way can take it away before the deletions after it.
const SNAPSHOTS_KEY: &str = "restored";

/// How many entries of the copy's trail are read at once while looking for those of the deletions.
const ENTRIES_AT_ONCE: usize = 1000;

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
    /// The entry as the trail keeps it.
    bytes: Vec<u8>,
    deletion: Deletion,
    period: Period,
}

/// What a deletion made again erased in a copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Erased {
    /// Entries of the history.
    pub entries: u64,
    /// Days whose totals it erased (ADR 0017).
    pub days: u64,
}

/// What became of the deletions noted, in a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redone {
    /// Each deletion noted whose entry the copy's trail does not hold, made again once, with what it erased in the
    /// copy; none where none was noted or the copy holds the entry of each.
    Made(Vec<(Deletion, Erased)>),
    /// The copy is of another node than the database the deletions were noted in: none was made again. How many
    /// deletions were noted, each profile and period once.
    OtherNode(usize),
    /// The copy, or the database the deletions were noted in, names no node, so that whether they are of one node
    /// cannot be told: none was made again. How many deletions were noted, each profile and period once.
    NoNode(usize),
}

impl Noted {
    /// Reads the deletions from the audit trail of the state database at `path`, which must be there and is only read.
    /// An entry that is no deletion, or that this program cannot read, is passed over.
    pub fn read(path: &Path) -> Result<Self, StoreError> {
        let snapshot = Snapshot::open(path)?;
        let node = node(snapshot.get(NODE, IDENTIFIER)?);
        let mut deletions = Vec::new();
        snapshot.entries(audit::JOURNAL, |_, bytes| {
            let noted = serde_json::from_slice::<Journaled>(bytes).ok();
            if let Some(Audited::HistoryDeleted { profile, from, to }) =
                noted.map(|noted| noted.what)
                && let Ok(period) = Period::of(from.as_deref(), to.as_deref())
            {
                deletions.push(Entry {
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
    /// noted whose entry the copy's audit trail does not hold at any position, once for each profile and period, in
    /// the order of the trail. Each deletion is made in parts, each part in a batch of its own, the first with the
    /// entries of the deletion that the copy lacked: a deletion cut off half-way leaves the copy with them in its
    /// trail and part of the history erased, and the caller does not put such a copy in place.
    pub fn redo(&self, copy: &mut dyn Store) -> Result<Redone, StoreError> {
        if self.deletions.is_empty() {
            return Ok(Redone::Made(Vec::new()));
        }
        let copy_node = node(copy.get(NODE, IDENTIFIER)?);
        let noted = once_each(&self.deletions).len();
        match (self.node, copy_node) {
            (Some(replaced), Some(copy_node)) if replaced != copy_node => {
                return Ok(Redone::OtherNode(noted));
            }
            (Some(_), Some(_)) => {}
            _ => return Ok(Redone::NoNode(noted)),
        }
        let mut held = held(&*copy, &self.deletions)?;
        // Each entry the copy lacks once, should the trail hold it twice.
        let lacking: Vec<&Entry> = (self.deletions.iter())
            .filter(|noted| held.insert(noted.bytes.as_slice()))
            .collect();
        let mut made = Vec::new();
        for first in once_each(lacking.iter().copied()) {
            let entries = (lacking.iter())
                .filter(|noted| noted.deletion == first.deletion)
                .map(|noted| noted.bytes.clone())
                .collect();
            let erased = delete(copy, first, entries)?;
            made.push((first.deletion.clone(), erased));
        }
        Ok(Redone::Made(made))
    }
}

/// Of the entries of `deletions`, those that the audit trail of `store` holds, at whatever position.
fn held<'a>(store: &dyn Store, deletions: &'a [Entry]) -> Result<HashSet<&'a [u8]>, StoreError> {
    let wanted: HashSet<&[u8]> = deletions
        .iter()
        .map(|noted| noted.bytes.as_slice())
        .collect();
    let mut held = HashSet::new();
    let mut from = 1;
    loop {
        let entries = store.read(audit::JOURNAL, from, ENTRIES_AT_ONCE)?;
        let Some(last) = entries.last().map(|entry| entry.position) else {
            return Ok(held);
        };
        held.extend(
            (entries.iter()).filter_map(|entry| wanted.get(entry.entry.as_slice()).copied()),
        );
        from = last + 1;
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
/// the first part's batch with `entries`, the deletion's entries of the audit trail as they were, and the batch of each
/// part that erases something, of the plays or of their totals, with what it owes. Returns what it erased.
fn delete(
    store: &mut dyn Store,
    noted: &Entry,
    entries: Vec<Vec<u8>>,
) -> Result<Erased, StoreError> {
    let Deletion { profile, .. } = &noted.deletion;
    let mut entries: Vec<Write> = (entries.into_iter())
        .map(|entry| Write::Append {
            journal: audit::JOURNAL.into(),
            entry,
        })
        .collect();
    let mut after = None;
    let mut erased = Erased::default();
    loop {
        let part = trim::delete(&*store, profile, noted.period, after)?;
        let owes = part.erased();
        let mut batch = std::mem::take(&mut entries);
        batch.extend(part.writes);
        if owes {
            batch.extend(super::owed(SNAPSHOTS_KEY.into()));
        }
        store.apply(batch)?;
        erased.entries += part.entries;
        erased.days += part.days;
        match part.more_after {
            // Each part reads on past the one before, or stays where it read no entry and erased totals, which are
            // then fewer; one that did neither would be made again for ever.
            Some(more)
                if after.is_some_and(|after| more < after || (more == after && part.days == 0)) =>
            {
                return Err(StoreError::Failed(format!(
                    "the deletion of the history of '{profile}' did not read on past position {more}"
                )));
            }
            Some(more) => after = Some(more),
            None => return Ok(erased),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::fold;
    use jukelet_api::audit::Who;
    use jukelet_core::history as recorded;
    use jukelet_core::storage::MemoryStore;
    use jukelet_core::time::Date;
    use serde_json::json;

    fn mia() -> ConfigKey {
        "mia".parse().unwrap()
    }

    fn the_node() -> NodeId {
        serde_json::from_str(r#""nod_0000000000002""#).unwrap()
    }

    /// The start of Mia's play `number` on `date` on the output `output`, and its end unless `open`.
    fn play(number: u64, date: &str, output: &str, open: bool) -> Vec<Write> {
        let session = format!("ses_{number:0>26}");
        let started = json!({
            "version": 1, "session": session, "at": 1_796_299_200_000_u64 + number * 1_000,
            "confidence": "trusted", "date": date, "entry": "started", "item": "itm_00000000000000000000000002",
            "title": "A made-up song", "owner": "mia", "output": output, "station": "hall", "origin": "device",
        });
        let ended = json!({
            "version": 1, "session": session, "entry": "ended", "heard-ms": 1_000, "finished": true,
        });
        let entries = if open {
            vec![started]
        } else {
            vec![started, ended]
        };
        (entries.into_iter())
            .map(|entry| Write::Append {
                journal: recorded::journal(&mia()),
                entry: serde_json::to_vec(&entry).unwrap(),
            })
            .collect()
    }

    fn keys(store: &MemoryStore, collection: &str) -> Vec<String> {
        let records = store.scan(collection, "", 100_000).unwrap();
        records.into_iter().map(|record| record.key).collect()
    }

    /// The deletion of Mia's history up to `to` as the node's trail noted it, with its entry.
    fn noted_to(to: &str) -> (Noted, Deletion, Vec<u8>) {
        let deletion = Deletion {
            profile: mia(),
            from: None,
            to: Some(to.into()),
        };
        let journaled = Journaled {
            at: 1_796_400_000_000,
            confidence: None,
            who: Who::Local,
            what: Audited::HistoryDeleted {
                profile: mia(),
                from: None,
                to: deletion.to.clone(),
            },
        };
        let bytes = serde_json::to_vec(&journaled).unwrap();
        let noted = Noted {
            node: Some(the_node()),
            deletions: vec![Entry {
                bytes: bytes.clone(),
                deletion: deletion.clone(),
                period: Period::of(None, Some(to)).unwrap(),
            }],
        };
        (noted, deletion, bytes)
    }

    /// A copy of the node with Mia's name and the writes `more`.
    fn copy(more: Vec<Write>) -> MemoryStore {
        let mut copy = MemoryStore::default();
        let mut batch = vec![
            Write::Put {
                collection: NODE.into(),
                key: IDENTIFIER.into(),
                value: serde_json::to_vec(&the_node()).unwrap(),
            },
            Write::Put {
                collection: recorded::PROFILES.into(),
                key: "mia".into(),
                value: Vec::new(),
            },
        ];
        batch.extend(more);
        copy.apply(batch).unwrap();
        copy
    }

    /// A deletion made again in a copy takes the totals of its days with the plays, also where they outlast the plays
    /// by more days than a part erases: the parts after the journal's end stay at its position while they erase
    /// totals. It takes the fold's play of those days whose end it waits for, and their day index, and owes a purge.
    #[test]
    fn a_deletion_made_again_takes_the_totals_of_its_days_in_parts() {
        let mut plays = play(1, "2024-06-01", "tab", true);
        plays.extend(play(2, "2026-12-03", "speaker", false));
        let mut copy = copy(plays);
        let step = fold::step(&copy, &mia(), 1_000).unwrap();
        copy.apply(step.writes).unwrap();
        let first = "2010-01-01".parse::<Date>().unwrap().days();
        let days = 2 * fold::TOTALS_AT_ONCE as i32 + 500;
        let old: Vec<Write> = (0..days)
            .map(|day| Write::Put {
                collection: fold::totals(&mia()),
                key: Date::from_days(first + day).to_string(),
                value: b"{}".to_vec(),
            })
            .collect();
        copy.apply(old).unwrap();
        let index = fold::days(&mia());
        assert_eq!(keys(&copy, &index).len(), 2);
        assert_eq!(fold::folded(&copy, &mia()).unwrap().unwrap().open.len(), 1);

        let (noted, deletion, bytes) = noted_to("2024-12-31");

        let erased = Erased {
            entries: 1,
            days: days as u64 + 1,
        };
        assert_eq!(
            noted.redo(&mut copy).unwrap(),
            Redone::Made(vec![(deletion, erased)])
        );
        assert_eq!(keys(&copy, &fold::totals(&mia())), ["2026-12-03"]);
        assert_eq!(keys(&copy, &index).len(), 1, "the index of 2024-06-01 goes");
        assert!(
            fold::folded(&copy, &mia())
                .unwrap()
                .unwrap()
                .open
                .is_empty()
        );
        let journal = copy.read(&recorded::journal(&mia()), 0, 10).unwrap();
        assert_eq!(journal.len(), 2, "the play of 2026-12-03 stays");
        assert!(
            copy.get(trim::PURGE_OWED, trim::PURGE_KEY)
                .unwrap()
                .is_some()
        );
        assert!(
            copy.get(super::super::SNAPSHOTS_OWED, SNAPSHOTS_KEY)
                .unwrap()
                .is_some()
        );
        let trail = copy.read(audit::JOURNAL, 0, 10).unwrap();
        assert_eq!(
            trail
                .into_iter()
                .map(|entry| entry.entry)
                .collect::<Vec<_>>(),
            [bytes]
        );
    }

    /// A deletion made again of days whose plays are gone, and whose totals are left, erases the totals and owes a
    /// purge and a replacement of the snapshots as one of plays does.
    #[test]
    fn a_deletion_made_again_of_totals_alone_owes_a_purge() {
        let totals = ["2024-06-01", "2024-06-02", "2025-01-01"].map(|date| Write::Put {
            collection: fold::totals(&mia()),
            key: date.into(),
            value: b"{}".to_vec(),
        });
        let mut copy = copy(totals.into());
        let (noted, deletion, _) = noted_to("2024-12-31");

        let erased = Erased {
            entries: 0,
            days: 2,
        };
        assert_eq!(
            noted.redo(&mut copy).unwrap(),
            Redone::Made(vec![(deletion, erased)])
        );
        assert_eq!(keys(&copy, &fold::totals(&mia())), ["2025-01-01"]);
        assert!(
            copy.get(trim::PURGE_OWED, trim::PURGE_KEY)
                .unwrap()
                .is_some()
        );
        assert!(
            copy.get(super::super::SNAPSHOTS_OWED, SNAPSHOTS_KEY)
                .unwrap()
                .is_some()
        );
    }
}
