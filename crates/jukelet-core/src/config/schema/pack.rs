//! The JSON Schemas of a content pack (F-COL-2, ADR 0005): of its manifest, `pack.yaml`, and of its other documents.
//!
//! A pack's documents are written as a household's, with the differences [`crate::config::pack`] lists that a schema
//! can say: only the sections a pack may have, the keys of its entities without a namespace, and no removal marker.
//! Within a pack an entity is in one document and the pack is read whole, so an entity is written whole, as in the
//! schema of the effective document. What a pack may not do beyond that (an action, a behaviour, a reference outside
//! the pack, a source it does not require) the node checks.

use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{CONFIG_KEY_PATTERN, SLUG_PATTERN};
use schemars::generate::SchemaSettings;
use serde_json::{Map, Value};

use crate::config::pack::{ManifestDocument, NESTED, PERMITTED};

/// The title of the schema of a pack's documents.
const TITLE: &str = "Jukelet content pack document";

/// What the schema of a pack's documents says of itself.
const DESCRIPTION: &str = "A document of a Jukelet content pack, any file of the pack but its manifest `pack.yaml`. \
    It is written as a household's configuration is, with fewer sections, the keys of its entities without a \
    namespace, which the node puts in front of them, and no `$remove`. The documents of a pack add up, and an entity \
    is in one of them, written whole.\n\nThe node checks more than this schema says: what the schema of the whole \
    configuration says it does not check, and what a pack may not do beyond its sections: name what the pack does not \
    define, do an action that reaches beyond what it shows, set a behaviour a pack may not set, or name a plugin its \
    manifest does not require.";

/// The title of the schema of a pack's manifest.
const MANIFEST_TITLE: &str = "Jukelet content pack manifest";

/// What the schema of a pack's manifest says of itself.
const MANIFEST_DESCRIPTION: &str = "The manifest of a Jukelet content pack, `pack.yaml` at the top of the pack's \
    folder: its namespace, name and version, what it needs of the node, and what a household is meant to use of it. \
    The node also checks that a version and the versions of a plugin are written as Cargo writes them, that a name is \
    not empty and that what is listed is listed once.";

/// The JSON Schema, draft 2020-12, of a document of a content pack other than its manifest.
#[must_use]
pub fn pack_schema() -> Value {
    let whole = super::schema();
    let Value::Object(mut root) = whole else {
        unreachable!("the schema of a document is an object");
    };
    root.insert("title".into(), TITLE.into());
    root.insert("description".into(), DESCRIPTION.into());
    let mut definitions = match root.remove("$defs") {
        Some(Value::Object(definitions)) => definitions,
        _ => unreachable!("the schema of a document has definitions"),
    };
    if let Some(Value::Object(sections)) = root.get_mut("properties") {
        sections.retain(|name, _| {
            name == "schema" || PERMITTED.iter().any(|(section, _)| section == name)
        });
        for (section, field) in NESTED {
            // The entities inside an entity of a pack are written without a namespace too.
            let target = (sections.get(section))
                .and_then(|section| {
                    section["patternProperties"][CONFIG_KEY_PATTERN]["$ref"].as_str()
                })
                .and_then(|target| target.strip_prefix("#/$defs/"))
                .map(String::from);
            let inner = target
                .and_then(|name| definitions.get_mut(&name))
                .and_then(|entity| entity.get_mut("properties"))
                .and_then(|fields| fields.get_mut(field));
            without_namespace(
                inner.expect("the entities inside a pack's entity are a map of the schema"),
            );
        }
        sections.values_mut().for_each(without_namespace);
    }
    let mut out = Value::Object(root);
    let used = super::layer::used(&out, &definitions);
    definitions.retain(|name, _| used.contains(name));
    if let Value::Object(root) = &mut out {
        root.insert("$defs".into(), Value::Object(definitions));
    }
    out
}

/// Takes the namespace out of the keys of a map of entities: a key is one word.
fn without_namespace(map: &mut Value) {
    let Some(Value::Object(patterns)) = map.get_mut("patternProperties") else {
        return;
    };
    if let Some(entity) = patterns.remove(CONFIG_KEY_PATTERN) {
        patterns.insert(SLUG_PATTERN.into(), entity);
    }
}

/// The JSON Schema, draft 2020-12, of a content pack's manifest, `pack.yaml`.
#[must_use]
pub fn pack_manifest_schema() -> Value {
    let generator = SchemaSettings::draft2020_12().into_generator();
    let mut schema = generator.into_root_schema_for::<ManifestDocument>();
    schema.insert("title".into(), MANIFEST_TITLE.into());
    schema.insert("description".into(), MANIFEST_DESCRIPTION.into());
    let mut schema = schema.to_value();
    super::without_null_defaults(&mut schema);
    // What a pack provides is of the sections a pack may have.
    let sections: Vec<Value> = PERMITTED
        .iter()
        .map(|(section, _)| (*section).into())
        .collect();
    let provides = &mut schema["properties"]["provides"];
    if let Value::Object(provides) = provides {
        let mut names = Map::new();
        names.insert("enum".into(), Value::Array(sections));
        provides.insert("propertyNames".into(), Value::Object(names));
    }
    schema
}
