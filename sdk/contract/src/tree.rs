//! The contract suite for category trees (ADR 0032).

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::{Node, TreeProvider};
use jukelet_plugin_api::types::{Artwork, Error, Item, ItemPage, Page};
use std::collections::BTreeSet;

/// How many nodes the suite visits at most, so that it ends on a large tree.
const VISIT_LIMIT: usize = 200;

/// Takes the tree of a source through its contract. `unknown` is a node key the tree does not have.
///
/// What a tree must do:
///
/// - Be offered: [`Source::tree`] gives one.
/// - Answer the same question the same way twice: `roots`, `child-nodes` and `entries` are stable.
/// - Name every node, with a key that no other node below the same node, or among the roots, has.
/// - Page child nodes and entries without gaps or repeats, with no more on a page than asked for, and reach the same
///   ones whatever the page size.
/// - Describe an entry as the source's `get` describes it.
/// - Name a node's icon at an absolute `http` or `https` address, if it has one.
/// - Give, when it searches, only entries of the node with a word of their title starting with the prefix, ignoring
///   case, and every such entry; or answer `not-supported`.
/// - Answer `not-found` for a key it does not have.
pub fn check(source: &mut dyn Source, unknown: &str) {
    let roots = tree(source).roots().expect("roots succeeds");
    assert_eq!(
        tree(source).roots().expect("roots succeeds twice"),
        roots,
        "roots is stable"
    );
    assert_distinct(&roots, "the roots");

    let mut queue = roots;
    let mut visited = BTreeSet::new();
    while let Some(node) = queue.pop() {
        if visited.len() == VISIT_LIMIT || !visited.insert(node.key.clone()) {
            continue;
        }
        let key = &node.key;
        assert!(!node.name.is_empty(), "'{key}' has a name");
        if let Some(Artwork::Url(url)) = &node.icon {
            let absolute = ["http://", "https://"].iter().any(|scheme| {
                url.strip_prefix(scheme)
                    .is_some_and(|rest| !rest.is_empty())
            });
            assert!(
                absolute,
                "the icon of '{key}' is at an http or https address, not '{url}'"
            );
        }

        let nodes = all_nodes(source, key, 50);
        assert_distinct(&nodes, &format!("the child nodes of '{key}'"));
        let entries = all_entries(source, key, 50);
        let identifiers: BTreeSet<&str> = entries
            .iter()
            .map(|entry| entry.external.as_str())
            .collect();
        assert_eq!(
            identifiers.len(),
            entries.len(),
            "the entries of '{key}' contain an identifier twice"
        );
        for limit in [1, 2, 3] {
            // Small pages are slow on a long list and prove nothing more than on a short one.
            if nodes.len() <= 12 {
                assert_eq!(
                    all_nodes(source, key, limit),
                    nodes,
                    "the child nodes of '{key}' in pages of {limit}"
                );
            }
            if entries.len() <= 12 {
                assert_eq!(
                    all_entries(source, key, limit),
                    entries,
                    "the entries of '{key}' in pages of {limit}"
                );
            }
        }
        for entry in &entries {
            let id = &entry.external;
            assert_eq!(
                source.get(id.clone()).as_ref(),
                Ok(entry),
                "`get` describes '{id}' as the entries of '{key}' did"
            );
        }
        check_search(source, key, &entries);
        queue.extend(nodes);
    }

    let page = || Page {
        cursor: None,
        limit: 10,
    };
    assert_eq!(
        tree(source).child_nodes(unknown.into(), page()),
        Err(Error::NotFound),
        "`child-nodes` of an unknown key"
    );
    assert_eq!(
        tree(source).entries(unknown.into(), page()),
        Err(Error::NotFound),
        "`entries` of an unknown key"
    );
    let searched = tree(source).entries_by_prefix(unknown.into(), "a".into(), page());
    assert!(
        matches!(searched, Err(Error::NotFound | Error::NotSupported)),
        "`entries-by-prefix` of an unknown key: {searched:?}"
    );
}

fn tree(source: &mut dyn Source) -> &mut dyn TreeProvider {
    source.tree().expect("the source offers a tree")
}

/// The entries the search gives for the first letter of each entry's title are those whose title has a word starting
/// with it.
fn check_search(source: &mut dyn Source, key: &str, entries: &[Item]) {
    let prefixes: BTreeSet<String> = (entries.iter())
        .filter_map(|entry| entry.title.chars().next())
        .map(|first| first.to_lowercase().collect())
        .collect();
    for prefix in prefixes {
        let mut found = Vec::new();
        let mut cursor = None;
        loop {
            let page = Page {
                cursor: cursor.clone(),
                limit: 50,
            };
            let answer = match tree(source).entries_by_prefix(key.into(), prefix.clone(), page) {
                Err(Error::NotSupported) => return,
                answer => answer
                    .unwrap_or_else(|error| panic!("entries of '{key}' by '{prefix}': {error:?}")),
            };
            let next = checked_page(answer, key, 50, &cursor, &mut found);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let expected: Vec<&Item> = (entries.iter())
            .filter(|entry| has_word_starting(&entry.title, &prefix))
            .collect();
        assert_eq!(
            found.iter().collect::<Vec<_>>(),
            expected,
            "the entries of '{key}' by '{prefix}' are those with a word starting with it, in their order"
        );
    }
}

fn has_word_starting(title: &str, prefix: &str) -> bool {
    (title.split(|character: char| !character.is_alphanumeric()))
        .any(|word| word.to_lowercase().starts_with(prefix))
}

/// Every child node of `key`, fetched in pages of `limit`.
fn all_nodes(source: &mut dyn Source, key: &str, limit: u32) -> Vec<Node> {
    let mut nodes = Vec::new();
    let mut cursor = None;
    loop {
        let page = Page {
            cursor: cursor.clone(),
            limit,
        };
        let answer = (tree(source).child_nodes(key.into(), page))
            .unwrap_or_else(|error| panic!("child nodes of '{key}' at {cursor:?}: {error:?}"));
        assert!(
            answer.nodes.len() <= limit as usize,
            "a page of the child nodes of '{key}' has more than {limit}"
        );
        assert!(
            !answer.nodes.is_empty() || answer.next.is_none(),
            "an empty page of the child nodes of '{key}' names a next page"
        );
        nodes.extend(answer.nodes);
        match answer.next {
            Some(next) => {
                assert_ne!(
                    Some(&next),
                    cursor.as_ref(),
                    "the cursor of the child nodes of '{key}' does not move"
                );
                cursor = Some(next);
            }
            None => return nodes,
        }
        assert!(
            nodes.len() <= 10_000,
            "the child nodes of '{key}' do not end"
        );
    }
}

/// Every entry of `key`, fetched in pages of `limit`.
fn all_entries(source: &mut dyn Source, key: &str, limit: u32) -> Vec<Item> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = Page {
            cursor: cursor.clone(),
            limit,
        };
        let answer = (tree(source).entries(key.into(), page))
            .unwrap_or_else(|error| panic!("entries of '{key}' at {cursor:?}: {error:?}"));
        match checked_page(answer, key, limit, &cursor, &mut entries) {
            Some(next) => cursor = Some(next),
            None => return entries,
        }
    }
}

/// Takes a page of entries into `entries` and gives the cursor of the next, after checking that the page keeps to its
/// limit and moves on.
fn checked_page(
    answer: ItemPage,
    key: &str,
    limit: u32,
    cursor: &Option<String>,
    entries: &mut Vec<Item>,
) -> Option<String> {
    assert!(
        answer.items.len() <= limit as usize,
        "a page of the entries of '{key}' has more than {limit}"
    );
    assert!(
        !answer.items.is_empty() || answer.next.is_none(),
        "an empty page of the entries of '{key}' names a next page"
    );
    entries.extend(answer.items);
    assert!(entries.len() <= 10_000, "the entries of '{key}' do not end");
    if let Some(next) = &answer.next {
        assert_ne!(
            Some(next),
            cursor.as_ref(),
            "the cursor of the entries of '{key}' does not move"
        );
    }
    answer.next
}

fn assert_distinct(nodes: &[Node], what: &str) {
    let keys: BTreeSet<&str> = nodes.iter().map(|node| node.key.as_str()).collect();
    assert_eq!(keys.len(), nodes.len(), "{what} contain a key twice");
}
