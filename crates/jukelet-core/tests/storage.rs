//! The store in memory passes the contract suite of the storage port.

use jukelet_core::storage::{MemoryStore, Store, contract};

#[test]
fn the_memory_store_passes_the_storage_suite() {
    contract::check(&mut || Box::new(MemoryStore::new()) as Box<dyn Store>);
}

#[test]
fn a_clone_of_a_memory_store_is_a_snapshot() {
    use jukelet_core::storage::Write;
    let mut store = MemoryStore::new();
    let put = |value: &[u8]| Write::Put {
        collection: "c".into(),
        key: "k".into(),
        value: value.into(),
    };
    store.apply(vec![put(b"before")]).unwrap();
    let snapshot = store.clone();
    store.apply(vec![put(b"after")]).unwrap();
    assert_eq!(snapshot.get("c", "k"), Ok(Some(b"before".to_vec())));
    assert_eq!(store.get("c", "k"), Ok(Some(b"after".to_vec())));
}

// --- The suite refuses stores that break the contract -------------------------------------------------------

use jukelet_core::storage::{Entry, Purge, Record, StoreError, Write};

/// What a broken store gets wrong.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// Applies the writes of a batch one by one, so a refused batch is half made.
    WritesOneByOne,
    /// Leaves out the record at `from` itself.
    ScansAfterFrom,
    /// Erases the entry at `before` too.
    ErasesThroughBefore,
    /// Answers the position of the last entry still in the journal, not of the last one appended.
    LastOfTheEntriesLeft,
    /// Loses everything it holds when it purges.
    PurgeEmpties,
}

struct Broken {
    inner: MemoryStore,
    fault: Fault,
}

impl Store for Broken {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(collection, key)
    }

    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        let mut records = self.inner.scan(collection, from, limit)?;
        if self.fault == Fault::ScansAfterFrom {
            records.retain(|record| record.key != from);
        }
        Ok(records)
    }

    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError> {
        self.inner.read(journal, from, limit)
    }

    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        if self.fault != Fault::LastOfTheEntriesLeft {
            return self.inner.last(journal);
        }
        let entries = self.inner.read(journal, 0, usize::MAX)?;
        Ok(entries.last().map_or(0, |entry| entry.position))
    }

    fn apply(&mut self, mut batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        if self.fault == Fault::ErasesThroughBefore {
            for write in &mut batch {
                if let Write::Erase { before, .. } = write {
                    *before = before.saturating_add(1);
                }
            }
        }
        if self.fault != Fault::WritesOneByOne {
            return self.inner.apply(batch);
        }
        let mut positions = Vec::new();
        for write in batch {
            positions.extend(self.inner.apply(vec![write])?);
        }
        Ok(positions)
    }

    fn purge(&mut self) -> Result<Purge, StoreError> {
        if self.fault == Fault::PurgeEmpties {
            self.inner = MemoryStore::new();
        }
        self.inner.purge()
    }
}

fn broken(fault: Fault) -> Box<dyn Store> {
    Box::new(Broken {
        inner: MemoryStore::new(),
        fault,
    })
}

#[test]
#[should_panic(expected = "the put was not made")]
fn a_store_that_half_applies_a_refused_batch() {
    contract::check(&mut || broken(Fault::WritesOneByOne));
}

#[test]
#[should_panic(expected = "from is inclusive")]
fn a_store_that_scans_from_after_the_key() {
    contract::check(&mut || broken(Fault::ScansAfterFrom));
}

#[test]
#[should_panic(expected = "from is inclusive and before is not")]
fn a_store_that_erases_the_entry_at_before() {
    contract::check(&mut || broken(Fault::ErasesThroughBefore));
}

#[test]
#[should_panic(expected = "erasing the last entry keeps its position")]
fn a_store_that_forgets_the_position_of_an_erased_last_entry() {
    contract::check(&mut || broken(Fault::LastOfTheEntriesLeft));
}

#[test]
#[should_panic(expected = "a purge changes nothing that the store holds")]
fn a_store_that_loses_what_it_holds_when_it_purges() {
    contract::check(&mut || broken(Fault::PurgeEmpties));
}
