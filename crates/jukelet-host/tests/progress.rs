//! Listening progress through a node that keeps its state (ADR 0012, F-PRG-1): the position the output reports is
//! kept in the store, and after a restart the item starts where it was left, in a household that sets `core.resume`
//! (D234).

mod common;

use common::*;
use jukelet_host::node::Node;
use jukelet_host::storage::SqliteStore;
use std::path::{Path, PathBuf};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("progress")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the store in `folder`, with the simulators.
fn node(folder: &Path, plugins: &Simulators) -> Node {
    let document = format!("{HOUSEHOLD}behaviours:\n  core.resume: true\n");
    let config = jukelet_host::config::parse(&document, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    Node::start_keeping(folder, store, &config, plugins, None).expect("the node starts")
}

fn press(node: &mut Node, plugins: &Simulators) {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
}

fn tick(node: &mut Node, plugins: &Simulators) {
    let output = plugins.output.borrow().clone().unwrap();
    output.borrow_mut().tick();
    node.pump();
}

#[test]
fn a_story_goes_on_where_it_was_left_after_the_node_restarts() {
    let folder = folder("restart");
    let plugins = Simulators::default();
    let mut first = node(&folder, &plugins);
    press(&mut first, &plugins);
    tick(&mut first, &plugins);
    tick(&mut first, &plugins);
    let output = plugins.output.borrow().clone().unwrap();
    output
        .borrow_mut()
        .report_position("tab", 40_000, Some(600_000));
    first.pump();
    output.borrow_mut().report_position("tab", 52_000, None);
    first.pump();
    first.shut_down();
    // Nothing was said of the store: the household has a missing item, which is all its log says.
    let log = first.take_log();
    assert!(log.iter().all(|line| line.contains("'deleted'")), "{log:?}");
    drop(first);

    let plugins = Simulators::default();
    let mut again = node(&folder, &plugins);
    press(&mut again, &plugins);
    let output = plugins.output.borrow().clone().unwrap();
    let taken = output
        .borrow()
        .taken("tab")
        .cloned()
        .expect("the story was asked to play");
    assert_eq!(taken.start_ms, 52_000);
}
