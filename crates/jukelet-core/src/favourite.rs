//! Favourites (F-ACT-14, G-06; D66, D68): the items each profile marked as its own, kept as listener state on the node.
//!
//! A favourite belongs to a profile, as progress does (ADR 0013), never to a source account: the PoC's heart wrote to
//! one account that the whole household shared, so that one child's favourites were everyone's. Writing a favourite
//! back to a source account is a choice per source that waits for a source that has favourites (milestone 0.4). Any
//! item can be a favourite: a file, an episode, a whole radio station.
//!
//! A record is kept under the key `<profile>/<item>` with the moment it was marked, as a count the node raises with
//! every favourite it marks; marking an item again leaves it where it was. A favourite taken away is deleted. The
//! record also keeps the item as its source last described it, its title and the forms it plays in, so that a
//! collection of favourites (F-COL-1) plays them after a restart, before or without their sources listing them again,
//! as a series plays the entries it kept (D62).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::playback::Form;
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps favourites, under the key `<profile>/<item>`.
pub const COLLECTION: &str = "favourites";

/// A favourite as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When the profile marked it, as a count the node raises with every favourite it marks: the larger, the later.
    /// The core has no clock of its own.
    marked: u64,
    /// The item as the node knew it when it was marked; a record without it, as the first ones were written, has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item: Option<KeptItem>,
}

/// What an item is and how it plays, as its source last described it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct KeptItem {
    title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    forms: Vec<Form>,
    /// The type as configuration writes it, `episode`, if its source said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item_type: Option<String>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    has_children: bool,
}

impl KeptItem {
    fn of(item: &Item) -> Self {
        Self {
            title: item.title.clone(),
            forms: item.forms.clone(),
            item_type: item.item_type.map(|kind| kind.as_str().into()),
            has_children: item.has_children,
        }
    }

    fn item(self, id: ItemId) -> Item {
        Item {
            id,
            title: self.title,
            forms: self.forms,
            item_type: (self.item_type).and_then(|kind| kind.parse::<ItemType>().ok()),
            has_children: self.has_children,
            // Its picture is its source's, shown once the source describes it again, as for a series' entries.
            artwork: false,
        }
    }
}

/// The favourites of every profile.
#[derive(Debug, Clone)]
pub(crate) struct Favourites {
    records: BTreeMap<(ConfigKey, ItemId), u64>,
    /// The items marked, as the node knew them when they were last marked or restored.
    described: BTreeMap<ItemId, Item>,
    /// The count of the next favourite marked, above every one kept.
    next: u64,
}

impl Default for Favourites {
    fn default() -> Self {
        Self {
            records: BTreeMap::new(),
            described: BTreeMap::new(),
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

    /// A favourite as the node knew it when it was last marked or restored; nothing for an item no profile marked, or
    /// one whose record does not describe it.
    pub(crate) fn described(&self, item: ItemId) -> Option<&Item> {
        self.described.get(&item)
    }

    /// Marks `item` as a favourite of `profile`, as `described`, or takes the mark away. Returns the write that keeps
    /// the change, or nothing if it was so already.
    pub(crate) fn set(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        favourite: bool,
        described: Option<&Item>,
    ) -> Option<Write> {
        let at = (profile.clone(), item);
        match favourite {
            // A favourite kept without its item, as the first records were, is kept again with it once it is known.
            true if self.records.contains_key(&at) => {
                let described = described.filter(|_| !self.described.contains_key(&item))?;
                self.described.insert(item, described.clone());
                let kept = Kept {
                    marked: self.records[&at],
                    item: Some(KeptItem::of(described)),
                };
                Some(Write::Put {
                    collection: COLLECTION.into(),
                    key: key(profile, item),
                    value: serde_json::to_vec(&kept).expect("a favourite is written as JSON"),
                })
            }
            true => {
                let marked = self.next;
                self.next += 1;
                self.records.insert(at, marked);
                if let Some(described) = described {
                    self.described.insert(item, described.clone());
                }
                let kept = Kept {
                    marked,
                    item: described.map(KeptItem::of),
                };
                Some(Write::Put {
                    collection: COLLECTION.into(),
                    key: key(profile, item),
                    value: serde_json::to_vec(&kept).expect("a favourite is written as JSON"),
                })
            }
            false => {
                let removed = self.records.remove(&at);
                if !self.records.keys().any(|(_, marked)| *marked == item) {
                    self.described.remove(&item);
                }
                removed.map(|_| Write::Delete {
                    collection: COLLECTION.into(),
                    key: key(profile, item),
                })
            }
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
                    if let Some(described) = kept.item {
                        self.described.insert(at.1, described.item(at.1));
                    }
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

    fn described(n: u8) -> Item {
        Item {
            id: item(n),
            title: format!("Story {n}"),
            forms: vec![Form::ServiceUri {
                service: "spotify".parse().unwrap(),
                uri: format!("spotify:track:{n}"),
            }],
            item_type: Some(ItemType::File),
            has_children: false,
            artwork: false,
        }
    }

    #[test]
    fn a_record_without_a_description_is_read() {
        let mut favourites = Favourites::default();
        let records = vec![Record {
            key: format!("mia/{}", item(1)),
            value: br#"{"marked":7}"#.to_vec(),
        }];
        assert!(favourites.restore(records).is_empty());
        assert_eq!(favourites.of(&profile("mia")), vec![item(1)]);
        assert_eq!(favourites.described(item(1)), None);
        // Marked again once the item is known, it is kept with it, where it was in the order.
        let write = favourites.set(&profile("mia"), item(1), true, Some(&described(1)));
        assert!(matches!(write, Some(Write::Put { .. })));
        assert_eq!(favourites.described(item(1)), Some(&described(1)));
        assert!(
            favourites
                .set(&profile("mia"), item(1), true, Some(&described(1)))
                .is_none()
        );
        let Some(Write::Put { value, .. }) = write else {
            unreachable!()
        };
        let kept: Kept = serde_json::from_slice(&value).unwrap();
        assert_eq!(kept.marked, 7);
    }

    #[test]
    fn a_favourite_is_marked_once_and_taken_away_once() {
        let mut favourites = Favourites::default();
        let mia = profile("mia");
        assert!(favourites.set(&mia, item(1), true, None).is_some());
        assert!(favourites.set(&mia, item(1), true, None).is_none());
        assert!(favourites.is(&mia, item(1)));
        assert!(!favourites.is(&profile("leo"), item(1)));
        assert!(matches!(
            favourites.set(&mia, item(1), false, None),
            Some(Write::Delete { .. })
        ));
        assert!(favourites.set(&mia, item(1), false, None).is_none());
        assert!(!favourites.is(&mia, item(1)));
    }

    #[test]
    fn favourites_are_listed_the_last_marked_first_and_survive_a_restore() {
        let mut favourites = Favourites::default();
        let (mia, leo) = (profile("mia"), profile("leo"));
        let mut writes = Vec::new();
        for (who, n) in [(&mia, 1), (&leo, 2), (&mia, 3), (&mia, 1)] {
            writes.extend(favourites.set(who, item(n), true, Some(&described(n))));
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
        // Each comes back as it was described when it was marked.
        assert_eq!(restored.described(item(3)), Some(&described(3)));
        assert_eq!(restored.described(item(2)), Some(&described(2)));
        // One marked after the restore is the newest.
        restored.set(&mia, item(4), true, None);
        assert_eq!(restored.of(&mia)[0], item(4));
    }
}
