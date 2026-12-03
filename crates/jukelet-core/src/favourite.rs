//! Favourites (F-ACT-14, G-06; D66, D68): the items each profile marked as its own, kept as listener state on the node.
//!
//! A favourite belongs to a profile, as progress does (ADR 0013), never to a source account: the PoC's heart wrote to
//! one account that the whole household shared, so that one child's favourites were everyone's. Writing a favourite
//! back to a source account is a choice per source that waits for a source that has favourites (milestone 0.4). Any
//! item can be a favourite: a file, an episode, a whole radio station.
//!
//! A record is kept under the key `<profile>/<item>` with the moment it was marked, as a count the node raises with
//! every favourite it marks; marking an item again leaves it where it was. A favourite taken away is deleted.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps favourites, under the key `<profile>/<item>`.
pub const COLLECTION: &str = "favourites";

/// A favourite as it is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When the profile marked it, as a count the node raises with every favourite it marks: the larger, the later.
    /// The core has no clock of its own.
    marked: u64,
}

/// The favourites of every profile.
#[derive(Debug, Clone)]
pub(crate) struct Favourites {
    records: BTreeMap<(ConfigKey, ItemId), u64>,
    /// The count of the next favourite marked, above every one kept.
    next: u64,
}

impl Default for Favourites {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            next: 1,
        }
    }
}

impl Favourites {
    /// Whether `profile` marked `item` as a favourite.
    pub(crate) fn is(&self, profile: &ConfigKey, item: ItemId) -> bool {
        self.records.contains_key(&(profile.clone(), item))
    }

    /// The favourites of `profile`, the one it marked last first.
    pub(crate) fn of(&self, profile: &ConfigKey) -> Vec<ItemId> {
        let mut of: Vec<(u64, ItemId)> = (self.records.iter())
            .filter(|((owner, _), _)| owner == profile)
            .map(|((_, item), marked)| (*marked, *item))
            .collect();
        of.sort_by(|a, b| b.cmp(a));
        of.into_iter().map(|(_, item)| item).collect()
    }

    /// Marks `item` as a favourite of `profile`, or takes the mark away. Returns the write that keeps the change, or
    /// nothing if it was so already.
    pub(crate) fn set(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        favourite: bool,
    ) -> Option<Write> {
        let at = (profile.clone(), item);
        match favourite {
            true if self.records.contains_key(&at) => None,
            true => {
                let marked = self.next;
                self.next += 1;
                self.records.insert(at, marked);
                Some(Write::Put {
                    collection: COLLECTION.into(),
                    key: key(profile, item),
                    value: serde_json::to_vec(&Kept { marked })
                        .expect("a favourite is written as JSON"),
                })
            }
            false => self.records.remove(&at).map(|_| Write::Delete {
                collection: COLLECTION.into(),
                key: key(profile, item),
            }),
        }
    }

    /// Takes the records the store kept. A record whose key or value cannot be read is passed over and named in the
    /// result, so that one damaged record does not cost the others.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let read =
                parse_key(&record.key).zip(serde_json::from_slice::<Kept>(&record.value).ok());
            match read {
                Some((at, kept)) => {
                    self.next = self.next.max(kept.marked.saturating_add(1));
                    self.records.insert(at, kept.marked);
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn profile(key: &str) -> ConfigKey {
        key.parse().unwrap()
    }

    fn item(n: u8) -> ItemId {
        ItemId::derive(&"files".parse().unwrap(), &format!("story-{n}.mp3"))
    }

    #[test]
    fn a_favourite_is_marked_once_and_taken_away_once() {
        let mut favourites = Favourites::default();
        let mia = profile("mia");
        assert!(favourites.set(&mia, item(1), true).is_some());
        assert!(favourites.set(&mia, item(1), true).is_none());
        assert!(favourites.is(&mia, item(1)));
        assert!(!favourites.is(&profile("leo"), item(1)));
        assert!(matches!(
            favourites.set(&mia, item(1), false),
            Some(Write::Delete { .. })
        ));
        assert!(favourites.set(&mia, item(1), false).is_none());
        assert!(!favourites.is(&mia, item(1)));
    }

    #[test]
    fn favourites_are_listed_the_last_marked_first_and_survive_a_restore() {
        let mut favourites = Favourites::default();
        let (mia, leo) = (profile("mia"), profile("leo"));
        let mut writes = Vec::new();
        for (who, n) in [(&mia, 1), (&leo, 2), (&mia, 3), (&mia, 1)] {
            writes.extend(favourites.set(who, item(n), true));
        }
        assert_eq!(favourites.of(&mia), vec![item(3), item(1)]);
        assert_eq!(favourites.of(&leo), vec![item(2)]);

        let mut records: Vec<Record> = (writes.into_iter())
            .filter_map(|write| match write {
                Write::Put { key, value, .. } => Some(Record { key, value }),
                _ => None,
            })
            .collect();
        records.push(Record {
            key: "mia/not-an-item".into(),
            value: b"{}".to_vec(),
        });
        let mut restored = Favourites::default();
        assert_eq!(
            restored.restore(records),
            vec![String::from("mia/not-an-item")]
        );
        assert_eq!(restored.of(&mia), vec![item(3), item(1)]);
        // One marked after the restore is the newest.
        restored.set(&mia, item(4), true);
        assert_eq!(restored.of(&mia)[0], item(4));
    }
}
