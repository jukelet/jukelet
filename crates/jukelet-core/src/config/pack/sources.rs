//! The sources a pack plays from (F-COL-3): a pack names the plugin, and the household's source of it plays.
//!
//! An item or a container at a source is written `{ source, path }` or `{ source, uri }`, and in a pack its `source`
//! is the id of a plugin the manifest requires, as `podcasts`: the sources are the household's, and their keys are its
//! own. The node puts the key of one of the household's sources of that plugin in its place ([`bind`]) when it reads the
//! pack as a layer. That is all of a source a pack reaches: the items and the containers it writes. A source's tree is
//! the household's library, its folders or the playlists of its account, so a pack explores only its own trees and a
//! pack's tree lists no node of a source's ([`super::gather`] refuses its `from`).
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
            let at_source = map.contains_key("path") || map.contains_key("uri");
            if at_source
                && let Some(Value::String(source)) = map.get_mut("source")
                && templates::hole(source).is_none()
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

/// The plugins that the items and the containers of a pack's document name in their `source`, as written.
#[must_use]
pub fn named(document: &Map<String, Value>) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let mut document = Value::Object(document.clone());
    each(&mut document, "", &mut |source, _| {
        named.insert(source.clone());
    });
    named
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
