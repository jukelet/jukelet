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

use jukelet_core::storage::{Entry, Record, StoreError, Write};

/// What a broken store gets wrong.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// Applies the writes of a batch one by one, so a refused batch is half made.
    WritesOneByOne,
    /// Leaves out the record at `from` itself.
    ScansAfterFrom,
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

    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        if self.fault != Fault::WritesOneByOne {
            return self.inner.apply(batch);
        }
        let mut positions = Vec::new();
        for write in batch {
            positions.extend(self.inner.apply(vec![write])?);
        }
        Ok(positions)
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
