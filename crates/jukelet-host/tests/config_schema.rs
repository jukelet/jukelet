//! The JSON Schema of the configuration (F-CFG-2) against what the node reads: the documents the repository ships
//! follow it, a document whose shape the node refuses does not, and the identifiers' patterns say what the node
//! reads as an identifier.

use jukelet_core::config::layers::Layer;
use jukelet_core::config::schema;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_host::config::Layers;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// Where the schema is put for the validator; nothing is read from there.
const AT: &str = "file:///jukelet/config.json";

/// The schema, compiled for validation: the whole, and the schemas of the identifiers in it.
struct Compiled {
    schemas: boon::Schemas,
    document: boon::SchemaIndex,
    definitions: Vec<(&'static str, boon::SchemaIndex)>,
}

impl Compiled {
    fn new() -> Self {
        let mut schemas = boon::Schemas::new();
        let mut compiler = boon::Compiler::new();
        compiler.add_resource(AT, schema()).unwrap();
        let mut compile = |pointer: &str| {
            (compiler.compile(&format!("{AT}#{pointer}"), &mut schemas))
                .unwrap_or_else(|error| panic!("the schema compiles: {error:#}"))
        };
        let document = compile("");
        let definitions = ["ConfigKey", "Slug", "ItemId"]
            .into_iter()
            .map(|name| (name, compile(&format!("/$defs/{name}"))))
            .collect();
        Compiled {
            schemas,
            document,
            definitions,
        }
    }

    /// What the schema finds wrong with a document, if anything.
    fn check(&self, document: &Value) -> Result<(), String> {
        (self.schemas.validate(document, self.document)).map_err(|error| format!("{error:#}"))
    }

    /// Whether the schema of the identifier `name` allows a text.
    fn allows(&self, name: &str, text: &str) -> bool {
        let (_, index) = (self.definitions.iter())
            .find(|(defined, _)| *defined == name)
            .unwrap();
        self.schemas.validate(&json!(text), *index).is_ok()
    }
}

/// A document as data, read as the host reads a file of configuration: YAML in the JSON data model, where only `true`
/// and `false` are booleans.
fn data(text: &str) -> Value {
    let options = serde_saphyr::options! { strict_booleans: true };
    serde_saphyr::from_str_with_options::<Value>(text, options).unwrap()
}

/// The configuration documents the repository ships, by their paths from its root.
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

/// The schema is valid JSON Schema of draft 2020-12: the validator checks it against the draft's metaschema when it
/// compiles it.
#[test]
fn the_schema_is_valid_against_its_metaschema() {
    Compiled::new();
}

#[test]
fn every_document_the_repository_ships_follows_the_schema() {
    let schema = Compiled::new();
    let documents = shipped();
    for (path, text) in &documents {
        if let Err(problems) = schema.check(&data(text)) {
            panic!("{path} does not follow the schema:\n{problems}");
        }
    }
    // What the node runs is their merge with the defaults of the release, which follows it too.
    let demo = &documents[1].1;
    let households = [&documents[2..4], &documents[4..6]];
    let layers = (households.iter())
        .map(|documents| {
            (documents.iter()).fold(Layers::new(), |layers, (path, text)| {
                layers.with(Layer::Files, *path, text.as_str())
            })
        })
        .chain([Layers::new().with(Layer::Files, "demo.yaml", demo.as_str())]);
    for layers in layers {
        let effective = layers.effective().unwrap();
        let document = Value::Object(effective.document().clone());
        schema
            .check(&document)
            .unwrap_or_else(|problems| panic!("{problems}"));
    }
}

/// A household with a station, a profile and a screen, which the cases below add to.
fn household(extra: Value) -> Value {
    let mut document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files", "settings": { "roots": ["/media/stories"] } } },
        "outputs": { "browser": { "plugin": "simulated-output" } },
        "stations": { "demo": { "output": "browser/tab", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "stories" } },
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "sam": { "order": 10, "item": { "source": "files", "path": "Stories/Sam" } },
                },
            },
        },
    });
    merge(document.as_object_mut().unwrap(), extra);
    document
}

/// Puts the maps of `extra` into `document`, key by key.
fn merge(document: &mut Map<String, Value>, extra: Value) {
    let Value::Object(extra) = extra else {
        unreachable!("the cases add maps");
    };
    for (key, value) in extra {
        match (document.get_mut(&key), value) {
            (Some(Value::Object(below)), Value::Object(above)) => {
                merge(below, Value::Object(above))
            }
            (_, value) => {
                document.insert(key, value);
            }
        }
    }
}

/// Whether the node runs a document, as the only document of the layer `files`.
fn runs(document: &Value) -> Result<(), String> {
    let text = serde_json::to_string(document).unwrap();
    let layers = Layers::new().with(Layer::Files, "household.yaml", text);
    (layers.config().map(|_| ())).map_err(|problems| format!("{problems:?}"))
}

/// Forms the types read by hand, and the rules made from templates, which the model reads only after they are made:
/// the node runs each, and the schema allows each.
#[test]
fn what_the_node_runs_the_schema_allows() {
    let schema = Compiled::new();
    let cases = [
        // A rule made from a template of the release, and a template of the household's own.
        json!({
            "rules": {
                "stories-a-day": {
                    "scope": { "profile": "mia" },
                    "template": "daily-count-limit",
                    "with": { "limit": 3, "types": ["episode"] },
                },
                "quiet": { "scope": "household", "template": "quiet-hours", "with": { "from": "20:00" } },
            },
            "rule-templates": {
                "quiet-hours": {
                    "parameters": {
                        "from": { "type": "time" },
                        "until": { "type": "time", "default": "07:00" },
                    },
                    "rule": { "if": { "time-between": ["$from", "$until"] }, "then": [{ "restrict": { "play": "deny" } }] },
                },
            },
        }),
        // A key's gestures: one action, and a list of steps.
        json!({
            "screens": { "stories": { "placements": { "sam": { "gestures": {
                "long-press": { "action": "volume.step", "with": { "by": 5 } },
                "double-press": [{ "do": "volume.set", "with": { "percent": 20 } }, { "do": "tile.default" }],
            } } } } },
        }),
        // A screen without a template, and a profile's screens as a key and as a map.
        json!({
            "screens": { "stories": { "template": false } },
            "profiles": {
                "mia": { "screens": ["stories"], "layout-template": false },
                "leo": {
                    "name": "Leo",
                    "home": "stories",
                    "screens": [{ "screen": "stories", "hidden-placements": ["sam"] }],
                },
            },
        }),
        // An item by its identifier.
        json!({
            "screens": { "stories": { "placements": {
                "radio": { "order": 20, "item": ItemId::derive(&"radio".parse().unwrap(), "trojka") },
            } } },
        }),
        // A template's `parameters:` and a rule's `with:` with nothing under them, which are none: a template without
        // parameters, and one whose parameters all have defaults.
        json!({
            "rule-templates": {
                "bedtime": {
                    "parameters": null,
                    "rule": { "if": { "time-between": ["20:00", "07:00"] }, "then": [{ "restrict": { "play": "deny" } }] },
                },
                "evening": {
                    "parameters": { "from": { "type": "time", "default": "19:00" } },
                    "rule": { "if": { "time-between": ["$from", "07:00"] }, "then": [{ "restrict": { "play": "deny" } }] },
                },
            },
            "rules": {
                "bedtime": { "scope": "household", "template": "bedtime", "with": null },
                "evening": { "scope": { "station": "demo" }, "template": "evening", "with": null },
            },
        }),
    ];
    for case in cases {
        let document = household(case.clone());
        runs(&document).unwrap_or_else(|problems| panic!("the node runs {case}: {problems}"));
        (schema.check(&document))
            .unwrap_or_else(|problems| panic!("the schema allows {case}: {problems}"));
    }
}

/// What the node refuses for its shape alone, the schema refuses too.
#[test]
fn what_the_node_refuses_for_its_shape_the_schema_refuses() {
    let schema = Compiled::new();
    let cases = [
        // A section the node does not read.
        json!({ "cards": {} }),
        // A field the node does not read.
        json!({ "profiles": { "mia": { "colour": "red" } } }),
        // A value of the wrong type.
        json!({ "profiles": { "mia": { "name": 5 } } }),
        // A key that is not one.
        json!({ "profiles": { "Mia": { "name": "Mia", "home": "stories" } } }),
        // A word the node does not know.
        json!({ "screens": { "stories": { "placements": { "sam": { "action": "nav.sideways" } } } } }),
        // An identifier that is not one.
        json!({ "screens": { "stories": { "placements": { "sam": { "item": "itm_123" } } } } }),
        // A step that waits for what fails later.
        json!({ "scenes": { "bedtime": { "steps": [{ "do": "playback.stop", "on-error": "continue" }] } } }),
        // A rule made from a template that says more than its template, scope and values.
        json!({ "rules": { "limit": {
            "scope": "household",
            "template": "daily-count-limit",
            "with": { "limit": 3 },
            "grace": "60s",
        } } }),
        // A parameter of a template with a field the node does not read.
        json!({ "rule-templates": { "quiet": {
            "parameters": { "from": { "type": "time", "required": true } },
            "rule": { "if": { "time-between": ["$from", "07:00"] }, "then": [{ "restrict": { "play": "deny" } }] },
        } } }),
        // A parameter of a template of a type the node does not know.
        json!({ "rule-templates": { "quiet": {
            "parameters": { "from": { "type": "clock" } },
            "rule": { "if": { "time-between": ["$from", "07:00"] }, "then": [{ "restrict": { "play": "deny" } }] },
        } } }),
        // Another version of the schema.
        json!({ "schema": 2 }),
        // A scope that is a word other than `household`, names nothing, names two, or names null.
        json!({ "rules": { "quiet": quiet_rule(json!("everyone")) } }),
        json!({ "rules": { "quiet": quiet_rule(json!({})) } }),
        json!({ "rules": { "quiet": quiet_rule(json!({ "profile": "mia", "station": "demo" })) } }),
        json!({ "rules": { "quiet": quiet_rule(json!({ "profile": null })) } }),
        // A parameter of a template that is optional or not with nothing under it, a default that is null, or a
        // bound that is null.
        json!({ "rule-templates": { "quiet": quiet_template(json!({ "type": "time", "optional": null })) } }),
        json!({ "rule-templates": { "quiet": quiet_template(json!({ "type": "time", "default": null })) } }),
        json!({ "rule-templates": { "quiet": quiet_template(json!({ "type": "number", "min": null })) } }),
    ];
    for case in cases {
        let document = household(case.clone());
        assert!(runs(&document).is_err(), "the node refuses {case}");
        assert!(
            schema.check(&document).is_err(),
            "the schema refuses {case}"
        );
    }
}

/// A rule of quiet hours with a scope.
fn quiet_rule(scope: Value) -> Value {
    json!({
        "scope": scope,
        "if": { "time-between": ["20:00", "07:00"] },
        "then": [{ "restrict": { "play": "deny" } }],
    })
}

/// A template of quiet hours whose parameter `from` is as written.
fn quiet_template(from: Value) -> Value {
    json!({
        "parameters": { "from": from },
        "rule": { "if": { "time-between": ["$from", "07:00"] }, "then": [{ "restrict": { "play": "deny" } }] },
    })
}

/// The patterns of the identifiers in the schema take exactly the texts the node reads as identifiers.
#[test]
fn the_patterns_of_identifiers_say_what_the_node_reads() {
    let keys = [
        "stories",
        "classic-tales/stories",
        "3-little-pigs",
        "a",
        "a-",
        "a--b",
        "",
        "/stories",
        "pack/",
        "-stories",
        "pack/-stories",
        "Stories",
        "stories for children",
        "baśnie",
        "a/b/c",
        "a_b",
        "stories\n",
        "\nstories",
    ];
    let derived: Vec<String> = [
        "trojka",
        "Stories/Sam",
        "",
        "a very long external identifier of a track",
    ]
    .into_iter()
    .map(|external| ItemId::derive(&"radio".parse().unwrap(), external).to_string())
    .collect();
    let items = [
        "itm_00000000000000000000000000",
        "itm_7zzzzzzzzzzzzzzzzzzzzzzzzz",
        "itm_80000000000000000000000000",
        "itm_0000000000000000000000000",
        "itm_000000000000000000000000000",
        "itm_0000000000000000000000000i",
        "itm_0000000000000000000000000l",
        "itm_0000000000000000000000000o",
        "itm_0000000000000000000000000u",
        "itm_0000000000000000000000000A",
        "ITM_00000000000000000000000000",
        "item_00000000000000000000000000",
        "itm_00000000000000000000000000\n",
    ];
    let schema = Compiled::new();
    let check = |definition: &str, text: &str, reads: bool| {
        let allows = schema.allows(definition, text);
        assert_eq!(
            allows, reads,
            "{definition} {text:?}: the node reads it: {reads}"
        );
    };
    for key in keys {
        check("ConfigKey", key, key.parse::<ConfigKey>().is_ok());
        check("Slug", key, key.parse::<Slug>().is_ok());
    }
    for item in derived.iter().map(String::as_str).chain(items) {
        check("ItemId", item, item.parse::<ItemId>().is_ok());
    }
    // The cases cover both answers.
    assert!("itm_7zzzzzzzzzzzzzzzzzzzzzzzzz".parse::<ItemId>().is_ok());
    assert!("itm_80000000000000000000000000".parse::<ItemId>().is_err());
}
