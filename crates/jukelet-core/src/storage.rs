//! The storage port (ADR 0006).
//!
//! Everything the core keeps is a **record** or a **journal** entry. A record is a value under a key in a
//! collection: progress, counters, remembered sessions. A journal is a list that only grows at its end:
//! history, the audit trail. Its oldest entries are dropped by truncation, which keeps it within its
//! retention, and any range of its entries by erasure, which is how a person's deletion of a period is carried
//! out (F-STAT-5). A **batch** applies several writes together or not at all, which is how the core keeps, say,
//! a history entry and the counter it changes in step when the power is cut (NF-REL-2).
//!
//! A store may keep copies of what was deleted on its medium, as a database keeps them in free space and in its log.
//! A **purge** removes them as far as the store can reach; it is for a deletion a person asked for, not for each
//! write.
//!
//! The port is narrow on purpose: no query language, so that a database file on a Raspberry Pi and a flash
//! store on an ESP32 can both implement it. Hosts execute the core's storage effects with a [`Store`];
//! [`MemoryStore`] is the implementation for tests and demo mode. The contract suite in [`contract`] runs
//! against every implementation, so that none grows behaviour the others lack.
//!
//! Blobs, the fourth operation of ADR 0006, arrive with the first cache that needs them.

#[cfg(feature = "storage-suite")]
pub mod contract;
mod memory;

pub use memory::MemoryStore;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// One change to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// Sets the record, replacing an earlier value.
    Put {
        collection: String,
        key: String,
        value: Vec<u8>,
    },
    /// Removes the record; nothing happens if there is none.
    Delete { collection: String, key: String },
    /// Adds an entry at the end of the journal.
    Append { journal: String, entry: Vec<u8> },
    /// Drops the entries of the journal before the position. Positions are not reused.
    Truncate { journal: String, before: u64 },
    /// Drops the entries of the journal at or after `from` and before `before`, wherever they are in it; nothing
    /// happens if `from` is not before `before`. Positions are not reused.
    Erase {
        journal: String,
        from: u64,
        before: u64,
    },
}

/// What came of a [`Store::purge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purge {
    /// The store removed what it can reach of what was deleted before.
    Done,
    /// Another user of the medium, such as a reader taking a backup or an export, kept the purge from finishing.
    /// Nothing the store holds is lost, but what was deleted may still be on the medium, and the store may have grown
    /// by as much as a copy of what it holds until a purge is done. A purge may be held after it wrote the whole store
    /// again, when another user began meanwhile, which a store cannot always tell beforehand: so purge again after a
    /// while, not at once and not in a loop.
    Held,
}

/// A record as a scan returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub key: String,
    pub value: Vec<u8>,
}

/// A journal entry with its position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub position: u64,
    pub entry: Vec<u8>,
}

/// Why a storage operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// A collection or a journal has an empty name.
    InvalidName,
    /// The medium failed; the text is for logs and diagnostics.
    Failed(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("a collection or a journal needs a name"),
            Self::Failed(reason) => write!(f, "the store failed: {reason}"),
        }
    }
}

impl core::error::Error for StoreError {}

/// A store of records and journals.
///
/// Collections and journals come into being with their first write and need no declaration. Keys are text and
/// order by their bytes; values and entries are bytes that the store does not interpret.
pub trait Store {
    /// The value of a record, or nothing if there is none.
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError>;

    /// The records of a collection whose keys are at or after `from`, in key order, at most `limit` of them.
    /// To continue, scan again from just after the last key returned.
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError>;

    /// The entries of a journal at or after the position, in order, at most `limit` of them. Positions start
    /// at 1 and grow by one with every append.
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError>;

    /// The position of the last entry ever appended to the journal, or 0 if none was. Truncation and erasure do
    /// not lower it: the next append gets the position after it.
    fn last(&self, journal: &str) -> Result<u64, StoreError>;

    /// Applies all the writes, in order, or none of them. Returns the position of each appended entry, in the
    /// order of the appends. When this returns, the writes survive a loss of power.
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError>;

    /// Removes from the medium the copies of what earlier batches deleted, truncated or erased, as far as the store
    /// can reach them; what the store holds stays as it was. It may write the whole store again, so it is for a
    /// deletion a person asked for (F-STAT-5, NF-PRIV-1), not for each batch. A store keeps nothing about a purge
    /// it did not finish: the caller keeps that it owes one, in the batch of the deletion, and purges again.
    fn purge(&mut self) -> Result<Purge, StoreError>;

    /// How many bytes the store takes on its medium, for a caller that weighs what a purge would cost, which grows
    /// with it; nothing from a store that cannot say, as one in memory.
    fn size(&self) -> Result<Option<u64>, StoreError> {
        Ok(None)
    }
}

/// Checks the names of a batch, so that an implementation can refuse it before it changes anything.
pub fn validate(batch: &[Write]) -> Result<(), StoreError> {
    let named = batch.iter().all(|write| match write {
        Write::Put { collection, .. } | Write::Delete { collection, .. } => !collection.is_empty(),
        Write::Append { journal, .. }
        | Write::Truncate { journal, .. }
        | Write::Erase { journal, .. } => !journal.is_empty(),
    });
    if named {
        Ok(())
    } else {
        Err(StoreError::InvalidName)
    }
}
