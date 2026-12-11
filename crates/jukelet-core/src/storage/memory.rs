use super::{Entry, Purge, Record, Store, StoreError, Write, validate};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Bound;

/// A store in memory, for tests and demo mode. It forgets everything when it is dropped.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    /// Records by collection and key.
    records: BTreeMap<(String, String), Vec<u8>>,
    journals: BTreeMap<String, Journal>,
}

#[derive(Debug, Clone, Default)]
struct Journal {
    /// The position the next entry gets, less one; it survives truncation, so positions are not reused.
    last: u64,
    entries: BTreeMap<u64, Vec<u8>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn check(name: &str) -> Result<(), StoreError> {
    if name.is_empty() {
        Err(StoreError::InvalidName)
    } else {
        Ok(())
    }
}

impl Store for MemoryStore {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        check(collection)?;
        Ok(self.records.get(&(collection.into(), key.into())).cloned())
    }

    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        check(collection)?;
        let start = Bound::Included((String::from(collection), String::from(from)));
        let records = self
            .records
            .range((start, Bound::Unbounded))
            .take_while(|((of, _), _)| of == collection)
            .take(limit)
            .map(|((_, key), value)| Record {
                key: key.clone(),
                value: value.clone(),
            });
        Ok(records.collect())
    }

    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError> {
        check(journal)?;
        let Some(journal) = self.journals.get(journal) else {
            return Ok(Vec::new());
        };
        let entries = journal
            .entries
            .range(from..)
            .take(limit)
            .map(|(&position, entry)| Entry {
                position,
                entry: entry.clone(),
            });
        Ok(entries.collect())
    }

    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        check(journal)?;
        Ok(self.journals.get(journal).map_or(0, |journal| journal.last))
    }

    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        // Nothing below can fail, so a batch that passes this check is applied whole.
        validate(&batch)?;
        let mut positions = Vec::new();
        for write in batch {
            match write {
                Write::Put {
                    collection,
                    key,
                    value,
                } => {
                    self.records.insert((collection, key), value);
                }
                Write::Delete { collection, key } => {
                    self.records.remove(&(collection, key));
                }
                Write::Append { journal, entry } => {
                    let journal = self.journals.entry(journal).or_default();
                    journal.last += 1;
                    journal.entries.insert(journal.last, entry);
                    positions.push(journal.last);
                }
                Write::Truncate { journal, before } => {
                    if let Some(journal) = self.journals.get_mut(&journal) {
                        journal.entries = journal.entries.split_off(&before);
                    }
                }
                Write::Erase {
                    journal,
                    from,
                    before,
                } => {
                    if let Some(journal) = self.journals.get_mut(&journal)
                        && from < before
                    {
                        let mut erased = journal.entries.split_off(&from);
                        journal.entries.append(&mut erased.split_off(&before));
                    }
                }
            }
        }
        Ok(positions)
    }

    /// What the store dropped is freed memory, which the store cannot reach again.
    fn purge(&mut self) -> Result<Purge, StoreError> {
        Ok(Purge::Done)
    }
}
