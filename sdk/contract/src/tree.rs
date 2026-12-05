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
/// - Without accounts, answer the same whatever account a call names (contract 0.11). This suite asks the tree of a
///   source with accounts for nobody in particular; what such a tree does with the account of a call is
///   [`check_account_of_a_call`], which the tests of a source with accounts run beside this.
pub fn check(source: &mut dyn Source, unknown: &str) {
    let roots = tree(source).roots(None).expect("roots succeeds");
    assert_eq!(
        tree(source).roots(None).expect("roots succeeds twice"),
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
                source.get(id.clone(), None).as_ref(),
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
        tree(source).child_nodes(unknown.into(), page(), None),
        Err(Error::NotFound),
        "`child-nodes` of an unknown key"
    );
    assert_eq!(
        tree(source).entries(unknown.into(), page(), None),
        Err(Error::NotFound),
        "`entries` of an unknown key"
    );
    let searched = tree(source).entries_by_prefix(unknown.into(), "a".into(), page(), None);
    assert!(
        matches!(searched, Err(Error::NotFound | Error::NotSupported)),
        "`entries-by-prefix` of an unknown key: {searched:?}"
    );
    if source.accounts().expect("accounts succeeds").is_empty() {
        check_account_of_a_call(source);
    }
}

/// Takes the tree of a source through what the contract says of the account of a call (contract 0.11): without
/// accounts it answers the same whatever account a call names; with accounts it answers `authorisation-needed` to a
/// call for an account that is not signed in or that the source does not name, whichever of `roots`, `child-nodes`,
/// `entries` and `entries-by-prefix` it is, and lists the roots of the tree of one that is, the same twice.
pub fn check_account_of_a_call(source: &mut dyn Source) {
    let accounts = source.accounts().expect("accounts succeeds");
    let stranger = (0..)
        .map(|n| format!("stranger{n}"))
        .find(|stranger| accounts.iter().all(|state| state.account != *stranger))
        .expect("some name is not an account's");
    if accounts.is_empty() {
        assert_eq!(
            tree(source).roots(Some(stranger)),
            tree(source).roots(None),
            "the tree of a source without accounts ignores the account of a call"
        );
        return;
    }
    assert_eq!(
        tree(source).roots(Some(stranger.clone())),
        Err(Error::AuthorisationNeeded),
        "an account the source does not name is not signed in: its tree needs a sign-in"
    );
    // A node that an account that is signed in has, to ask the others about.
    let node = (accounts.iter())
        .filter(|state| state.authorised)
        .find_map(|state| {
            let roots = tree(source).roots(Some(state.account.clone())).ok()?;
            roots.into_iter().next()
        });
    if let Some(node) = node {
        let out = (accounts.iter())
            .filter(|state| !state.authorised)
            .map(|state| state.account.clone())
            .chain([stranger]);
        for account in out {
            let key = || node.key.clone();
            let whom = || Some(account.clone());
            let first = || Page {
                cursor: None,
                limit: 1,
            };
            let refused = [
                (
                    "child-nodes",
                    tree(source).child_nodes(key(), first(), whom()).err(),
                ),
                (
                    "entries",
                    tree(source).entries(key(), first(), whom()).err(),
                ),
                (
                    "entries-by-prefix",
                    tree(source)
                        .entries_by_prefix(key(), "a".into(), first(), whom())
                        .err()
                        // A tree that does not search says so for anyone.
                        .map(|error| match error {
                            Error::NotSupported => Error::AuthorisationNeeded,
                            error => error,
                        }),
                ),
            ];
            for (call, answer) in refused {
                assert_eq!(
                    answer,
                    Some(Error::AuthorisationNeeded),
                    "`{call}` of the node '{}' for '{account}', which is not signed in, needs a sign-in",
                    node.key
                );
            }
        }
    }
    for state in accounts {
        let account = &state.account;
        let roots = tree(source).roots(Some(account.clone()));
        match state.authorised {
            false => assert_eq!(
                roots,
                Err(Error::AuthorisationNeeded),
                "the account '{account}' is not signed in: its tree needs a sign-in"
            ),
            true => assert_eq!(
                tree(source).roots(Some(account.clone())).as_ref(),
                Ok(&roots.unwrap_or_else(|error| {
                    panic!("the account '{account}' is signed in: the roots of its tree are listed, not {error:?}")
                })),
                "the roots of the tree of '{account}' are stable"
            ),
        }
    }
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
            let answer =
                match tree(source).entries_by_prefix(key.into(), prefix.clone(), page, None) {
                    Err(Error::NotSupported) => return,
                    answer => answer.unwrap_or_else(|error| {
                        panic!("entries of '{key}' by '{prefix}': {error:?}")
                    }),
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
        let answer = (tree(source).child_nodes(key.into(), page, None))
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
        let answer = (tree(source).entries(key.into(), page, None))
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
