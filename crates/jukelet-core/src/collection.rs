//! Collections (F-COL-1, row G2): lists of items that the household makes, where a source's container is a list its
//! source makes. A static collection lists the items its configuration names, from any sources; a smart one is made
//! by a rule at the press: the latest entries of a container, entries of a container drawn at random, or the
//! favourites of a profile. "Recently played" and "most played" need the history of milestone 0.5.
//!
//! A collection is an item of the type `collection` that has entries and no form to play as a whole: a placement shows
//! it as it shows an item, and a press does what it does on any container (D74): `core.on-enter`, `core.sort` and
//! `core.next` say whether its entries are listed or play one after another, in which order, and what follows one. A
//! collection keeps nothing in the node's state: what its rule makes is made anew at every press (D76).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};

/// How many entries a smart collection of a container's entries has, unless its rule says.
pub const LIMIT: usize = 10;
/// The most entries a rule may ask for.
pub const MOST: usize = 100;

/// A collection as the configuration sets it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionSetup {
    pub key: ConfigKey,
    pub name: String,
    pub rule: Rule,
}

/// What a collection's entries are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// The items named, in the order written. An item the node does not know now is passed over.
    Static(Vec<ItemId>),
    /// The `limit` entries of a container that its source released last, the latest first; those it gives no date
    /// come after, in the source's order (D75).
    Latest { of: ItemId, limit: usize },
    /// `limit` entries of a container drawn at the press, each once, in the order drawn (D75).
    Random { of: ItemId, limit: usize },
    /// The favourites of a profile, the one marked last first (F-ACT-14, D75).
    Favourites(Whose),
}

/// Whose favourites a collection lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    /// The active profile of the station where the collection is pressed: `favourites-of: profile`.
    Active,
    Profile(ConfigKey),
}

impl CollectionSetup {
    /// The collection as an item: its identifier, its name as its title, and its type.
    pub fn item(&self) -> Item {
        Item {
            id: id(&self.key),
            title: self.name.clone(),
            forms: Vec::new(),
            item_type: Some(ItemType::Collection),
            has_children: true,
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        }
    }

    /// The container whose entries the collection's rule takes, which the node asks its source to list.
    pub fn of(&self) -> Option<ItemId> {
        match self.rule {
            Rule::Latest { of, .. } | Rule::Random { of, .. } => Some(of),
            Rule::Static(_) | Rule::Favourites(_) => None,
        }
    }
}

/// The identifier of the collection `key`: derived as an item at a source is, from a kind no source has.
pub fn id(key: &ConfigKey) -> ItemId {
    ItemId::derive(
        &"jukelet".parse().expect("a slug"),
        &format!("collection/{key}"),
    )
}

/// The `limit` entries released last, the latest first, and after them those without a date, in the order given;
/// containers are passed over.
pub(crate) fn latest(
    entries: Vec<Item>,
    released: &BTreeMap<ItemId, i64>,
    limit: usize,
) -> Vec<Item> {
    let mut entries: Vec<(usize, Item)> = (entries.into_iter())
        .filter(|entry| !entry.has_children)
        .enumerate()
        .collect();
    // Dated ones first, the latest first; then the others, in the source's order.
    entries.sort_by_key(|(at, entry)| match released.get(&entry.id) {
        Some(when) => (0, core::cmp::Reverse(*when), *at),
        None => (1, core::cmp::Reverse(0), *at),
    });
    (entries.into_iter())
        .take(limit)
        .map(|(_, entry)| entry)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn entry(n: u8, container: bool) -> Item {
        Item {
            id: ItemId::derive(&"podcasts".parse().unwrap(), &format!("episode-{n}")),
            title: format!("Episode {n}"),
            forms: Vec::new(),
            item_type: None,
            has_children: container,
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        }
    }

    #[test]
    fn the_latest_come_first_and_undated_ones_after_them() {
        let entries: Vec<Item> = (1..=5).map(|n| entry(n, n == 4)).collect();
        let released = BTreeMap::from([(entries[0].id, 100), (entries[2].id, 300)]);
        let titles = |entries: Vec<Item>| -> Vec<String> {
            entries.into_iter().map(|entry| entry.title).collect()
        };
        assert_eq!(
            titles(latest(entries.clone(), &released, 10)),
            ["Episode 3", "Episode 1", "Episode 2", "Episode 5"]
        );
        assert_eq!(
            titles(latest(entries, &released, 3)),
            ["Episode 3", "Episode 1", "Episode 2"]
        );
    }

    #[test]
    fn a_collection_is_a_container_named_after_it_with_an_identifier_of_its_own() {
        let setup = CollectionSetup {
            key: "lullabies".parse().unwrap(),
            name: "Kołysanki".into(),
            rule: Rule::Static(vec![entry(1, false).id]),
        };
        let item = setup.item();
        assert_eq!(item.title, "Kołysanki");
        assert_eq!(item.item_type, Some(ItemType::Collection));
        assert!(item.has_children && item.forms.is_empty());
        assert_eq!(item.id, id(&setup.key));
        assert_ne!(item.id, id(&"stories".parse().unwrap()));
        assert_eq!(setup.of(), None);
    }
}
