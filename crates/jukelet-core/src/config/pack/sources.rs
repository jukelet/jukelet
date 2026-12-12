//! The sources a pack plays from (F-COL-3): a pack names the plugin, and the household's source of it plays.
//!
//! An item or a container at a source is written `{ source, path }` or `{ source, uri }`, and in a pack its `source`
//! is the id of a plugin the manifest requires, as `podcasts`: the sources are the household's, and their keys are its
//! own. The node puts the key of one of the household's sources of that plugin in its place ([`bind`]) when it reads
//! the pack as a layer. That is all of a source a pack reaches: the items and the containers it writes, which may be
//! any folder of the source but neither the whole of it nor a shelf of an account's library ([`too_wide`]). A source's
//! tree is the household's library, its folders or the playlists of its account, so a pack explores only its own trees
//! and a pack's tree lists no node of a source's ([`super::gather`] refuses its `from`).
//!
//! A pack checked on its own has no sources: each plugin it requires stands for one of the household's while it is
//! checked, under a key that no `explore` of the pack can name ([`stand_in`]).

use super::super::templates;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use serde_json::{Map, Value};

/// The namespace of the key of a source that stands for the household's source of a plugin while a pack is checked
/// on its own: a pack's `explore` names the source of a node by its first word, which is never a key with a
/// namespace, so it reaches no stand-in.
const STAND_IN: &str = "plugin";

/// The key of the source that stands for the household's source of `plugin` while a pack is checked on its own.
pub(super) fn stand_in(plugin: &str) -> String {
    format!("{STAND_IN}/{plugin}")
}

/// Calls `visit` with the `source` of each item and container at a source written in `value`, and the path to it,
/// where `value` is at `path`: a map with a text `source` beside a `path` or a `uri`. A hole (`$name`) is passed over.
pub(super) fn each(value: &mut Value, path: &str, visit: &mut impl FnMut(&mut String, String)) {
    let inner = |key: &str| match path {
        "" => String::from(key),
        path => format!("{path}.{key}"),
    };
    match value {
        Value::Object(map) => {
            if source_of(map).is_some()
                && let Some(Value::String(source)) = map.get_mut("source")
            {
                visit(source, inner("source"));
            }
            for (key, value) in map.iter_mut() {
                each(value, &inner(key), visit);
            }
        }
        Value::Array(values) => {
            for (number, value) in values.iter_mut().enumerate() {
                each(value, &inner(&format!("{number}")), visit);
            }
        }
        _ => {}
    }
}

/// The plugins that the items and the containers of a pack's document name in their `source`, as written, each with
/// the `path` or the `uri` of each: what the pack names at the household's source of the plugin. A hole (`$name`) in
/// either is passed over, as the household fills it in the rule it makes.
#[must_use]
pub fn named(document: &Map<String, Value>) -> BTreeMap<String, BTreeSet<String>> {
    fn walk(value: &Value, named: &mut BTreeMap<String, BTreeSet<String>>) {
        match value {
            Value::Object(map) => {
                if let Some(source) = source_of(map) {
                    let names = named.entry(source.into()).or_default();
                    for field in ["path", "uri"] {
                        if let Some(name) = map.get(field).and_then(Value::as_str)
                            && templates::hole(name).is_none()
                        {
                            names.insert(name.into());
                        }
                    }
                }
                map.values().for_each(|value| walk(value, named));
            }
            Value::Array(values) => values.iter().for_each(|value| walk(value, named)),
            _ => {}
        }
    }
    let mut named = BTreeMap::new();
    document.values().for_each(|value| walk(value, &mut named));
    named
}

/// The `source` of a map that is an item or a container at a source: a text, no hole, beside a `path` or a `uri`.
fn source_of(map: &Map<String, Value>) -> Option<&str> {
    let at_source = map.contains_key("path") || map.contains_key("uri");
    let source = map.get("source").and_then(Value::as_str)?;
    (at_source && templates::hole(source).is_none()).then_some(source)
}

/// Refuses the items and the containers at a source in `value`, written at `path`, whose `path` or `uri` reaches more
/// than a pack may name of the household's source: the whole source ([`is_whole`]), which is the household's library,
/// or a shelf of an account's library ([`is_shelf`]), which is all that the household's account keeps of a kind. A
/// hole (`$name`) is the household's to fill.
pub(super) fn too_wide(value: &Value, path: &str, problem: &mut impl FnMut(String, String)) {
    match value {
        Value::Object(map) => {
            if source_of(map).is_some() {
                for field in ["path", "uri"] {
                    let Some(name) = map.get(field).and_then(Value::as_str) else {
                        continue;
                    };
                    let message = match templates::hole(name) {
                        Some(_) => continue,
                        None if is_whole(name) => {
                            "a pack names a folder or an item of a source, not the whole source: that is the \
                             household's library"
                        }
                        None if is_shelf(name) => {
                            "a pack names no `path` or `uri` that begins with a folder `library`: at a source \
                             with accounts that is a shelf of an account's library, all that the household's \
                             account keeps of a kind, as every playlist it follows, and the name is refused at every \
                             source, as a pack is checked where no plugin says which have accounts"
                        }
                        None => continue,
                    };
                    problem(format!("{path}.{field}"), message.into());
                }
            }
            for (key, inner) in map {
                too_wide(inner, &format!("{path}.{key}"), problem);
            }
        }
        Value::Array(values) => {
            for (number, inner) in values.iter().enumerate() {
                too_wide(inner, &format!("{path}.{number}"), problem);
            }
        }
        _ => {}
    }
}

/// The first part of the identifier of a shelf of an account's library, as the contract with plugins names one:
/// `library/playlists` is every playlist the account follows.
const LIBRARY: &str = "library";

/// The parts of `name`, as an item's or a container's `path` or `uri`, between its `/`, without spaces around them and
/// without the empty ones and `.`, which stand for nothing.
fn parts(name: &str) -> impl Iterator<Item = &str> {
    name.split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != ".")
}

/// Whether `name` is a shelf of an account's library, or the library itself: its first part is [`LIBRARY`].
fn is_shelf(name: &str) -> bool {
    parts(name).next() == Some(LIBRARY)
}

/// Whether `name`, as an item's or a container's `path` or `uri`, is the whole of its source, however it is written:
/// empty, spaces, `/`, `.`, `./` and the like, which have no part but empty ones, `.` and spaces between their `/`.
fn is_whole(name: &str) -> bool {
    parts(name).next().is_none()
}

/// Puts in a pack's document, in place of the plugin each item and container names in its `source`, the key of the
/// household's source that `bound` has for that plugin, by its id. A plugin that `bound` does not have stays as it is.
pub fn bind(document: &mut Map<String, Value>, bound: &BTreeMap<String, String>) {
    for value in document.values_mut() {
        each(value, "", &mut |source, _| {
            if let Some(key) = bound.get(source.as_str()) {
                source.clone_from(key);
            }
        });
    }
}
