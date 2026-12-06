//! Favourites (F-ACT-14, G-06; D66, D68): the items each profile marked as its own, kept as listener state on the node.
//!
//! A favourite belongs to a profile, as progress does (ADR 0013), never to a source account: the PoC's heart wrote to
//! one account that the whole household shared, so that one listener's favourites were everyone's. Writing a favourite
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
    /// The source of the item, when its service asks for a sign-in (F-SRC-9), so that after a restart the favourite
    /// still says which account it needs. A record written before, and one of any other source, has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<ConfigKey>,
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
    /// The containers its source keeps it in, the nearest first, so that a rule that names one of them selects it
    /// after a restart (D99). A record written before has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ancestors: Vec<ItemId>,
}

impl KeptItem {
    fn of(item: &Item) -> Self {
        Self {
            title: item.title.clone(),
            forms: item.forms.clone(),
            item_type: item.item_type.map(|kind| kind.as_str().into()),
            has_children: item.has_children,
            ancestors: item.ancestors.clone(),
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
            policy: Default::default(),
            ancestors: self.ancestors,
        }
    }
}

/// The favourites of every profile.
#[derive(Debug, Clone)]
pub(crate) struct Favourites {
    records: BTreeMap<(ConfigKey, ItemId), Mark>,
    /// The count of the next favourite marked, above every one kept.
    next: u64,
}

/// A favourite of one profile: when it was marked, and the item as its record keeps it.
#[derive(Debug, Clone)]
struct Mark {
    marked: u64,
    item: Option<Item>,
    source: Option<ConfigKey>,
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
            .map(|((_, item), mark)| (mark.marked, *item))
            .collect();
        of.sort_by(|a, b| b.cmp(a));
        of.into_iter().map(|(_, item)| item).collect()
    }

    /// A favourite as the node knew it when a profile last marked it; nothing for an item no profile marked, or whose
    /// records do not describe it.
    pub(crate) fn described(&self, item: ItemId) -> Option<&Item> {
        (self.records.iter())
            .filter(|((_, marked), _)| *marked == item)
            .filter_map(|(_, mark)| mark.item.as_ref().map(|known| (mark.marked, known)))
            .max_by_key(|(marked, _)| *marked)
            .map(|(_, known)| known)
    }

    /// The source of each favourite whose record names one.
    pub(crate) fn sources(&self) -> impl Iterator<Item = (ItemId, &ConfigKey)> {
        (self.records.iter()).filter_map(|((_, item), mark)| Some((*item, mark.source.as_ref()?)))
    }

    /// Marks `item` as a favourite of `profile`, as `described` and at `source`, if its service asks for a sign-in, or
    /// takes the mark away. Returns the write that keeps the change, or nothing if it was so already.
    pub(crate) fn set(
        &mut self,
        profile: &ConfigKey,
        item: ItemId,
        favourite: bool,
        described: Option<&Item>,
        source: Option<&ConfigKey>,
    ) -> Option<Write> {
        let at = (profile.clone(), item);
        let mark = match (favourite, self.records.get_mut(&at)) {
            // A favourite marked again is kept again with the item as the node knows it now, if its record keeps
            // another or none, as the first records did; it stays where it was in the order.
            // A source that is known now is kept too; one that is not known now leaves the one kept.
            (true, Some(mark)) => {
                let described = described.filter(|known| mark.item.as_ref() != Some(*known));
                let source = source.filter(|known| mark.source.as_ref() != Some(*known));
                if described.is_none() && source.is_none() {
                    return None;
                }
                if let Some(described) = described {
                    mark.item = Some(described.clone());
                }
                if let Some(source) = source {
                    mark.source = Some(source.clone());
                }
                mark.clone()
            }
            (true, None) => {
                let mark = Mark {
                    marked: self.next,
                    item: described.cloned(),
                    source: source.cloned(),
                };
                self.next += 1;
                self.records.insert(at, mark.clone());
                mark
            }
            (false, _) => {
                return self.records.remove(&at).map(|_| Write::Delete {
                    collection: COLLECTION.into(),
                    key: key(profile, item),
                });
            }
        };
        let kept = Kept {
            marked: mark.marked,
            item: mark.item.as_ref().map(KeptItem::of),
            source: mark.source,
        };
        Some(Write::Put {
            collection: COLLECTION.into(),
            key: key(profile, item),
            value: serde_json::to_vec(&kept).expect("a favourite is written as JSON"),
        })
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
                    let item = kept.item.map(|described| described.item(at.1));
                    let (marked, source) = (kept.marked, kept.source);
                    let mark = Mark {
                        marked,
                        item,
                        source,
                    };
                    self.records.insert(at, mark);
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
            policy: Default::default(),
            // Kept with the item, so that a rule on the folder selects it after a restart (D99).
            ancestors: vec![ItemId::derive(&"files".parse().unwrap(), "stories")],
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
        let write = favourites.set(&profile("mia"), item(1), true, Some(&described(1)), None);
        assert!(matches!(write, Some(Write::Put { .. })));
        assert_eq!(favourites.described(item(1)), Some(&described(1)));
        assert!(
            favourites
                .set(&profile("mia"), item(1), true, Some(&described(1)), None)
                .is_none()
        );
        // Another profile's record of the item does not stand for this one's.
        let mut others = Favourites::default();
        let records = vec![Record {
            key: format!("mia/{}", item(1)),
            value: br#"{"marked":7}"#.to_vec(),
        }];
        others.restore(records);
        others.set(&profile("leo"), item(1), true, Some(&described(1)), None);
        assert!(
            others
                .set(&profile("mia"), item(1), true, Some(&described(1)), None)
                .is_some()
        );
        let Some(Write::Put { value, .. }) = write else {
            unreachable!()
        };
        let kept: Kept = serde_json::from_slice(&value).unwrap();
        assert_eq!(kept.marked, 7);
        // One described otherwise now is kept again as it is now.
        let mut moved = described(1);
        moved.title = "Story 1, read again".into();
        assert!(
            favourites
                .set(&profile("mia"), item(1), true, Some(&moved), None)
                .is_some()
        );
        assert_eq!(favourites.described(item(1)), Some(&moved));
    }

    #[test]
    fn a_favourite_is_marked_once_and_taken_away_once() {
        let mut favourites = Favourites::default();
        let mia = profile("mia");
        assert!(favourites.set(&mia, item(1), true, None, None).is_some());
        assert!(favourites.set(&mia, item(1), true, None, None).is_none());
        assert!(favourites.is(&mia, item(1)));
        assert!(!favourites.is(&profile("leo"), item(1)));
        assert!(matches!(
            favourites.set(&mia, item(1), false, None, None),
            Some(Write::Delete { .. })
        ));
        assert!(favourites.set(&mia, item(1), false, None, None).is_none());
        assert!(!favourites.is(&mia, item(1)));
    }

    #[test]
    fn favourites_are_listed_the_last_marked_first_and_survive_a_restore() {
        let mut favourites = Favourites::default();
        let (mia, leo) = (profile("mia"), profile("leo"));
        let mut writes = Vec::new();
        for (who, n) in [(&mia, 1), (&leo, 2), (&mia, 3), (&mia, 1)] {
            writes.extend(favourites.set(who, item(n), true, Some(&described(n)), None));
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
        restored.set(&mia, item(4), true, None, None);
        assert_eq!(restored.of(&mia)[0], item(4));
    }
}
