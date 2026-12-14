//! The JSON Schemas of one document of a layer and of a content pack (F-CFG-2, F-COL-2) against what the node reads: a
//! document of a layer that says part of an entity, or removes one, follows the schema of a layer where the node takes
//! it, and a misspelt key or a value of the wrong type is refused by both; a pack's manifest and documents follow
//! theirs where `jukelet pack check` takes them, and what a pack may not write by its shape is refused by both.

use jukelet_core::config::layers::Layer;
use jukelet_core::config::{layer_schema, pack_manifest_schema, pack_schema, schema};
use jukelet_host::config::{Layers, pack};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The schemas, compiled for validation.
struct Compiled {
    schemas: boon::Schemas,
    whole: boon::SchemaIndex,
    layer: boon::SchemaIndex,
    pack: boon::SchemaIndex,
    manifest: boon::SchemaIndex,
}

impl Compiled {
    /// Compiles every schema, which also checks it against the metaschema of draft 2020-12.
    fn new() -> Self {
        let mut schemas = boon::Schemas::new();
        let mut compiler = boon::Compiler::new();
        let mut compile = |name: &str, schema: Value| {
            let at = format!("file:///jukelet/{name}");
            compiler.add_resource(&at, schema).unwrap();
            (compiler.compile(&at, &mut schemas))
                .unwrap_or_else(|error| panic!("{name} compiles: {error:#}"))
        };
        let whole = compile("config.json", schema());
        let layer = compile("config-layer.json", layer_schema());
        let pack = compile("pack.json", pack_schema());
        let manifest = compile("pack-manifest.json", pack_manifest_schema());
        Compiled {
            schemas,
            whole,
            layer,
            pack,
            manifest,
        }
    }

    fn check(&self, index: boon::SchemaIndex, text: &str) -> Result<(), String> {
        (self.schemas.validate(&data(text), index)).map_err(|error| format!("{error:#}"))
    }
}

/// A document as data, read as the host reads a file: YAML in the JSON data model, where only `true` and `false` are
/// booleans.
fn data(text: &str) -> Value {
    let options = serde_saphyr::options! { strict_booleans: true };
    serde_saphyr::from_str_with_options::<Value>(text, options).unwrap()
}

/// The configuration documents the repository ships, each a document of a layer, by their paths from its root.
fn shipped() -> Vec<(&'static str, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    [
        "crates/jukelet-host/src/config/defaults.yaml",
        "crates/jukeletd/src/demo.yaml",
        "tools/poc-migration/tests/fixtures/expected/household.yaml",
        "tools/poc-migration/tests/fixtures/expected/screens.yaml",
        "tools/poc-migration/tests/fixtures/expected-spotify/household.yaml",
        "tools/poc-migration/tests/fixtures/expected-spotify/screens.yaml",
    ]
    .into_iter()
    .map(|path| (path, std::fs::read_to_string(root.join(path)).unwrap()))
    .collect()
}

#[test]
fn every_document_the_repository_ships_follows_the_schema_of_a_layer() {
    let compiled = Compiled::new();
    for (path, text) in shipped() {
        if let Err(problems) = compiled.check(compiled.layer, &text) {
            panic!("{path} does not follow the schema of a layer:\n{problems}");
        }
    }
}

/// The layer below the documents of the cases: a household whole.
const BELOW: &str = "\
schema: 1
sources:
  files: { plugin: local-files, settings: { roots: [/media/stories] } }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo: { output: browser/tab, default-profile: mia, brightness: 60 }
profiles:
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, label: Sam, item: { source: files, path: Stories/Sam } }
      calm: { order: 20, label: Calm, gestures: { press: { action: scene.run, with: { scene: calm } } } }
scenes:
  calm:
    steps:
      - do: playback.stop
";

/// Whether the node runs the layer below with a document of the layer `files` over it.
fn node_takes(document: &str) -> Result<(), String> {
    let layers = Layers::new()
        .with(Layer::Defaults, "below.yaml", BELOW)
        .with(Layer::Files, "home.yaml", document);
    layers.config().map(|_| ()).map_err(|problems| {
        let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
        problems.join("\n")
    })
}

#[test]
fn the_layer_below_follows_the_schema_of_the_whole() {
    let compiled = Compiled::new();
    compiled.check(compiled.whole, BELOW).unwrap();
    node_takes("schema: 1\n").unwrap();
}

/// Documents of a layer that the node takes over the layer below, as a person or the panel writes them: each follows
/// the schema of a layer. Those with a marker or a part of an entity that lacks what the entity needs do not follow
/// the schema of the whole.
#[test]
fn a_document_that_says_part_of_an_entity_or_removes_one_follows_the_schema_of_a_layer() {
    let compiled = Compiled::new();
    for (document, whole) in [
        // Another name for a screen, and nothing else of it.
        ("schema: 1\nscreens: { stories: { name: Bedtime } }\n", true),
        // A placement's order alone, without what it shows.
        (
            "schema: 1\nscreens: { stories: { placements: { sam: { order: 30 } } } }\n",
            false,
        ),
        // A placement removed.
        (
            "schema: 1\nscreens: { stories: { placements: { calm: { $remove: true } } } }\n",
            false,
        ),
        // A field removed, and another changed.
        (
            "schema: 1\nstations: { demo: { brightness: { $remove: true }, hidden-edge: 3 } }\n",
            false,
        ),
        // A screen replaced: the marker beside what is then all there is.
        (
            "schema: 1\nscreens: { stories: { $remove: true, name: Other } }\n",
            false,
        ),
        // The item of a placement at another path of the same source.
        (
            "schema: 1\nscreens: { stories: { placements: { sam: { item: { path: Stories/Sam2 } } } } }\n",
            false,
        ),
        // A section removed, which nothing below has.
        ("schema: 1\ntrees: { $remove: true }\n", false),
        // The household's times, in part.
        ("schema: 1\nhousehold: { oops-within: 2m }\n", true),
        // A list replaced whole.
        (
            "schema: 1\nscenes: { calm: { steps: [{ do: volume.set, with: { percent: 20 } }] } }\n",
            true,
        ),
    ] {
        node_takes(document)
            .unwrap_or_else(|problems| panic!("the node takes {document}: {problems}"));
        if let Err(problems) = compiled.check(compiled.layer, document) {
            panic!("{document} follows the schema of a layer:\n{problems}");
        }
        assert_eq!(
            compiled.check(compiled.whole, document).is_ok(),
            whole,
            "{document} against the schema of the whole"
        );
    }
}

/// What the node refuses in a document of a layer by its shape, the schema of a layer refuses too.
#[test]
fn a_misspelt_key_a_wrong_type_or_a_misplaced_marker_is_refused_by_both() {
    let compiled = Compiled::new();
    for document in [
        // A misspelt field of an entity written in part.
        "schema: 1\nscreens: { stories: { nmae: Bedtime } }\n",
        // A misspelt field of a placement written in part.
        "schema: 1\nscreens: { stories: { placements: { sam: { lable: Sam } } } }\n",
        // A number written as a word.
        "schema: 1\nscreens: { stories: { placements: { sam: { order: ten } } } }\n",
        // A brightness above what a station takes.
        "schema: 1\nstations: { demo: { brightness: 101 } }\n",
        // A marker that is not `true`.
        "schema: 1\nstations: { demo: { brightness: { $remove: false } } }\n",
        // A marker at the top of a document.
        "schema: 1\n$remove: true\n",
        // A marker inside a list, which is replaced whole.
        "schema: 1\nscenes: { calm: { steps: [{ $remove: true }] } }\n",
        // A step of a list written in part: a list is written whole.
        "schema: 1\nscenes: { calm: { steps: [{ with: { percent: 20 } }] } }\n",
        // A section the node does not know.
        "schema: 1\nscreenz: { stories: { name: Bedtime } }\n",
        // No version of the schema.
        "screens: { stories: { name: Bedtime } }\n",
    ] {
        assert!(node_takes(document).is_err(), "the node refuses {document}");
        assert!(
            compiled.check(compiled.layer, document).is_err(),
            "the schema of a layer refuses {document}"
        );
    }
}

const MANIFEST: &str = "\
schema: 1
id: classic-tales
name: { en: Classic fairy tales, pl: Klasyczne baśnie }
version: 1.0.0
licence: CC0-1.0
authors: [Someone]
requires:
  plugins:
    - { id: podcasts, version: '>=0.1' }
  capabilities: [render.colour-emoji]
provides:
  screens: [stories]
";

const STORIES: &str = "\
schema: 1
screens:
  stories:
    name: Stories
    placements:
      more: { order: 10, screen: more, label: More }
      calm: { order: 20, label: Calm, gestures: { press: { action: scene.run, with: { scene: calm } } } }
      feed: { order: 30, label: Tales, item: { source: podcasts, uri: feed/tales } }
  more:
    name: More
scenes:
  calm:
    steps:
      - do: playback.stop
        with: { after: 20m }
";

const MODES: &str = "\
schema: 1
modes:
  quiet:
    name: Quiet
    rules:
      pressed: { scope: household, when: { press: stories/calm }, then: [{ do: playback.stop }] }
";

/// Writes a pack into a folder of its own and checks it as `jukelet pack check` does.
fn pack_check(name: &str, documents: &[(&str, &str)]) -> Result<(), String> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("layer-schema")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (file, text) in documents {
        std::fs::write(folder.join(file), text).unwrap();
    }
    pack::check(&folder).map(|_| ()).map_err(|problems| {
        let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
        problems.join("\n")
    })
}

#[test]
fn a_pack_that_pack_check_takes_follows_the_schemas_of_a_pack() {
    let compiled = Compiled::new();
    let documents = [
        ("pack.yaml", MANIFEST),
        ("stories.yaml", STORIES),
        ("modes.yaml", MODES),
    ];
    pack_check("whole", &documents).unwrap();
    compiled.check(compiled.manifest, MANIFEST).unwrap();
    for text in [STORIES, MODES] {
        if let Err(problems) = compiled.check(compiled.pack, text) {
            panic!("{text} follows the schema of a pack:\n{problems}");
        }
    }
}

#[test]
fn what_a_pack_may_not_write_by_its_shape_is_refused_by_both() {
    let compiled = Compiled::new();
    for (case, document) in [
        // A section a pack does not have.
        (
            "sources",
            "schema: 1\nsources: { files: { plugin: local-files } }\n",
        ),
        // A key with a namespace.
        (
            "namespace",
            "schema: 1\nscreens: { other/stories: { name: Stories } }\n",
        ),
        // A key with a namespace inside a mode.
        (
            "mode-rule",
            "schema: 1\nmodes: { quiet: { name: Quiet, rules: { a/b: { scope: household, then: [] } } } }\n",
        ),
        // A removal marker.
        ("marker", "schema: 1\nscreens: { $remove: true }\n"),
        // A screen in part, which a pack writes whole.
        (
            "part",
            "schema: 1\nscreens: { extra: { placements: {} } }\n",
        ),
        // A misspelt field.
        (
            "misspelt",
            "schema: 1\nscreens: { extra: { nmae: Extra } }\n",
        ),
    ] {
        let documents = [
            ("pack.yaml", MANIFEST),
            ("stories.yaml", STORIES),
            ("more.yaml", document),
        ];
        assert!(
            pack_check(case, &documents).is_err(),
            "pack check refuses {document}"
        );
        assert!(
            compiled.check(compiled.pack, document).is_err(),
            "the schema of a pack refuses {document}"
        );
    }
    for (case, manifest) in [
        // A field the manifest does not have.
        (
            "homepage",
            &format!("{MANIFEST}homepage: https://tales.example\n")[..],
        ),
        // What a pack provides of a section it may not have.
        (
            "provides",
            &MANIFEST.replace("screens: [stories]", "profiles: [mia]")[..],
        ),
        // A namespace that is not one word.
        (
            "id",
            &MANIFEST.replace("id: classic-tales", "id: Classic Tales")[..],
        ),
        // No version.
        ("version", &MANIFEST.replace("version: 1.0.0\n", "")[..]),
    ] {
        let documents = [("pack.yaml", manifest), ("stories.yaml", STORIES)];
        assert!(
            pack_check(case, &documents).is_err(),
            "pack check refuses {manifest}"
        );
        assert!(
            compiled.check(compiled.manifest, manifest).is_err(),
            "the schema of a manifest refuses {manifest}"
        );
    }
}
