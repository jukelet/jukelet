//! A household with a very large catalogue of its own (NF-PERF-2): 200 000 items placed over 200 screens of 1000,
//! with made-up identifiers, generated when it runs and not checked in. What the node costs with it is measured by
//! hand, not checked, on the machine that runs it:
//!
//! ```text
//! cargo test --release -p jukelet-host --test catalogue -- --ignored --nocapture --test-threads 1
//! ```
//!
//! It prints how long the configuration takes to be read and checked, a start, a press that plays, a screen change, a
//! tick and a change of the configuration; how many requests the source had; how much memory the process holds; and
//! what the persistent cache does with an entry for every item: how long it takes to fill, its size on disk, how long
//! opening it takes (it lists and looks at every file) and a start over it. The stand-in source keeps its 200 000
//! entries in memory and finds one by walking its folder: what a lookup costs it is printed apart, and is in the
//! times of the node that asks it.

mod common;

use common::*;
use jukelet_core::config::Config;
use jukelet_core::config::layers::Layer;
use jukelet_host::cache::Cache;
use jukelet_host::config::Layers;
use jukelet_host::node::{DESCRIBE_EVERY, Node};
use jukelet_host::storage::SqliteStore;
use jukelet_plugin_api::source::Source;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const ITEMS: u64 = 200_000;
const PER_SCREEN: u64 = 1_000;

/// Where the node of the measurement keeps its state and its cache: under `JUKELET_CATALOGUE_DIR`, or the system's
/// folder for temporary files. The cache of every item takes some hundreds of MiB; it is removed at the end.
fn folder(test: &str) -> PathBuf {
    let base =
        std::env::var_os("JUKELET_CATALOGUE_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let path = base.join("jukelet-catalogue").join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The household, as a folder of documents: the first with its devices and profile, and one for each screen, since
/// the reader of a document takes at most 250 000 nodes of YAML (`serde-saphyr`'s budget), about 25 000 placements.
/// Screen `s0` is the profile's home; the first key of every screen opens the next one.
fn documents() -> Vec<(String, String)> {
    let mut documents = vec![(
        "home.yaml".to_owned(),
        r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source, settings: { many: 200000 } }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: s0 }
"#
        .to_owned(),
    )];
    let screens = ITEMS / PER_SCREEN;
    for screen in 0..screens {
        let next = (screen + 1) % screens;
        let mut text = String::from("schema: 1\nscreens:\n");
        writeln!(
            text,
            "  s{screen}:\n    name: Screen {screen}\n    placements:"
        )
        .unwrap();
        writeln!(text, "      next: {{ order: 0, screen: s{next} }}").unwrap();
        for at in 0..PER_SCREEN {
            let n = screen * PER_SCREEN + at + 1;
            writeln!(
                text,
                "      i{n}: {{ order: {}, item: {{ source: catalogue, path: many/{n} }} }}",
                at + 1
            )
            .unwrap();
        }
        documents.push((format!("screens/s{screen}.yaml"), text));
    }
    documents
}

fn config_of(documents: &[(String, String)]) -> Config {
    let layers = (documents.iter()).fold(Layers::new(), |layers, (name, text)| {
        layers.with(Layer::Files, name.clone(), text.clone())
    });
    layers.config().expect("the documents are valid")
}

/// The memory the process holds, in MiB, as `ps` says it.
fn resident_mib() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps runs");
    let kib: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    kib / 1024.0
}

fn ms(duration: Duration) -> String {
    format!("{:.1} ms", duration.as_secs_f64() * 1000.0)
}

fn timed<T>(what: impl FnOnce() -> T) -> (T, Duration) {
    let began = Instant::now();
    let out = what();
    (out, began.elapsed())
}

fn size_on_disk(folder: &Path) -> (u64, u64) {
    let out = std::process::Command::new("du")
        .args(["-sk", &folder.display().to_string()])
        .output()
        .expect("du runs");
    let kib: u64 = (String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next())
    .and_then(|kib| kib.parse().ok())
    .unwrap_or(0);
    let files = std::fs::read_dir(folder).map_or(0, |entries| entries.count() as u64);
    (kib, files)
}

fn start(folder: &Path, documents: &[(String, String)], plugins: &Simulators) -> (Node, Duration) {
    let config = config_of(documents);
    timed(|| {
        let store = Box::new(SqliteStore::open(folder.join("state.db")).expect("the store opens"));
        let cache = Cache::open(&folder.join("cache")).expect("the cache opens");
        Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts")
    })
}

#[test]
#[ignore = "measured by hand: builds 200 000 items"]
fn a_catalogue_of_200_000_items() {
    let folder = folder("200k");
    let base = resident_mib();
    let documents = documents();
    let bytes: usize = documents.iter().map(|(_, text)| text.len()).sum();
    println!(
        "the configuration: {} documents, {:.1} MiB of YAML",
        documents.len(),
        bytes as f64 / (1024.0 * 1024.0)
    );
    let (config, read) = timed(|| config_of(&documents));
    println!(
        "read and checked: {}, {} items, {} screens",
        ms(read),
        config.items.len(),
        config.screens.len()
    );
    let with_config = resident_mib();

    // What the stand-in costs by itself: its entries, and a lookup of the last of them.
    let (mut alone, _) = timed(|| catalogue_with_many(ITEMS));
    let with_stand_in = resident_mib();
    let (_, lookup) = timed(|| alone.get(format!("many/{ITEMS}"), None));
    drop(alone);
    println!(
        "the stand-in: {:.0} MiB, a lookup of its last entry {}",
        with_stand_in - with_config,
        ms(lookup)
    );

    let plugins = Simulators::default();
    let before_node = resident_mib();
    let (mut household, started) = {
        let store = Box::new(SqliteStore::open(folder.join("state.db")).expect("the store opens"));
        let cache = Cache::open(&folder.join("cache")).expect("the cache opens");
        let (node, took) = timed(|| {
            Node::start_cached(&folder, store, cache, &config, &plugins, None)
                .expect("the node starts")
        });
        (node, took)
    };
    let requests = |plugins: &Simulators| plugins.gotten.borrow().len();
    println!(
        "a start with nothing kept: {}, {} requests, the process holds {:.0} MiB ({:.0} MiB more than before the \
         node, of which the stand-in's {:.0}; {:.0} MiB at the beginning)",
        ms(started),
        requests(&plugins),
        resident_mib(),
        resident_mib() - before_node,
        with_stand_in - with_config,
        base
    );

    let surface = plugins.surface.borrow().clone().expect("the surface");
    let press = |household: &mut Node, row: u8, column: u8| {
        timed(|| {
            surface.borrow_mut().press("deck", row, column).unwrap();
            household.pump();
        })
        .1
    };
    let asked = requests(&plugins);
    let played = press(&mut household, 0, 1);
    println!(
        "a press that plays: {}, {} requests",
        ms(played),
        requests(&plugins) - asked
    );
    let mut changes = Vec::new();
    let asked = requests(&plugins);
    for _ in 0..20 {
        changes.push(press(&mut household, 0, 0));
    }
    changes.sort();
    println!(
        "a screen change: median {}, slowest {}, {} requests for 20 screens",
        ms(changes[changes.len() / 2]),
        ms(changes[changes.len() - 1]),
        requests(&plugins) - asked
    );
    let asked = requests(&plugins);
    let (_, ticked) = timed(|| household.advance(Duration::from_millis(100)));
    let (_, minute) = timed(|| household.advance(DESCRIBE_EVERY));
    let mut hours = Duration::ZERO;
    for _ in 0..120 {
        hours += timed(|| household.advance(DESCRIBE_EVERY)).1;
    }
    println!(
        "a tick: {}, a minute's pass: {}, two hours of minutes: {} in all, {} requests",
        ms(ticked),
        ms(minute),
        ms(hours),
        requests(&plugins) - asked
    );
    let mut relabelled = documents.clone();
    relabelled[8].1 = relabelled[8]
        .1
        .replace("name: Screen 7\n", "name: Screen seven\n");
    let changed = config_of(&relabelled);
    let asked = requests(&plugins);
    let (applied, took) = timed(|| household.apply(&changed, &plugins));
    assert_eq!(applied, Ok(true));
    println!(
        "a change of the configuration (a screen's name): {}, {} requests",
        ms(took),
        requests(&plugins) - asked
    );
    drop(household);
    let restarted_plugins = Simulators::default();
    let (node, took) = start(&folder, &documents, &restarted_plugins);
    println!(
        "a restart with what the first run kept: {}, {} requests",
        ms(took),
        requests(&restarted_plugins)
    );
    drop(node);

    // The persistent cache with an entry for every item.
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let now = SystemTime::now();
    let (_, filled) = timed(|| {
        for n in 1..=ITEMS {
            let item = jukelet_domain::item::Item {
                id: item(&format!("many/{n}")),
                title: format!("many/{n}"),
                forms: Vec::new(),
                item_type: None,
                has_children: false,
                artwork: false,
                policy: Default::default(),
                ancestors: Vec::new(),
            };
            cache.keep_for(&item, Some(24 * 60 * 60), now).unwrap();
        }
    });
    drop(cache);
    let (kib, files) = size_on_disk(&folder.join("cache/items"));
    let (_, opened) = timed(|| Cache::open(&folder.join("cache")).unwrap());
    println!(
        "the cache with every item: filled in {}, {files} files, {:.0} MiB on disk, opened in {}",
        ms(filled),
        kib as f64 / 1024.0,
        ms(opened)
    );
    let cached_plugins = Simulators::default();
    let (node, took) = start(&folder, &documents, &cached_plugins);
    println!(
        "a start over that cache: {}, {} requests, the process holds {:.0} MiB",
        ms(took),
        requests(&cached_plugins),
        resident_mib()
    );
    drop(node);
    let _ = std::fs::remove_dir_all(&folder);
}
