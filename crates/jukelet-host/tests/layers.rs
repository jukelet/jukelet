//! A configuration in layers of documents (ADR 0005): what runs is their merge, and a problem names the
//! document it is written in.

use jukelet_core::config::layers::Layer;
use jukelet_core::light::Light;
use jukelet_domain::id::ConfigKey;
use jukelet_host::config::{Diagnostic, Layers, read};
use std::path::{Path, PathBuf};

/// The household's devices, as a maker wrote them.
const DEVICES: &str = "\
schema: 1
sources:
  files: { plugin: local-files, settings: { roots: [/media/stories] } }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    output: browser/tab
    default-profile: family
    brightness: 70
";

/// The household's profiles and screens, in a second file.
const LIBRARY: &str = "\
schema: 1
profiles:
  family:
    name: Family
    home: stories
screens:
  stories:
    name: Stories
    placements:
      bookworm: { order: 20, item: { source: files, path: stories/bookworm.mp3 }, label: Bookworm }
      sam: { order: 10, label: Sam }
  music:
    name: Music
";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The two files of the household, and what was changed through the program on top.
fn household(managed: &str) -> Layers {
    let layers = Layers::new()
        .with(Layer::Files, "devices.yaml", DEVICES)
        .with(Layer::Files, "library.yaml", LIBRARY);
    if managed.is_empty() {
        layers
    } else {
        layers.with(Layer::Managed, "managed.yaml", managed)
    }
}

fn problems(layers: &Layers) -> Vec<String> {
    layers
        .config()
        .expect_err("the configuration is not valid")
        .iter()
        .map(Diagnostic::to_string)
        .collect()
}

/// The keys of a screen's placements, in screen order.
fn placements(layers: &Layers, screen: &str) -> Vec<String> {
    let config = layers.config().expect("the configuration is valid");
    config.screens[&key(screen)]
        .placements()
        .iter()
        .map(|placement| format!("{}={}", placement.key, placement.label))
        .collect()
}

#[test]
fn the_documents_of_a_layer_are_one_configuration() {
    let config = household("").config().expect("the household is valid");
    assert_eq!(
        config.stations[0].profiles.default_profile().home,
        key("stories")
    );
    assert_eq!(config.stations[0].light.map(|light| light.awake), Some(70));
    assert_eq!(config.screens.len(), 2);
    assert_eq!(config.items.len(), 1);
}

#[test]
fn the_managed_layer_overrides_the_files_value_by_value() {
    // One label and the order of one placement change, a placement is added, one is removed, a field is
    // removed, and a screen is removed; everything else is the files'.
    let managed = "\
schema: 1
stations:
  demo:
    brightness: { $remove: true }
screens:
  stories:
    placements:
      bookworm: { label: The Bookworm, order: 5 }
      sam: { $remove: true }
      clock: { order: 30, label: Clock }
  music: { $remove: true }
";
    let layers = household(managed);
    assert_eq!(
        placements(&layers, "stories"),
        ["bookworm=The Bookworm", "clock=Clock"]
    );
    let config = layers.config().unwrap();
    assert!(!config.screens.contains_key(&key("music")));
    assert_eq!(config.stations[0].light, None::<Light>);
    assert_eq!(
        config.items.len(),
        1,
        "the overridden placement kept its item"
    );

    // The files are as they were: without the managed layer the household is what its maker wrote.
    assert_eq!(
        placements(&household(""), "stories"),
        ["sam=Sam", "bookworm=Bookworm"]
    );
}

#[test]
fn a_problem_names_the_document_and_the_line_it_is_written_in() {
    // A contradiction that an override brings is shown in the managed document.
    let layers = household("schema: 1\nprofiles:\n  family:\n    home: lullabies\n");
    let found = layers.config().unwrap_err();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].layer, Some(Layer::Managed));
    assert_eq!(
        found[0].to_string(),
        "managed.yaml:4:11: profiles.family.home: there is no screen 'lullabies'"
    );

    // One that removing brings is shown where the value that now points at nothing is written.
    let layers = household("schema: 1\nscreens:\n  stories: { $remove: true }\n");
    let found = layers.config().unwrap_err();
    assert_eq!(found[0].layer, Some(Layer::Files));
    assert_eq!(
        found[0].to_string(),
        "library.yaml:5:11: profiles.family.home: there is no screen 'stories'"
    );

    // A value of the wrong shape, and what an entity lacks, are found through the merge as well.
    assert_eq!(
        problems(&household(
            "schema: 1\nscreens:\n  stories:\n    placements:\n      sam: { order: first }\n"
        )),
        [
            "managed.yaml:5:21: screens.stories.placements.sam.order: invalid type: string \"first\", expected i32"
        ]
    );
    assert_eq!(
        problems(&household(
            "schema: 1\nscreens:\n  lullabies:\n    placements:\n      moon: { order: 1 }\n"
        )),
        ["managed.yaml:3:3: screens.lullabies: missing field `name`"]
    );

    // A contradiction that an override makes of two values is shown at the override, not at the value below
    // it, which was right before.
    let layers = household(
        "schema: 1\nscreens:\n  stories:\n    placements:\n      bookworm:\n        item: { uri: \"x:y\" }\n",
    );
    assert_eq!(
        problems(&layers),
        [
            "managed.yaml:6:9: screens.stories.placements.bookworm.item: an item at a source has either a path or \
             a uri"
        ]
    );
    // A marker inside a list is refused once, and does not hide what else is wrong.
    let layers = household(
        "schema: 1\nstations:\n  demo:\n    surfaces: [{ plugin: a, $remove: true }]\nprofiles:\n  family: { home: gone }\n",
    );
    assert_eq!(
        problems(&layers),
        [
            "managed.yaml:4:16: stations.demo.surfaces.0: a list is replaced as a whole; '$remove' cannot remove \
             anything inside one",
            "managed.yaml:6:19: profiles.family.home: there is no screen 'gone'",
        ]
    );

    // What is wrong with single documents and what is wrong with the whole are reported together.
    let layers = Layers::new()
        .with(
            Layer::Files,
            "devices.yaml",
            DEVICES.replace("browser/tab", "kitchen/tab"),
        )
        .with(
            Layer::Files,
            "library.yaml",
            LIBRARY.replace("schema: 1", "schema: 7"),
        )
        .with(
            Layer::Files,
            "more.yaml",
            "schema: 1\nscreens:\n  music:\n    name: More music\n",
        )
        .with(
            Layer::Managed,
            "managed.yaml",
            "schema: 1\nscreens: { stories: { $remove: yes } }\n",
        );
    assert_eq!(
        problems(&layers),
        [
            "library.yaml:1:9: schema: this program reads schema 1, the document says 7",
            "more.yaml:3:3: screens.music: this is also in library.yaml; in the layer 'files' it is in one \
             document",
            "managed.yaml:2:32: screens.stories.$remove: '$remove' is written with 'true' and nothing else; \
             found \"yes\"",
            "devices.yaml:8:13: stations.demo.output: there is no output 'kitchen'",
        ]
    );
}

#[test]
fn what_no_document_says_is_put_to_no_document_when_several_could_say_it() {
    let layers = Layers::new()
        .with(Layer::Files, "a.yaml", "schema: 1\n")
        .with(Layer::Files, "b.yaml", "schema: 1\n");
    let found = layers.config().unwrap_err();
    assert_eq!((found[0].layer, found[0].file.as_deref()), (None, None));
    assert_eq!(found[0].to_string(), "stations: a node needs a station");

    // The defaults alone are no household.
    assert_eq!(
        problems(&Layers::new()),
        ["stations: a node needs a station"]
    );
}

#[test]
fn a_document_that_cannot_be_read_stops_everything() {
    let layers = household("schema: 1\nscreens: [\n").with(Layer::Files, "more.yaml", "a: b: c\n");
    assert_eq!(
        problems(&layers),
        [
            "managed.yaml:2:10: unclosed bracket '['",
            "more.yaml:1:5: mapping values are not allowed in this context",
        ]
    );
}

/// An empty folder for a test, in the build's temporary directory.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("layers")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn layers_are_read_from_a_folder_and_a_managed_file() {
    let folder = folder("household");
    std::fs::write(folder.join("devices.yaml"), DEVICES).unwrap();
    // Folders inside the folder are looked into, as deep as they go.
    std::fs::create_dir_all(folder.join("screens/children")).unwrap();
    std::fs::write(folder.join("screens/children/library.yml"), LIBRARY).unwrap();
    // What is not a document of the layer: other files, and files and folders whose name starts with a dot.
    std::fs::write(folder.join("notes.txt"), "not yaml: [").unwrap();
    std::fs::write(folder.join(".draft.yaml"), "not yaml: [").unwrap();
    std::fs::create_dir(folder.join("old.yaml")).unwrap();
    std::fs::create_dir(folder.join(".state")).unwrap();
    std::fs::write(folder.join(".state/copy.yaml"), LIBRARY).unwrap();
    let managed = folder.join(".state/managed.yaml");

    // The folder alone, and with a managed file that does not exist yet.
    assert_eq!(read(&folder).unwrap().screens.len(), 2);
    let layers = Layers::read(&folder, Some(&managed)).unwrap();
    assert_eq!(
        placements(&layers, "stories"),
        ["sam=Sam", "bookworm=Bookworm"]
    );

    std::fs::write(
        &managed,
        "schema: 1\nscreens:\n  stories:\n    placements:\n      sam: { label: Fireman Sam }\n",
    )
    .unwrap();
    let layers = Layers::read(&folder, Some(&managed)).unwrap();
    assert_eq!(
        placements(&layers, "stories"),
        ["sam=Fireman Sam", "bookworm=Bookworm"]
    );

    // A managed file among the documents would be read as both layers; that is said plainly.
    std::fs::write(folder.join("screens/managed.yaml"), "schema: 1\n").unwrap();
    let inside = folder.join("screens/../screens/managed.yaml");
    let found = Layers::read(&folder, Some(&inside)).unwrap_err();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].layer, Some(Layer::Managed));
    assert!(
        found[0]
            .message
            .starts_with("the managed file is among the documents of"),
        "{}",
        found[0]
    );
    std::fs::remove_file(folder.join("screens/managed.yaml")).unwrap();

    // A problem names the file as it was found.
    std::fs::write(&managed, "schema: 1\nprofiles:\n  family: { home: gone }\n").unwrap();
    let found = Layers::read(&folder, Some(&managed))
        .unwrap()
        .config()
        .unwrap_err();
    let file = found[0].file.as_deref().unwrap();
    assert!(
        file.ends_with("managed.yaml") && Path::new(file).is_file(),
        "{file}"
    );
    assert_eq!(found[0].position, Some((3, 19)));
}

#[test]
fn what_cannot_be_read_from_disk_is_reported() {
    let empty = folder("empty");
    std::fs::create_dir(empty.join("inside")).unwrap();
    let found = Layers::read(&empty, None).unwrap_err();
    assert_eq!(found.len(), 1);
    assert!(
        found[0]
            .to_string()
            .ends_with("empty: the folder has no configuration document (*.yaml, *.yml)"),
        "{}",
        found[0]
    );

    let found = Layers::read(&empty.join("missing.yaml"), None).unwrap_err();
    assert!(
        found[0].message.starts_with("the file cannot be read"),
        "{}",
        found[0]
    );

    // A managed layer that is there and cannot be read is not taken for an empty one.
    let folder = folder("unreadable");
    std::fs::write(folder.join("home.yaml"), DEVICES).unwrap();
    let found = Layers::read(&folder.join("home.yaml"), Some(&folder)).unwrap_err();
    assert_eq!(found[0].layer, Some(Layer::Managed));
    assert!(
        found[0].message.starts_with("the file cannot be read"),
        "{}",
        found[0]
    );
}

/// Documents are merged as data, so a value is what its writing makes it (the JSON data model of ADR 0005).
#[test]
fn a_value_is_typed_by_how_it_is_written() {
    let label = |written: &str| {
        let managed = format!(
            "schema: 1\nscreens:\n  stories:\n    placements:\n      sam: {{ label: {written} }}\n"
        );
        let config = household(&managed)
            .config()
            .map_err(|found| found[0].to_string())?;
        Ok::<_, String>(
            config.screens[&key("stories")].placements()[0]
                .label
                .clone(),
        )
    };
    // Only `true` and `false` are booleans, as in YAML 1.2; the other words of YAML 1.1 are text.
    for text in ["yes", "No", "On", "2024-01-01", "\"123\"", "'true'"] {
        let unquoted = text.trim_matches(['"', '\'']);
        assert_eq!(label(text).as_deref(), Ok(unquoted));
    }
    for (other, found) in [
        ("123", "integer `123`"),
        ("true", "boolean `true`"),
        ("1.5", "floating point `1.5`"),
    ] {
        assert_eq!(
            label(other),
            Err(format!(
                "managed.yaml:5:21: screens.stories.placements.sam.label: invalid type: {found}, expected a string"
            ))
        );
    }
}

/// What the CLI shows of a configuration (ADR 0005): the merged view with where each value comes from, and
/// the overrides of the managed layer.
#[test]
fn the_effective_configuration_says_where_its_values_are_written() {
    use jukelet_core::config::layers::Effect;

    let layers = household(
        "schema: 1\nstations:\n  demo:\n    brightness: { $remove: true }\nscreens:\n  stories:\n    \
         placements:\n      sam: { label: Fireman Sam }\n      clock: { order: 30 }\n  gone: { $remove: true }\n",
    );
    let effective = layers.effective().unwrap();
    assert_eq!(
        effective.document()["screens"]["stories"]["placements"]["sam"]["label"],
        "Fireman Sam"
    );
    let origin = |path: &str| {
        effective
            .origin(path)
            .map(|origin| (origin.layer, origin.to_string()))
    };
    assert_eq!(
        origin("screens.stories.placements.sam.label"),
        Some((Layer::Managed, "managed.yaml:8:21".into()))
    );
    assert_eq!(
        origin("screens.stories.placements.sam.order"),
        Some((Layer::Files, "library.yaml:11:21".into()))
    );
    assert_eq!(
        origin("stations.demo.output"),
        Some((Layer::Files, "devices.yaml:8:13".into()))
    );
    assert_eq!(origin("rules.bedtime"), None);

    let overrides = layers.overrides().unwrap();
    let listed: Vec<String> = overrides
        .iter()
        .map(|found| {
            let below = found
                .below
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            format!(
                "{} {:?} at {} below {below}",
                found.change.path,
                found.change.effect(),
                found.at
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            "screens.gone RemovesNothing at managed.yaml:10:3 below ",
            "screens.stories.placements.clock.order Adds at managed.yaml:9:23 below ",
            "screens.stories.placements.sam.label Changes at managed.yaml:8:21 below library.yaml:11:32",
            "stations.demo.brightness Removes at managed.yaml:4:5 below devices.yaml:10:17",
        ]
    );
    assert_eq!(overrides[1].change.effect(), Effect::Adds);
    // Without a managed layer there is nothing to list.
    assert_eq!(household("").overrides().unwrap(), []);
}

/// A folder that the program may not read for as long as this lives; it can be read and removed afterwards,
/// also when the test fails in between.
#[cfg(unix)]
struct Locked(PathBuf);

#[cfg(unix)]
impl Locked {
    /// Takes the right to read a folder away. Nothing if that does not hold whoever runs the test, as root.
    fn lock(folder: &Path) -> Option<Self> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = Locked(folder.to_path_buf());
        std::fs::read_dir(folder).is_err().then_some(locked)
    }
}

#[cfg(unix)]
impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

/// A folder below the configuration folder that the program may not read is passed over, as a volume's own
/// folders are (`lost+found`), and is named for whoever starts the node.
#[cfg(unix)]
#[test]
fn a_folder_below_that_may_not_be_read_is_passed_over_and_named() {
    let folder = folder("unreadable-below");
    std::fs::write(folder.join("devices.yaml"), DEVICES).unwrap();
    std::fs::write(folder.join("library.yaml"), LIBRARY).unwrap();
    let below = folder.join("lost+found");
    std::fs::create_dir(&below).unwrap();
    std::fs::write(below.join("more.yaml"), "not: [yaml").unwrap();
    {
        let Some(_locked) = Locked::lock(&below) else {
            return;
        };
        let layers = Layers::read(&folder, None).expect("the folder is passed over");
        assert_eq!(layers.config().map(|config| config.screens.len()), Ok(2));
        let passed = layers.passed_over();
        assert_eq!(passed.len(), 1, "{passed:?}");
        assert!(
            passed[0].contains("lost+found: the folder cannot be read and is passed over: "),
            "{passed:?}"
        );
    }
    // Readable again, the folder is read, and its broken document is a problem like any other.
    let layers = Layers::read(&folder, None).unwrap();
    assert_eq!(layers.passed_over(), [] as [String; 0]);
    assert!(layers.config().is_err());

    // If the only documents are in such a folder, there is no configuration, and the folder is named.
    std::fs::remove_file(folder.join("devices.yaml")).unwrap();
    std::fs::remove_file(folder.join("library.yaml")).unwrap();
    let Some(_locked) = Locked::lock(&below) else {
        return;
    };
    let found: Vec<String> = Layers::read(&folder, None)
        .unwrap_err()
        .iter()
        .map(Diagnostic::to_string)
        .collect();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].ends_with("the folder has no configuration document (*.yaml, *.yml)"));
    assert!(
        found[1].contains("lost+found: the folder cannot be read: "),
        "{found:?}"
    );
}
