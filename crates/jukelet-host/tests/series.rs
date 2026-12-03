//! Series through a node that keeps its state (ADR 0012, D62, D63): the node lists the recipe's container when it
//! starts, keeps the list, and has it after a restart before its source is asked again.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_core::storage::Store;
use jukelet_domain::id::ConfigKey;
use jukelet_host::node::Node;
use jukelet_host::storage::SqliteStore;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HOUSEHOLD: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements: {}
series:
  sam:
    name: Strażak Sam
    recipe: { from: { source: catalogue, path: sam } }
"#;

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("series")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn node(folder: &Path, plugins: &Simulators) -> Node {
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    Node::start_keeping(folder, store, &config, plugins, None).expect("the node starts")
}

fn titles(node: &Node) -> Vec<String> {
    let series = node
        .series(&"sam".parse::<ConfigKey>().unwrap())
        .expect("the series is configured");
    series
        .entries
        .into_iter()
        .map(|entry| entry.title)
        .collect()
}

#[test]
fn a_series_is_listed_when_the_node_starts_and_kept_across_a_restart() {
    let folder = folder("restart");
    let plugins = Simulators::default();
    let mut first = node(&folder, &plugins);
    assert_eq!(titles(&first), Vec::<String>::new(), "not listed yet");
    first.advance(Duration::from_millis(100));
    let events = first.take_events();
    assert!(
        events.contains(&Event::SeriesRefreshed {
            series: "sam".parse().unwrap(),
            entries: 1,
            added: 1,
            lost: 0,
        }),
        "{events:?}"
    );
    assert_eq!(titles(&first), ["Wielki pożar"]);
    first.shut_down();
    drop(first);

    let store = SqliteStore::open(folder.join("state.db")).unwrap();
    let kept = store.scan("series", "", 10).unwrap();
    assert_eq!(
        kept.iter()
            .map(|record| record.key.as_str())
            .collect::<Vec<_>>(),
        ["sam"]
    );
    drop(store);

    let plugins = Simulators::default();
    let again = node(&folder, &plugins);
    assert_eq!(
        titles(&again),
        ["Wielki pożar"],
        "kept, before the source is asked"
    );
}

/// "Strażak Sam" as a folder of two seasons, each a folder, with a loose special beside them and a folder in the second.
fn seasons() -> SimulatedSource {
    let track =
        |id: &str, title: &str| Entry::track(id, title, stream(&format!("http://files/{id}.mp3")));
    SimulatedSource::new(vec![Entry::folder(
        "sam",
        "Strażak Sam",
        vec![
            Entry::folder(
                "sam/1",
                "Sezon 1",
                vec![track("sam/1/1", "Pożar"), track("sam/1/2", "Kot")],
            ),
            track("sam/special", "Święta"),
            Entry::folder(
                "sam/2",
                "Sezon 2",
                vec![
                    track("sam/2/1", "Śnieg"),
                    Entry::folder("sam/2/cd", "CD", vec![track("sam/2/cd/1", "Lód")]),
                ],
            ),
        ],
    )])
}

#[test]
fn a_folder_of_folders_is_a_series_of_seasons_and_a_slow_or_unreachable_source_is_waited_for_or_said()
 {
    let folder = folder("seasons");
    let plugins = Simulators::default();
    plugins.changed.set(Some(seasons));
    // The source answers `timeout` twice before its answer comes.
    plugins.waiting.set(2);
    let mut node = node(&folder, &plugins);
    for _ in 0..4 {
        node.advance(Duration::from_millis(100));
    }
    assert_eq!(titles(&node), ["Święta", "Pożar", "Kot", "Śnieg"]);
    let series = node.series(&"sam".parse().unwrap()).unwrap();
    let seasons: Vec<&str> = series
        .seasons
        .iter()
        .map(|season| season.title.as_str())
        .collect();
    assert_eq!(
        seasons,
        ["Strażak Sam", "Sezon 1", "Sezon 2"],
        "the loose entries are the folder's own season"
    );
    let of: Vec<usize> = series.entries.iter().map(|entry| entry.season).collect();
    assert_eq!(of, [0, 1, 1, 2]);

    // A folder within a season is not an episode, and the log says so.
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("'sam/2/cd' is in the season 'Sezon 2'")),
        "{log:?}"
    );

    // An hour later the source cannot be reached: the node says so and keeps the list.
    plugins.offline.set(true);
    for _ in 0..36_001 {
        node.advance(Duration::from_millis(100));
    }
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("did not list the series 'sam'")
                && line.contains("plays from the list kept")),
        "{log:?}"
    );
    assert_eq!(titles(&node), ["Święta", "Pożar", "Kot", "Śnieg"]);
}
