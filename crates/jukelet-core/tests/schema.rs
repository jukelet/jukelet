//! The published JSON Schema of the configuration is what the code generates (F-CFG-2).
//!
//! `schemas/config.json` is compared with the output of `jukelet_core::config::schema`. After a change to the types a
//! configuration document is read into, regenerate it and commit it with the change, so that a review shows what
//! changed for people who write configuration:
//!
//! ```sh
//! JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema
//! ```

use jukelet_core::config::{SCHEMA, schema};
use serde_json::{Value, json};
use std::path::PathBuf;

fn published() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../schemas/config.json")
}

/// The schema as the file holds it: pretty-printed, with a newline at the end.
fn text(schema: &Value) -> String {
    let mut text = serde_json::to_string_pretty(schema).unwrap();
    text.push('\n');
    text
}

#[test]
fn the_published_schema_is_up_to_date() {
    let path = published();
    let generated = text(&schema());
    if std::env::var_os("JUKELET_UPDATE_SCHEMAS").is_some() {
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let stored = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        stored == generated,
        "{} is not what the code generates. If the change is intended, regenerate it with\n  \
         JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema\nand commit it.",
        path.display()
    );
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
            "items",
            "modes",
            "outputs",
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

/// Every object of the schema that lists its fields refuses others, as the program refuses an unknown key.
#[test]
fn an_object_with_fields_allows_no_others() {
    fn walk(at: &str, value: &Value, open: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                if map.contains_key("properties")
                    && map.get("additionalProperties") != Some(&Value::Bool(false))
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
    let mut open = Vec::new();
    walk("#", &schema(), &mut open);
    assert!(
        open.is_empty(),
        "objects that allow unknown fields: {open:?}"
    );
}

/// The descriptions are written for people who write configuration: they may name a requirement, but no decision of
/// a plan and no plan, which are the project's working papers.
#[test]
fn no_description_names_a_decision_or_a_plan() {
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
    let schema = schema();
    let mut found = Vec::new();
    descriptions(&schema, &mut found);
    assert!(found.len() > 100, "the types have their descriptions");
    let wrong: Vec<&str> = (found.into_iter())
        .filter(|text| names_a_decision(text) || names_a_plan(text))
        .collect();
    assert!(
        wrong.is_empty(),
        "descriptions that name a decision or a plan: {wrong:#?}"
    );
}

/// Whether a text has a word that is `D` and digits, as `D157`.
fn names_a_decision(text: &str) -> bool {
    words(text).any(|word| {
        word.strip_prefix('D').is_some_and(|digits| {
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
    })
}

/// Whether a text has the word `plan` or `plans`, in any case, also as in `plan-0.4.md`.
fn names_a_plan(text: &str) -> bool {
    words(text).any(|word| matches!(word.to_ascii_lowercase().as_str(), "plan" | "plans"))
}

/// The words of a text: what lies between characters that are neither letters nor digits.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

#[test]
fn the_check_of_descriptions_finds_decisions_and_plans() {
    assert!(names_a_decision("A mode as written (D157): its name"));
    assert!(names_a_decision("D59"));
    assert!(!names_a_decision("a 3D picture, a DJ, D-1 and DB2"));
    assert!(names_a_plan("row C2 of plan 0.4"));
    assert!(names_a_plan("as plan-0.4.md says"));
    assert!(names_a_plan("Plans"));
    assert!(!names_a_plan("an explanation of the planet"));
}
