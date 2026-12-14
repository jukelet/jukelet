//! The JSON Schema of the configuration as this program reads it (F-CFG-2): what the query `config.schema` answers
//! and what `jukelet config schema` prints.
//!
//! The text is `schemas/config.json`, compiled in. The core generates that file from the types it reads a document
//! into, with its feature `schema`; the programs leave the feature out, as the generator takes much more room in them
//! than the text. A test of this crate holds the text compiled in to what the core generates, as a test of the core
//! holds the file to it, so the schema is always that of the build that answers.
//!
//! A section's schema is a schema of its own: the section's part of the whole, with the definitions it uses and no
//! others, so that a client that asks for one section refers to nothing outside its answer. It carries the whole's
//! title and description too, which say what the schema does not check, so that a reader of one section learns that
//! as a reader of the whole does.
//!
//! A node's answer names the node's version, so that a program that asks a node knows whose schema it was given, and
//! types the settings of the plugins the node has ([`typed`]): each plugin declares the JSON Schema of its settings
//! ([`jukelet_plugin_api::settings`]), and an instance that names the plugin has its settings checked against it. The
//! file, and what `jukelet config schema` prints of its own, stays the schema of the core, where settings are free-form,
//! as no plugin is linked into the core or into `jukelet`.

use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fmt;
use std::sync::OnceLock;

/// The schema as `schemas/config.json` writes it.
pub const TEXT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schemas/config.json"
));

/// Where a schema of draft 2020-12 keeps the definitions its parts refer to, as a reference names them.
const DEFINITIONS: &str = "#/$defs/";

/// The keyword of a node's answer that names the node's version: one of this program's own, which a validator passes
/// over, as JSON Schema lets it.
pub const VERSION: &str = "x-jukelet-version";

/// The definition that types the settings of the plugins a node has, under every instance of a plugin.
pub const PLUGINS: &str = "SettingsOfPlugins";

/// What the description of a node's answer adds when the node's plugins declare their settings.
const TYPED: &str = "In this answer of a node, the settings of an instance of a plugin the node has follow the \
    schema that plugin declares; the settings of another plugin are free-form.";

/// A plugin's settings as it declares them: the plugin's name, as an instance names it, and the JSON Schema, draft
/// 2020-12, of the settings of its instances. A linked plugin declares it as a file of its crate, offered as text; a
/// packaged plugin's manifest names the same file (ADR 0004, "Manifest").
#[derive(Debug, Clone, PartialEq)]
pub struct Declared {
    pub plugin: String,
    pub schema: Value,
}

/// The whole schema with the settings of the plugins `declared` typed. Each plugin's schema becomes a definition,
/// `settings.<plugin>`, and the definitions it has its own, `settings.<plugin>.<name>`; every definition of an
/// instance, one with `plugin` and `settings`, says that where `plugin` names one of them, `settings` follows its
/// schema, and must be written where that schema requires a setting. A setting that grants access keeps the
/// `writeOnly` its plugin gives it. Without plugins, the whole as it is.
pub fn typed(declared: &[Declared]) -> Value {
    let mut whole = whole().clone();
    if declared.is_empty() {
        return whole;
    }
    let Some(Value::Object(definitions)) = whole.get_mut("$defs") else {
        return whole;
    };
    let mut conditions = Vec::new();
    let mut seen = BTreeSet::new();
    for Declared { plugin, schema } in declared {
        if !seen.insert(plugin.as_str()) {
            continue;
        }
        let name = format!("settings.{plugin}");
        let mut schema = schema.clone();
        let own = match &mut schema {
            Value::Object(fields) => {
                fields.remove("$schema");
                match fields.remove("$defs") {
                    Some(Value::Object(own)) => own,
                    _ => Map::new(),
                }
            }
            _ => Map::new(),
        };
        let renamed = |old: &str| format!("{DEFINITIONS}{name}.{old}");
        let renames: Vec<(String, String)> = (own.keys())
            .map(|old| (format!("{DEFINITIONS}{old}"), renamed(old)))
            .collect();
        renamed_references(&mut schema, &renames);
        for (old, mut definition) in own {
            renamed_references(&mut definition, &renames);
            definitions.insert(format!("{name}.{old}"), definition);
        }
        let required = (schema.get("required").and_then(Value::as_array))
            .is_some_and(|required| !required.is_empty());
        definitions.insert(name.clone(), schema);
        let mut then =
            json!({ "properties": { "settings": { "$ref": format!("{DEFINITIONS}{name}") } } });
        if required {
            then["required"] = json!(["settings"]);
        }
        conditions.push(json!({
            "if": { "properties": { "plugin": { "const": plugin } }, "required": ["plugin"] },
            "then": then,
        }));
    }
    let instances: Vec<String> = (definitions.iter())
        .filter(|(_, definition)| {
            let properties = &definition["properties"];
            properties.get("plugin").is_some() && properties.get("settings").is_some()
        })
        .map(|(name, _)| name.clone())
        .collect();
    for instance in instances {
        if let Some(Value::Object(definition)) = definitions.get_mut(&instance) {
            let all = definition.entry("allOf").or_insert_with(|| json!([]));
            if let Value::Array(all) = all {
                all.push(json!({ "$ref": format!("{DEFINITIONS}{PLUGINS}") }));
            }
        }
    }
    definitions.insert(
        PLUGINS.into(),
        json!({
            "description": "The settings of the plugins this node has, each typed by the schema the plugin declares.",
            "allOf": conditions,
        }),
    );
    if let Some(Value::String(description)) = whole.get_mut("description") {
        description.push_str("\n\n");
        description.push_str(TYPED);
    }
    whole
}

/// Rewrites every reference in `schema` that `renames` names, from the first of a pair to the second.
fn renamed_references(schema: &mut Value, renames: &[(String, String)]) {
    match schema {
        Value::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                match (key.as_str(), &value) {
                    ("$ref", Value::String(reference)) => {
                        if let Some((_, new)) = renames.iter().find(|(old, _)| old == reference) {
                            *value = Value::String(new.clone());
                        }
                    }
                    _ => renamed_references(value, renames),
                }
            }
        }
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| renamed_references(value, renames)),
        _ => {}
    }
}

/// The whole schema.
pub fn whole() -> &'static Value {
    static WHOLE: OnceLock<Value> = OnceLock::new();
    // The core generates the text as JSON, and the test of this crate reads it as JSON.
    WHOLE.get_or_init(|| serde_json::from_str(TEXT).expect("the schema compiled in is JSON"))
}

/// The sections a document may have, in the order of their names.
pub fn sections() -> Vec<&'static str> {
    let mut sections: Vec<&str> = (whole()["properties"].as_object())
        .map(|sections| sections.keys().map(String::as_str).collect())
        .unwrap_or_default();
    sections.sort_unstable();
    sections
}

/// What a node answers to `config.schema`: the whole schema, or one section's, with the version of this program.
pub fn answer(section: Option<&str>) -> Result<Value, NoSuchSection> {
    answer_of(whole(), section)
}

/// What a node whose schema is `whole`, as [`typed`] makes it, answers to `config.schema`.
pub fn answer_of(whole: &Value, section: Option<&str>) -> Result<Value, NoSuchSection> {
    let mut schema = match section {
        None => whole.clone(),
        Some(section) => section_of(whole, section)?,
    };
    if let Value::Object(fields) = &mut schema {
        fields.insert(
            VERSION.into(),
            Value::String(env!("CARGO_PKG_VERSION").into()),
        );
    }
    Ok(schema)
}

/// The schema of one section of a document: its part of the whole, with the dialect of the whole and the definitions
/// it uses, directly or through another definition. Its description is the section's, then the whole's, and its title
/// names the section.
pub fn section(name: &str) -> Result<Value, NoSuchSection> {
    section_of(whole(), name)
}

/// The schema of one section of `whole`, as [`section`] makes it of the core's.
pub fn section_of(whole: &Value, name: &str) -> Result<Value, NoSuchSection> {
    let Some(Value::Object(part)) = whole["properties"].get(name) else {
        return Err(NoSuchSection { asked: name.into() });
    };
    let empty = Map::new();
    let definitions = whole["$defs"].as_object().unwrap_or(&empty);
    let mut used = BTreeSet::new();
    for value in part.values() {
        uses(value, definitions, &mut used);
    }
    let mut schema = Map::new();
    if let Some(dialect) = whole.get("$schema") {
        schema.insert("$schema".into(), dialect.clone());
    }
    schema.extend(part.clone());
    if let Some(title) = whole.get("title").and_then(Value::as_str) {
        let titled = Value::String(format!("{title}: the section `{name}`"));
        schema.entry("title").or_insert(titled);
    }
    let described: Vec<&str> = [part.get("description"), whole.get("description")]
        .into_iter()
        .filter_map(|description| description?.as_str())
        .collect();
    if !described.is_empty() {
        let description = described.join("\n\nOf the whole document, its schema says:\n\n");
        schema.insert("description".into(), Value::String(description));
    }
    if !used.is_empty() {
        let used = (used.into_iter())
            .filter_map(|name| Some((name.to_owned(), definitions.get(name)?.clone())))
            .collect();
        schema.insert("$defs".into(), Value::Object(used));
    }
    Ok(Value::Object(schema))
}

/// Puts into `used` the name of every definition that `schema` refers to, and of every one those refer to in turn.
fn uses<'a>(schema: &'a Value, definitions: &'a Map<String, Value>, used: &mut BTreeSet<&'a str>) {
    match schema {
        Value::Object(fields) => {
            for (key, value) in fields {
                let named = (key == "$ref")
                    .then(|| value.as_str()?.strip_prefix(DEFINITIONS))
                    .flatten();
                match named {
                    Some(name) => {
                        if used.insert(name)
                            && let Some(definition) = definitions.get(name)
                        {
                            uses(definition, definitions, used);
                        }
                    }
                    None => uses(value, definitions, used),
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                uses(value, definitions, used);
            }
        }
        _ => {}
    }
}

/// A section the schema does not have; it says which it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoSuchSection {
    pub asked: String,
}

impl fmt::Display for NoSuchSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a configuration has no section '{}'; its sections are {}",
            self.asked,
            sections().join(", ")
        )
    }
}

impl std::error::Error for NoSuchSection {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_carries_the_definitions_it_uses_and_no_others() {
        // `items` uses no definition; `rules` uses some, among them through another definition.
        let items = section("items").unwrap();
        assert!(items.get("$defs").is_none(), "{items:#}");
        assert_eq!(items["$schema"], whole()["$schema"]);
        let rules = section("rules").unwrap();
        let carried = rules["$defs"].as_object().unwrap();
        let mut used = BTreeSet::new();
        let empty = Map::new();
        let definitions = whole()["$defs"].as_object().unwrap_or(&empty);
        uses(&whole()["properties"]["rules"], definitions, &mut used);
        assert_eq!(
            carried.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            used
        );
        assert!(carried.len() < definitions.len());
    }

    /// A reader of one section learns what the schema does not check, as a reader of the whole does.
    #[test]
    fn a_section_says_what_the_whole_says_of_every_section() {
        for name in sections() {
            let section = section(name).unwrap();
            let description = section["description"].as_str().unwrap();
            let own = whole()["properties"][name]["description"].as_str();
            assert!(description.starts_with(own.unwrap_or_default()), "{name}");
            assert!(
                description.ends_with(whole()["description"].as_str().unwrap()),
                "{name}"
            );
            let title = section["title"].as_str().unwrap();
            assert!(
                title.starts_with(whole()["title"].as_str().unwrap()),
                "{name}"
            );
            assert!(title.ends_with(&format!("`{name}`")), "{name}");
        }
    }

    /// A node's answer is the schema with the node's version, whole or by section.
    #[test]
    fn an_answer_names_the_version() {
        let mut whole_answer = answer(None).unwrap();
        let version = whole_answer.as_object_mut().unwrap().remove(VERSION);
        assert_eq!(
            version,
            Some(Value::String(env!("CARGO_PKG_VERSION").into()))
        );
        assert_eq!(&whole_answer, whole());
        let mut rules = answer(Some("rules")).unwrap();
        assert!(rules.as_object_mut().unwrap().remove(VERSION).is_some());
        assert_eq!(rules, section("rules").unwrap());
        assert!(answer(Some("cards")).is_err());
    }

    #[test]
    fn a_section_that_is_not_there_is_refused_with_those_that_are() {
        let refused = section("rule").unwrap_err();
        let said = refused.to_string();
        assert!(said.contains("no section 'rule'"), "{said}");
        for section in ["household", "rules", "rule-templates", "screens"] {
            assert!(said.contains(section), "{said}");
        }
        assert!(section("").is_err());
    }
}
