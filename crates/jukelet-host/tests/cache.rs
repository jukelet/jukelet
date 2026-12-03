//! The persistent cache of what sources said of their items (NF-OFF-3, D43): a node that restarts while its sources
//! cannot be reached shows the tiles of its library screens as they were, from the first image on (S-16, its first
//! criterion), asks the sources again, and takes what they say once they answer.

mod common;

use common::*;
use jukelet_domain::tile::Live;
use jukelet_host::cache::Cache;
use jukelet_host::config::parse;
use jukelet_host::node::{DESCRIBE_SOON, Node};
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::path::{Path, PathBuf};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cache")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the cache in `folder`, with the simulators the test holds.
fn node(folder: &Path, plugins: &Simulators) -> Node {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts")
}

fn retagged() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track(
            "album",
            "Kind of Blue (Legacy)",
            stream("http://files/album.flac"),
        ),
    ])
}

#[test]
fn s16_a_restart_without_the_sources_shows_the_tiles_as_the_cache_kept_them() {
    let folder = folder("restart");
    let first = Simulators::default();
    drop(node(&folder, &first));

    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut node = node(&folder, &plugins);
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    // The album's title is its source's, which the placement does not repeat; the item the source does not have was
    // not kept.
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue", Live::Idle));
    assert_eq!(key(0, 0), drawn(Some("🚒"), "Wielki pożar", Live::Idle));
    assert_eq!(key(0, 1), drawn(None, "Radio", Live::Idle));
    let said = node.take_log();
    assert!(
        said.iter().any(|line| line.contains(
            "items shown as the cache kept them, as their sources cannot say them now: 3"
        )),
        "{said:?}"
    );

    // The source answers again, with an album retagged meanwhile: the tile follows it without waiting for the minute.
    plugins.offline.set(false);
    plugins.changed.set(Some(retagged));
    node.advance(DESCRIBE_SOON);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
}

#[test]
fn without_a_cache_a_restart_without_the_sources_shows_them_offline() {
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).unwrap();
    drop(node);
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle)
    );
}
