//! The JSON Schema of the configuration (F-CFG-2) against what the node reads: the documents the repository ships
//! follow it, a document whose shape the node refuses does not, the patterns of identifiers, times, periods and
//! anchors say what the node reads, the ranges of numbers are those it checks, and the defaults are what it takes
//! without a value.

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
        // The household's source a pack plays from, by the plugin the pack names.
        json!({
            "sources": { "pods": { "plugin": "podcasts" }, "feeds": { "plugin": "podcasts" } },
            "packs": { "classic-tales": { "sources": { "podcasts": "pods" } } },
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
        // A profile keyed as answers say a private profile they do not name.
        json!({ "profiles": { "private": { "name": "Private", "home": "stories" } } }),
        // And as they say a second one.
        json!({ "profiles": { "private-2": { "name": "Private", "home": "stories" } } }),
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
        // A window of time that is not two times of day.
        json!({ "rules": { "quiet": quiet_window(json!(["20:00"])) } }),
        json!({ "rules": { "quiet": quiet_window(json!(["20:00", "07:00", "08:00"])) } }),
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

/// A rule of quiet hours for the household in the window of time `between`.
fn quiet_window(between: Value) -> Value {
    json!({
        "scope": "household",
        "if": { "time-between": between },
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

/// A field whose text the node reads with a grammar: where it is, as a household that is right but for a `"$"` in the
/// place of its value, the texts the node takes there, and texts it refuses for their form.
struct Written {
    field: &'static str,
    case: Value,
    takes: &'static [&'static str],
    refuses: Vec<&'static str>,
}

/// Texts that are no time span of `s`, `m` or `h`.
const NO_SPAN: &[&str] = &[
    "", "5", "m", "s", "5 m", " 5m", "5m ", "5M", "+5m", "-5m", "5.5m", "5d", "5ms", "5min",
    "1h30m", "m5", "5m\n", "５m",
];

/// Texts that are no time span above 0, besides those of [`NO_SPAN`].
const ZERO_SPANS: &[&str] = &["0s", "00m", "0h"];

/// Texts that are no time of day `HH:MM`.
const NO_TIME_OF_DAY: &[&str] = &[
    "", "24:00", "7:00", "07:0", "07:60", "0700", "07:00:00", " 07:00", "07:00 ", "07.00", "-1:00",
    "+7:00", "07:00\n", "０7:00",
];

/// Texts that are no period of days or years.
const NO_PERIOD: &[&str] = &[
    "", "0d", "0y", "00d", "90", "d", "90 d", "90D", "90w", "-1d", "+1d", "1.5y", "None", "90d\n",
];

/// Texts that are no time of `ms` or `s`.
const NO_SHORT_TIME: &[&str] = &[
    "", "600", "ms", "s", "600 ms", "0.6s", "1m", "600MS", "-300ms", "+300ms", "1h", "600msec",
    "600ms\n",
];

/// Texts that are no time of `ms`, `s`, `m` or `h`.
const NO_TIME: &[&str] = &[
    "", "180", "ms", "s", "3 m", "3M", "3d", "1.5s", "-1s", "+1s", "3min", "1h30m", "3mss",
    "180s\n",
];

/// Texts that are no anchor.
const NO_ANCHOR: &[&str] = &[
    "",
    "dial",
    "dial 1",
    "top left",
    "Top-left",
    "top-left-ish",
    "row 0, column 1",
    "row 01, column 1",
    "row 256, column 1",
    "row -0, column 1",
    "row -256, column 1",
    "row 1",
    "row1, column 1",
    "row 1, column",
    "row 1, column1",
    "row 1, column 1, column 2",
    "row 1, 1",
    "row 1 column 1",
    "column 1, row 1",
    "row 1, columns 1",
    "row 1.5, last",
    "row 1, column 1\u{feff}",
    "\u{feff}top-left",
];

/// The fields the node reads with a grammar, each with texts in its range that it takes and texts it refuses for
/// their form.
fn written() -> Vec<Written> {
    let gesture = |with: Value| gesture_step(json!({ "do": "playback.stop", "with": with }));
    let mode = |with: Value| {
        let mut case = time_rule(json!({ "then": [{ "do": "mode.start", "with": with }] }));
        merge(
            case.as_object_mut().unwrap(),
            json!({ "modes": { "evening": { "name": "Evening" } } }),
        );
        case
    };
    vec![
        Written {
            field: "rules.*.grace",
            case: json!({ "rules": { "stories": {
                "scope": { "profile": "mia" },
                "counter": { "name": "stories", "window": "day" },
                "grace": "$",
                "if": { "counter": "stories", "at-least": 3 },
                "then": [{ "restrict": { "play": "deny" } }],
            } } }),
            takes: &[
                "0s",
                "0ms",
                "500ms",
                "180s",
                "3m",
                "1h",
                "3600000ms",
                "0060s",
            ],
            refuses: NO_TIME.to_vec(),
        },
        Written {
            field: "rules.*.catch-up",
            case: time_rule(json!({ "catch-up": "$", "then": [{ "do": "playback.stop" }] })),
            takes: &["0s", "90s", "30m", "2h"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "rules.*.when.time",
            case: time_rule(
                json!({ "when": { "time": "$" }, "then": [{ "do": "playback.stop" }] }),
            ),
            takes: &["00:00", "07:00", "20:30", "23:59", "19:05"],
            refuses: NO_TIME_OF_DAY.to_vec(),
        },
        Written {
            field: "rules.*.when.inactivity",
            case: json!({ "rules": { "sleep": {
                "scope": "household",
                "when": { "inactivity": "$" },
                "then": [{ "do": "playback.stop" }],
            } } }),
            takes: &["1s", "90s", "20m", "1h", "01m"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "rules.*.if.time-between",
            case: json!({ "rules": { "quiet": quiet_window(json!(["$", "12:34"])) } }),
            takes: &["00:00", "07:00", "20:30", "23:59"],
            refuses: NO_TIME_OF_DAY.to_vec(),
        },
        Written {
            field: "rules.*.then.with.after",
            case: time_rule(
                json!({ "then": [{ "do": "timer.start", "with": { "timer": "bedtime", "after": "$" } }] }),
            ),
            takes: &["1s", "90s", "20m", "2h"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "rules.*.then.with.fade",
            case: time_rule(
                json!({ "then": [{ "do": "playback.stop", "with": { "fade": "$" } }] }),
            ),
            takes: &["5s", "30s", "5m", "300s"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "rules.*.then.with.until",
            case: mode(json!({ "mode": "evening", "until": "$" })),
            takes: &["00:00", "07:00", "23:59"],
            refuses: NO_TIME_OF_DAY.to_vec(),
        },
        Written {
            field: "rules.*.then.with.for",
            case: mode(json!({ "mode": "evening", "for": "$" })),
            takes: &["1s", "90s", "2h"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "rules.*.then.restrict.overrun",
            case: restrict(json!({ "play": "deny", "overrun": "$" })),
            takes: &["0s", "90s", "5m", "1h", "3600s"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "rules.*.then.restrict.fade",
            case: restrict(json!({ "play": "deny", "overrun": "5m", "fade": "$" })),
            takes: &["5s", "30s", "5m", "300s"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "household.oops-within",
            case: json!({ "household": { "oops-within": "$" } }),
            takes: &["30s", "90s", "5m", "30m", "1800s"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "household.retention.detail",
            case: json!({ "household": { "retention": { "detail": "$" } } }),
            takes: &["none", "1d", "90d", "0090d", "1y", "3y"],
            refuses: NO_PERIOD.to_vec(),
        },
        Written {
            field: "household.retention.totals",
            case: json!({ "household": { "retention": { "totals": "$" } } }),
            takes: &["90d", "3y", "100y", "36525d"],
            refuses: [NO_PERIOD, &["none"]].concat(),
        },
        Written {
            field: "household.gestures.long-press-after",
            case: json!({ "household": { "gestures": { "long-press-after": "$" } } }),
            takes: &["300ms", "600ms", "1s", "2s", "2000ms"],
            refuses: NO_SHORT_TIME.to_vec(),
        },
        Written {
            field: "household.gestures.double-press-within",
            case: json!({ "household": { "gestures": { "double-press-within": "$" } } }),
            takes: &["150ms", "300ms", "600ms"],
            refuses: NO_SHORT_TIME.to_vec(),
        },
        Written {
            field: "household.finished-rule.remaining",
            case: json!({ "household": { "finished-rule": { "remaining": "$" } } }),
            takes: &["0s", "30s", "2m", "1h"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "screens.*.placements.*.gestures.*.with.after",
            case: gesture(json!({ "after": "$" })),
            takes: &["1s", "90s", "20m"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "screens.*.placements.*.gestures.*.with.fade",
            case: gesture(json!({ "fade": "$" })),
            takes: &["5s", "30s", "5m"],
            refuses: NO_SPAN.to_vec(),
        },
        Written {
            field: "stations.*.pin-lockout.for",
            case: json!({ "stations": { "demo": { "pin-lockout": { "failures": 3, "for": "$" } } } }),
            takes: &["1s", "5m", "1h"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "stations.*.dim.after-inactivity",
            case: json!({ "stations": { "demo": { "dim": { "after-inactivity": "$", "to": 10 } } } }),
            takes: &["1s", "90s", "2m", "1h"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "profiles.*.return.after-inactivity",
            case: json!({ "profiles": { "mia": { "return": { "after-inactivity": "$" } } } }),
            takes: &["1s", "30m", "4h"],
            refuses: [NO_SPAN, ZERO_SPANS].concat(),
        },
        Written {
            field: "templates.*.slots.*.anchor",
            case: json!({ "templates": { "basic": { "slots": { "home": { "anchor": "$", "action": "nav.home" } } } } }),
            takes: &[
                "top-left",
                "top-right",
                "bottom-left",
                "bottom-right",
                "row 1, column 1",
                "row -1, column -3",
                "row 1, last",
                "row 2, first",
                "row first, column last",
                "row last,first",
                "row 255, column -255",
                "row 99, column 100",
                "  top-left  ",
                "row\t1 ,  last",
                "row 1,column 2",
                "row\u{85}1, last",
                "row 1,\u{3000}first",
                "\u{a0}bottom-left\u{2029}",
            ],
            refuses: NO_ANCHOR.to_vec(),
        },
    ]
}

/// A rule of the household that fires at 20:00, with `extra` in it.
fn time_rule(extra: Value) -> Value {
    let mut rule = json!({ "scope": "household", "when": { "time": "20:00" }, "then": [] });
    merge(rule.as_object_mut().unwrap(), extra);
    json!({ "rules": { "evening": rule } })
}

/// A long press on a placement that does `step`.
fn gesture_step(step: Value) -> Value {
    json!({ "screens": { "stories": { "placements": { "sam": { "gestures": { "long-press": [step] } } } } } })
}

/// A rule of the household that sets `restrict` in the evening.
fn restrict(restrict: Value) -> Value {
    json!({ "rules": { "quiet": {
        "scope": "household",
        "if": { "time-between": ["20:00", "07:00"] },
        "then": [{ "restrict": restrict }],
    } } })
}

/// A rule of a profile that keeps the counter `stories`, of items or of minutes, with `condition` on it.
fn counted(time: bool, condition: Value) -> Value {
    let mut on = json!({ "counter": "stories" });
    merge(on.as_object_mut().unwrap(), condition);
    json!({ "rules": { "stories": {
        "scope": { "profile": "mia" },
        "counter": { "name": "stories", "window": "day", "counts-time": time },
        "if": on,
        "then": [{ "restrict": { "play": "deny" } }],
    } } })
}

/// A household with `value` in the place of every `"$"` of `case`.
fn filled(case: &Value, value: &Value) -> Value {
    match case {
        Value::String(text) if text == "$" => value.clone(),
        Value::Array(values) => {
            Value::Array(values.iter().map(|each| filled(each, value)).collect())
        }
        Value::Object(map) => Value::Object(
            (map.iter())
                .map(|(key, each)| (key.clone(), filled(each, value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The patterns of durations, times of day, periods and anchors in the schema take the texts the node reads in each
/// field that has them, and refuse the texts the node refuses for their form. A text of the right form out of a
/// field's range, as `10s` for `oops-within`, the node refuses and the schema allows.
#[test]
fn the_patterns_of_durations_times_and_anchors_say_what_the_node_reads() {
    let schema = Compiled::new();
    for Written {
        field,
        case,
        takes,
        refuses,
    } in written()
    {
        let texts = (takes.iter().map(|text| (*text, true)))
            .chain(refuses.iter().map(|text| (*text, false)));
        for (text, reads) in texts {
            let document = household(filled(&case, &json!(text)));
            let ran = runs(&document);
            assert_eq!(
                ran.is_ok(),
                reads,
                "{field} {text:?}: the node reads it: {reads}: {ran:?}"
            );
            let allowed = schema.check(&document);
            assert_eq!(
                allowed.is_ok(),
                reads,
                "{field} {text:?}: the schema allows it: {reads}: {allowed:?}"
            );
        }
    }
}

/// A field the node reads as a number within a range: where it is, as a household that is right but for a `"$"` in
/// the place of its value, the numbers the node takes there, and numbers out of the range.
struct Ranged {
    field: &'static str,
    case: Value,
    takes: Vec<Value>,
    refuses: Vec<Value>,
}

/// The fields the node reads as numbers within a range, each with numbers at and within its ends and numbers beyond
/// them.
fn ranged() -> Vec<Ranged> {
    let placement = |action: &str, with: Value| {
        json!({ "screens": { "stories": { "placements": {
            "volume": { "order": 20, "action": action, "with": with },
        } } } })
    };
    let percent = || {
        let takes = vec![json!(0), json!(20), json!(100)];
        (takes, vec![json!(-1), json!(101), json!(1000)])
    };
    let step = || {
        let takes = vec![json!(-100), json!(-5), json!(1), json!(100)];
        (takes, vec![json!(-101), json!(0), json!(101)])
    };
    let counts = || {
        let takes = vec![json!(0), json!(3), json!(u32::MAX)];
        (takes, vec![json!(-1), json!(u64::from(u32::MAX) + 1)])
    };
    let cases = [
        (
            "rules.*.then.with.percent",
            time_rule(json!({ "then": [{ "do": "volume.set", "with": { "percent": "$" } }] })),
            percent(),
        ),
        (
            "rules.*.then.with.by",
            time_rule(json!({ "then": [{ "do": "volume.step", "with": { "by": "$" } }] })),
            step(),
        ),
        (
            "screens.*.placements.*.gestures.*.with.percent",
            gesture_step(json!({ "do": "volume.set", "with": { "percent": "$" } })),
            percent(),
        ),
        (
            "screens.*.placements.*.gestures.*.with.by",
            gesture_step(json!({ "do": "volume.step", "with": { "by": "$" } })),
            step(),
        ),
        (
            "screens.*.placements.*.with.percent",
            placement("volume.set", json!({ "percent": "$" })),
            percent(),
        ),
        (
            "screens.*.placements.*.with.by",
            placement("volume.step", json!({ "by": "$" })),
            step(),
        ),
        (
            "rules.*.then.restrict.volume.max",
            restrict(json!({ "volume.max": "$" })),
            percent(),
        ),
        (
            "profiles.*.volume.max",
            json!({ "profiles": { "mia": { "volume": { "max": "$" } } } }),
            percent(),
        ),
        (
            "rules.*.if.at-least",
            counted(false, json!({ "at-least": "$" })),
            counts(),
        ),
        (
            "rules.*.if.at-least-minutes",
            counted(true, json!({ "at-least-minutes": "$" })),
            counts(),
        ),
        (
            "collections.*.smart.limit",
            json!({ "collections": { "latest": {
                "name": "Latest",
                "smart": { "random-of": { "source": "files", "path": "Stories" }, "limit": "$" },
            } } }),
            (
                vec![json!(1), json!(10), json!(100)],
                vec![json!(0), json!(101), json!(-1)],
            ),
        ),
        (
            "stations.*.brightness",
            json!({ "stations": { "demo": { "brightness": "$" } } }),
            (
                vec![json!(0), json!(60), json!(100)],
                vec![json!(-1), json!(101), json!(256)],
            ),
        ),
        (
            "stations.*.hidden-edge",
            json!({ "stations": { "demo": { "hidden-edge": "$" } } }),
            (
                vec![json!(0), json!(5), json!(20)],
                vec![json!(-1), json!(21), json!(256)],
            ),
        ),
        (
            "stations.*.pin-lockout.failures",
            json!({ "stations": { "demo": { "pin-lockout": { "failures": "$", "for": "5m" } } } }),
            (
                vec![json!(1), json!(3), json!(20)],
                vec![json!(0), json!(21), json!(-1)],
            ),
        ),
        (
            "stations.*.shift.right",
            json!({ "stations": { "demo": { "shift": { "right": "$" } } } }),
            (
                vec![json!(-8), json!(0), json!(8)],
                vec![json!(-9), json!(9), json!(40_000)],
            ),
        ),
        (
            "stations.*.shift.down",
            json!({ "stations": { "demo": { "shift": { "down": "$" } } } }),
            (
                vec![json!(-8), json!(0), json!(8)],
                vec![json!(-9), json!(9), json!(40_000)],
            ),
        ),
        (
            "household.finished-rule.listened-share",
            json!({ "household": { "finished-rule": { "listened-share": "$" } } }),
            (
                vec![json!(0.001), json!(0.5), json!(0.9), json!(1)],
                vec![json!(0), json!(0.0009), json!(1.001), json!(-1), json!(2)],
            ),
        ),
    ];
    (cases.into_iter())
        .map(|(field, case, (takes, refuses))| Ranged {
            field,
            case,
            takes,
            refuses,
        })
        .collect()
}

/// The ranges of numbers in the schema are those the node checks: the numbers at and within the ends of each range
/// the node takes and the schema allows, and the numbers beyond them neither does.
#[test]
fn the_ranges_of_numbers_are_those_the_node_checks() {
    let schema = Compiled::new();
    for Ranged {
        field,
        case,
        takes,
        refuses,
    } in ranged()
    {
        let numbers = (takes.into_iter().map(|number| (number, true)))
            .chain(refuses.into_iter().map(|number| (number, false)));
        for (number, reads) in numbers {
            let document = household(filled(&case, &number));
            let ran = runs(&document);
            assert_eq!(
                ran.is_ok(),
                reads,
                "{field} {number}: the node reads it: {reads}: {ran:?}"
            );
            let allowed = schema.check(&document);
            assert_eq!(
                allowed.is_ok(),
                reads,
                "{field} {number}: the schema allows it: {reads}: {allowed:?}"
            );
        }
    }
}

/// `case` without the fields whose value is `"$"`.
fn without(case: &Value) -> Value {
    match case {
        Value::Array(values) => Value::Array(values.iter().map(without).collect()),
        Value::Object(map) => Value::Object(
            (map.iter())
                .filter(|(_, each)| each.as_str() != Some("$"))
                .map(|(key, each)| (key.clone(), without(each)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The defaults the schema gives the fields that the node gives a value when a document leaves them out: in every
/// variant of the field's parent, the node reads a document that writes the schema's default as it reads one that
/// leaves the field out, whether it runs the document or refuses it.
#[test]
fn the_defaults_in_the_schema_are_what_the_node_takes_without_them() {
    let generated = schema();
    let household_with = |extra: Value| json!({ "household": extra });
    let gestures = |gestures: Value| household_with(json!({ "gestures": gestures }));
    let retention = |history: bool, retention: Value| {
        household_with(json!({ "history": history, "retention": retention }))
    };
    let station = |station: Value| json!({ "stations": { "demo": station } });
    let cases = [
        (
            "HouseholdDocument",
            "oops-within",
            vec![
                household_with(json!({ "oops-within": "$" })),
                household_with(
                    json!({ "oops-within": "$", "gestures": { "long-press-after": "1s" } }),
                ),
            ],
        ),
        (
            "GestureTimesDocument",
            "long-press-after",
            vec![
                gestures(json!({ "long-press-after": "$" })),
                gestures(json!({ "long-press-after": "$", "double-press-within": "600ms" })),
                gestures(json!({ "long-press-after": "$", "double-press-within": "1s" })),
            ],
        ),
        (
            "GestureTimesDocument",
            "double-press-within",
            vec![
                gestures(json!({ "double-press-within": "$" })),
                gestures(json!({ "double-press-within": "$", "long-press-after": "300ms" })),
                gestures(json!({ "double-press-within": "$", "long-press-after": "3s" })),
            ],
        ),
        (
            "RetentionDocument",
            "detail",
            vec![
                retention(true, json!({ "detail": "$" })),
                retention(false, json!({ "detail": "$" })),
                retention(true, json!({ "detail": "$", "totals": "3y" })),
                retention(true, json!({ "detail": "$", "totals": "90d" })),
                retention(true, json!({ "detail": "$", "totals": "30d" })),
            ],
        ),
        (
            "RetentionDocument",
            "totals",
            vec![
                retention(true, json!({ "totals": "$" })),
                retention(false, json!({ "totals": "$" })),
                retention(true, json!({ "totals": "$", "detail": "none" })),
                retention(true, json!({ "totals": "$", "detail": "1y" })),
                retention(true, json!({ "totals": "$", "detail": "5y" })),
            ],
        ),
        (
            "StationDocument",
            "hidden-edge",
            vec![
                station(json!({ "hidden-edge": "$" })),
                station(json!({ "hidden-edge": "$", "shift": { "right": 8, "down": -8 } })),
                station(
                    json!({ "hidden-edge": "$", "brightness": 50, "dim": { "after-inactivity": "2m", "to": 10 } }),
                ),
            ],
        ),
    ];
    for (definition, field, variants) in cases {
        let default = &generated["$defs"][definition]["properties"][field]["default"];
        assert!(!default.is_null(), "{definition}.{field} has a default");
        assert!(
            read(&household(filled(&variants[0], default))).is_some(),
            "{definition}.{field} alone runs"
        );
        for variant in variants {
            assert_eq!(
                read(&household(filled(&variant, default))),
                read(&household(without(&variant))),
                "{definition}.{field}: {default} in {variant}"
            );
        }
    }
}

/// A smart collection's `limit` has no default in the schema: the node lists 10 entries of `latest-children-of` and
/// `random-of` without it, but refuses any limit with `favourites-of`, so an editor that wrote the default there would
/// write a document the node refuses.
#[test]
fn a_limit_only_some_smart_collections_take_has_no_default() {
    let generated = schema();
    assert!(
        generated["$defs"]["SmartDocument"]["properties"]["limit"]
            .get("default")
            .is_none()
    );
    let smart =
        |rule: Value| json!({ "collections": { "these": { "name": "These", "smart": rule } } });
    let limit = json!(jukelet_core::collection::LIMIT);
    let stories = json!({ "source": "files", "path": "Stories" });
    for rule in [
        json!({ "latest-children-of": stories, "limit": "$" }),
        json!({ "random-of": stories, "limit": "$" }),
    ] {
        let case = smart(rule);
        let without_it = read(&household(without(&case)));
        assert!(without_it.is_some(), "{case} runs");
        assert_eq!(
            read(&household(filled(&case, &limit))),
            without_it,
            "{case}"
        );
    }
    let favourites = smart(json!({ "favourites-of": "mia", "limit": "$" }));
    assert!(read(&household(without(&favourites))).is_some());
    assert!(read(&household(filled(&favourites, &limit))).is_none());
}

/// The configuration the node runs from a document, as the only document of the layer `files`, or none if it
/// refuses it.
fn read(document: &Value) -> Option<jukelet_core::config::Config> {
    let text = serde_json::to_string(document).unwrap();
    let layers = Layers::new().with(Layer::Files, "household.yaml", text);
    layers.config().ok()
}

/// Times, periods and anchors written in YAML without quotes, as a household writes them: the node's own reader of
/// YAML, which reads YAML 1.2, makes texts of them that the node runs and the schema allows. A reader of YAML 1.1 would
/// take `20:00` for the number 1200, which is why the schema's description asks for times of day in quotes.
#[test]
fn times_written_without_quotes_follow_the_schema_as_the_node_reads_them() {
    let text = r#"
schema: 1
sources:
  files: { plugin: local-files, settings: { roots: [/media/stories] } }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    output: browser/tab
    default-profile: mia
    dim: { after-inactivity: 2m, to: 10 }
    pin-lockout: { failures: 3, for: 5m }
profiles:
  mia:
    name: Mia
    home: stories
    return: { after-inactivity: 30m }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: files, path: Stories/Sam } }
templates:
  basic:
    slots:
      back: { anchor: top-left, action: nav.back }
      home:
        anchor: row -1, column -3
        action: nav.home
household:
  oops-within: 5m
  gestures: { long-press-after: 600ms, double-press-within: 300ms }
  history: true
  retention: { detail: 90d, totals: 3y }
modes:
  evening: { name: Evening }
rules:
  evening:
    scope: household
    when: { time: 20:00 }
    catch-up: 30m
    then:
      - do: mode.start
        with: { mode: evening, until: 23:00 }
  quiet:
    scope: household
    if: { time-between: [20:00, 07:30] }
    then:
      - restrict: { play: deny, overrun: 5m, fade: 30s }
"#;
    let layers = Layers::new().with(Layer::Files, "household.yaml", text);
    layers
        .config()
        .unwrap_or_else(|problems| panic!("the node runs it: {problems:?}"));
    let effective = layers.effective().unwrap();
    let document = Value::Object(effective.document().clone());
    assert_eq!(document["rules"]["evening"]["when"]["time"], "20:00");
    assert_eq!(
        document["templates"]["basic"]["slots"]["home"]["anchor"],
        "row -1, column -3"
    );
    assert_eq!(
        document["rules"]["quiet"]["if"]["time-between"],
        json!(["20:00", "07:30"])
    );
    Compiled::new()
        .check(&document)
        .unwrap_or_else(|problems| panic!("the schema allows it: {problems}"));
}

/// What `config.schema` answers is what the core generates: the text the programs carry is the schema of their build.
#[test]
fn the_schema_the_node_answers_is_the_one_the_core_generates() {
    assert_eq!(jukelet_host::config::schema::whole(), &schema());
}

/// The schema of each section alone, as `config.schema` answers it for one section, compiled each as a schema of its
/// own: one that referred to a definition it does not carry would not compile.
struct Sections {
    schemas: boon::Schemas,
    sections: Vec<(&'static str, boon::SchemaIndex)>,
}

impl Sections {
    fn new() -> Self {
        let mut schemas = boon::Schemas::new();
        let mut compiler = boon::Compiler::new();
        let sections = (jukelet_host::config::schema::sections().into_iter())
            .map(|name| {
                let at = format!("file:///jukelet/sections/{name}.json");
                let section = jukelet_host::config::schema::section(name).unwrap();
                compiler.add_resource(&at, section).unwrap();
                let index = (compiler.compile(&at, &mut schemas))
                    .unwrap_or_else(|error| panic!("the section {name} compiles alone: {error:#}"));
                (name, index)
            })
            .collect();
        Sections { schemas, sections }
    }

    /// What the schemas of the sections find wrong with the sections of a document, each with its own.
    fn check(&self, document: &Value) -> Result<(), String> {
        for (name, value) in document.as_object().into_iter().flatten() {
            let Some((_, index)) = self.sections.iter().find(|(section, _)| section == name) else {
                return Err(format!("no section {name}"));
            };
            (self.schemas.validate(value, *index)).map_err(|error| format!("{name}: {error:#}"))?;
        }
        Ok(())
    }
}

/// Each section's schema alone judges its section of a document as the whole schema judges the document: in the
/// documents the repository ships, and in the documents with times, periods, anchors and numbers that the node reads
/// and that it refuses, whose fields lie in many sections.
#[test]
fn each_sections_schema_judges_its_section_as_the_whole_does() {
    let whole = Compiled::new();
    let sections = Sections::new();
    let mut documents: Vec<Value> = (shipped().iter()).map(|(_, text)| data(text)).collect();
    for Written {
        case,
        takes,
        refuses,
        ..
    } in written()
    {
        for text in takes.iter().chain(&refuses) {
            documents.push(household(filled(&case, &json!(text))));
        }
    }
    for Ranged {
        case,
        takes,
        refuses,
        ..
    } in ranged()
    {
        for number in takes.iter().chain(&refuses) {
            documents.push(household(filled(&case, number)));
        }
    }
    let mut allowed = 0;
    for document in &documents {
        let (by_whole, by_sections) = (whole.check(document), sections.check(document));
        assert_eq!(
            by_whole.is_ok(),
            by_sections.is_ok(),
            "{document}: the whole: {by_whole:?}; the sections: {by_sections:?}"
        );
        allowed += usize::from(by_whole.is_ok());
    }
    assert!(0 < allowed && allowed < documents.len(), "{allowed}");
}
