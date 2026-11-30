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
//! - Within one layer the documents add up, and an entity (`screens.stories`) is in one of them only.
//!
//! Every document says its schema, and the effective document is of the schema this program reads.

use super::SCHEMA;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use serde_json::{Map, Value};

/// The key that marks a removal.
pub const REMOVE: &str = "$remove";

/// Whose documents these are, from the lowest precedence to the highest. Packs and a subscribed remote
/// configuration come between `Defaults` and `Files` when they are built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// What the release brings.
    Defaults,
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

/// Which document says a value. For a map that several documents add to, it is the lowest of them: the one
/// that defines the entity.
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
    /// nearest value around it; nothing if no document says anything on the way there.
    ///
    /// A path is cut at its dots, so a key that has a dot in it is found only as far as the map it is in.
    #[must_use]
    pub fn origin(&self, path: &str) -> Option<usize> {
        let mut origins = &self.origins;
        let mut found = None;
        for name in path.split('.') {
            let Some(origin) = origins.get(name) else {
                break;
            };
            found = Some(origin.document);
            origins = &origin.below;
        }
        found
    }
}

/// Merges documents into the effective one. The documents may come in any order: layers are taken from the
/// lowest to the highest, and the documents of one layer in the order given.
#[must_use]
pub fn merge(sheets: &[Sheet<'_>]) -> Merged {
    let mut merged = Merged {
        document: Map::new(),
        problems: Vec::new(),
        origins: BTreeMap::new(),
    };
    let mut order: Vec<usize> = (0..sheets.len()).collect();
    order.sort_by_key(|number| sheets[*number].layer);
    // Which document of a layer has an entity, to find one that is in two.
    let mut entities: BTreeMap<(Layer, &str, &str), usize> = BTreeMap::new();

    for number in order {
        let sheet = &sheets[number];
        let mut problem = |path: String, message: String| {
            merged.problems.push(Misplaced {
                document: number,
                path,
                message,
            });
        };

        match sheet.content.get("schema") {
            None => problem(
                "schema".into(),
                format!("a document says its schema, as in 'schema: {SCHEMA}'"),
            ),
            Some(found) if found.as_u64() != Some(u64::from(SCHEMA)) => problem(
                "schema".into(),
                format!("this program reads schema {SCHEMA}, the document says {found}"),
            ),
            Some(_) => {}
        }
        if sheet.content.contains_key(REMOVE) {
            problem(
                REMOVE.into(),
                format!(
                    "'{REMOVE}' removes one entity or field; a document cannot remove everything"
                ),
            );
        }
        for (section, entries) in sheet.content {
            let Value::Object(entries) = entries else {
                continue;
            };
            for key in entries.keys().filter(|key| *key != REMOVE) {
                let first = entities
                    .entry((sheet.layer, section, key))
                    .or_insert(number);
                if *first != number {
                    let (layer, other) = (sheet.layer.name(), sheets[*first].name);
                    problem(
                        format!("{section}.{key}"),
                        format!(
                            "this is also in {other}; in the layer '{layer}' an entity is in one document"
                        ),
                    );
                }
            }
        }

        lay(
            &mut merged.document,
            &mut merged.origins,
            sheet.content,
            number,
            "",
            &mut merged.problems,
        );
    }
    // Every document is of the schema this program reads, or said otherwise and is refused for it.
    merged.document.insert("schema".into(), SCHEMA.into());
    merged
}

/// Lays a map of a higher document over what is there.
fn lay(
    target: &mut Map<String, Value>,
    origins: &mut BTreeMap<String, Origin>,
    from: &Map<String, Value>,
    document: usize,
    path: &str,
    problems: &mut Vec<Misplaced>,
) {
    for (key, value) in from {
        if key == REMOVE {
            // The map that holds the marker was dealt with one level up.
            continue;
        }
        let at = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let Value::Object(map) = value else {
            markers_in_a_list(value, &at, document, problems);
            target.insert(key.clone(), value.clone());
            origins.insert(key.clone(), Origin::of(document));
            continue;
        };
        match map.get(REMOVE) {
            None => {}
            Some(Value::Bool(true)) => {
                target.remove(key);
                origins.remove(key);
                if map.len() == 1 {
                    continue;
                }
            }
            Some(other) => problems.push(Misplaced {
                document,
                path: format!("{at}.{REMOVE}"),
                message: format!(
                    "'{REMOVE}' is written with 'true' and nothing else; found {other}"
                ),
            }),
        }
        let below = target.entry(key.clone()).or_insert(Value::Null);
        if !below.is_object() {
            // Nothing was there, or something that is not a map: this document says all of it.
            *below = Value::Object(Map::new());
            origins.insert(key.clone(), Origin::of(document));
        }
        let origin = origins
            .entry(key.clone())
            .or_insert_with(|| Origin::of(document));
        if let Value::Object(below) = below {
            lay(below, &mut origin.below, map, document, &at, problems);
        }
    }
}

/// A list is replaced as a whole, so a removal marker inside one would remove nothing.
fn markers_in_a_list(value: &Value, path: &str, document: usize, problems: &mut Vec<Misplaced>) {
    match value {
        Value::Array(elements) => {
            for (number, element) in elements.iter().enumerate() {
                markers_in_a_list(element, &format!("{path}.{number}"), document, problems);
            }
        }
        Value::Object(map) => {
            if map.contains_key(REMOVE) {
                problems.push(Misplaced {
                    document,
                    path: path.to_string(),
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
