//! The packs a household imported, read from the node's state folder as the layer `packs` (ADR 0005): each in its
//! namespace, below what the household writes, and refused where it says what a pack may not. A node leaves out a pack
//! that fails its checks, whole, and runs the rest; a check of the configuration reports it.

mod common;

use common::Simulators;
use jukelet_api::station::{Mode, StartMode};
use jukelet_core::config::layers::Layer;
use jukelet_core::{Event, ModeEnding};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::watch::Watcher;
use jukelet_host::config::{Diagnostic, Layers, LeftOut};
use jukelet_host::node::{Node, READ_CLOCK_EVERY};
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
    Layers::read_with_packs(&folder.join("home"), Some(&folder.join("state/packs")))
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
    let home_yaml = folder.join("home/home.yaml");
    let problems = read(&folder).unwrap().config().unwrap_err();
    // The pack is left out, what the household says of it with it, and what names its screen has nothing to name.
    assert_eq!(
        said(&problems),
        [
            format!(
                "{}:6:34: screens.stories.placements.more.screen: there is no screen 'music'",
                stories_yaml.display()
            ),
            format!(
                "{}:10:3: screens.classic-tales/stories: the pack 'classic-tales' is left out, and what the \
                 household's documents say of it is not applied until it is back",
                home_yaml.display()
            ),
            format!(
                "{}:7:33: profiles.family.home: there is no screen 'classic-tales/stories'; it is of the pack \
                 'classic-tales', which is left out, as it fails its checks",
                home_yaml.display()
            ),
        ]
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
    let layers = read(&folder).unwrap();
    let misnamed = folder.join("state/packs/tales");
    let expected = [format!(
        "{}: the folder of the pack 'classic-tales' is named after its namespace: classic-tales",
        misnamed.display()
    )];
    assert_eq!(said(&layers.config().unwrap_err()), expected);
    let running = layers.running().unwrap();
    assert_eq!(running.left_out.len(), 1);
    assert_eq!(running.left_out[0].path, misnamed);
    assert_eq!(said(&running.left_out[0].problems), expected);
}

/// A synchronised clock that stands at a time.
struct At(u64);

impl Clock for At {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: self.0,
            synchronised: true,
        }
    }
}

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;
const MINUTE: u64 = 60_000;

/// A household with a deck, whose own screens name nothing of a pack.
const WITH_A_DECK: &str = "\
schema: 1
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Family, home: music }
screens:
  music: { name: Music }
";

/// A pack that ran and fails its checks on a change: a node leaves it out and runs on. Its screens leave the surfaces,
/// which show the household's home; its mode that was active ends, as one the configuration no longer has; a timer it
/// started runs on, and runs out at its time, as a timer is the station's. When it passes its checks again, it is back,
/// and its mode is not active again until it is started.
#[test]
fn a_pack_that_ran_and_fails_on_a_change_leaves_and_comes_back() {
    let folder = folder("reload", WITH_A_DECK);
    let stories = STORIES.replace(
        "    name: Quiet\n",
        "    name: Quiet\n    screens: [stories]\n",
    );
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", &stories)],
    );
    let running = |folder: &Path| {
        let running = read(folder).unwrap().running();
        running.map_err(|problems| said(&problems)).unwrap()
    };
    let plugins = Simulators::default();
    let mut node = Node::start(&running(&folder).config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(At(NOON)));
    node.advance(READ_CLOCK_EVERY);
    let quiet = key("classic-tales/quiet");
    let start = StartMode {
        station: key("demo"),
        mode: quiet.clone(),
        until: None,
        lasting: None,
    };
    node.start_mode(&Caller::local(), &start)
        .expect("the mode starts");
    node.pump();
    let shown = |events: &[Event], screen: &str| {
        events.iter().any(|event| {
            matches!(event, Event::ScreenShown { screen: shown, .. } if shown.to_string() == screen)
        })
    };
    let events = node.take_events();
    assert!(shown(&events, "classic-tales/stories"), "{events:#?}");
    // `calm` runs the pack's scene, which stops playback in 20 minutes with the pack's own timer.
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    // A key with gestures waits to see whether a second press follows.
    node.advance(Duration::from_secs(1));
    let events = node.take_events();
    let sleep = key("classic-tales/sleep");
    let started = |events: &[Event]| {
        events.iter().any(|event| {
            matches!(
                event,
                Event::TimerStarted { timer, .. } if *timer == sleep
            )
        })
    };
    assert!(started(&events), "{events:#?}");
    // The API runs the pack's scene as the key does.
    let calm = jukelet_api::rules::RunScene {
        station: key("demo"),
        scene: key("classic-tales/calm"),
    };
    assert_eq!(node.run_scene(&Caller::local(), &calm), Ok(()));
    let events = node.take_events();
    assert!(started(&events), "{events:#?}");

    // The pack now names the household's screen, which a pack may not.
    let outward = folder.join("state/packs/classic-tales/outward.yaml");
    std::fs::write(&outward, BROKEN).unwrap();
    let left = running(&folder);
    assert_eq!(left.left_out.len(), 1);
    assert_eq!(node.apply(&left.config, &plugins), Ok(true));
    node.pump();
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::ModeEnded { mode, why: ModeEnding::Removed, .. } if *mode == quiet
        )),
        "{events:#?}"
    );
    assert!(shown(&events, "music"), "{events:#?}");
    let modes = node
        .station_mode(
            &Caller::local(),
            &Mode {
                station: key("demo"),
            },
        )
        .unwrap();
    assert_eq!(modes.active, None);

    node.use_clock(Box::new(At(NOON + 21 * MINUTE)));
    node.advance(READ_CLOCK_EVERY);
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::TimerRanOut { timer, .. } if *timer == sleep
        )),
        "{events:#?}"
    );

    // It passes its checks again.
    std::fs::remove_file(&outward).unwrap();
    let back = running(&folder);
    assert!(back.left_out.is_empty());
    assert_eq!(node.apply(&back.config, &plugins), Ok(true));
    node.pump();
    let modes = node
        .station_mode(
            &Caller::local(),
            &Mode {
                station: key("demo"),
            },
        )
        .unwrap();
    assert_eq!(modes.active, None);
    assert!(modes.modes.iter().any(|mode| mode.key == quiet));
}

/// A pack that refers to `music`, which the household defines, and a screen that is right.
const BROKEN: &str = "\
schema: 1
screens:
  fine: { name: Fine }
  outward:
    name: Outward
    placements:
      music: { order: 10, screen: music }
";

fn broken(folder: &Path) {
    pack(
        folder,
        "broken",
        &[
            ("pack.yaml", &MANIFEST.replace("classic-tales", "broken")),
            ("screens.yaml", BROKEN),
        ],
    );
}

#[test]
fn a_pack_that_fails_its_checks_is_left_out_whole_and_the_rest_runs() {
    let folder = folder("left-out", ALONE);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    broken(&folder);
    let layers = read(&folder).unwrap();
    let screens_yaml = folder.join("state/packs/broken/screens.yaml");
    let expected = [format!(
        "{}:7:35: screens.outward.placements.music.screen: there is no screen 'music'",
        screens_yaml.display()
    )];
    // A check of the configuration reports it.
    assert_eq!(said(&layers.config().unwrap_err()), expected);

    // A node runs the household's configuration and the other pack, and none of the pack that fails.
    let running = layers
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert!(running.config.screens.contains_key(&key("music")));
    assert!(
        running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );
    assert!(!running.config.screens.contains_key(&key("broken/fine")));
    let broken = folder.join("state/packs/broken");
    assert_eq!(running.left_out.len(), 1);
    assert_eq!(running.left_out[0].path, broken);
    assert_eq!(running.left_out[0].namespace().as_deref(), Some("broken"));
    assert_eq!(
        running.left_out[0].lines(),
        [
            format!(
                "{} is left out of the configuration, as it fails the checks of a pack:",
                broken.display()
            ),
            format!("  {}", expected[0]),
        ]
    );
}

#[test]
fn a_household_that_names_what_a_pack_left_out_defines_is_told_which_pack() {
    let folder = folder(
        "named-left-out",
        &ALONE.replace("home: music", "home: broken/fine"),
    );
    broken(&folder);
    let problems = said(&read(&folder).unwrap().running().unwrap_err());
    let home_yaml = folder.join("home/home.yaml");
    assert_eq!(
        problems[1..],
        [format!(
            "{}:7:33: profiles.family.home: there is no screen 'broken/fine'; it is of the pack 'broken', which is \
             left out, as it fails its checks",
            home_yaml.display()
        )]
    );
}

/// What a household's own document says of a pack's screen is left out with the pack, as what the panel wrote there
/// is, and is told with the pack: the household runs without both.
#[test]
fn a_household_that_overrides_what_a_pack_left_out_defines_is_told_which_pack() {
    let household =
        format!("{ALONE}  broken/fine:\n    placements:\n      wolf: {{ label: The fox }}\n");
    let folder = folder("overrides-left-out", &household);
    broken(&folder);
    let running = read(&folder).unwrap().running().unwrap();
    let home_yaml = folder.join("home/home.yaml");
    assert_eq!(
        said(&running.left_out[0].overrides),
        [format!(
            "{}:10:3: screens.broken/fine: the pack 'broken' is left out, and what the household's documents say \
             of it is not applied until it is back",
            home_yaml.display()
        )]
    );
}

/// The pack `broken` with a placement and a mode of its own, which the panel changed.
const MANAGED: &str = "\
schema: 1
screens:
  broken/fine:
    placements:
      wolf: { label: The fox }
modes:
  broken/quiet: { name: Calm }
";

/// What the household's documents say of a pack that is left out, as the panel writes it, is left out with it, in
/// every section, and the document is as it was: once the pack passes its checks again, it is applied again.
#[test]
fn what_the_panel_changed_of_a_pack_left_out_is_left_out_with_it() {
    let folder = folder("managed-left-out", ALONE);
    let fine = "\
schema: 1
screens:
  fine:
    name: Fine
    placements:
      wolf: { order: 10, label: The wolf }
modes:
  quiet: { name: Quiet }
";
    pack(
        &folder,
        "broken",
        &[
            ("pack.yaml", &MANIFEST.replace("classic-tales", "broken")),
            ("fine.yaml", fine),
            (
                "screens.yaml",
                BROKEN.replace("  fine: { name: Fine }\n", "").as_str(),
            ),
        ],
    );
    let managed_yaml = folder.join("home/panel.yaml");
    std::fs::write(&managed_yaml, MANAGED).unwrap();

    let layers = read(&folder).unwrap();
    let running = layers
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert!(running.config.screens.contains_key(&key("music")));
    assert!(!running.config.screens.contains_key(&key("broken/fine")));
    assert!(
        running
            .config
            .modes
            .iter()
            .all(|mode| mode.key != key("broken/quiet"))
    );
    let not_applied = |line: u32, column: u32, path: &str| {
        format!(
            "{}:{line}:{column}: {path}: the pack 'broken' is left out, and what the household's documents say of \
             it is not applied until it is back",
            managed_yaml.display()
        )
    };
    let mut managed = said(&running.left_out[0].overrides);
    managed.sort();
    assert_eq!(
        managed,
        [
            not_applied(3, 3, "screens.broken/fine"),
            not_applied(7, 3, "modes.broken/quiet"),
        ]
    );
    let lines = running.left_out[0].lines();
    assert!(
        lines.contains(&format!("  {}", not_applied(3, 3, "screens.broken/fine"))),
        "{lines:#?}"
    );
    // A check of the configuration says it among the problems.
    let problems = said(&layers.config().unwrap_err());
    assert!(
        problems.contains(&not_applied(7, 3, "modes.broken/quiet")),
        "{problems:#?}"
    );
    assert_eq!(std::fs::read_to_string(&managed_yaml).unwrap(), MANAGED);

    // The pack passes its checks again, and what the panel changed is applied again.
    std::fs::remove_file(folder.join("state/packs/broken/screens.yaml")).unwrap();
    let layers = read(&folder).unwrap();
    let config = layers.config().map_err(|problems| said(&problems)).unwrap();
    let quiet = config
        .modes
        .iter()
        .find(|mode| mode.key == key("broken/quiet"));
    assert_eq!(quiet.map(|mode| mode.name.as_str()), Some("Calm"));
    let effective = layers.effective().unwrap();
    let document = serde_json::Value::Object(effective.document().clone());
    assert_eq!(
        document["screens"]["broken/fine"]["placements"]["wolf"]["label"],
        "The fox"
    );
}

#[test]
fn what_is_no_pack_in_the_folder_of_packs_is_left_out_and_said() {
    let folder = folder("no-pack", ALONE);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let packs = folder.join("state/packs");
    std::fs::write(packs.join("notes.txt"), "not a pack").unwrap();
    let mut expected = vec![(
        packs.join("notes.txt"),
        "a file, which the folder of packs does not have: a pack is a folder in it, with its manifest".to_string(),
    )];
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        symlink(packs.join("classic-tales"), packs.join("linked")).unwrap();
        expected.push((
            packs.join("linked"),
            "a link, which the folder of packs does not have: a pack is a folder in it, and all of it is inside \
             that folder"
                .into(),
        ));
        pack(&folder, "locked", &[("pack.yaml", MANIFEST)]);
        let locked = packs.join("locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Whoever may read every folder reads this one too.
        if std::fs::read_dir(&locked).is_err() {
            expected.push((locked.clone(), "cannot be read".into()));
        }
    }
    let layers = read(&folder).unwrap();
    let running = layers
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(packs.join("locked"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    assert!(
        running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );
    expected.sort();
    let found: Vec<(PathBuf, String)> = (running.left_out.iter())
        .map(|left_out: &LeftOut| (left_out.path.clone(), left_out.problems[0].message.clone()))
        .collect();
    assert_eq!(found.len(), expected.len(), "{found:#?}");
    for ((path, message), (expected_path, expected_message)) in found.iter().zip(&expected) {
        assert_eq!(path, expected_path);
        assert!(message.contains(expected_message.as_str()), "{message}");
    }
    assert_eq!(layers.config().unwrap_err().len(), expected.len());
    // What is no pack is not said to be one.
    let notes = (running.left_out.iter())
        .find(|left_out| left_out.path == packs.join("notes.txt"))
        .unwrap();
    assert!(!notes.pack);
    assert_eq!(notes.namespace(), None);
    assert_eq!(
        notes.lines()[0],
        format!(
            "No pack is read from {}:",
            packs.join("notes.txt").display()
        )
    );
}

/// `explore: files/music` would name the node `music` of the household's source `files` and the tree `music` of the
/// pack `files`.
#[test]
fn a_pack_whose_namespace_is_a_source_of_the_household_s_is_left_out() {
    let household = format!("{ALONE}sources:\n  files: {{ plugin: simulated-source }}\n");
    let folder = folder("clash", &household);
    let tree = "\
schema: 1
trees:
  music:
    roots:
      - { key: songs, name: Songs, items: [itm_0000000000000000000000000a] }
screens:
  songs:
    name: Songs
    placements:
      all: { order: 10, explore: music }
";
    pack(
        &folder,
        "files",
        &[
            ("pack.yaml", &MANIFEST.replace("classic-tales", "files")),
            ("music.yaml", tree),
        ],
    );
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert!(running.config.screens.contains_key(&key("music")));
    assert!(!running.config.screens.contains_key(&key("files/songs")));
    assert_eq!(
        said(&running.left_out[0].problems),
        [format!(
            "{}: the namespace of the pack, 'files', is also the key of a source of the household's, and \
             `explore: files/…` would name a node of both",
            folder.join("state/packs/files").display()
        )]
    );
}

/// A pack that plays a story and a series from a source of the plugin it requires, which a mode of it shows.
const PLAYING: &str = "\
schema: 1
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: simulated-source, path: sam/1 } }
      more: { order: 20, series: sam }
series:
  sam: { name: Fireman Sam, recipe: { from: { source: simulated-source, path: sam } } }
modes:
  quiet:
    name: Quiet
    screens: [stories]
";

/// The manifest of a pack that requires the simulated source.
const REQUIRING: &str = "\
schema: 1
id: classic-tales
name: { en: Classic fairy tales }
version: 1.0.0
requires:
  plugins:
    - { id: simulated-source }
";

/// A household with a deck and a source of the simulated plugin, which goes on where a story was left.
const WITH_A_SOURCE: &str = "\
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
  family: { name: Family, home: music }
screens:
  music: { name: Music }
behaviours:
  core.resume: true
";

/// The household's source that the pack's items and series play from, as the node runs it.
fn played_from(layers: &Layers) -> (String, String) {
    let effective = layers.effective().unwrap();
    let document = effective.document();
    let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
    (
        text(&document["screens"]["classic-tales/stories"]["placements"]["sam"]["item"]["source"]),
        text(&document["series"]["classic-tales/sam"]["recipe"]["from"]["source"]),
    )
}

/// A pack's rule template that plays a story by default, and its mode's rule made from it with another.
const WAKE: &str = "\
schema: 1
rule-templates:
  wake:
    parameters:
      at: { type: time }
      story: { type: item, default: { source: simulated-source, path: sam/1 } }
    rule: { when: { time: $at }, then: [{ do: play, with: { item: $story } }] }
modes:
  morning:
    name: Morning
    rules:
      wake:
        scope: household
        template: wake
        with: { at: \"07:00\", story: { source: simulated-source, path: trojka } }
";

#[test]
fn a_pack_plays_from_the_household_s_source_of_the_plugin_it_names() {
    let folder = folder("bound", WITH_A_SOURCE);
    pack(
        &folder,
        "classic-tales",
        &[
            ("pack.yaml", REQUIRING),
            ("stories.yaml", PLAYING),
            ("wake.yaml", WAKE),
        ],
    );
    // The household's rule made from the pack's template, with its default.
    std::fs::write(
        folder.join("home/rules.yaml"),
        "schema: 1\nrules:\n  up: { scope: household, template: classic-tales/wake, with: { at: \"06:00\" } }\n",
    )
    .unwrap();
    // The household's only source of the plugin, which the node says the pack plays from, with what it names there.
    let layers = read(&folder).unwrap();
    let running = layers
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert_eq!(
        running.notes,
        [format!(
            "{} plays from the household's source 'catalogue' of the plugin 'simulated-source', and names there \
             'sam', 'sam/1' and 'trojka'",
            folder.join("state/packs/classic-tales").display()
        )]
    );
    let config = layers.config().map_err(|problems| said(&problems)).unwrap();
    assert!(
        config
            .items
            .iter()
            .any(|item| item.source == key("catalogue") && item.external == "sam/1")
    );
    assert_eq!(
        played_from(&layers),
        ("catalogue".into(), "catalogue".into())
    );
    // What the templates play, as the pack's mode and the household make their rules from them.
    let effective = layers.effective().unwrap();
    let document = effective.document();
    let played = |rule: &serde_json::Value| rule["then"][0]["with"]["item"].clone();
    assert_eq!(
        played(&document["modes"]["classic-tales/morning"]["rules"]["classic-tales/wake"]),
        serde_json::json!({ "source": "catalogue", "path": "trojka" })
    );
    assert_eq!(
        played(&document["rules"]["up"]),
        serde_json::json!({ "source": "catalogue", "path": "sam/1" })
    );

    // A second source of the plugin: the household says which one the pack plays from, in its files or in the panel,
    // whose change wins over the files, as everywhere.
    let second = WITH_A_SOURCE.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source }\n  second: { plugin: simulated-source }\n",
    );
    std::fs::write(
        folder.join("home/home.yaml"),
        format!("{second}packs:\n  classic-tales: {{ sources: {{ simulated-source: second }} }}\n"),
    )
    .unwrap();
    let layers = read(&folder).unwrap();
    assert!(layers.running().unwrap().left_out.is_empty());
    assert_eq!(played_from(&layers), ("second".into(), "second".into()));
    std::fs::write(
        folder.join("home/home.yaml"),
        format!(
            "{second}packs:\n  classic-tales: {{ sources: {{ simulated-source: catalogue }} }}\n"
        ),
    )
    .unwrap();
    let layers = read(&folder).unwrap();
    assert_eq!(
        played_from(&layers),
        ("catalogue".into(), "catalogue".into())
    );
}

/// The household's source that a pack plays from cannot be told: the pack is left out with a notice that says what to
/// set, and the rest runs.
#[test]
fn a_pack_without_a_source_to_play_from_is_left_out_with_what_to_set() {
    let folder = folder("unbound", WITH_A_SOURCE);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", REQUIRING), ("stories.yaml", PLAYING)],
    );
    let notice = |household: &str| {
        std::fs::write(folder.join("home/home.yaml"), household).unwrap();
        let running = read(&folder)
            .unwrap()
            .running()
            .map_err(|problems| said(&problems))
            .unwrap();
        assert!(
            running
                .config
                .screens
                .keys()
                .all(|screen| screen.namespace().is_none())
        );
        let [left] = running.left_out.as_slice() else {
            panic!("{:#?}", running.left_out);
        };
        assert_eq!(left.namespace().as_deref(), Some("classic-tales"));
        said(&left.problems)
    };
    let pack_folder = folder
        .join("state/packs/classic-tales")
        .display()
        .to_string();
    let at = |message: &str| vec![format!("{pack_folder}: {message}")];

    let none = WITH_A_SOURCE.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: other }\n",
    );
    assert_eq!(
        notice(&none),
        at(
            "the pack plays 'sam' and 'sam/1' from a source of the plugin 'simulated-source', and the household has \
             none: add one"
        )
    );
    let two = WITH_A_SOURCE.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source }\n  second: { plugin: simulated-source }\n",
    );
    assert_eq!(
        notice(&two),
        at(
            "the pack plays 'sam' and 'sam/1' from a source of the plugin 'simulated-source', and the household has \
             several, 'catalogue' and 'second': name the one in `packs.classic-tales.sources.simulated-source`"
        )
    );
    let named = |source: &str| {
        format!("{two}packs:\n  classic-tales: {{ sources: {{ simulated-source: {source} }} }}\n")
    };
    assert_eq!(
        notice(&named("gone")),
        at(
            "`packs.classic-tales.sources.simulated-source` names 'gone', which is no source of the household's: name \
            the source of the plugin 'simulated-source' that the pack plays 'sam' and 'sam/1' from; the household has \
            'catalogue' and 'second'"
        )
    );
    let other = two.replace(
        "  second: { plugin: simulated-source }\n",
        "  second: { plugin: other }\n",
    );
    assert_eq!(
        notice(&format!(
            "{other}packs:\n  classic-tales: {{ sources: {{ simulated-source: second }} }}\n"
        )),
        at(
            "`packs.classic-tales.sources.simulated-source` names 'second', a source of the plugin 'other': name the \
            source of the plugin 'simulated-source' that the pack plays 'sam' and 'sam/1' from; the household has \
            'catalogue'"
        )
    );
}

/// A pack that names many items says the first few and counts the rest, in the node's notes and in the notice of a
/// pack left out alike; `jukelet pack check` lists them all.
#[test]
fn what_a_pack_names_is_said_in_a_few_names_and_a_count() {
    let folder = folder("few", WITH_A_SOURCE);
    let placements: String = (1..=7)
        .map(|number| {
            format!("      n{number}: {{ order: {number}, item: {{ source: simulated-source, path: sam/{number} }} }}\n")
        })
        .collect();
    let stories = format!(
        "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n{placements}"
    );
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", REQUIRING), ("stories.yaml", &stories)],
    );
    let pack_folder = folder
        .join("state/packs/classic-tales")
        .display()
        .to_string();
    let named = "'sam/1', 'sam/2', 'sam/3', 'sam/4', 'sam/5' and 2 more";
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert_eq!(
        running.notes,
        [format!(
            "{pack_folder} plays from the household's source 'catalogue' of the plugin 'simulated-source', and names \
             there {named}"
        )]
    );
    std::fs::write(
        folder.join("home/home.yaml"),
        WITH_A_SOURCE.replace(
            "  catalogue: { plugin: simulated-source }\n",
            "  catalogue: { plugin: other }\n",
        ),
    )
    .unwrap();
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    let [left] = running.left_out.as_slice() else {
        panic!("{:#?}", running.left_out);
    };
    assert_eq!(
        said(&left.problems),
        [format!(
            "{pack_folder}: the pack plays {named} from a source of the plugin 'simulated-source', and the household \
             has none: add one"
        )]
    );
}

/// What the household's `packs` says that nothing reads, of a pack that is not there or of a plugin the pack does not
/// require, is noted and keeps nothing from running: with one source of a plugin a pack needs none of it.
#[test]
fn what_packs_says_that_nothing_reads_is_noted() {
    let folder = folder("unread", WITH_A_SOURCE);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", REQUIRING), ("stories.yaml", PLAYING)],
    );
    std::fs::write(
        folder.join("home/packs.yaml"),
        "\
schema: 1
packs:
  classic-tale: { sources: { simulated-source: catalogue } }
  classic-tales: { sources: { simulated-sorce: catalogue } }
",
    )
    .unwrap();
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert!(running.left_out.is_empty());
    assert!(
        running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );
    assert_eq!(
        running.notes,
        [
            format!(
                "{} plays from the household's source 'catalogue' of the plugin 'simulated-source', and names there \
                 'sam' and 'sam/1'",
                folder.join("state/packs/classic-tales").display()
            ),
            "`packs.classic-tale` is said of the pack 'classic-tale', and there is no such pack: nothing reads it \
             until there is"
                .into(),
            "`packs.classic-tales.sources.simulated-sorce` is said of the plugin 'simulated-sorce', which the pack \
             'classic-tales' does not require: nothing reads it, as it requires 'simulated-source'"
                .into(),
        ]
    );
}

/// Of a source, a pack reaches the items and the series it names: it explores neither the household's source, by its
/// key or by its plugin, nor another pack's tree, and its trees list no node of a source's. Such a pack is left out,
/// and the pack beside it runs.
#[test]
fn a_pack_reaches_no_more_of_the_source_it_plays_from_than_it_names() {
    let folder = folder("reach", WITH_A_SOURCE);
    let own_tree = format!(
        "{PLAYING}trees:\n  tales:\n    roots: [{{ key: sam, name: Sam, items: [{{ source: simulated-source, path: sam/1 }}] }}]\n"
    );
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", REQUIRING), ("stories.yaml", &own_tree)],
    );
    let nosy = "\
schema: 1
screens:
  look:
    name: Look
    placements:
      plugin: { order: 10, explore: simulated-source }
      folder: { order: 20, explore: simulated-source/sam }
      source: { order: 30, explore: catalogue/sam }
      other: { order: 40, explore: classic-tales/tales }
series:
  whole: { name: Whole, recipe: { from: { source: simulated-source, path: \"\" } } }
trees:
  all:
    roots: [{ key: all, name: All, from: [catalogue/sam] }]
";
    pack(
        &folder,
        "nosy",
        &[
            (
                "pack.yaml",
                &REQUIRING.replace("id: classic-tales", "id: nosy"),
            ),
            ("look.yaml", nosy),
        ],
    );
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    assert!(
        running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );
    assert!(!running.config.screens.contains_key(&key("nosy/look")));
    let [left] = running.left_out.as_slice() else {
        panic!("{:#?}", running.left_out);
    };
    assert_eq!(left.namespace().as_deref(), Some("nosy"));
    let messages: Vec<&str> = left
        .problems
        .iter()
        .map(|problem| problem.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "a pack names a folder or an item of a source, not the whole source: that is the household's library",
            "a pack's tree lists no node of a source's tree: a source's tree is the household's library, and of a source a \
          pack reaches only the items and the containers it names"
        ]
    );
    // What it explores is said once its trees and its series are put right.
    std::fs::write(
        folder.join("state/packs/nosy/look.yaml"),
        nosy.replace(
            "from: [catalogue/sam]",
            "children: [{ key: a, name: A, items: [itm_00000000000000000000000000] }]",
        )
        .replace("path: \"\"", "path: sam"),
    )
    .unwrap();
    let running = read(&folder)
        .unwrap()
        .running()
        .map_err(|problems| said(&problems))
        .unwrap();
    let [left] = running.left_out.as_slice() else {
        panic!("{:#?}", running.left_out);
    };
    let mut paths: Vec<(String, String)> = (left.problems.iter())
        .map(|problem| {
            (
                problem.path.clone().unwrap_or_default(),
                problem.message.clone(),
            )
        })
        .collect();
    paths.sort();
    let elsewhere = |tree: &str| {
        format!(
            "there is no tree '{tree}' in the pack: a pack explores only its own trees, as a source's tree is the \
             household's library"
        )
    };
    assert_eq!(
        paths,
        [
            (
                "screens.look.placements.folder.explore".to_owned(),
                elsewhere("simulated-source")
            ),
            (
                "screens.look.placements.other.explore".to_owned(),
                elsewhere("classic-tales")
            ),
            (
                "screens.look.placements.plugin.explore".to_owned(),
                elsewhere("simulated-source")
            ),
            (
                "screens.look.placements.source.explore".to_owned(),
                elsewhere("catalogue")
            ),
        ]
    );
}

/// The household's sources change while a pack plays: a second source of its plugin leaves the pack out, as the node
/// cannot tell which one it plays from, and naming one brings it back, playing from that one. What played goes on to
/// its end, and where a story was left is kept: an item is the same item from every source of its plugin.
#[test]
fn a_pack_is_bound_again_when_the_household_s_sources_change() {
    let folder = folder("rebound", WITH_A_SOURCE);
    pack(
        &folder,
        "classic-tales",
        &[("pack.yaml", REQUIRING), ("stories.yaml", PLAYING)],
    );
    let running = |folder: &Path| {
        let running = read(folder).unwrap().running();
        running.map_err(|problems| said(&problems)).unwrap()
    };
    let plugins = Simulators::default();
    let mut node = Node::start(&running(&folder).config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(At(NOON)));
    node.advance(READ_CLOCK_EVERY);
    let quiet = key("classic-tales/quiet");
    let start = StartMode {
        station: key("demo"),
        mode: quiet.clone(),
        until: None,
        lasting: None,
    };
    node.start_mode(&Caller::local(), &start)
        .expect("the mode starts");
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output = plugins.output.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    output.borrow_mut().tick();
    node.pump();
    let sam = common::item("sam/1");
    let taken = output
        .borrow()
        .taken("tab")
        .cloned()
        .expect("the story plays");
    assert_eq!(taken.title, "Wielki pożar");
    output.borrow_mut().tick();
    node.pump();
    output
        .borrow_mut()
        .report_position("tab", 40_000, Some(600_000));
    node.pump();
    assert_eq!(
        output.borrow().current("tab").map(|(_, playing)| playing),
        Some(true)
    );

    // A second source of the plugin.
    let two = WITH_A_SOURCE.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source }\n  second: { plugin: simulated-source }\n",
    );
    std::fs::write(folder.join("home/home.yaml"), &two).unwrap();
    let left = running(&folder);
    assert_eq!(left.left_out.len(), 1);
    assert_eq!(node.apply(&left.config, &plugins), Ok(true));
    node.pump();
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::ModeEnded { mode, why: ModeEnding::Removed, .. } if *mode == quiet
        )),
        "{events:#?}"
    );
    // The story goes on, and where it is is kept.
    assert_eq!(
        output.borrow().current("tab").map(|(_, playing)| playing),
        Some(true)
    );
    output.borrow_mut().report_position("tab", 52_000, None);
    node.pump();

    // The household names the second source.
    std::fs::write(
        folder.join("home/home.yaml"),
        format!("{two}packs:\n  classic-tales: {{ sources: {{ simulated-source: second }} }}\n"),
    )
    .unwrap();
    let back = running(&folder);
    assert!(back.left_out.is_empty());
    assert!(
        back.config
            .items
            .iter()
            .any(|item| item.source == key("second") && item.id == sam)
    );
    assert!(
        !back
            .config
            .items
            .iter()
            .any(|item| item.source == key("catalogue"))
    );
    assert_eq!(node.apply(&back.config, &plugins), Ok(true));
    node.pump();
    output.borrow_mut().finish("tab").unwrap();
    node.pump();
    node.start_mode(&Caller::local(), &start)
        .expect("the mode starts again");
    node.pump();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let taken = output
        .borrow()
        .taken("tab")
        .cloned()
        .expect("the story plays again");
    assert_eq!(taken.title, "Wielki pożar");
    assert_eq!(taken.start_ms, 52_000);
}

#[test]
fn the_folder_of_packs_is_not_among_the_household_s_documents() {
    let folder = folder("among", ALONE);
    let packs = folder.join("home/packs");
    let problems = Layers::read_with_packs(&folder.join("home"), Some(&packs)).unwrap_err();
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
    assert!(Layers::read_with_packs(&folder.join("home"), Some(&hidden)).is_ok());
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
    let running = outcome.map_err(|problems| said(&problems)).unwrap();
    assert!(
        running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );
}

/// A pack as someone hands it over, outside the node's state folder, in a folder of any name.
fn handed_over(folder: &Path, documents: &[(&str, &str)]) -> PathBuf {
    let handed = folder.join("downloads/classic-tales-1.0.0");
    for (name, text) in documents {
        let path = handed.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    handed
}

#[test]
fn an_imported_pack_is_put_in_place_whole_and_never_read_on_the_way() {
    let folder = folder("installed", ALONE);
    let packs = folder.join("state/packs");
    let handed = handed_over(
        &folder,
        &[
            ("pack.yaml", MANIFEST),
            ("screens/stories.yaml", STORIES),
            ("icons/wolf.png", "a picture"),
            (".git/HEAD", "what the author's tools keep"),
        ],
    );
    // A whole pack in the folder an import copies into, as one that stopped on the way leaves it, is no pack.
    pack(
        &folder,
        ".import-classic-tales",
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let running = read(&folder).unwrap().running().unwrap();
    assert!(running.left_out.is_empty() && running.notes.is_empty());
    let checked = jukelet_host::config::pack::check(&handed).unwrap();
    assert!(
        !running
            .config
            .screens
            .contains_key(&key("classic-tales/stories"))
    );

    let at = jukelet_host::config::pack::install(&handed, &packs, &checked).unwrap();
    assert_eq!(at, packs.join("classic-tales"));
    assert_eq!(names(&packs), [".import.lock", "classic-tales"]);
    assert_eq!(
        std::fs::read_to_string(at.join("icons/wolf.png")).unwrap(),
        "a picture"
    );
    assert_eq!(
        std::fs::read_to_string(at.join("screens/stories.yaml")).unwrap(),
        STORIES
    );
    assert!(!at.join(".git").exists());
    let config = read(&folder).unwrap().config().unwrap();
    assert!(config.screens.contains_key(&key("classic-tales/stories")));

    // A pack that is there is not replaced.
    let again = jukelet_host::config::pack::install(&handed, &packs, &checked).unwrap_err();
    assert_eq!(
        again,
        format!(
            "{} is there already: an import does not replace a pack",
            packs.join("classic-tales").display()
        )
    );

    // The pack in place is the one handed over as a node reads it, what starts with a dot apart, until one changes.
    let same = || jukelet_host::config::pack::same(&handed, &at).unwrap();
    assert!(same());
    std::fs::create_dir(at.join("empty")).unwrap();
    assert!(!same());
    std::fs::remove_dir(at.join("empty")).unwrap();
    std::fs::write(at.join("icons/wolf.png"), "a pictur!").unwrap();
    assert!(!same());
    std::fs::write(at.join("icons/wolf.png"), "a picture").unwrap();
    assert!(same());
    std::fs::rename(at.join("icons/wolf.png"), at.join("icons/fox.png")).unwrap();
    assert!(!same());
}

#[cfg(unix)]
#[test]
fn a_pack_that_cannot_be_copied_whole_is_not_put_in_place() {
    let folder = folder("not-installed", ALONE);
    let packs = folder.join("state/packs");
    let handed = handed_over(
        &folder,
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let checked = jukelet_host::config::pack::check(&handed).unwrap();
    // The pack changes after it was checked: a document, and then a link.
    std::fs::write(
        handed.join("stories.yaml"),
        STORIES.replace("Stories", "Others"),
    )
    .unwrap();
    let refused = jukelet_host::config::pack::install(&handed, &packs, &checked).unwrap_err();
    assert_eq!(
        refused,
        format!(
            "{}: the pack changed while it was copied; import it again to see what it is now",
            handed.display()
        )
    );
    assert_eq!(names(&packs), [".import.lock"]);
    std::fs::write(handed.join("stories.yaml"), STORIES).unwrap();
    std::fs::write(folder.join("secret.txt"), "the household's").unwrap();
    std::os::unix::fs::symlink(folder.join("secret.txt"), handed.join("zz-secret.png")).unwrap();
    let refused = jukelet_host::config::pack::install(&handed, &packs, &checked).unwrap_err();
    assert!(
        refused.ends_with("zz-secret.png: a link, which a pack does not have: everything of a pack is in its folder"),
        "{refused}"
    );
    assert_eq!(names(&packs), [".import.lock"]);
}

/// What is in a folder, by name.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Two imports do not write the folder of packs at once: one that finds the lock of another held is refused and writes
/// nothing, and a pack is taken out again, as it came in, under the same lock.
#[test]
fn an_import_is_refused_while_another_writes_the_folder_of_packs() {
    use jukelet_host::config::pack::{IMPORT_LOCK, install, withdraw};
    use jukelet_host::storage::lock::hold_file;
    let folder = folder("installed-twice", ALONE);
    let packs = folder.join("state/packs");
    let handed = handed_over(
        &folder,
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    let checked = jukelet_host::config::pack::check(&handed).unwrap();
    let namespace = checked.manifest.namespace.clone();
    std::fs::create_dir_all(&packs).unwrap();
    let busy = format!(
        "another import puts a pack into {} or takes one out now: import again once it has ended",
        packs.display()
    );

    let other = hold_file(&packs.join(IMPORT_LOCK)).ok().unwrap();
    assert_eq!(install(&handed, &packs, &checked).unwrap_err(), busy);
    assert_eq!(names(&packs), [".import.lock"]);
    drop(other);
    // What an import of another pack left when it was stopped is taken away by the next import, of any pack.
    std::fs::create_dir_all(packs.join(".import-other-tales/screens")).unwrap();
    install(&handed, &packs, &checked).unwrap();
    assert_eq!(names(&packs), [".import.lock", "classic-tales"]);

    let other = hold_file(&packs.join(IMPORT_LOCK)).ok().unwrap();
    assert_eq!(withdraw(&packs, &namespace).unwrap_err(), busy);
    assert_eq!(names(&packs), [".import.lock", "classic-tales"]);
    drop(other);
    withdraw(&packs, &namespace).unwrap();
    assert_eq!(names(&packs), [".import.lock"]);
    // What is left is no pack: the node reads the household as it was.
    let running = read(&folder).unwrap().running().unwrap();
    assert!(running.left_out.is_empty() && running.notes.is_empty());
}

#[test]
fn a_pack_of_more_files_than_a_pack_may_have_is_refused() {
    let folder = folder("many-files", ALONE);
    let handed = handed_over(
        &folder,
        &[("pack.yaml", MANIFEST), ("stories.yaml", STORIES)],
    );
    std::fs::create_dir_all(handed.join("icons")).unwrap();
    for number in 0..jukelet_host::config::pack::PACK_FILES {
        std::fs::write(handed.join(format!("icons/{number}.png")), "").unwrap();
    }
    let refused = jukelet_host::config::pack::check(&handed).unwrap_err();
    let too_many = format!(
        "{}: the pack has more than the 4096 files and folders a pack may have",
        handed.display()
    );
    assert_eq!(said(&refused), std::slice::from_ref(&too_many));

    // Folders count too, empty ones as well.
    std::fs::remove_dir_all(handed.join("icons")).unwrap();
    for number in 0..jukelet_host::config::pack::PACK_FILES {
        std::fs::create_dir_all(handed.join(format!("empty/{number}"))).unwrap();
    }
    let refused = jukelet_host::config::pack::check(&handed).unwrap_err();
    assert_eq!(said(&refused), [too_many]);
}
