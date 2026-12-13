//! Edits the household's configuration documents in place (ADR 0044).
//!
//! The documents are YAML that a person may have written: an edit changes the text of the one value it names and
//! leaves every other line, comment and blank line as it was. A value is changed in the document that says it; an
//! entity that no document of the household's has yet goes into the document that holds the other entities of its
//! section, if there is exactly one such document, and otherwise into `<section>.yaml` at the top of the folder of
//! the configuration, made if it is missing. A configuration that is one file takes everything.
//!
//! This module knows text and paths only: it neither reads nor writes files, and does not validate the configuration
//! that results.

use jukelet_api::config::Edit;
use jukelet_core::config::SCHEMA;
use jukelet_core::config::layers::REMOVE;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use yaml_edit::{Document, Mapping, YamlNode};

/// The household's documents as text, by their paths, and where a new document goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documents {
    /// The folder of the configuration, where a new document is made; nothing for a configuration of one file.
    folder: Option<PathBuf>,
    texts: BTreeMap<PathBuf, String>,
}

impl Documents {
    /// The documents of a configuration that is the folder `folder`, or one file if `folder` is nothing.
    #[must_use]
    pub fn new(folder: Option<PathBuf>, texts: BTreeMap<PathBuf, String>) -> Self {
        Documents { folder, texts }
    }

    /// The documents as they are now, by their paths.
    #[must_use]
    pub fn texts(&self) -> &BTreeMap<PathBuf, String> {
        &self.texts
    }

    /// Makes the edits, in their order. `below` is what the packs and the defaults say, merged: a removal of what only
    /// they say is written as the removal marker of ADR 0005. Nothing is changed if one edit cannot be made.
    pub fn edit(&mut self, edits: &[Edit], below: &Map<String, Value>) -> Result<(), String> {
        let mut parsed: BTreeMap<PathBuf, Document> = BTreeMap::new();
        // Each document as the parser writes it before the edits, so that one the edits left alone is kept as it is
        // written, byte for byte, whatever the parser would make of it.
        let mut before: BTreeMap<PathBuf, String> = BTreeMap::new();
        for (path, text) in &self.texts {
            let document = Document::from_str(text)
                .map_err(|error| format!("{} cannot be edited: {error}", path.display()))?;
            before.insert(path.clone(), document.to_string());
            parsed.insert(path.clone(), document);
        }
        for edit in edits {
            self.edit_one(&mut parsed, edit, below)?;
        }
        for (path, document) in parsed {
            let mut text = document.to_string();
            if before.get(&path) == Some(&text) {
                continue;
            }
            if !text.ends_with('\n') {
                text.push('\n');
            }
            self.texts.insert(path, text);
        }
        Ok(())
    }

    fn edit_one(
        &self,
        parsed: &mut BTreeMap<PathBuf, Document>,
        edit: &Edit,
        below: &Map<String, Value>,
    ) -> Result<(), String> {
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
        let holder = holder(parsed, path)?;
        // A removal of what the household's documents say alone takes it out of them; what the packs or the defaults
        // say as well is removed with the marker.
        let removal = value.filter(|value| is_marker(value));
        if value.is_none() || (removal.is_some() && !says(below, path)) {
            if let Some(holder) = holder {
                let document = &parsed[&holder];
                if let Some(map) = walk(document, way, false)? {
                    map.remove(last.as_str());
                }
            }
            return Ok(());
        }
        let value = value.expect("a set has a value");
        let holder = match holder {
            Some(holder) => holder,
            None => self.place_of_new(parsed, &path[0]),
        };
        if !parsed.contains_key(&holder) {
            let document = Document::from_str(&format!("schema: {SCHEMA}\n"))
                .map_err(|error| format!("a new document cannot be made: {error}"))?;
            parsed.insert(holder.clone(), document);
        }
        let document = &parsed[&holder];
        let map = walk(document, way, true)?.expect("a walk that makes maps finds one");
        put(&map, last, value)
    }

    /// The document that something new of the section `section` goes into.
    fn place_of_new(&self, parsed: &BTreeMap<PathBuf, Document>, section: &str) -> PathBuf {
        let Some(folder) = &self.folder else {
            return (parsed.keys().next().cloned())
                .unwrap_or_else(|| PathBuf::from("jukelet.yaml"));
        };
        let holding: Vec<&PathBuf> = (parsed.iter())
            .filter(|(_, document)| root(document).is_some_and(|map| map.contains_key(section)))
            .map(|(path, _)| path)
            .collect();
        match holding.as_slice() {
            [one] => (*one).clone(),
            _ => folder.join(format!("{section}.yaml")),
        }
    }
}

/// The document that says the value at `path`, or the entity it is part of: a section's entity (`screens.stories`) is
/// in one document of the household's. Nothing if no document says it.
fn holder(
    parsed: &BTreeMap<PathBuf, Document>,
    path: &[String],
) -> Result<Option<PathBuf>, String> {
    let found: Vec<&PathBuf> = (parsed.iter())
        .filter(|(_, document)| {
            let Some(section) = root(document).and_then(|map| map.get(path[0].as_str())) else {
                return false;
            };
            match path.get(1) {
                None => true,
                Some(entity) => {
                    (section.as_mapping()).is_some_and(|map| map.contains_key(entity.as_str()))
                }
            }
        })
        .map(|(path, _)| path)
        .collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some((*one).clone())),
        // Only a whole section can be in several documents: each holds some of its entities.
        _ => Err(format!(
            "'{}' is written in several documents; edit its entities one by one",
            path[0]
        )),
    }
}

fn root(document: &Document) -> Option<Mapping> {
    document.as_mapping()
}

/// The map that the keys `way` lead to in a document. With `make`, the maps on the way that are missing are made; a
/// value on the way that is not a map is an error then, as an edit inside it cannot be made.
fn walk(document: &Document, way: &[String], make: bool) -> Result<Option<Mapping>, String> {
    let Some(mut map) = root(document) else {
        return Err("the document is not a map of sections".into());
    };
    for (depth, key) in way.iter().enumerate() {
        match map.get(key.as_str()) {
            Some(node) => match node.as_mapping() {
                Some(below) => map = below.clone(),
                None if make => {
                    let at = way[..=depth].join(".");
                    return Err(format!(
                        "the configuration has a value at '{at}' that is not a map; set that value as a whole"
                    ));
                }
                None => return Ok(None),
            },
            None if make => {
                map.set(key.as_str(), Mapping::new());
                map = map
                    .get_mapping(key.as_str())
                    .expect("the map was just made");
            }
            None => return Ok(None),
        }
    }
    Ok(Some(map))
}

/// Puts a value at a key of a map. A map over a map is put key by key, and the keys it does not have are taken out,
/// so that what is said of the keys it keeps stays as written, with its comments.
fn put(map: &Mapping, key: &str, value: &Value) -> Result<(), String> {
    match value {
        Value::Object(inner) if !inner.is_empty() && !inner.contains_key(REMOVE) => {
            let existing = map
                .get(key)
                .and_then(|node| node.as_mapping().cloned())
                .filter(|existing| !existing.is_flow_style());
            let target = match existing {
                Some(existing) => existing,
                None => {
                    map.set(key, Mapping::new());
                    map.get_mapping(key).expect("the map was just made")
                }
            };
            let gone: Vec<String> = (target.keys())
                .filter_map(|node| node.as_scalar().map(|scalar| scalar.as_string()))
                .filter(|existing| !inner.contains_key(existing))
                .collect();
            for existing in gone {
                target.remove(existing.as_str());
            }
            for (inner_key, inner_value) in inner {
                put(&target, inner_key, inner_value)?;
            }
            Ok(())
        }
        other => {
            map.set(key, node(other)?);
            Ok(())
        }
    }
}

/// A value that is no map of keys, or a map with the removal marker, as a node of YAML: a text plain where it reads as
/// the same text, and everything else as JSON, which is YAML too.
fn node(value: &Value) -> Result<YamlNode, String> {
    let text = match value {
        Value::String(text) if reads_plain(text) => text.clone(),
        other => other.to_string(),
    };
    let document = Document::from_str(&format!("value: {text}\n"))
        .map_err(|error| format!("the value cannot be written: {error}"))?;
    (root(&document).and_then(|map| map.get("value")))
        .ok_or_else(|| "the value cannot be written".into())
}

/// Whether a text reads back as the same text when it is written plain.
fn reads_plain(text: &str) -> bool {
    if text.is_empty() || text.trim() != text || text.contains('\n') || text.contains('#') {
        return false;
    }
    let options = serde_saphyr::options! { strict_booleans: true };
    let read = serde_saphyr::from_str_with_options::<Value>(&format!("value: {text}\n"), options);
    matches!(read, Ok(Value::Object(map)) if map.get("value") == Some(&Value::String(text.into())))
}

fn is_marker(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|map| map.len() == 1 && map.get(REMOVE) == Some(&Value::Bool(true)))
}

/// Whether the merged document says anything at a path.
fn says(document: &Map<String, Value>, path: &[String]) -> bool {
    let mut at = document;
    for (depth, key) in path.iter().enumerate() {
        match at.get(key) {
            None => return false,
            Some(_) if depth + 1 == path.len() => return true,
            Some(Value::Object(below)) => at = below,
            Some(_) => return false,
        }
    }
    false
}

/// The path of a document relative to the folder of the configuration, as the history writes it.
#[must_use]
pub fn relative(folder: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(folder)
        .map_or_else(|_| path.to_path_buf(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::Documents;
    use jukelet_api::config::Edit;
    use serde_json::{Map, Value, json};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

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

    fn read(text: &str) -> Value {
        let options = serde_saphyr::options! { strict_booleans: true };
        serde_saphyr::from_str_with_options(text, options).expect(text)
    }

    fn folder(documents: &[(&str, &str)]) -> Documents {
        let texts = (documents.iter())
            .map(|(name, text)| (PathBuf::from("/home").join(name), (*text).to_string()))
            .collect();
        Documents::new(Some(PathBuf::from("/home")), texts)
    }

    fn text<'a>(documents: &'a Documents, name: &str) -> &'a str {
        &documents.texts()[&PathBuf::from("/home").join(name)]
    }

    const STORIES: &str = "\
schema: 1
# Bedtime stories, three a day.
screens:
  stories:
    name: Bajki   # shown on the deck
    placements:
      sam:
        order: 1
        label: Sam
      # the dragon is a favourite
      dragon:
        order: 2
";

    #[test]
    fn an_edit_changes_its_value_and_keeps_every_other_line() {
        let mut documents = folder(&[("screens.yaml", STORIES)]);
        documents
            .edit(
                &[
                    set(&["screens", "stories", "name"], json!("Bajki na dobranoc")),
                    set(
                        &["screens", "stories", "placements", "dragon", "order"],
                        json!(0),
                    ),
                    drop(&["screens", "stories", "placements", "sam"]),
                ],
                &Map::new(),
            )
            .unwrap();
        assert_eq!(
            text(&documents, "screens.yaml"),
            "\
schema: 1
# Bedtime stories, three a day.
screens:
  stories:
    name: Bajki na dobranoc   # shown on the deck
    placements:
      # the dragon is a favourite
      dragon:
        order: 0
"
        );
    }

    #[test]
    fn a_map_is_put_key_by_key() {
        let mut documents = folder(&[("screens.yaml", STORIES)]);
        let sam = ["screens", "stories", "placements", "sam"];
        documents
            .edit(
                &[set(&sam, json!({ "order": 5, "icon": { "emoji": "🚒" } }))],
                &Map::new(),
            )
            .unwrap();
        let read = read(text(&documents, "screens.yaml"));
        assert_eq!(
            read["screens"]["stories"]["placements"]["sam"],
            json!({ "order": 5, "icon": { "emoji": "🚒" } })
        );
        assert!(text(&documents, "screens.yaml").contains("# the dragon is a favourite"));
    }

    #[test]
    fn something_new_goes_where_its_section_is_or_into_a_document_of_its_own() {
        let mut documents = folder(&[
            ("screens.yaml", STORIES),
            ("profiles.yaml", "schema: 1\nprofiles: {}\n"),
        ]);
        documents
            .edit(
                &[
                    set(&["screens", "radio"], json!({ "name": "Radio" })),
                    set(&["profiles", "kid", "name"], json!("Kid")),
                    set(&["rules", "bedtime"], json!({ "template": "quiet-hours" })),
                ],
                &Map::new(),
            )
            .unwrap();
        assert_eq!(
            read(text(&documents, "screens.yaml"))["screens"]["radio"],
            json!({ "name": "Radio" })
        );
        assert_eq!(
            read(text(&documents, "profiles.yaml"))["profiles"]["kid"],
            json!({ "name": "Kid" })
        );
        assert_eq!(
            read(text(&documents, "rules.yaml")),
            json!({ "schema": 1, "rules": { "bedtime": { "template": "quiet-hours" } } })
        );
    }

    #[test]
    fn a_removal_of_what_the_packs_say_is_written_as_the_marker() {
        let mut documents = folder(&[("screens.yaml", STORIES)]);
        let below = json!({ "screens": { "tales/stories": { "name": "Tales" } } });
        documents
            .edit(
                &[
                    set(&["screens", "tales/stories"], json!({ "$remove": true })),
                    set(&["screens", "stories"], json!({ "$remove": true })),
                ],
                below.as_object().unwrap(),
            )
            .unwrap();
        assert_eq!(
            read(text(&documents, "screens.yaml"))["screens"],
            json!({ "tales/stories": { "$remove": true } })
        );
    }

    #[test]
    fn values_are_written_so_that_they_read_back_the_same() {
        let mut documents = folder(&[("screens.yaml", STORIES)]);
        let values = json!({
            "a": "Bajki: \"Strażak Sam\" #1",
            "b": "yes",
            "c": "123",
            "d": -5,
            "e": [1, 2.5, null, true, "a b"],
            "f": {},
            "g": "é",
            "h": " space",
        });
        let edits: Vec<Edit> = (values.as_object().unwrap().iter())
            .map(|(key, value)| set(&["screens", "stories", "x", key], value.clone()))
            .collect();
        documents.edit(&edits, &Map::new()).unwrap();
        assert_eq!(
            read(text(&documents, "screens.yaml"))["screens"]["stories"]["x"],
            values
        );
    }

    #[test]
    fn an_edit_that_cannot_be_made_changes_nothing() {
        let mut documents = folder(&[("screens.yaml", STORIES)]);
        let before = documents.clone();
        let refused = documents.edit(
            &[
                set(&["screens", "stories", "name"], json!("Changed")),
                set(&["screens", "stories", "name", "deeper"], json!(1)),
            ],
            &Map::new(),
        );
        assert!(refused.unwrap_err().contains("is not a map"));
        assert_eq!(documents, before);
        assert!(
            documents
                .edit(&[set(&["schema"], json!(2))], &Map::new())
                .is_err()
        );
        assert!(documents.edit(&[set(&[], json!(2))], &Map::new()).is_err());
    }

    #[test]
    fn a_configuration_of_one_file_takes_everything() {
        let texts = BTreeMap::from([(PathBuf::from("/home.yaml"), STORIES.to_string())]);
        let mut documents = Documents::new(None, texts);
        documents
            .edit(
                &[set(&["rules", "bedtime", "template"], json!("quiet-hours"))],
                &Map::new(),
            )
            .unwrap();
        assert_eq!(documents.texts().len(), 1);
        assert_eq!(
            read(&documents.texts()[&PathBuf::from("/home.yaml")])["rules"],
            json!({ "bedtime": { "template": "quiet-hours" } })
        );
    }

    /// A document the edits do not touch stays as it is written, byte for byte, without a newline at its end too.
    #[test]
    fn a_document_an_edit_does_not_touch_stays_as_written() {
        let profiles = "schema: 1\nprofiles:\n  family:   { name: Family, home: stories }";
        let mut documents = folder(&[("screens.yaml", STORIES), ("profiles.yaml", profiles)]);
        documents
            .edit(
                &[set(&["screens", "stories", "name"], json!("Tales"))],
                &Map::new(),
            )
            .unwrap();
        assert_eq!(text(&documents, "profiles.yaml"), profiles);
        assert!(text(&documents, "screens.yaml").contains("Tales"));
    }
}
