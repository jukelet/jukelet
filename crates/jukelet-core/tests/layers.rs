//! The merge of configuration layers (ADR 0005, `docs/config-schema.md` section 1).

use jukelet_core::config::layers::{Layer, Merged, Sheet, merge};
use serde_json::{Map, Value, json};

/// Merges documents given as (layer, name, content).
fn merged(documents: &[(Layer, &str, Value)]) -> Merged {
    let contents: Vec<&Map<String, Value>> = documents
        .iter()
        .map(|(_, _, content)| content.as_object().expect("a document is a map"))
        .collect();
    let sheets: Vec<Sheet<'_>> = documents
        .iter()
        .zip(contents)
        .map(|((layer, name, _), content)| Sheet {
            layer: *layer,
            name,
            content,
        })
        .collect();
    merge(&sheets)
}

/// The problems of a merge, as text.
fn problems(merged: &Merged) -> Vec<String> {
    merged
        .problems
        .iter()
        .map(|problem| {
            format!(
                "{}: {}: {}",
                problem.document, problem.path, problem.message
            )
        })
        .collect()
}

#[test]
fn maps_merge_by_key_and_everything_else_is_replaced() {
    let result = merged(&[
        (
            Layer::Files,
            "home.yaml",
            json!({
                "schema": 1,
                "sources": { "files": { "plugin": "local-files", "settings": { "roots": ["/a", "/b"], "deep": { "x": 1, "y": 2 } } } },
                "screens": { "stories": { "name": "Stories", "placements": { "sam": { "order": 10, "label": "Sam" } } } },
            }),
        ),
        (
            Layer::Managed,
            "managed.yaml",
            json!({
                "schema": 1,
                "sources": { "files": { "settings": { "roots": ["/c"], "deep": { "y": 3 } } } },
                "screens": {
                    "stories": { "placements": { "sam": { "label": "Fireman Sam" }, "new": { "order": 20 } } },
                    "music": { "name": "Music" },
                },
            }),
        ),
    ]);
    assert_eq!(problems(&result), [] as [&str; 0]);
    assert_eq!(
        Value::Object(result.document.clone()),
        json!({
            "schema": 1,
            // A list is replaced, a map inside free-form settings is merged like any other.
            "sources": { "files": { "plugin": "local-files", "settings": { "roots": ["/c"], "deep": { "x": 1, "y": 3 } } } },
            "screens": {
                "stories": {
                    "name": "Stories",
                    "placements": { "sam": { "order": 10, "label": "Fireman Sam" }, "new": { "order": 20 } },
                },
                "music": { "name": "Music" },
            },
        })
    );

    // Where each value comes from: the document that says it, and for a map the highest that adds to it.
    assert_eq!(result.origin("screens.stories.name"), Some(0));
    assert_eq!(
        result.origin("screens.stories.placements.sam.label"),
        Some(1)
    );
    assert_eq!(result.origin("screens.stories.placements.sam"), Some(1));
    assert_eq!(result.origin("sources.files.plugin"), Some(0));
    assert_eq!(result.origin("sources.files"), Some(1));
    assert_eq!(result.origin("screens.stories.placements.new"), Some(1));
    assert_eq!(result.origin("screens.music"), Some(1));
    assert_eq!(result.origin("sources.files.settings.roots.0"), Some(1));
    // What nothing says is looked for around it.
    assert_eq!(result.origin("screens.stories.icon"), Some(1));
    assert_eq!(result.origin("sources.files.plugin.nothing"), Some(0));
    assert_eq!(result.origin("rules.bedtime"), None);
}

#[test]
fn layers_are_taken_from_the_lowest_whatever_the_order_given() {
    let managed = (
        Layer::Managed,
        "m",
        json!({ "schema": 1, "profiles": { "kid": { "name": "Managed" } } }),
    );
    let files = (
        Layer::Files,
        "f",
        json!({ "schema": 1, "profiles": { "kid": { "name": "File", "home": "a" } } }),
    );
    let defaults = (
        Layer::Defaults,
        "d",
        json!({ "schema": 1, "profiles": { "kid": { "name": "Default", "home": "z" } } }),
    );
    for documents in [
        [managed.clone(), files.clone(), defaults.clone()],
        [defaults, files, managed],
    ] {
        let result = merged(&documents);
        assert_eq!(
            result.document["profiles"]["kid"],
            json!({ "name": "Managed", "home": "a" })
        );
    }
}

#[test]
fn the_packs_are_above_the_defaults_and_below_the_household_s_files() {
    let pack = (
        Layer::Packs,
        "packs/classic-tales/stories.yaml",
        json!({
            "schema": 1,
            "screens": { "classic-tales/stories": { "name": "Stories", "placements": { "a": { "order": 1 } } } },
        }),
    );
    let other = (
        Layer::Packs,
        "packs/radio/stations.yaml",
        json!({ "schema": 1, "screens": { "radio/stations": { "name": "Radio" } } }),
    );
    let files = (
        Layer::Files,
        "home.yaml",
        json!({ "schema": 1, "screens": { "classic-tales/stories": { "name": "Bajki" } } }),
    );
    let defaults = (
        Layer::Defaults,
        "d",
        json!({ "schema": 1, "screens": { "classic-tales/stories": { "name": "Default" } } }),
    );
    let result = merged(&[files, pack, defaults, other]);
    assert_eq!(problems(&result), Vec::<String>::new());
    assert_eq!(
        result.document["screens"],
        json!({
            "classic-tales/stories": { "name": "Bajki", "placements": { "a": { "order": 1 } } },
            "radio/stations": { "name": "Radio" },
        })
    );
    assert_eq!(result.origin("screens.classic-tales/stories.name"), Some(0));
    assert_eq!(
        result.origin("screens.classic-tales/stories.placements.a"),
        Some(1)
    );
    assert_eq!(Layer::Packs.name(), "packs");
}

#[test]
fn a_marker_removes_what_lower_layers_say() {
    let lower = json!({
        "schema": 1,
        "stations": { "demo": { "output": "a/b", "brightness": 60, "dim": { "after-inactivity": "2m", "to": 5 } } },
        "screens": { "stories": { "name": "Stories", "placements": { "sam": { "order": 10 } } }, "music": { "name": "Music" } },
    });
    let result = merged(&[
        (Layer::Files, "home.yaml", lower.clone()),
        (
            Layer::Managed,
            "managed.yaml",
            json!({
                "schema": 1,
                "stations": { "demo": { "brightness": { "$remove": true }, "dim": { "$remove": true, "after-inactivity": "5m" } } },
                "screens": {
                    // An entity is removed.
                    "music": { "$remove": true },
                    // A marker with other keys replaces: nothing of the lower screen is left.
                    "stories": { "$remove": true, "name": "Tales" },
                    // Nothing to remove is not a mistake: the lower layer may have changed.
                    "gone": { "$remove": true },
                    "fresh": { "name": "Fresh", "placements": { "old": { "$remove": true } } },
                },
            }),
        ),
    ]);
    assert_eq!(problems(&result), [] as [&str; 0]);
    assert_eq!(
        Value::Object(result.document.clone()),
        json!({
            "schema": 1,
            "stations": { "demo": { "output": "a/b", "dim": { "after-inactivity": "5m" } } },
            "screens": { "stories": { "name": "Tales" }, "fresh": { "name": "Fresh", "placements": {} } },
        })
    );
    assert_eq!(
        result.origin("screens.stories"),
        Some(1),
        "the screen is the higher layer's now"
    );
    assert_eq!(
        result.origin("stations.demo.brightness"),
        Some(1),
        "gone; shown at the station, which the higher document changed"
    );

    // A higher layer can bring back what a lower one removed, and a marker in the lowest removes nothing.
    let result = merged(&[
        (
            Layer::Defaults,
            "d",
            json!({ "schema": 1, "screens": { "music": { "name": "M", "$remove": true } } }),
        ),
        (
            Layer::Files,
            "f",
            json!({ "schema": 1, "screens": { "music": { "$remove": true } } }),
        ),
        (
            Layer::Managed,
            "m",
            json!({ "schema": 1, "screens": { "music": { "name": "Again" } } }),
        ),
    ]);
    assert_eq!(
        result.document["screens"],
        json!({ "music": { "name": "Again" } })
    );
    assert_eq!(result.origin("screens.music.name"), Some(2));
}

#[test]
fn a_marker_that_would_mean_nothing_is_refused() {
    let result = merged(&[(
        Layer::Files,
        "home.yaml",
        json!({
            "schema": 1,
            "$remove": true,
            "screens": { "music": { "$remove": false }, "stories": { "$remove": "yes", "name": "S" } },
            "stations": { "demo": { "surfaces": [{ "plugin": "a" }, { "plugin": "b", "settings": { "$remove": true } }] } },
        }),
    )]);
    assert_eq!(
        problems(&result),
        [
            "0: $remove: '$remove' removes one entity or field; a document cannot remove everything",
            "0: screens.music.$remove: '$remove' is written with 'true' and nothing else; found false",
            "0: screens.stories.$remove: '$remove' is written with 'true' and nothing else; found \"yes\"",
            "0: stations.demo.surfaces.1.settings: a list is replaced as a whole; '$remove' cannot remove \
             anything inside one",
        ]
    );
    // A refused marker is never left in the effective document, where the model would trip over it as a key
    // it does not know and say nothing of what else is wrong.
    assert_eq!(
        result.document["stations"]["demo"]["surfaces"],
        json!([{ "plugin": "a" }, { "plugin": "b", "settings": {} }])
    );
    assert_eq!(
        result.document["screens"]["stories"],
        json!({ "name": "S" })
    );
}

#[test]
fn the_documents_of_a_layer_add_up_and_share_no_entity() {
    let result = merged(&[
        (
            Layer::Files,
            "a.yaml",
            json!({ "schema": 1, "screens": { "stories": { "name": "A" } }, "profiles": { "kid": { "name": "K" } } }),
        ),
        (
            Layer::Files,
            "b.yaml",
            json!({ "schema": 1, "screens": { "music": { "name": "B" } } }),
        ),
    ]);
    assert_eq!(problems(&result), [] as [&str; 0]);
    assert_eq!(
        result.document["screens"],
        json!({ "stories": { "name": "A" }, "music": { "name": "B" } })
    );

    let result = merged(&[
        (
            Layer::Files,
            "a.yaml",
            json!({ "schema": 1, "screens": { "stories": { "name": "A" } } }),
        ),
        (
            Layer::Managed,
            "m.yaml",
            json!({ "schema": 1, "screens": { "stories": { "name": "M" } } }),
        ),
        (
            Layer::Files,
            "b.yaml",
            json!({ "schema": 1, "screens": { "stories": { "placements": {} }, "music": { "$remove": true } } }),
        ),
    ]);
    assert_eq!(
        problems(&result),
        ["2: screens.stories: this is also in a.yaml; in the layer 'files' it is in one document"],
        "the same entity in another layer is an override, not a clash"
    );
}

#[test]
fn every_document_says_the_schema_the_program_reads() {
    let result = merged(&[
        (Layer::Defaults, "d", json!({ "schema": 1 })),
        (Layer::Files, "a.yaml", json!({ "screens": {} })),
        (Layer::Files, "b.yaml", json!({ "schema": 2 })),
        (Layer::Managed, "m.yaml", json!({ "schema": "1" })),
    ]);
    assert_eq!(
        problems(&result),
        [
            "1: schema: a document says its schema, as in 'schema: 1'",
            "2: schema: this program reads schema 1, the document says 2",
            "3: schema: this program reads schema 1, the document says \"1\"",
        ]
    );
    assert_eq!(result.document["schema"], json!(1));
    assert_eq!(
        merged(&[]).document,
        *json!({ "schema": 1 }).as_object().unwrap()
    );
}

/// File names carry no meaning: the documents of a layer are one layer in whatever order they are read.
#[test]
fn a_marker_removes_nothing_of_its_own_layer() {
    let lower = (
        Layer::Defaults,
        "d",
        json!({ "schema": 1, "screens": { "old": { "name": "Old" } } }),
    );
    let stories = (
        Layer::Files,
        "a.yaml",
        json!({ "schema": 1, "screens": { "stories": { "name": "Stories" } } }),
    );
    let music = (
        Layer::Files,
        "z.yaml",
        json!({ "schema": 1, "screens": { "$remove": true, "music": { "name": "Music" } } }),
    );
    let expected = json!({ "stories": { "name": "Stories" }, "music": { "name": "Music" } });
    for documents in [
        [lower.clone(), stories.clone(), music.clone()],
        [music, lower, stories],
    ] {
        let result = merged(&documents);
        assert_eq!(problems(&result), [] as [&str; 0]);
        assert_eq!(result.document["screens"], expected);
    }

    // A section that only removes leaves no section behind, and one that is written empty is there.
    let result = merged(&[
        (
            Layer::Files,
            "f",
            json!({ "schema": 1, "rules": { "bedtime": {} }, "screens": { "a": {} } }),
        ),
        (
            Layer::Managed,
            "m",
            json!({ "schema": 1, "rules": { "$remove": true }, "screens": {}, "profiles": {} }),
        ),
    ]);
    assert_eq!(
        Value::Object(result.document.clone()),
        json!({ "schema": 1, "screens": { "a": {} }, "profiles": {} })
    );
    assert_eq!(result.origin("screens.a"), Some(0));
}

#[test]
fn a_section_that_is_no_map_is_in_one_document_of_a_layer() {
    // `screens:` with nothing after it is null in YAML: it cannot be added to what another document says.
    let empty = (
        Layer::Files,
        "a.yaml",
        json!({ "schema": 1, "screens": null }),
    );
    let full = (
        Layer::Files,
        "b.yaml",
        json!({ "schema": 1, "screens": { "stories": { "name": "S" } } }),
    );
    assert_eq!(
        problems(&merged(&[empty.clone(), full.clone()])),
        ["1: screens: this is also in a.yaml; in the layer 'files' it is in one document"]
    );
    assert_eq!(
        problems(&merged(&[full, empty])),
        ["1: screens: this is also in b.yaml; in the layer 'files' it is in one document"]
    );
    // In a higher layer it replaces, as everything that is not a map does.
    let result = merged(&[
        (
            Layer::Files,
            "f",
            json!({ "schema": 1, "screens": { "a": {} } }),
        ),
        (Layer::Managed, "m", json!({ "schema": 1, "screens": null })),
    ]);
    assert_eq!(problems(&result), [] as [&str; 0]);
    assert_eq!(result.document["screens"], Value::Null);
    assert_eq!(result.origin("screens.a"), Some(1));
}

#[test]
fn a_key_with_dots_is_found_by_its_document() {
    let result = merged(&[
        (
            Layer::Files,
            "a",
            json!({ "schema": 1, "screens": { "fireman": { "name": "F" } } }),
        ),
        (
            Layer::Files,
            "b",
            json!({ "schema": 1, "screens": { "fireman.sam": { "name": "S", "sam": 1 } } }),
        ),
    ]);
    assert_eq!(result.origin("screens.fireman.name"), Some(0));
    assert_eq!(result.origin("screens.fireman.sam"), Some(1));
    assert_eq!(result.origin("screens.fireman.sam.name"), Some(1));
    assert_eq!(result.origin("screens.fireman.sam.sam"), Some(1));
    assert_eq!(
        result.origin("screens.firemen"),
        Some(1),
        "the section, by its highest document"
    );
}

#[test]
fn the_overrides_of_a_document_are_listed_value_by_value() {
    use jukelet_core::config::layers::{Effect, overrides};

    let below = json!({
        "schema": 1,
        "stations": { "demo": { "output": "a/b", "brightness": 70, "surfaces": [{ "plugin": "deck" }] } },
        "screens": {
            "stories": { "name": "Stories", "placements": { "sam": { "order": 10, "label": "Sam" } } },
            "music": { "name": "Music" },
            "old": { "name": "Old" },
        },
    });
    let managed = json!({
        "schema": 1,
        "stations": { "demo": { "brightness": { "$remove": true }, "surfaces": [], "output": "a/b" } },
        "screens": {
            "stories": { "placements": { "sam": { "label": "Fireman Sam" }, "new": { "order": 20 } } },
            "music": { "$remove": true },
            "old": { "$remove": true, "name": "New" },
            "gone": { "$remove": true },
            "empty": {},
        },
    });
    let found = overrides(below.as_object().unwrap(), managed.as_object().unwrap());
    let listed: Vec<(&str, Effect)> = found
        .iter()
        .map(|found| (found.path.as_str(), found.effect()))
        .collect();
    assert_eq!(
        listed,
        [
            ("screens.empty", Effect::Adds),
            ("screens.gone", Effect::RemovesNothing),
            ("screens.music", Effect::Removes),
            // A marker with other keys: what was there goes, and what the map says is added.
            ("screens.old", Effect::Removes),
            ("screens.old.name", Effect::Adds),
            ("screens.stories.placements.new.order", Effect::Adds),
            ("screens.stories.placements.sam.label", Effect::Changes),
            ("stations.demo.brightness", Effect::Removes),
            ("stations.demo.output", Effect::ChangesNothing),
            // A list is one value.
            ("stations.demo.surfaces", Effect::Changes),
        ]
    );
    let label = &found[6];
    assert_eq!(
        (label.before.clone(), label.after.clone()),
        (Some(json!("Sam")), Some(json!("Fireman Sam")))
    );
    assert_eq!(found[2].before, Some(json!({ "name": "Music" })));
    assert_eq!(
        overrides(
            below.as_object().unwrap(),
            json!({ "schema": 1 }).as_object().unwrap()
        ),
        []
    );
}

/// The listing says what the merge does: every value the merge takes from the document is listed, also a map
/// that the document only brings into being.
#[test]
fn the_overrides_account_for_everything_the_merge_changes() {
    use jukelet_core::config::layers::{Effect, overrides};

    let below = json!({ "schema": 1, "stations": { "demo": { "output": "a/b" } } });
    // The station was renamed in the files after this override was written.
    let managed = json!({
        "schema": 1,
        "stations": { "kitchen": { "brightness": { "$remove": true }, "dim": { "to": { "$remove": true } } } },
        "screens": { "new": { "$remove": true, "placements": {} } },
    });
    let found = overrides(below.as_object().unwrap(), managed.as_object().unwrap());
    let listed: Vec<(&str, Effect)> = found
        .iter()
        .map(|found| (found.path.as_str(), found.effect()))
        .collect();
    assert_eq!(
        listed,
        [
            ("screens.new", Effect::RemovesNothing),
            ("screens.new.placements", Effect::Adds),
            ("stations.kitchen.brightness", Effect::RemovesNothing),
            // The merge makes an empty map of this, and with it the station, which a node then refuses.
            ("stations.kitchen.dim", Effect::Adds),
            ("stations.kitchen.dim.to", Effect::RemovesNothing),
        ]
    );
    let result = merged(&[(Layer::Files, "f", below), (Layer::Managed, "m", managed)]);
    assert_eq!(result.document["stations"]["kitchen"], json!({ "dim": {} }));
    assert_eq!(
        result.document["screens"]["new"],
        json!({ "placements": {} })
    );

    // A map that only removes what is not there is listed itself: the merge makes an empty station of it.
    let managed =
        json!({ "schema": 1, "stations": { "kitchen": { "brightness": { "$remove": true } } } });
    let below = json!({ "schema": 1, "stations": { "demo": { "output": "a/b" } } });
    let found = overrides(below.as_object().unwrap(), managed.as_object().unwrap());
    let listed: Vec<(&str, Effect)> = found
        .iter()
        .map(|found| (found.path.as_str(), found.effect()))
        .collect();
    assert_eq!(
        listed,
        [
            ("stations.kitchen", Effect::Adds),
            ("stations.kitchen.brightness", Effect::RemovesNothing)
        ]
    );
    let result = merged(&[(Layer::Files, "f", below), (Layer::Managed, "m", managed)]);
    assert_eq!(result.document["stations"]["kitchen"], json!({}));
}
