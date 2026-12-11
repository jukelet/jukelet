//! Series through a node that keeps its state (ADR 0012, D62, D63): the node lists the recipe's container when it
//! starts, keeps the list, and has it after a restart before its source is asked again.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_core::storage::Store;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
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

/// The API's operations on series through a node (F-PRG-5, D63, D65): the list and a profile's progress, the
/// corrections, a refresh, and what each says of a series, a profile or an item the node does not have.
#[test]
fn a_parent_reads_and_corrects_a_series_through_the_api() {
    use jukelet_api::series::{Entries, Finish, Progress, Refresh, Restart, StepBack};
    let folder = folder("api");
    let plugins = Simulators::default();
    let node_at = node;
    let mut node = node_at(&folder, &plugins);
    node.advance(Duration::from_millis(100));
    let sam: ConfigKey = "sam".parse().unwrap();
    let family: ConfigKey = "family".parse().unwrap();
    let entries = |node: &Node| {
        node.series_entries(
            &Caller::local(),
            &Entries {
                series: sam.clone(),
                profile: Some(family.clone()),
            },
        )
        .expect("the series is there")
    };
    let listed = entries(&node);
    assert_eq!(
        (
            listed.name.as_str(),
            listed.seasons.len(),
            listed.entries.len()
        ),
        ("Strażak Sam", 1, 1)
    );
    let item = listed.entries[0].item;
    assert_eq!(listed.entries[0].progress, None);

    node.finish_progress(
        &Caller::local(),
        &Finish {
            profile: family.clone(),
            item,
        },
    )
    .expect("it is marked finished");
    assert_eq!(
        entries(&node).entries[0].progress,
        Some(Progress {
            position_ms: 0,
            finished: true
        })
    );
    node.step_back_series(
        &Caller::local(),
        &StepBack {
            series: sam.clone(),
            profile: family.clone(),
        },
    )
    .expect("it steps back");
    assert_eq!(
        entries(&node).entries[0]
            .progress
            .map(|progress| progress.finished),
        Some(false)
    );
    node.restart_series(
        &Caller::local(),
        &Restart {
            series: sam.clone(),
            profile: family.clone(),
        },
    )
    .expect("it restarts");
    // The source lists other episodes now: the first is lost, and a user may still mark it finished (ADR 0012).
    plugins.changed.set(Some(seasons));
    node.refresh_series(
        &Caller::local(),
        &Refresh {
            series: sam.clone(),
        },
    )
    .expect("it is listed again");
    node.advance(Duration::from_millis(100));
    let lost = |node: &Node| {
        (entries(node).entries.into_iter())
            .find(|entry| entry.item == item)
            .expect("the first is kept")
    };
    assert!(lost(&node).lost);
    // After a restart the node plays only what its sources list, and still takes the lost entry's progress.
    node.shut_down();
    drop(node);
    let mut node = node_at(&folder, &plugins);
    node.finish_progress(
        &Caller::local(),
        &Finish {
            profile: family.clone(),
            item,
        },
    )
    .expect("a lost entry is marked finished");
    assert_eq!(
        lost(&node).progress.map(|progress| progress.finished),
        Some(true)
    );
    // An entry of a series is marked as a favourite as it is marked finished, though no key shows it (D68).
    node.set_favourite(
        &Caller::local(),
        &jukelet_api::favourite::SetFavourite {
            profile: family.clone(),
            item,
            favourite: true,
        },
    )
    .expect("an entry of a series is marked as a favourite");

    let reason = |error: jukelet_api::error::Error| error.reason.unwrap_or_default();
    let nowhere: ConfigKey = "nowhere".parse().unwrap();
    assert_eq!(
        reason(
            node.series_entries(
                &Caller::local(),
                &Entries {
                    series: nowhere.clone(),
                    profile: None
                }
            )
            .unwrap_err()
        ),
        "no-such-series"
    );
    assert_eq!(
        reason(
            node.refresh_series(&Caller::local(), &Refresh { series: nowhere })
                .unwrap_err()
        ),
        "no-such-series"
    );
    assert_eq!(
        reason(
            node.finish_progress(
                &Caller::local(),
                &Finish {
                    profile: "grandma".parse().unwrap(),
                    item
                }
            )
            .unwrap_err()
        ),
        "no-such-profile"
    );
    assert_eq!(
        reason(
            node.finish_progress(
                &Caller::local(),
                &Finish {
                    profile: family,
                    item: "itm_0000000000000000000000000z".parse().unwrap()
                }
            )
            .unwrap_err()
        ),
        "unknown-item"
    );
}
