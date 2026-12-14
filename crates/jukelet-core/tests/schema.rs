//! The published JSON Schemas of the configuration are what the code generates (F-CFG-2).
//!
//! `schemas/config.json` is compared with the output of `jukelet_core::config::schema`, `config-layer.json` with that
//! of `layer_schema`, `pack.json` with that of `pack_schema` and `pack-manifest.json` with that of
//! `pack_manifest_schema`. After a change to the types a configuration document or a pack's manifest is read into,
//! regenerate them and commit them with the change, so that a review shows what changed for people who write
//! configuration:
//!
//! ```sh
//! JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema
//! ```

use jukelet_core::config::layers::REMOVE;
use jukelet_core::config::pack::PERMITTED;
use jukelet_core::config::templates::{MADE_RULE_FIELDS, PARAMETER_FIELDS, TEMPLATE_FIELDS};
use jukelet_core::config::{SCHEMA, layer_schema, pack_manifest_schema, pack_schema, schema};
use serde_json::{Value, json};
use std::path::PathBuf;

/// What generates a published schema.
type Generator = fn() -> Value;

/// The published schemas: each file of `schemas/` and what generates it.
fn published() -> [(&'static str, Generator); 4] {
    [
        ("config.json", schema),
        ("config-layer.json", layer_schema),
        ("pack.json", pack_schema),
        ("pack-manifest.json", pack_manifest_schema),
    ]
}

fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas")
        .join(file)
}

/// The schema as the file holds it: pretty-printed, with a newline at the end.
fn text(schema: &Value) -> String {
    let mut text = serde_json::to_string_pretty(schema).unwrap();
    text.push('\n');
    text
}

#[test]
fn the_published_schemas_are_up_to_date() {
    for (file, generate) in published() {
        let path = path(file);
        let generated = text(&generate());
        if std::env::var_os("JUKELET_UPDATE_SCHEMAS").is_some() {
            std::fs::write(&path, &generated).unwrap();
            continue;
        }
        let stored = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            stored == generated,
            "{} is not what the code generates. If the change is intended, regenerate it with\n  \
             JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema\nand commit it.",
            path.display()
        );
    }
}

#[test]
fn the_schema_is_of_draft_2020_12_and_a_document_says_its_version() {
    let schema = schema();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["required"], json!(["schema"]));
    assert_eq!(schema["properties"]["schema"]["const"], SCHEMA);
}

/// Each schema is of draft 2020-12 and asks a document for its version; the manifest's too.
#[test]
fn every_schema_asks_for_the_version() {
    for (file, generate) in published() {
        let schema = generate();
        assert_eq!(
            schema["$schema"], "https://json-schema.org/draft/2020-12/schema",
            "{file}"
        );
        assert_eq!(schema["required"][0], "schema", "{file}");
        assert_eq!(schema["properties"]["schema"]["const"], SCHEMA, "{file}");
        assert!(
            schema["title"].is_string() && schema["description"].is_string(),
            "{file}"
        );
    }
}

/// A document of a layer has the sections of the whole, each of which may be removed, and no marker at its top.
#[test]
fn a_document_of_a_layer_has_the_sections_of_the_whole() {
    let whole = schema();
    let layer = layer_schema();
    let keys = |schema: &Value| -> Vec<String> {
        schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(keys(&layer), keys(&whole));
    assert!(layer["properties"].get(REMOVE).is_none());
    assert_eq!(layer["additionalProperties"], false);
    for (name, section) in layer["properties"].as_object().unwrap() {
        if name != "schema" {
            let choices = section["anyOf"].as_array().unwrap();
            assert!(
                choices.contains(&json!({ "$ref": "#/$defs/Removal" })),
                "the section {name} may be removed"
            );
        }
    }
    // Nothing a document of a layer writes is required but the version.
    let text = serde_json::to_string(&layer["$defs"]).unwrap();
    let whole_text = serde_json::to_string(&whole["$defs"]).unwrap();
    assert!(
        text.contains("\"Partial"),
        "the entities have a form in part"
    );
    assert!(whole_text.contains("\"required\""));
}

/// A pack's document has the sections a pack may have, with keys without a namespace.
#[test]
fn a_pack_s_document_has_the_sections_a_pack_may_have() {
    let pack = pack_schema();
    let mut sections: Vec<&str> = pack["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut permitted: Vec<&str> = PERMITTED.iter().map(|(section, _)| *section).collect();
    permitted.push("schema");
    sections.sort_unstable();
    permitted.sort_unstable();
    assert_eq!(sections, permitted);
    let text = serde_json::to_string(&pack).unwrap();
    assert!(
        !text.contains("\"^([a-z0-9][a-z0-9-]*/)?[a-z0-9][a-z0-9-]*$\":"),
        "no key of a pack has a namespace"
    );
    assert!(
        !text.contains(&format!("\"{REMOVE}\":")),
        "a pack removes nothing"
    );
    assert_eq!(
        pack_manifest_schema()["properties"]["provides"]["propertyNames"]["enum"],
        json!(
            PERMITTED
                .iter()
                .map(|(section, _)| *section)
                .collect::<Vec<_>>()
        )
    );
}

/// Every key a document may write at its top is a section the program reads, and no other key is allowed, as the
/// program refuses any other.
#[test]
fn the_sections_are_those_the_program_reads_and_no_others() {
    let schema = schema();
    let sections: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        sections,
        [
            "behaviours",
            "collections",
            "household",
            "http-requests",
            "integrations",
            "items",
            "modes",
            "outputs",
            "packs",
            "profiles",
            "rule-templates",
            "rules",
            "scenes",
            "schema",
            "screens",
            "series",
            "sources",
            "speech",
            "stations",
            "templates",
            "trees",
        ]
    );
    assert_eq!(schema["additionalProperties"], false);
}

/// Every object of the schemas that lists its fields refuses others, or holds them to a schema, as the program
/// refuses an unknown key.
#[test]
fn an_object_with_fields_allows_no_others() {
    fn walk(at: &str, value: &Value, open: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                // A map of a document of a layer may list the marker beside the schema of its other keys.
                let others = map.get("additionalProperties");
                if map.contains_key("properties")
                    && matches!(others, None | Some(Value::Bool(true)))
                {
                    open.push(at.to_owned());
                }
                for (key, value) in map {
                    walk(&format!("{at}/{key}"), value, open);
                }
            }
            Value::Array(values) => {
                for (index, value) in values.iter().enumerate() {
                    walk(&format!("{at}/{index}"), value, open);
                }
            }
            _ => {}
        }
    }
    for (file, generate) in published() {
        let mut open = Vec::new();
        walk("#", &generate(), &mut open);
        assert!(
            open.is_empty(),
            "objects of {file} that allow unknown fields: {open:?}"
        );
    }
}

/// A template, its parameters and a rule made from one are read by hand before the types read the document. The
/// schema's shapes of them have the fields the reader takes, and no others.
#[test]
fn the_shapes_of_templates_have_the_fields_their_reader_takes() {
    let schema = schema();
    for (definition, fields) in [
        ("RuleTemplate", &TEMPLATE_FIELDS[..]),
        ("TemplateParameter", &PARAMETER_FIELDS[..]),
        ("TemplatedRule", &MADE_RULE_FIELDS[..]),
    ] {
        let shape = &schema["$defs"][definition];
        let mut properties: Vec<&str> = (shape["properties"].as_object())
            .unwrap_or_else(|| panic!("the schema has the shape {definition}"))
            .keys()
            .map(String::as_str)
            .collect();
        let mut fields = fields.to_vec();
        properties.sort_unstable();
        fields.sort_unstable();
        assert_eq!(properties, fields, "the fields of {definition}");
        assert_eq!(shape["additionalProperties"], false, "{definition}");
    }
}

/// The descriptions are written for people who write configuration: they may name a requirement, but nothing of how
/// the program came to be (a decision, a plan or a row of one, a milestone, a review, an ADR), which such a person
/// has no use for.
#[test]
fn no_description_tells_how_the_program_came_to_be() {
    fn descriptions<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("description", Value::String(text)) => found.push(text),
                        _ => descriptions(value, found),
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|value| descriptions(value, found)),
            _ => {}
        }
    }
    for (file, generate) in published() {
        let schema = generate();
        let mut found = Vec::new();
        descriptions(&schema, &mut found);
        assert!(
            found.len() > 5,
            "the types of {file} have their descriptions"
        );
        let wrong: Vec<(&str, &str)> = (found.into_iter())
            .filter_map(|text| Some((how_it_came_to_be(text)?, text)))
            .collect();
        assert!(
            wrong.is_empty(),
            "descriptions of {file} that name how the program came to be: {wrong:#?}"
        );
    }
}

/// What a text names of how the program came to be, if anything: a decision (`D` and digits), a plan, a row of one
/// (`row` and a letter with digits), a milestone, a review (`review of`) or an ADR (`ADR` and digits).
fn how_it_came_to_be(text: &str) -> Option<&'static str> {
    let words: Vec<&str> = words(text).collect();
    for (index, word) in words.iter().enumerate() {
        let next = words.get(index + 1).copied().unwrap_or_default();
        if word.strip_prefix('D').is_some_and(digits) {
            return Some("a decision");
        }
        match word.to_ascii_lowercase().as_str() {
            "plan" | "plans" => return Some("a plan"),
            "row" | "rows" if names_a_row(next) => return Some("a row of a plan"),
            "milestone" | "milestones" => return Some("a milestone"),
            "review" if next.eq_ignore_ascii_case("of") => return Some("a review"),
            "adr" if digits(next) => return Some("an ADR"),
            _ => {}
        }
    }
    None
}

/// Whether a word is one or more digits.
fn digits(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether a word names a row of a plan: a capital letter, digits, and maybe a small letter, as `B3` or `E1a`.
fn names_a_row(word: &str) -> bool {
    let mut characters = word.chars();
    let letter = characters
        .next()
        .is_some_and(|first| first.is_ascii_uppercase());
    let rest = characters.as_str();
    let number = rest.trim_end_matches(|last: char| last.is_ascii_lowercase());
    letter && digits(number) && rest.len() - number.len() <= 1
}

/// The words of a text: what lies between characters that are neither letters nor digits.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

#[test]
fn the_check_of_descriptions_finds_how_the_program_came_to_be() {
    let found = |text| how_it_came_to_be(text);
    assert_eq!(
        found("A mode as written (D999): its name"),
        Some("a decision")
    );
    assert_eq!(found("D9"), Some("a decision"));
    assert_eq!(found("as plan-9.9.md says"), Some("a plan"));
    assert_eq!(found("Plans"), Some("a plan"));
    assert_eq!(found("built in row Q7"), Some("a row of a plan"));
    assert_eq!(found("rows Q7a to Q9"), Some("a row of a plan"));
    assert_eq!(found("since milestone 9.9"), Some("a milestone"));
    assert_eq!(found("found by the review of Q7"), Some("a review"));
    assert_eq!(found("as ADR 9999 says"), Some("an ADR"));
    assert_eq!(found("adr 1"), Some("an ADR"));
    for fine in [
        "a 3D picture, a DJ, D-1 and DB2",
        "an explanation of the planet",
        "the first row, the row of keys at the top, row 1 and row -1",
        "a review mode, the ADR of a device, F-CFG-2",
    ] {
        assert_eq!(found(fine), None, "{fine}");
    }
}
