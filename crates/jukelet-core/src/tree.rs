//! Trees written in the configuration (F-EXP-3, ADR 0016): nodes the household names and arranges itself, each with
//! child nodes, items it lists, and nodes of sources' trees whose entries it shows with them (D116). A placement opens
//! one with `explore: <tree>[/<node key>]`, as it opens a source's tree (D115).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Reverse;
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::tree::{Node, NodeAt};

/// A tree of the configuration, by its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSetup {
    pub key: ConfigKey,
    /// The keys of its roots, in the configuration's order.
    pub roots: Vec<String>,
    /// Every node of the tree, by its key, which is unique in the tree.
    pub nodes: BTreeMap<String, Defined>,
}

/// A node of a tree of the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defined {
    pub name: String,
    /// The keys of its child nodes, in the configuration's order.
    pub children: Vec<String>,
    /// The nodes of sources' trees whose entries it lists, in the configuration's order (D116).
    pub from: Vec<NodeAt>,
    /// The items it lists before those entries.
    pub items: Vec<ItemId>,
    /// Whether its entries come the newest first, by the day their sources released them; else in the order of its
    /// items and then of `from`.
    pub newest: bool,
}

/// The parent of each node of the trees `trees` that has one, as a node of its tree: a node is inside its parent, whose
/// key does not say so (D115, D123).
pub fn parents<'a>(trees: impl IntoIterator<Item = &'a TreeSetup>) -> BTreeMap<NodeAt, NodeAt> {
    let mut parents = BTreeMap::new();
    for tree in trees {
        let at = |key: &str| NodeAt {
            source: tree.key.clone(),
            node: Some(key.into()),
        };
        for (key, defined) in &tree.nodes {
            for child in &defined.children {
                parents.entry(at(child)).or_insert_with(|| at(key));
            }
        }
    }
    parents
}

impl TreeSetup {
    /// What is below `node`, or below the top of the tree: its child nodes, and its items as `known` describes them
    /// followed by the entries `listed` from its `from`, each once, the newest first if it says so, by `released`, with
    /// those without a day last. Nothing for a node the tree does not have.
    pub fn branch(
        &self,
        node: Option<&str>,
        listed: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
        known: impl Fn(ItemId) -> Option<Item>,
    ) -> Option<(Vec<Node>, Vec<Item>)> {
        let named = |keys: &[String]| -> Vec<Node> {
            (keys.iter())
                .filter_map(|key| {
                    let defined = self.nodes.get(key)?;
                    Some(Node {
                        key: key.clone(),
                        name: defined.name.clone(),
                    })
                })
                .collect()
        };
        let Some(key) = node else {
            return Some((named(&self.roots), Vec::new()));
        };
        let defined = self.nodes.get(key)?;
        let mut seen = BTreeSet::new();
        let mut entries: Vec<Item> = (defined.items.iter().filter_map(|item| known(*item)))
            .chain(listed)
            .filter(|entry| seen.insert(entry.id))
            .collect();
        if defined.newest {
            // A stable sort: entries of one day, and those of none, keep the order they had.
            entries.sort_by_key(|entry| Reverse(released.get(&entry.id).copied()));
        }
        Some((named(&defined.children), entries))
    }

    /// The nodes of sources' trees that `node` lists entries of; none for the top of the tree, or for a node the
    /// tree does not have.
    pub fn from(&self, node: Option<&str>) -> Vec<NodeAt> {
        (node.and_then(|key| self.nodes.get(key)))
            .map(|defined| defined.from.clone())
            .unwrap_or_default()
    }

    /// Whether `node` has child nodes or items of its own, which it shows also when nothing it lists `from` answers.
    pub fn lists_own(&self, node: Option<&str>) -> bool {
        (node.and_then(|key| self.nodes.get(key)))
            .is_some_and(|defined| !defined.children.is_empty() || !defined.items.is_empty())
    }
}
