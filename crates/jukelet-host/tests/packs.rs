//! The packs a household imported, read from the node's state folder as the layer `packs` (ADR 0005): each in its
//! namespace, below what the household writes, and refused where it says what a pack may not.

use jukelet_core::config::layers::Layer;
use jukelet_domain::id::ConfigKey;
use jukelet_host::config::watch::Watcher;
use jukelet_host::config::{Diagnostic, Layers};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The household, which shows a pack's screen and names it differently.
const HOUSEHOLD: &str = "\
schema: 1
outputs:
  browser: { plugin: simulated-output }
stations:
  demo: { output: browser/tab, default-profile: family }
profiles:
  family: { name: Family, home: classic-tales/stories }
screens:
  music: { name: Music }
  classic-tales/stories: { name: Bajki }
";

/// The household before it shows anything of a pack.
const ALONE: &str = "\
schema: 1
outputs:
  browser: { plugin: simulated-output }
stations:
  demo: { output: browser/tab, default-profile: family }
profiles:
  family: { name: Family, home: music }
screens:
  music: { name: Music }
";

const MANIFEST: &str = "\
schema: 1
id: classic-tales
name: { en: Classic fairy tales }
version: 1.0.0
";

const STORIES: &str = "\
schema: 1
screens:
  stories:
    name: Stories
    placements:
      more: { order: 10, screen: more, label: More }
      calm: { order: 20, label: Calm, gestures: { press: { action: scene.run, with: { scene: calm } } } }
  more:
    name: More
scenes:
  calm:
    steps:
      - do: playback.stop
        with: { after: 20m }
modes:
  quiet:
    name: Quiet
    rules:
      pressed: { scope: household, when: { press: stories/calm }, then: [{ do: playback.stop }] }
";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// A folder of a test with the household's documents in `home/` and the node's state in `state/`.
fn folder(name: &str, household: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("packs")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("home")).unwrap();
    std::fs::create_dir_all(folder.join("state")).unwrap();
    std::fs::write(folder.join("home/home.yaml"), household).unwrap();
    folder
}

/// Puts a pack into the folder of packs, in a folder of the name given, with its documents.
fn pack(folder: &Path, named: &str, documents: &[(&str, &str)]) {
    let pack = folder.join("state/packs").join(named);
    std::fs::create_dir_all(&pack).unwrap();
    for (name, text) in documents {
        std::fs::write(pack.join(name), text).unwrap();
    }
}

fn read(folder: &Path) -> Result<Layers, Vec<Diagnostic>> {
    Layers::read_with_packs(
        &folder.join("home"),
        Some(&folder.join("state/managed.yaml")),
        Some(&folder.join("state/packs")),
    )
}

fn said(diagnostics: &[Diagnostic]) -> Vec<String> {
    diagnostics.iter().map(ToString::to_string).collect()
}

#[test]
fn a_pack_is_a_layer_in_its_namespace_below_the_household_s_files() {
    let folder = folder("layer", HOUSEHOLD);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let layers = read(&folder).unwrap();
    let config = layers.config().map_err(|problems| said(&problems)).unwrap();
    // The household's name of the pack's screen is the one shown.
    let stories = &config.screens[&key("classic-tales/stories")];
    assert_eq!(stories.name(), "Bajki");
    assert!(config.screens.contains_key(&key("classic-tales/more")));

    let effective = layers.effective().unwrap();
    let document = serde_json::Value::Object(effective.document().clone());
    let placements = &document["screens"]["classic-tales/stories"]["placements"];
    assert_eq!(placements["more"]["screen"], "classic-tales/more");
    assert_eq!(
        placements["calm"]["gestures"]["press"]["with"]["scene"],
        "classic-tales/calm"
    );
    assert_eq!(
        document["modes"]["classic-tales/quiet"]["rules"]["classic-tales/pressed"]["when"]["press"],
        "classic-tales/stories/calm"
    );
    // The pack's own `sleep`.
    assert_eq!(
        document["scenes"]["classic-tales/calm"]["steps"][0]["with"]["timer"],
        "classic-tales/sleep"
    );
    // Where a value of the pack is written, in the pack's document as the pack writes it.
    let stories_yaml = folder.join("state/packs/classic-tales/stories.yaml");
    let origin = effective
        .origin("screens.classic-tales/stories.placements.more.screen")
        .unwrap();
    assert_eq!(origin.layer, Layer::Packs);
    assert_eq!(origin.file, stories_yaml.display().to_string());
    assert_eq!(origin.position, Some((6, 34)));
    let origin = effective
        .origin("screens.classic-tales/stories.name")
        .unwrap();
    assert_eq!(origin.layer, Layer::Files);
}

#[test]
fn a_pack_that_names_what_the_household_defines_is_refused_where_it_does() {
    let folder = folder("outward", HOUSEHOLD);
    let outward = STORIES.replace("screen: more", "screen: music");
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", &outward)],
    );
    let stories_yaml = folder.join("state/packs/classic-tales/stories.yaml");
    let problems = read(&folder).unwrap().config().unwrap_err();
    assert_eq!(
        said(&problems),
        [format!(
            "{}:6:34: screens.stories.placements.more.screen: there is no screen 'music'",
            stories_yaml.display()
        )]
    );
    assert_eq!(problems[0].layer, Some(Layer::Packs));
}

#[test]
fn a_pack_s_folder_is_named_after_its_namespace() {
    let folder = folder("misnamed", ALONE);
    pack(
        &folder,
        "tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let problems = read(&folder).unwrap_err();
    assert_eq!(
        said(&problems),
        [format!(
            "{}: the folder of the pack 'classic-tales' is named after its namespace: classic-tales",
            folder.join("state/packs/tales").display()
        )]
    );
}

#[test]
fn the_folder_of_packs_is_not_among_the_household_s_documents() {
    let folder = folder("among", ALONE);
    let packs = folder.join("home/packs");
    let problems = Layers::read_with_packs(&folder.join("home"), None, Some(&packs)).unwrap_err();
    assert_eq!(
        said(&problems),
        [format!(
            "{}: the folder of packs is among the documents of {}; keep it outside, or below a folder whose name \
             starts with a dot",
            packs.display(),
            folder.join("home").display()
        )]
    );
    let hidden = folder.join("home/.state/packs");
    assert!(Layers::read_with_packs(&folder.join("home"), None, Some(&hidden)).is_ok());
}

#[test]
fn a_node_without_packs_reads_none() {
    let folder = folder("none", ALONE);
    assert!(read(&folder).unwrap().config().is_ok());
    // A folder of packs whose name starts with a dot is passed over, as a previous version kept beside.
    pack(&folder, ".previous", &[("pack.yaml", "not a manifest")]);
    assert!(read(&folder).unwrap().config().is_ok());
}

#[test]
fn a_pack_that_comes_is_seen_by_the_watcher() {
    let folder = folder("watched", ALONE);
    let running = read(&folder).unwrap();
    let interval = Duration::from_millis(20);
    let watcher = Watcher::start_with_packs(
        folder.join("home"),
        Some(folder.join("state/managed.yaml")),
        Some(folder.join("state/packs")),
        interval,
        running,
    );
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let until = Instant::now() + Duration::from_secs(20);
    let outcome = loop {
        if let Some(outcome) = watcher.next() {
            break outcome;
        }
        assert!(Instant::now() < until, "the watcher handed nothing on");
        std::thread::sleep(interval);
    };
    let config = outcome.map_err(|problems| said(&problems)).unwrap();
    assert!(config.screens.contains_key(&key("classic-tales/stories")));
}
