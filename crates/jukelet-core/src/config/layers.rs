//! The layers of a configuration and their merge (ADR 0005).
//!
//! The truth of a configuration is an ordered set of documents. Each belongs to a [`Layer`]; the **effective**
//! document is what [`merge`] makes of them, and only that is read into the model and validated. A document is
//! plain data here, as it is in the JSON data model: hosts read it from YAML.
//!
//! The rules, from `docs/config-schema.md`:
//!
//! - A map is merged by key, as deep as maps go.
//! - Anything else, a list too, is replaced by the higher layer.
//! - A map that says `$remove: true` removes what lower layers have in its place. What else it says is then
//!   all there is in that place: the marker alone removes, the marker with other keys replaces.
//! - Within one layer the documents add up, and an entity (`screens.stories`) is in one of them only. They
//!   are one layer whatever their order: a marker in one of them removes what lower layers say and nothing
//!   of what another document of its own layer says.
//!
//! Every document says its schema, and the effective document is of the schema this program reads.

use super::SCHEMA;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde_json::{Map, Value};

/// The key that marks a removal.
pub const REMOVE: &str = "$remove";

/// Whose documents these are, from the lowest precedence to the highest. A subscribed remote configuration comes
/// between `Packs` and `Files` when it is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// What the release brings.
    Defaults,
    /// The packs the household imported, each in its namespace. ADR 0005 writes a layer `packs/<namespace>` for each;
    /// their keys cannot meet, as each pack's are in its own namespace, so they are one layer here.
    Packs,
    /// What a person wrote with an editor; the program only reads it.
    Files,
    /// What the panel, MCP, the API and the CLI changed.
    Managed,
}

impl Layer {
    /// The name of the layer, as ADR 0005 writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Layer::Defaults => "defaults",
            Layer::Packs => "packs",
            Layer::Files => "files",
            Layer::Managed => "managed",
        }
    }
}

/// One document of a layer.
#[derive(Debug, Clone, Copy)]
pub struct Sheet<'a> {
    pub layer: Layer,
    /// What the document is called where problems are shown: a file's path.
    pub name: &'a str,
    pub content: &'a Map<String, Value>,
}

/// Something wrong with one document that shows before the documents are read as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misplaced {
    /// The number of the document among those given to [`merge`].
    pub document: usize,
    /// Where, as the keys that lead to the value.
    pub path: String,
    pub message: String,
}

/// The effective document, and where every value of it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub document: Map<String, Value>,
    /// What is wrong with single documents. The effective document is made all the same, so that everything
    /// wrong with a configuration can be shown at once; it must not be applied when this is not empty.
    pub problems: Vec<Misplaced>,
    origins: BTreeMap<String, Origin>,
}

/// Which document says a value. For a map that several documents add to, it is the highest of them: the
/// merged map was valid, or was another's problem, until that document changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    document: usize,
    below: BTreeMap<String, Origin>,
}

impl Origin {
    fn of(document: usize) -> Self {
        Origin {
            document,
            below: BTreeMap::new(),
        }
    }
}

impl Merged {
    /// The number of the document that says the value at a path (`screens.stories.name`), or that says the
    /// nearest value around it; nothing if no document says anything on the way there. For a map it is the
    /// highest document that adds to it.
    #[must_use]
    pub fn origin(&self, path: &str) -> Option<usize> {
        let mut origins = &self.origins;
        let mut found = None;
        let mut rest = path;
        while !rest.is_empty() {
            // A key may have dots of its own, so the longest key that the path goes on with is taken.
            let next = (origins.iter())
                .filter(|(key, _)| {
                    rest.strip_prefix(key.as_str())
                        .is_some_and(|after| after.is_empty() || after.starts_with('.'))
                })
                .max_by_key(|(key, _)| key.len());
            let Some((key, origin)) = next else {
                break;
            };
            found = Some(origin.document);
            origins = &origin.below;
            rest = rest[key.len()..].trim_start_matches('.');
        }
        found
    }
}

/// Merges documents into the effective one. The documents may come in any order: layers are taken from the
/// lowest to the highest, and the order of the documents of one layer changes nothing but which of two
/// documents with the same entity is the one refused.
#[must_use]
pub fn merge(sheets: &[Sheet<'_>]) -> Merged {
    let mut merged = Merged {
        document: Map::new(),
        problems: Vec::new(),
        origins: BTreeMap::new(),
    };
    let mut layers: BTreeMap<Layer, Vec<usize>> = BTreeMap::new();
    for (number, sheet) in sheets.iter().enumerate() {
        layers.entry(sheet.layer).or_default().push(number);
    }

    for (layer, numbers) in layers {
        // What is wrong with a document by itself.
        for &number in &numbers {
            let content = sheets[number].content;
            let mut problem = |path: &str, message: String| {
                merged.problems.push(Misplaced {
                    document: number,
                    path: path.into(),
                    message,
                });
            };
            match content.get("schema") {
                None => problem(
                    "schema",
                    format!("a document says its schema, as in 'schema: {SCHEMA}'"),
                ),
                Some(found) if found.as_u64() != Some(u64::from(SCHEMA)) => problem(
                    "schema",
                    format!("this program reads schema {SCHEMA}, the document says {found}"),
                ),
                Some(_) => {}
            }
            if content.contains_key(REMOVE) {
                problem(
                    REMOVE,
                    format!(
                        "'{REMOVE}' removes one entity or field; a document cannot remove everything"
                    ),
                );
            }
        }

        // The sections of the layer, each with the documents that say it.
        let mut sections: BTreeMap<&str, Vec<(usize, &Value)>> = BTreeMap::new();
        for &number in &numbers {
            for (section, value) in sheets[number].content {
                if section != "schema" && section != REMOVE {
                    sections.entry(section).or_default().push((number, value));
                }
            }
        }
        for (section, said) in sections {
            let also = |first: usize| {
                let (layer, other) = (layer.name(), sheets[first].name);
                format!("this is also in {other}; in the layer '{layer}' it is in one document")
            };
            let (first, value) = said[0];
            if !said.iter().all(|(_, value)| value.is_object()) {
                // Something that is not a map of entities cannot be added up.
                lay_entry(
                    &mut merged.document,
                    &mut merged.origins,
                    (section, value),
                    first,
                    "",
                    &mut merged.problems,
                );
                for &(number, _) in &said[1..] {
                    merged.problems.push(Misplaced {
                        document: number,
                        path: section.into(),
                        message: also(first),
                    });
                }
                continue;
            }

            // A marker in any document of the layer removes the section of the lower layers, once and before
            // any of the layer's own entities are laid.
            let mut removes = false;
            for &(number, value) in &said {
                removes |= marker(value, section, number, &mut merged.problems);
            }
            if removes {
                merged.document.remove(section);
                merged.origins.remove(section);
            }
            let mut entities: BTreeMap<&str, usize> = BTreeMap::new();
            for &(number, value) in &said {
                for (key, entity) in value.as_object().into_iter().flatten() {
                    if key == REMOVE {
                        continue;
                    }
                    let holder = *entities.entry(key).or_insert(number);
                    if holder != number {
                        merged.problems.push(Misplaced {
                            document: number,
                            path: format!("{section}.{key}"),
                            message: also(holder),
                        });
                        continue;
                    }
                    let below = merged
                        .document
                        .entry(section)
                        .or_insert_with(|| Value::Object(Map::new()));
                    if !below.is_object() {
                        *below = Value::Object(Map::new());
                        merged.origins.remove(section);
                    }
                    let origin = (merged.origins.entry(section.into()))
                        .or_insert_with(|| Origin::of(number));
                    origin.document = number;
                    if let Value::Object(below) = below {
                        lay_entry(
                            below,
                            &mut origin.below,
                            (key, entity),
                            number,
                            section,
                            &mut merged.problems,
                        );
                    }
                }
            }
            if entities.is_empty() && !removes {
                // A section that is written and has nothing in it: `screens: {}`.
                let below =
                    (merged.document.entry(section)).or_insert_with(|| Value::Object(Map::new()));
                if !below.is_object() {
                    *below = Value::Object(Map::new());
                }
                (merged.origins.entry(section.into())).or_insert_with(|| Origin::of(first));
            }
        }
    }
    // Every document is of the schema this program reads, or said otherwise and is refused for it.
    merged.document.insert("schema".into(), SCHEMA.into());
    merged
}

/// Whether a map says that it removes what lower layers have in its place. A marker written with anything but
/// `true` is a problem and removes nothing.
fn marker(value: &Value, path: &str, document: usize, problems: &mut Vec<Misplaced>) -> bool {
    match value.get(REMOVE) {
        None => false,
        Some(Value::Bool(true)) => true,
        Some(other) => {
            problems.push(Misplaced {
                document,
                path: format!("{path}.{REMOVE}"),
                message: format!(
                    "'{REMOVE}' is written with 'true' and nothing else; found {other}"
                ),
            });
            false
        }
    }
}

/// Lays one entry of a map of a higher document over what is there.
fn lay_entry(
    target: &mut Map<String, Value>,
    origins: &mut BTreeMap<String, Origin>,
    (key, value): (&str, &Value),
    document: usize,
    path: &str,
    problems: &mut Vec<Misplaced>,
) {
    let at = if path.is_empty() {
        key.into()
    } else {
        format!("{path}.{key}")
    };
    let Value::Object(map) = value else {
        let mut value = value.clone();
        markers_in_a_list(&mut value, &at, document, problems);
        target.insert(key.into(), value);
        origins.insert(key.into(), Origin::of(document));
        return;
    };
    if marker(value, &at, document, problems) {
        target.remove(key);
        origins.remove(key);
        if map.len() == 1 {
            return;
        }
    }
    let below = target.entry(key).or_insert(Value::Null);
    if !below.is_object() {
        // Nothing was there, or something that is not a map: this document says all of it.
        *below = Value::Object(Map::new());
        origins.remove(key);
    }
    let origin = (origins.entry(key.into())).or_insert_with(|| Origin::of(document));
    origin.document = document;
    if let Value::Object(below) = below {
        for (key, value) in map {
            // The marker of this map was dealt with above.
            if key != REMOVE {
                lay_entry(
                    below,
                    &mut origin.below,
                    (key, value),
                    document,
                    &at,
                    problems,
                );
            }
        }
    }
}

/// A list is replaced as a whole, so a removal marker inside one would remove nothing. It is a problem, and it
/// is taken out, so that the model is not also given a key it does not know.
fn markers_in_a_list(
    value: &mut Value,
    path: &str,
    document: usize,
    problems: &mut Vec<Misplaced>,
) {
    match value {
        Value::Array(elements) => {
            for (number, element) in elements.iter_mut().enumerate() {
                markers_in_a_list(element, &format!("{path}.{number}"), document, problems);
            }
        }
        Value::Object(map) => {
            if map.remove(REMOVE).is_some() {
                problems.push(Misplaced {
                    document,
                    path: path.into(),
                    message: format!(
                        "a list is replaced as a whole; '{REMOVE}' cannot remove anything inside one"
                    ),
                });
            }
            for (key, element) in map {
                markers_in_a_list(element, &format!("{path}.{key}"), document, problems);
            }
        }
        _ => {}
    }
}

/// What one document of a higher layer says about one value of the layers below it.
#[derive(Debug, Clone, PartialEq)]
pub struct Override {
    /// The keys that lead to the value.
    pub keys: Vec<String>,
    /// The keys joined with dots, as a path is written everywhere in the configuration. Keys of entities have
    /// no dots; keys inside the free-form settings of a plugin may, and two such values then share a path.
    pub path: String,
    /// What the layers below have there; nothing if they have nothing.
    pub before: Option<Value>,
    /// What the document puts there; nothing if it removes what is there.
    pub after: Option<Value>,
}

/// What an override does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// There was nothing below.
    Adds,
    Changes,
    Removes,
    /// The document says what the layers below say already.
    ChangesNothing,
    /// The document removes what is not there: the layer below may have changed since.
    RemovesNothing,
}

impl Override {
    #[must_use]
    pub fn effect(&self) -> Effect {
        match (&self.before, &self.after) {
            (None, Some(_)) => Effect::Adds,
            (Some(before), Some(after)) if before == after => Effect::ChangesNothing,
            (Some(_), Some(_)) => Effect::Changes,
            (Some(_), None) => Effect::Removes,
            (None, None) => Effect::RemovesNothing,
        }
    }
}

/// Lists what a document says against the merge of the layers below it, value by value, in the order of the
/// document's keys: where maps merge, each value inside them is its own override. The document's `schema` is
/// not one. A map with a removal marker is the removal of what is below and, if it has other keys, what it
/// then adds.
#[must_use]
pub fn overrides(below: &Map<String, Value>, document: &Map<String, Value>) -> Vec<Override> {
    let mut found = Vec::new();
    for (key, value) in document {
        if key != "schema" && key != REMOVE {
            compare(below.get(key), value, alloc::vec![key.clone()], &mut found);
        }
    }
    found
}

fn compare(below: Option<&Value>, value: &Value, keys: Vec<String>, found: &mut Vec<Override>) {
    let listed = |keys: Vec<String>, before: Option<&Value>, after: Option<Value>| Override {
        path: keys.join("."),
        keys,
        before: before.cloned(),
        after,
    };
    let Value::Object(map) = value else {
        return found.push(listed(keys, below, Some(value.clone())));
    };
    let removes = map.get(REMOVE) == Some(&Value::Bool(true));
    let inside = || map.iter().filter(|(key, _)| *key != REMOVE);
    let below = match below {
        _ if removes => {
            found.push(listed(keys.clone(), below, None));
            None
        }
        // A map takes the place of something that is no map.
        Some(other) if !other.is_object() => {
            let map = inside().map(|(key, value)| (key.clone(), value.clone()));
            return found.push(listed(
                keys,
                Some(other),
                Some(Value::Object(map.collect())),
            ));
        }
        below => below,
    };
    if removes && inside().next().is_none() {
        // The marker alone: the merge puts nothing in the place of what it removes.
        return;
    }
    let first = found.len();
    for (key, value) in inside() {
        let under = below.and_then(|below| below.get(key));
        let mut deeper = keys.clone();
        deeper.push(key.clone());
        compare(under, value, deeper, found);
    }
    // Where nothing is below, the merge makes a map for what the document says inside it. If nothing inside
    // puts a value there, because the map is empty or only removes what is not there, the map is what the
    // document adds: an entity with nothing in it, which a node may refuse.
    if below.is_none() && found[first..].iter().all(|inner| inner.after.is_none()) {
        found.insert(first, listed(keys, None, Some(Value::Object(Map::new()))));
    }
}
