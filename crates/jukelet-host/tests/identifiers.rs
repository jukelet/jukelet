//! The node's identifier (F-NODE-3, ADR 0020): made at random at the first start, kept in the state database and
//! the same at every start after it.

mod common;

use common::*;
use jukelet_core::storage::{Store, Write};
use jukelet_domain::id::NodeId;
use jukelet_host::node::{IDENTIFIER, NODE, Node};
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("identifiers")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the state database in `folder`, with the simulators, and what it logged as it started.
fn node(folder: &Path) -> (Node, Vec<String>) {
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let mut node = Node::start_keeping(folder, store, &config, &Simulators::default(), None)
        .expect("the node starts");
    let log = node.take_log();
    (node, log)
}

fn about_the_identifier(log: &[String]) -> Vec<&String> {
    (log.iter())
        .filter(|line| line.contains("identifier"))
        .collect()
}

#[test]
fn the_identifier_is_made_at_the_first_start_and_kept_for_every_start_after_it() {
    let folder = folder("kept");
    let (first, log) = node(&folder);
    let made = first.identifier();
    assert_ne!(made, NodeId::default());
    assert_eq!(about_the_identifier(&log), Vec::<&String>::new());
    drop(first);

    let (again, log) = node(&folder);
    assert_eq!(again.identifier(), made);
    assert_eq!(about_the_identifier(&log), Vec::<&String>::new());

    let kept = SqliteStore::open(folder.join("state.db"))
        .unwrap()
        .get(NODE, IDENTIFIER)
        .unwrap()
        .expect("the identifier is in the state database");
    assert_eq!(kept, format!("\"{made}\"").into_bytes());
    assert!(made.to_string().starts_with("nod_"));
}

#[test]
fn nodes_that_keep_nothing_have_identifiers_of_their_own() {
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let one = Node::start(&config, &Simulators::default(), None).unwrap();
    let other = Node::start(&config, &Simulators::default(), None).unwrap();
    assert_ne!(one.identifier(), other.identifier());
    assert_ne!(one.identifier(), NodeId::default());
}

#[test]
fn an_identifier_that_cannot_be_read_is_replaced_and_said() {
    let folder = folder("unread");
    SqliteStore::open(folder.join("state.db"))
        .unwrap()
        .apply(vec![Write::Put {
            collection: NODE.into(),
            key: IDENTIFIER.into(),
            value: b"\"not an identifier\"".to_vec(),
        }])
        .unwrap();

    let (first, log) = node(&folder);
    assert_eq!(
        about_the_identifier(&log),
        ["the node's identifier could not be read; the node takes a new one"]
    );
    let made = first.identifier();
    assert_ne!(made, NodeId::default());
    drop(first);

    let (again, log) = node(&folder);
    assert_eq!(again.identifier(), made, "the new one is kept");
    assert_eq!(about_the_identifier(&log), Vec::<&String>::new());
}

#[test]
fn a_kept_identifier_of_zero_is_replaced() {
    let folder = folder("zero");
    SqliteStore::open(folder.join("state.db"))
        .unwrap()
        .apply(vec![Write::Put {
            collection: NODE.into(),
            key: IDENTIFIER.into(),
            value: serde_json::to_vec(&NodeId::default()).unwrap(),
        }])
        .unwrap();
    let (node, log) = node(&folder);
    assert_ne!(node.identifier(), NodeId::default());
    assert_eq!(about_the_identifier(&log).len(), 1, "{log:?}");
}
