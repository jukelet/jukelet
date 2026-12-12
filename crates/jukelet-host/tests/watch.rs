//! Watching the files of a configuration (ADR 0005, S-25): a change on disk becomes a configuration to apply,
//! or the reasons why it is none.

use jukelet_core::config::layers::Layer;
use jukelet_domain::id::ConfigKey;
use jukelet_host::config::Layers;
use jukelet_host::config::watch::{Outcome, Watcher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HOUSEHOLD: &str = "\
schema: 1
outputs:
  browser: { plugin: simulated-output }
stations:
  demo: { output: browser/tab, default-profile: family }
profiles:
  family: { name: Family, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, label: Sam }
";

/// How often the watcher of a test looks. A change counts after two looks that read the same.
const INTERVAL: Duration = Duration::from_millis(20);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// A folder of a test with the household in `home.yaml`, and a watcher of it that has seen the household.
fn watched(name: &str) -> (PathBuf, Watcher) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("watch")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join(".state")).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let managed = folder.join(".state/managed.yaml");
    let running = Layers::read(&folder, Some(&managed)).unwrap();
    assert!(running.config().is_ok());
    let watcher = Watcher::start(folder.clone(), Some(managed), INTERVAL, running);
    (folder, watcher)
}

/// Saves a file as an editor that is careful does: whole, under another name, and then in its place. A plain
/// write empties the file first, and a watcher that looks every few milliseconds could read it empty twice.
fn save(path: impl AsRef<Path>, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    let path = path.as_ref();
    let beside = path.with_extension("saving");
    std::fs::write(&beside, text)?;
    std::fs::rename(beside, path)
}

/// The next outcome, waited for as long as a slow machine may need.
fn next(watcher: &Watcher) -> Outcome {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = watcher.next() {
            return outcome;
        }
        assert!(Instant::now() < until, "the watcher handed nothing on");
        std::thread::sleep(INTERVAL);
    }
}

/// Nothing is handed on for a while that is many looks long.
fn nothing(watcher: &Watcher) {
    std::thread::sleep(INTERVAL * 10);
    assert!(watcher.next().is_none());
}

fn label(outcome: &Outcome) -> String {
    let running = outcome.as_ref().expect("the configuration is valid");
    running.config.screens[&key("stories")].placements()[0]
        .label
        .clone()
}

#[test]
fn a_changed_file_is_handed_on_once() {
    let (folder, watcher) = watched("changed");
    nothing(&watcher);

    save(
        folder.join("home.yaml"),
        HOUSEHOLD.replace("label: Sam", "label: Fireman Sam"),
    )
    .unwrap();
    assert_eq!(label(&next(&watcher)), "Fireman Sam");
    nothing(&watcher);

    // A file that is written again with what it says already is no change.
    save(
        folder.join("home.yaml"),
        HOUSEHOLD.replace("label: Sam", "label: Fireman Sam"),
    )
    .unwrap();
    nothing(&watcher);
}

/// S-25: a broken file is reported with its line and is not a configuration; the fixed one is.
#[test]
fn a_broken_file_is_reported_and_the_fixed_one_is_handed_on() {
    let (folder, watcher) = watched("broken");
    save(
        folder.join("home.yaml"),
        HOUSEHOLD.replace("home: stories", "home: lullabies"),
    )
    .unwrap();
    let problems = next(&watcher).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].layer, Some(Layer::Files));
    assert!(
        problems[0]
            .to_string()
            .ends_with("home.yaml:7:33: profiles.family.home: there is no screen 'lullabies'"),
        "{}",
        problems[0]
    );
    // It is said once, not at every look.
    nothing(&watcher);

    save(
        folder.join("home.yaml"),
        HOUSEHOLD.replace("label: Sam", "label: Fixed"),
    )
    .unwrap();
    assert_eq!(label(&next(&watcher)), "Fixed");

    // Going back to what ran at the start is a change like any other.
    save(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    assert_eq!(label(&next(&watcher)), "Sam");
}

#[test]
fn files_that_come_and_go_and_the_managed_file_are_seen() {
    let (folder, watcher) = watched("files");
    // A new document in a folder below.
    std::fs::create_dir(folder.join("screens")).unwrap();
    save(
        folder.join("screens/music.yaml"),
        "schema: 1\nscreens:\n  music: { name: Music }\n",
    )
    .unwrap();
    let outcome = next(&watcher);
    assert!(outcome.unwrap().config.screens.contains_key(&key("music")));

    // The managed file appears.
    save(
        folder.join(".state/managed.yaml"),
        "schema: 1\nscreens:\n  stories:\n    placements:\n      sam: { label: Managed }\n",
    )
    .unwrap();
    assert_eq!(label(&next(&watcher)), "Managed");

    // A document is deleted.
    std::fs::remove_file(folder.join("screens/music.yaml")).unwrap();
    let outcome = next(&watcher);
    assert!(!outcome.unwrap().config.screens.contains_key(&key("music")));

    // What is not a document changes nothing.
    save(folder.join("notes.txt"), "remember the milk").unwrap();
    save(folder.join(".state/other.yaml"), "not: [yaml").unwrap();
    nothing(&watcher);

    // The last document goes: that is reported, and the node would keep what it runs.
    std::fs::remove_file(folder.join("home.yaml")).unwrap();
    std::fs::remove_dir(folder.join("screens")).unwrap();
    let problems = next(&watcher).unwrap_err();
    assert!(
        problems[0].message.contains("no configuration document"),
        "{}",
        problems[0]
    );
}

#[test]
fn a_dropped_watcher_stops_looking() {
    let (folder, watcher) = watched("dropped");
    let dropping = Instant::now();
    drop(watcher);
    assert!(dropping.elapsed() < Duration::from_secs(5));
    // Nothing reads the folder any more: it can be removed.
    std::fs::remove_dir_all(&folder).unwrap();
}
