//! The layer `managed` on disk: what was changed through the program (ADR 0005).
//!
//! It is one document that the program writes and nobody else needs to. A change is a list of edits to that
//! document. The layers with the edited document are validated as a whole; only if the node then applies the
//! configuration is the document written, whole and in one step, so that a power cut leaves the old one or the
//! new one. A document in the layer `files` is never written.
//!
//! A person may edit the managed document as well; it is watched like the others. What they write there is
//! kept, except comments: the program writes the document from its data.

use super::{Diagnostic, Layer, Layers, Written};
use crate::node::{Node, Plugins};
use jukelet_api::config::{Edit, Effect as Told, Overridden, Override as ToldOverride, Place};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_core::config::SCHEMA;
use jukelet_core::config::layers::{Effect, REMOVE};
use serde_json::{Map, Value};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// What the document starts with, for whoever opens it.
const HEADER: &str = "\
# The managed layer of this Jukelet's configuration (ADR 0005): what was changed through the panel, the API or
# the command line. Jukelet writes this file. It overrides the household's own documents value by value and
# never changes them; `jukelet config diff` lists what it overrides. Comments written here are not kept.
";

/// The managed layer of a node, and the documents below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Managed {
    files: PathBuf,
    path: PathBuf,
}

/// A problem with an edit, which is in no document.
fn refused(message: String) -> Vec<Diagnostic> {
    vec![Diagnostic {
        layer: Some(Layer::Managed),
        file: None,
        position: None,
        path: None,
        message,
    }]
}

impl Managed {
    /// The managed document at `path`, over the layer `files` that [`Layers::read`] reads from `files`.
    pub fn new(files: impl Into<PathBuf>, path: impl Into<PathBuf>) -> Self {
        Managed {
            files: files.into(),
            path: path.into(),
        }
    }

    /// Where the document is; it need not exist yet.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The managed document as it would be after these edits, and the layers with it. Nothing is written and
    /// nothing is validated beyond the edits themselves.
    pub fn edited(&self, edits: &[Edit]) -> Result<(String, Layers), Vec<Diagnostic>> {
        let documents = Layers::find(&self.files, Some(&self.path))?;
        let layers = Layers::load(&documents, None)?;
        let name = self.path.display().to_string();
        let mut document = match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                // A managed document that is broken is not edited over: what it was meant to say is unknown.
                let written = Written {
                    layer: Layer::Managed,
                    name: name.clone(),
                    text,
                };
                written.content().map_err(|diagnostic| vec![diagnostic])?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(error) => {
                return Err(vec![Diagnostic {
                    file: Some(name),
                    ..refused(format!("the file cannot be read: {error}")).remove(0)
                }]);
            }
        };
        for edit in edits {
            edit_document(&mut document, edit).map_err(refused)?;
        }
        document.insert("schema".into(), SCHEMA.into());
        let text = format!("{HEADER}{}", yaml(&document));
        Ok((text.clone(), layers.with(Layer::Managed, name, text)))
    }

    /// Writes the document: beside itself first and then in its place, so that it is never half written.
    pub fn write(&self, text: &str) -> std::io::Result<()> {
        if let Some(folder) = self
            .path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            std::fs::create_dir_all(folder)?;
        }
        let mut beside = self.path.clone().into_os_string();
        beside.push(".new");
        let beside = PathBuf::from(beside);
        let mut file = std::fs::File::create(&beside)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&beside, &self.path)
    }

    /// Makes a change: edits the managed document, validates the configuration that results as a whole, has
    /// the node apply it, and then writes the document. If any of that fails, nothing is changed: not the
    /// node, not the document. Returns the layers as they are now, for whoever watches the files.
    pub fn change(
        &self,
        node: &mut Node,
        plugins: &dyn Plugins,
        edits: &[Edit],
    ) -> Result<Layers, Error> {
        let invalid = |problems: Vec<Diagnostic>| Error {
            kind: ErrorKind::Validation,
            message: lines(problems.iter().map(ToString::to_string)),
            reason: Some("invalid-configuration".into()),
        };
        let (text, layers) = self.edited(edits).map_err(invalid)?;
        let config = layers.config().map_err(invalid)?;
        let before = node.config().clone();
        node.apply(&config, plugins).map_err(|reasons| Error {
            kind: ErrorKind::Unavailable,
            message: lines(reasons.into_iter()),
            reason: Some("not-applied".into()),
        })?;
        if let Err(error) = self.write(&text) {
            // What cannot be kept must not run: after a restart the node would be another one.
            let back = match node.apply(&before, plugins) {
                Ok(_) => "nothing was changed".to_string(),
                Err(reasons) => format!(
                    "and the node could not go back to what it ran: {}",
                    lines(reasons.into_iter())
                ),
            };
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!(
                    "the change cannot be kept in {}: {error}; {back}",
                    self.path.display()
                ),
                reason: Some("not-kept".into()),
            });
        }
        Ok(layers)
    }

    /// What the managed document overrides in the layers below it, as the API tells it.
    pub fn overrides(&self) -> Result<Overridden, Error> {
        let found = Layers::read(&self.files, Some(&self.path))
            .and_then(|layers| layers.overrides())
            .map_err(|problems| Error {
                kind: ErrorKind::Unavailable,
                message: lines(problems.iter().map(ToString::to_string)),
                reason: Some("unreadable-configuration".into()),
            })?;
        let overrides = found.into_iter().map(|found| ToldOverride {
            effect: match found.change.effect() {
                Effect::Adds => Told::Adds,
                Effect::Changes => Told::Changes,
                Effect::Removes => Told::Removes,
                Effect::ChangesNothing => Told::ChangesNothing,
                Effect::RemovesNothing => Told::RemovesNothing,
            },
            path: found.change.keys,
            before: found.change.before,
            after: found.change.after,
            defined: found.below.map(|below| Place {
                layer: below.layer.name().into(),
                document: below.file,
                line: below.position.map(|(line, _)| line),
                column: below.position.map(|(_, column)| column),
            }),
        });
        Ok(Overridden {
            overrides: overrides.collect(),
        })
    }
}

fn lines(lines: impl Iterator<Item = String>) -> String {
    lines.collect::<Vec<_>>().join("\n")
}

/// Makes one edit in the managed document.
fn edit_document(document: &mut Map<String, Value>, edit: &Edit) -> Result<(), String> {
    let (path, value) = match edit {
        Edit::Set { path, value } => (path, Some(value)),
        Edit::Drop { path } => (path, None),
    };
    let Some((last, way)) = path.split_last() else {
        return Err("an edit names a value by the keys that lead to it; it has none".into());
    };
    if path[0] == "schema" || path[0] == REMOVE {
        return Err(format!("'{}' is not for an edit to change", path[0]));
    }
    match value {
        Some(value) => {
            let mut map = document;
            for (depth, key) in way.iter().enumerate() {
                let below = map
                    .entry(key.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                map = below.as_object_mut().ok_or_else(|| {
                    let at = path[..=depth].join(".");
                    format!("the managed layer has a value at '{at}' that is not a map; set that value as a whole")
                })?;
            }
            map.insert(last.clone(), value.clone());
        }
        None => drop_at(document, path),
    }
    Ok(())
}

/// Takes the value at a path out, and with it every map that is empty for it.
fn drop_at(map: &mut Map<String, Value>, path: &[String]) {
    let Some((key, rest)) = path.split_first() else {
        return;
    };
    if rest.is_empty() {
        map.remove(key);
    } else if let Some(Value::Object(below)) = map.get_mut(key) {
        drop_at(below, rest);
        if below.is_empty() {
            map.remove(key);
        }
    }
}

/// A document as YAML: maps in block style, one key a line, and every other value as JSON, which is YAML
/// too. `schema` comes first, as a document starts with it.
fn yaml(document: &Map<String, Value>) -> String {
    let mut text = String::new();
    if let Some(schema) = document.get("schema") {
        let _ = writeln!(text, "schema: {schema}");
    }
    block(document, 0, true, &mut text);
    text
}

fn block(map: &Map<String, Value>, indent: usize, top: bool, text: &mut String) {
    for (key, value) in map {
        if top && key == "schema" {
            continue;
        }
        let _ = write!(text, "{:indent$}{}:", "", key_as_yaml(key));
        match value {
            Value::Object(inner) if !inner.is_empty() => {
                text.push('\n');
                block(inner, indent + 2, false, text);
            }
            other => {
                let _ = writeln!(text, " {other}");
            }
        }
    }
}

/// A key as YAML writes it: plain where that reads as the same text, and quoted as JSON otherwise.
fn key_as_yaml(key: &str) -> String {
    let plain = key.starts_with(|first: char| first.is_ascii_alphabetic())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
        // The words YAML has read as something other than text at one time or another.
        && !["true", "false", "null", "yes", "no", "on", "off", "y", "n"]
            .contains(&key.to_ascii_lowercase().as_str());
    if plain {
        key.into()
    } else {
        Value::String(key.into()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{edit_document, yaml};
    use jukelet_api::config::Edit;
    use serde_json::{Map, Value, json};

    fn set(path: &[&str], value: Value) -> Edit {
        Edit::Set {
            path: path.iter().map(|key| (*key).into()).collect(),
            value,
        }
    }

    fn drop(path: &[&str]) -> Edit {
        Edit::Drop {
            path: path.iter().map(|key| (*key).into()).collect(),
        }
    }

    fn edited(start: Value, edits: &[Edit]) -> Result<Value, String> {
        let mut document = start.as_object().unwrap().clone();
        for edit in edits {
            edit_document(&mut document, edit)?;
        }
        Ok(Value::Object(document))
    }

    #[test]
    fn an_edit_sets_or_drops_one_value() {
        let label = ["screens", "stories", "placements", "sam", "label"];
        let one = edited(json!({}), &[set(&label, json!("Fireman Sam"))]).unwrap();
        assert_eq!(
            one,
            json!({ "screens": { "stories": { "placements": { "sam": { "label": "Fireman Sam" } } } } })
        );
        // A second value beside it, a marker, and a value replaced.
        let more = edited(
            one,
            &[
                set(
                    &["screens", "stories", "placements", "sam", "order"],
                    json!(5),
                ),
                set(&["screens", "music"], json!({ "$remove": true })),
                set(&label, json!("Sam")),
            ],
        )
        .unwrap();
        assert_eq!(
            more,
            json!({ "screens": {
                "music": { "$remove": true },
                "stories": { "placements": { "sam": { "label": "Sam", "order": 5 } } },
            } })
        );
        // Dropping takes the value out and every map that is empty for it; what is not there is left alone.
        let less = edited(
            more,
            &[
                drop(&label),
                drop(&["screens", "stories", "placements", "sam", "order"]),
                drop(&["screens", "gone", "name"]),
                drop(&["profiles"]),
            ],
        )
        .unwrap();
        assert_eq!(less, json!({ "screens": { "music": { "$remove": true } } }));
    }

    #[test]
    fn an_edit_that_cannot_be_made_says_why() {
        let start = json!({ "stations": { "demo": { "brightness": 40 } } });
        assert_eq!(
            edited(start.clone(), &[set(&["stations", "demo", "brightness", "night"], json!(5))]),
            Err("the managed layer has a value at 'stations.demo.brightness' that is not a map; set that \
                 value as a whole"
                .into())
        );
        assert!(
            edited(start.clone(), &[set(&[], json!(1))])
                .unwrap_err()
                .contains("it has none")
        );
        assert!(edited(start.clone(), &[set(&["schema"], json!(2))]).is_err());
        assert!(edited(start, &[drop(&["$remove"])]).is_err());
    }

    /// What is written is read back as the same data by the reader of configuration documents.
    #[test]
    fn the_document_is_written_as_yaml_that_reads_back_the_same() {
        let document = json!({
            "schema": 1,
            "screens": {
                "stories": {
                    "name": "Bajki: \"Strażak Sam\" #1",
                    "placements": {
                        "sam": { "label": "yes", "order": -5, "icon": { "emoji": "🚒" } },
                        "007": { "label": "123" },
                        "empty": {},
                    },
                },
                "music": { "$remove": true },
                "pack/screen": { "name": "No" },
            },
            "sources": { "files": { "settings": {
                "roots": ["/a b", "c: d"], "deep": [{ "x": [1, 2.5, null, true] }], "on": false, "a.b": "é\n\t",
            } } },
        });
        let text = yaml(document.as_object().unwrap());
        assert!(text.starts_with("schema: 1\n"), "{text}");
        assert!(
            text.contains("\n  music:\n    $remove: true\n") || text.contains("\"$remove\": true"),
            "{text}"
        );
        let options = serde_saphyr::options! { strict_booleans: true };
        let read: Map<String, Value> =
            serde_saphyr::from_str_with_options(&text, options).expect(&text);
        assert_eq!(Value::Object(read), document, "{text}");
    }
}
