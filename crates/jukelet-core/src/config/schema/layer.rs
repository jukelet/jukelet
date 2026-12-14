//! The lenient JSON Schema of one document of a layer (ADR 0005, ADR 0044).
//!
//! A document of a layer is merged with the layers below it before the node reads it ([`crate::config::layers`]), so
//! it may say only part of an entity, and it may remove an entity or a field with the marker `{ $remove: true }`.
//! This schema is made from the schema of the effective document by these rules, which are the merge's:
//!
//! - Where the merge goes by key (a section, an entity, a field of a map), every field may be left out, and the value
//!   may be the marker instead. A map there may carry the marker beside other keys, which then replace what is below.
//! - A list is replaced whole, so what is inside a list is written whole, as the schema of the effective document
//!   says, and carries no marker.
//! - The top of a document says its schema and carries no marker.
//!
//! What the schema of the effective document refuses of keys and types it still refuses, so a misspelt key or a value
//! of the wrong type is found in a document of a layer too. What only the merge can show (a field an entity needs that
//! no layer gives, two members of a choice that two layers give) is left to the node.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde_json::{Map, Value, json};

use crate::config::layers::REMOVE;

/// The title of the schema.
const TITLE: &str = "Jukelet configuration document of one layer";

/// What the schema says of itself.
const DESCRIPTION: &str = "One document of a layer of a Jukelet node's configuration, as a person writes it in the \
    folder of the configuration: it is merged with the layers below it before the node reads it, so it may say only \
    part of an entity, and it may remove an entity or a field with `{ $remove: true }`. A map is merged by key, and a \
    list is replaced whole, so what is inside a list is written whole. A misspelt key and a value of the wrong type \
    are refused here as they are by the node; that an entity has what it needs once the layers are merged, the node \
    checks. The rest of what the node checks beyond this schema is what the schema of the whole configuration says \
    it does not check.\n\nThe schema describes the document as YAML 1.2 reads it, as the node does: write times of \
    day in quotes, as `\"20:00\"`.";

/// The name of the definition of the marker alone.
const REMOVAL: &str = "Removal";

/// What the marker is called in the descriptions.
const REMOVAL_DESCRIPTION: &str = "Removes what the layers below have in this place: `{ $remove: true }` alone \
    removes it, and beside other keys of a map, they are all there is in its place.";

/// The prefix of the name of a definition as a document of a layer writes it, in part.
const PARTIAL: &str = "Partial";

/// The keywords whose value is a schema or a list of schemas that apply in the same place as their parent.
const SAME_PLACE: [&str; 3] = ["anyOf", "oneOf", "allOf"];

/// The keywords of a schema that annotate it and do not judge a value; a wrapper keeps them, so that an editor shows
/// them where the field is.
const ANNOTATIONS: [&str; 4] = ["description", "title", "default", "examples"];

/// The JSON Schema, draft 2020-12, of one document of a layer, made from the schema of the effective document.
#[must_use]
pub fn layer_schema() -> Value {
    lenient(super::schema())
}

/// Makes the schema of a document of a layer from that of the effective document.
fn lenient(whole: Value) -> Value {
    let Value::Object(mut root) = whole else {
        unreachable!("the schema of a document is an object");
    };
    let Some(Value::Object(definitions)) = root.remove("$defs") else {
        unreachable!("the schema of a document has definitions");
    };
    let partial = needing_parts(&definitions);
    let lenient = Lenient { partial: &partial };

    let mut out = Map::new();
    for (key, value) in root {
        match key.as_str() {
            "title" => out.insert(key, TITLE.into()),
            "description" => out.insert(key, DESCRIPTION.into()),
            // A section is merged by key; the version of the schema is written whole.
            "properties" => {
                let Value::Object(sections) = value else {
                    unreachable!("the sections are a map");
                };
                let sections = (sections.into_iter())
                    .map(|(name, section)| {
                        let section = match name.as_str() {
                            "schema" => section,
                            _ => removable(lenient.part(&section)),
                        };
                        (name, section)
                    })
                    .collect();
                out.insert(key, Value::Object(sections))
            }
            _ => out.insert(key, value),
        };
    }

    let mut all = definitions.clone();
    for name in &partial {
        let part = lenient.part(&definitions[name.as_str()]);
        let partial_name = format!("{PARTIAL}{name}");
        assert!(
            !definitions.contains_key(&partial_name),
            "a definition is already named {partial_name}"
        );
        all.insert(partial_name, part);
    }
    assert!(
        !definitions.contains_key(REMOVAL),
        "a definition is already named {REMOVAL}"
    );
    all.insert(
        REMOVAL.into(),
        json!({
            "description": REMOVAL_DESCRIPTION,
            "type": "object",
            "properties": { REMOVE: { "const": true } },
            "required": [REMOVE],
            "additionalProperties": false,
        }),
    );
    let mut out = Value::Object(out);
    let used = used(&out, &all);
    all.retain(|name, _| used.contains(name));
    if let Value::Object(map) = &mut out {
        map.insert("$defs".into(), Value::Object(all));
    }
    out
}

/// The definitions whose form in part differs from their whole form: those that have a field or an entry merged by
/// key, or that refer in such a place to one that does. Found as a fixed point, since definitions refer to each other.
fn needing_parts(definitions: &Map<String, Value>) -> BTreeSet<String> {
    let mut partial = BTreeSet::new();
    loop {
        let lenient = Lenient { partial: &partial };
        let more: Vec<String> = (definitions.iter())
            .filter(|(name, _)| !partial.contains(*name))
            .filter(|(_, definition)| lenient.part(definition) != **definition)
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            return partial;
        }
        partial.extend(more);
    }
}

/// How a schema is read where a document of a layer writes it in part.
struct Lenient<'a> {
    /// The definitions that have a form in part, under the name with [`PARTIAL`] in front.
    partial: &'a BTreeSet<String>,
}

impl Lenient<'_> {
    /// The schema of a value that the merge lays over what is below by key: an entity, a field of one, a section.
    /// Every field may be left out, and every value merged by key may be the marker; what is inside a list stays whole.
    fn part(&self, schema: &Value) -> Value {
        let Value::Object(map) = schema else {
            return schema.clone();
        };
        let mut out = Map::new();
        for (key, value) in map {
            match key.as_str() {
                // What the layers below give, the node checks once they are merged.
                "required" | "minProperties" | "maxProperties" => {}
                // Parts of two choices may look alike where none is written whole, so exactly one is no longer
                // asked for where a choice is written in part.
                "oneOf" => {
                    let each = self.each(value);
                    let key = match each == *value {
                        true => "oneOf",
                        false => {
                            assert!(
                                !map.contains_key("anyOf"),
                                "a schema with both oneOf and anyOf"
                            );
                            "anyOf"
                        }
                    };
                    out.insert(key.into(), each);
                }
                _ if SAME_PLACE.contains(&key.as_str()) => {
                    out.insert(key.clone(), self.each(value));
                }
                "$ref" => {
                    let target = value.as_str().unwrap_or_default();
                    let name = target.strip_prefix("#/$defs/").unwrap_or_default();
                    let target = match self.partial.contains(name) {
                        true => Value::String(format!("#/$defs/{PARTIAL}{name}")),
                        false => value.clone(),
                    };
                    out.insert(key.clone(), target);
                }
                "properties" | "patternProperties" => {
                    let Value::Object(fields) = value else {
                        unreachable!("{key} is a map");
                    };
                    let fields = (fields.iter())
                        .map(|(name, field)| (name.clone(), removable(self.part(field))))
                        .collect();
                    out.insert(key.clone(), Value::Object(fields));
                }
                "additionalProperties" if value.is_object() => {
                    out.insert(key.clone(), removable(self.part(value)));
                }
                // `items`, `prefixItems` and `contains` are inside a list, `not` and `propertyNames` judge a value
                // whole, and annotations stay as they are.
                _ => {
                    out.insert(key.clone(), value.clone());
                }
            }
        }
        // A map merged by key may carry the marker beside its other keys.
        let fields = ["properties", "patternProperties", "additionalProperties"];
        let closed = out.get("additionalProperties") != Some(&Value::Bool(true));
        if closed && fields.iter().any(|field| out.contains_key(*field)) {
            let properties = out
                .entry("properties")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(properties) = properties {
                properties.insert(
                    REMOVE.into(),
                    json!({ "const": true, "description": REMOVAL_DESCRIPTION }),
                );
            }
        }
        Value::Object(out)
    }

    /// [`Self::part`] of each of a list of schemas.
    fn each(&self, schemas: &Value) -> Value {
        match schemas {
            Value::Array(schemas) => schemas.iter().map(|schema| self.part(schema)).collect(),
            other => self.part(other),
        }
    }
}

/// A schema that also takes the marker alone, `{ $remove: true }`. Its annotations stay on the outside.
fn removable(schema: Value) -> Value {
    let Value::Object(map) = schema else {
        // `true` takes the marker already, and nothing is written as `false`.
        return schema;
    };
    let (annotations, rest): (Map<String, Value>, Map<String, Value>) =
        (map.into_iter()).partition(|(key, _)| ANNOTATIONS.contains(&key.as_str()));
    if rest.is_empty() {
        // A schema that takes everything takes the marker.
        return Value::Object(annotations);
    }
    let removal = json!({ "$ref": format!("#/$defs/{REMOVAL}") });
    let choices = match rest.get("anyOf") {
        Some(Value::Array(choices)) if rest.len() == 1 => {
            let mut choices = choices.clone();
            choices.push(removal);
            choices
        }
        _ => vec![Value::Object(rest), removal],
    };
    let mut out = annotations;
    out.insert("anyOf".into(), Value::Array(choices));
    Value::Object(out)
}

/// The names of the definitions that a schema refers to, directly or through another.
pub(super) fn used(schema: &Value, definitions: &Map<String, Value>) -> BTreeSet<String> {
    fn walk(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match (key.as_str(), value) {
                        ("$ref", Value::String(target)) => {
                            if let Some(name) = target.strip_prefix("#/$defs/") {
                                found.push(name.to_string());
                            }
                        }
                        _ => walk(value, found),
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|value| walk(value, found)),
            _ => {}
        }
    }
    let mut seen = BTreeSet::new();
    let mut next = Vec::new();
    walk(schema, &mut next);
    while let Some(name) = next.pop() {
        if seen.insert(name.clone())
            && let Some(definition) = definitions.get(&name)
        {
            walk(definition, &mut next);
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(definitions: Value, properties: Value) -> Value {
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "required": ["schema"],
            "properties": properties,
            "additionalProperties": false,
            "$defs": definitions,
        })
    }

    #[test]
    fn a_field_may_be_left_out_or_removed_and_a_list_stays_whole() {
        let schema = lenient(whole(
            json!({
                "Thing": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "The name." },
                        "steps": { "type": "array", "items": { "$ref": "#/$defs/Step" } },
                    },
                    "required": ["name"],
                    "additionalProperties": false,
                },
                "Step": {
                    "type": "object",
                    "properties": { "do": { "type": "string" } },
                    "required": ["do"],
                    "additionalProperties": false,
                },
                "Unused": { "type": "string" },
            }),
            json!({
                "schema": { "const": 1 },
                "things": {
                    "type": "object",
                    "patternProperties": { "^[a-z]+$": { "$ref": "#/$defs/Thing" } },
                    "additionalProperties": false,
                },
            }),
        ));
        let removal = json!({ "$ref": "#/$defs/Removal" });
        assert_eq!(schema["properties"]["schema"], json!({ "const": 1 }));
        assert_eq!(schema["required"], json!(["schema"]));
        let things = &schema["properties"]["things"]["anyOf"];
        assert_eq!(things[1], removal);
        assert_eq!(
            things[0]["patternProperties"]["^[a-z]+$"],
            json!({ "anyOf": [{ "$ref": "#/$defs/PartialThing" }, removal] })
        );
        assert_eq!(things[0]["properties"][REMOVE]["const"], true);
        let thing = &schema["$defs"]["PartialThing"];
        assert!(thing.get("required").is_none());
        assert_eq!(
            thing["properties"]["name"],
            json!({ "description": "The name.", "anyOf": [{ "type": "string" }, removal] })
        );
        // Inside a list, the whole step, with what it needs.
        assert_eq!(
            thing["properties"]["steps"]["anyOf"][0]["items"],
            json!({ "$ref": "#/$defs/Step" })
        );
        assert_eq!(schema["$defs"]["Step"]["required"], json!(["do"]));
        assert!(schema["$defs"].get("PartialStep").is_none());
        // The whole thing is not used, nor what nothing uses.
        assert!(schema["$defs"].get("Thing").is_none());
        assert!(schema["$defs"].get("Unused").is_none());
    }

    #[test]
    fn a_definition_without_a_field_merged_by_key_has_one_form() {
        let schema = lenient(whole(
            json!({
                "Key": { "type": "string", "pattern": "^[a-z]+$" },
                "Choice": { "oneOf": [{ "const": "a" }, { "const": "b" }] },
                "Either": { "oneOf": [
                    { "type": "object", "properties": { "a": { "type": "string" } }, "required": ["a"] },
                    { "type": "object", "properties": { "b": { "type": "string" } }, "required": ["b"] },
                ] },
            }),
            json!({
                "schema": { "const": 1 },
                "keys": { "type": "array", "items": { "$ref": "#/$defs/Key" } },
                "home": { "$ref": "#/$defs/Key" },
                "choice": { "$ref": "#/$defs/Choice" },
                "either": { "$ref": "#/$defs/Either" },
            }),
        ));
        assert_eq!(
            schema["properties"]["home"]["anyOf"][0],
            json!({ "$ref": "#/$defs/Key" })
        );
        assert!(schema["$defs"].get("PartialKey").is_none());
        // A choice of words is read as before; of two objects in part, both may match.
        assert!(schema["$defs"].get("PartialChoice").is_none());
        let either = &schema["$defs"]["PartialEither"];
        assert!(either.get("oneOf").is_none());
        assert!(either["anyOf"][0].get("required").is_none());
    }

    #[test]
    fn a_free_form_map_takes_the_marker_as_it_takes_everything() {
        let schema = lenient(whole(
            json!({}),
            json!({
                "schema": { "const": 1 },
                "settings": { "type": "object", "additionalProperties": true, "description": "Free." },
            }),
        ));
        let settings = &schema["properties"]["settings"];
        assert_eq!(settings["description"], "Free.");
        assert!(settings["anyOf"][0]["properties"].is_null());
    }
}
