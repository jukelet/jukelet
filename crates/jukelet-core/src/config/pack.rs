//! Content packs (F-COL-2; ADR 0005, ADR 0016; threat model 4.6): what a pack's manifest and documents may say.
//!
//! A pack is data that a household imports: screens, series, trees and the like that someone arranged to share. Its
//! manifest, `pack.yaml`, names it, and that name is the **namespace** of everything the pack defines. Its documents
//! are written as a household's are, with three differences:
//!
//! - They have only the sections of [`PERMITTED`]: what is arranged to be listened to and shown. The household's
//!   sources, outputs, stations, profiles, rules, HTTP requests and settings are its own, and a pack brings none; nor
//!   values on items or recorded speech, which would hold beyond the pack.
//! - The keys of their entities are written without a namespace, and a reference names what the pack itself defines,
//!   or an item by its identifier. A node puts every key of a pack in the pack's namespace when it reads the pack as a
//!   layer, so that a pack can neither change nor name what the household or another pack defines.
//! - They remove nothing: the layers below a pack's are not its own.
//! - An item or a container at a source names the plugin the manifest requires, not one of the household's sources,
//!   and the node binds it to one of them ([`bind`]); a pack explores no source's tree.
//!
//! [`manifest`] checks a manifest as written; [`gather`] reads a pack's documents as one layer and refuses what a pack
//! may not say; [`defined`] reads what it defines into the model, with the rules of the pack's templates beside it,
//! and [`validate`]s it as a configuration is checked; [`provided`] checks the manifest's list of what the pack
//! provides against what it defines. Hosts read the files.

mod namespace;
mod sources;

pub use namespace::Namespacing;
pub use sources::{bind, named};

use super::layers::REMOVE;
use super::templates::{self, SECTION as TEMPLATES};
use super::{Document, Problem, SCHEMA};
use crate::behaviour;
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::Slug;
use semver::{Version, VersionReq};
use serde::Deserialize;
use serde_json::{Map, Value};

/// The name of a pack's manifest, at the top of the pack's folder.
pub const MANIFEST: &str = "pack.yaml";

/// The sections a pack's documents may have, each with the word for one of its entities, whose keys the pack's
/// namespace is put in front of.
pub const PERMITTED: [(&str, &str); 8] = [
    ("screens", "screen"),
    ("templates", "layout template"),
    ("series", "series"),
    ("collections", "collection"),
    ("trees", "tree"),
    ("modes", "mode"),
    ("rule-templates", "rule template"),
    ("scenes", "scene"),
];

/// The word for one entity of a permitted section.
fn entity(section: &str) -> Option<&'static str> {
    (PERMITTED.iter()).find_map(|(name, one)| (*name == section).then_some(*one))
}

/// Why a pack's document cannot have a section.
fn refusal(section: &str) -> String {
    match section {
        REMOVE => MARKER.into(),
        "sources" | "outputs" | "stations" => format!(
            "a pack cannot have '{section}': the household's sources, outputs and stations are its own"
        ),
        "profiles" => "a pack cannot have 'profiles': the household attaches what a pack provides to its own \
                       profiles"
            .into(),
        "rules" => "a pack cannot have 'rules', which would hold without the household choosing them; it may have \
                    'rule-templates', which a rule of the household names"
            .into(),
        "http-requests" => "a pack cannot have 'http-requests': it sends nothing over the network".into(),
        "household" => {
            "a pack cannot have 'household': what holds for the whole household is the household's own".into()
        }
        "behaviours" => "a pack cannot have 'behaviours', the values for the whole household and for item types; it \
                         sets behaviours on its own entities"
            .into(),
        "items" => "a pack cannot have 'items': a value set on an item holds wherever the household shows the item, \
                    as an item is nobody's; a pack sets its values on its own screens and placements, and a placement \
                    has a label and an icon of its own"
            .into(),
        "speech" => "a pack cannot have 'speech': a recording is said in the place of its text whoever says it, the \
                     node's own messages included, and a voice runs a program"
            .into(),
        "plugins" | "packs" => format!(
            "a pack cannot have '{section}': it is data, installs nothing, and names the plugins it needs in its \
             manifest"
        ),
        _ => {
            let sections: Vec<&str> = PERMITTED.iter().map(|(name, _)| *name).collect();
            format!(
                "a pack has no section '{section}'; its sections are {}",
                sections.join(", ")
            )
        }
    }
}

/// Why a pack has no removal marker.
const MARKER: &str = "a pack removes nothing, since the layers below it are not its own: '$remove' is not \
                      written in a pack";

/// A manifest as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ManifestDocument {
    /// The version of the schema the manifest is written in.
    #[cfg_attr(feature = "schema", schemars(extend("const" = SCHEMA)))]
    pub schema: u32,
    /// The pack's namespace: a lower-case word, as `classic-tales`.
    pub id: Slug,
    /// The pack's name, by language tag.
    pub name: BTreeMap<String, String>,
    /// The pack's version, as `1.2.0`.
    pub version: String,
    /// The licence of what the pack brings, as an SPDX expression: `CC0-1.0`.
    #[serde(default)]
    pub licence: Option<String>,
    /// Who made the pack, by name.
    #[serde(default)]
    pub authors: Vec<String>,
    /// What the pack needs of the node it is imported on.
    #[serde(default)]
    pub requires: RequiresDocument,
    /// The keys of the entities a household is meant to use, by section: the screens it attaches to its profiles.
    #[serde(default)]
    pub provides: BTreeMap<String, Vec<Slug>>,
}

/// What a pack needs of the node it is imported on, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RequiresDocument {
    /// The plugins whose items the pack names, each once; the household plays them from its own source of the plugin.
    #[serde(default)]
    pub plugins: Vec<PluginRequirementDocument>,
    /// What the pack needs the devices to be able to do, each once: lower-case words with dots between them, as
    /// `render.colour-emoji`.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// A plugin a pack needs, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PluginRequirementDocument {
    /// The plugin's identifier, as `spotify`.
    pub id: Slug,
    /// The versions of the plugin the pack works with, as Cargo writes a requirement: `>=0.4`, `^1.2`. Without it,
    /// any.
    #[serde(default)]
    pub version: Option<String>,
}

/// A manifest that was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub namespace: Slug,
    /// The pack's name, by language tag, without the spaces around it.
    pub name: BTreeMap<String, String>,
    pub version: Version,
    pub licence: Option<String>,
    pub authors: Vec<String>,
    pub plugins: Vec<PluginRequirement>,
    pub capabilities: Vec<String>,
    /// The keys of the entities a household is meant to use, by section, as written: without the namespace.
    pub provides: BTreeMap<String, Vec<Slug>>,
}

/// A plugin a pack needs, and the versions of it the pack works with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRequirement {
    pub plugin: Slug,
    /// Any version where the manifest names none.
    pub versions: VersionReq,
}

/// Checks a manifest as written, and returns what it says or everything that is wrong with it.
pub fn manifest(written: &ManifestDocument) -> Result<Manifest, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });

    if written.schema != SCHEMA {
        let found = written.schema;
        problem(
            "schema".into(),
            format!("this program reads schema {SCHEMA}, the manifest says {found}"),
        );
    }

    if written.name.is_empty() {
        problem(
            "name".into(),
            "a pack has a name in at least one language, as 'name: { en: Classic fairy tales }'"
                .into(),
        );
    }
    let mut name = BTreeMap::new();
    for (tag, text) in &written.name {
        let at = format!("name.{tag}");
        if !super::language(&at, tag, &mut problem) {
            continue;
        }
        match text.trim() {
            "" => problem(at, "a name is not empty".into()),
            text => {
                name.insert(tag.clone(), text.into());
            }
        }
    }

    let version = Version::parse(written.version.trim()).map_err(|error| {
        let found = &written.version;
        format!("a version is three numbers, as '1.2.0'; found '{found}': {error}")
    });
    let version = match version {
        Ok(version) => Some(version),
        Err(message) => {
            problem("version".into(), message);
            None
        }
    };

    let licence = written.licence.as_deref().map(str::trim);
    if licence == Some("") {
        problem(
            "licence".into(),
            "a licence is named, as 'CC0-1.0'; without one, leave it out".into(),
        );
    }
    let mut authors = Vec::new();
    for (number, author) in written.authors.iter().enumerate() {
        match author.trim() {
            "" => problem(format!("authors.{number}"), "an author is named".into()),
            author => authors.push(author.into()),
        }
    }

    let mut plugins: Vec<PluginRequirement> = Vec::new();
    for (number, required) in written.requires.plugins.iter().enumerate() {
        let at = format!("requires.plugins.{number}");
        // Also when the entry before was wrong and left out.
        let before = &written.requires.plugins[..number];
        if before.iter().any(|plugin| plugin.id == required.id) {
            let id = &required.id;
            problem(
                format!("{at}.id"),
                format!("the plugin '{id}' is required once"),
            );
            continue;
        }
        let versions = match required.version.as_deref().map(str::trim) {
            None => VersionReq::STAR,
            Some(written) => match VersionReq::parse(written) {
                Ok(versions) => versions,
                Err(error) => {
                    problem(
                        format!("{at}.version"),
                        format!(
                            "the versions are written as Cargo writes them, as '>=0.4' or '^1.2'; found '{written}': \
                             {error}"
                        ),
                    );
                    continue;
                }
            },
        };
        plugins.push(PluginRequirement {
            plugin: required.id.clone(),
            versions,
        });
    }

    let mut capabilities: Vec<String> = Vec::new();
    for (number, capability) in written.requires.capabilities.iter().enumerate() {
        let at = format!("requires.capabilities.{number}");
        let words: Vec<&str> = capability.split('.').collect();
        if words.len() < 2 || !words.iter().all(|word| word.parse::<Slug>().is_ok()) {
            problem(
                at,
                format!(
                    "a capability is lower-case words with dots between them, as 'render.colour-emoji'; found \
                     '{capability}'"
                ),
            );
        } else if capabilities.contains(capability) {
            problem(
                at,
                format!("the capability '{capability}' is required once"),
            );
        } else {
            capabilities.push(capability.clone());
        }
    }

    for (section, keys) in &written.provides {
        let at = format!("provides.{section}");
        if entity(section).is_none() {
            let sections: Vec<&str> = PERMITTED.iter().map(|(name, _)| *name).collect();
            problem(
                at,
                format!(
                    "a pack provides entities of {}; found '{section}'",
                    sections.join(", ")
                ),
            );
            continue;
        }
        for (number, key) in keys.iter().enumerate() {
            if keys[..number].contains(key) {
                problem(format!("{at}.{number}"), format!("'{key}' is listed once"));
            }
        }
    }

    match version {
        Some(version) if problems.is_empty() => Ok(Manifest {
            namespace: written.id.clone(),
            name,
            version,
            licence: licence.map(String::from),
            authors,
            plugins,
            capabilities,
            provides: written.provides.clone(),
        }),
        _ => Err(problems),
    }
}

/// One document of a pack.
#[derive(Debug, Clone, Copy)]
pub struct Written<'a> {
    /// What the document is called where problems are shown: a file's path.
    pub name: &'a str,
    pub content: &'a Map<String, Value>,
}

/// Something a document of a pack says that a pack may not say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The number of the document among those given to [`gather`].
    pub document: usize,
    /// Where, as the keys that lead to the value.
    pub path: String,
    pub message: String,
}

/// What the documents of a pack say together, read as one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Gathered {
    /// The entities of the permitted sections, with their keys as written, and the schema. What a pack may not say is
    /// left out, so that it is not also refused as something the model does not know.
    pub document: Map<String, Value>,
    /// What the documents say that a pack may not. The pack must not be imported while this is not empty.
    pub problems: Vec<Refused>,
    /// The document that says each entity, by section and key.
    said: BTreeMap<String, BTreeMap<String, usize>>,
}

impl Gathered {
    /// The number of the document that says the value at a path (`screens.stories.name`): the one with the entity the
    /// path leads into, or for a section alone the first with that section. Nothing for a path of nothing the pack
    /// defines.
    #[must_use]
    pub fn document_of(&self, path: &str) -> Option<usize> {
        let mut keys = path.splitn(3, '.');
        // A key may be followed by the index of an element of a list, as `recorded[0]`.
        fn key(written: &str) -> &str {
            written.split_once('[').map_or(written, |(key, _)| key)
        }
        let entities = self.said.get(key(keys.next()?))?;
        match keys.next() {
            Some(written) => entities.get(key(written)).copied(),
            None => entities.values().min().copied(),
        }
    }

    /// Whether the pack defines an entity: a section's key, as written.
    #[must_use]
    pub fn defines(&self, section: &str, key: &str) -> bool {
        (self.said.get(section)).is_some_and(|entities| entities.contains_key(key))
    }
}

/// Reads the documents of a pack as one layer: within it, as within a household's layer, the documents add up and an
/// entity is in one of them. What a pack may not say is a problem and is left out: a section that is not permitted, a
/// key with a namespace, a removal marker, an action a pack does not do.
#[must_use]
pub fn gather(documents: &[Written<'_>]) -> Gathered {
    let mut problems = Vec::new();
    let mut document = Map::new();
    let mut said: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();

    for (number, written) in documents.iter().enumerate() {
        let mut problem = |path: String, message: String| {
            problems.push(Refused {
                document: number,
                path,
                message,
            });
        };
        match written.content.get("schema") {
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
        for (section, value) in written.content {
            if section == "schema" {
                continue;
            }
            if entity(section).is_none() {
                problem(section.clone(), refusal(section));
                continue;
            }
            let Value::Object(entities) = value else {
                problem(
                    section.clone(),
                    "a section is a map, of entities by their keys".into(),
                );
                continue;
            };
            for (key, value) in entities {
                let at = format!("{section}.{key}");
                if key == REMOVE {
                    problem(at, MARKER.into());
                    continue;
                }
                if let Some(message) = namespaced(key) {
                    problem(at, message);
                    continue;
                }
                let entities = said.entry(section.clone()).or_default();
                match entities.entry(key.clone()) {
                    Entry::Occupied(holder) => {
                        let other = documents[*holder.get()].name;
                        problem(
                            at,
                            format!(
                                "this is also in {other}; in a pack an entity is in one document"
                            ),
                        );
                    }
                    Entry::Vacant(place) => {
                        place.insert(number);
                        let mut value = value.clone();
                        markers(&mut value, &at, &mut problem);
                        nested(section, &mut value, &at, &mut problem);
                        behaviours(&value, &at, &mut problem);
                        actions(&value, &at, section == TEMPLATES, &mut problem);
                        sources::too_wide(&value, &at, &mut problem);
                        if section == TEMPLATES {
                            holes_only(&value, &at, &mut problem);
                            source_holes(&value, &at, &mut problem);
                        }
                        if section == "trees" {
                            tree_from(&mut value, &at, &mut problem);
                        }
                        let section = (document.entry(section.clone()))
                            .or_insert_with(|| Value::Object(Map::new()));
                        if let Value::Object(section) = section {
                            section.insert(key.clone(), value);
                        }
                    }
                }
            }
        }
    }
    made_rules(&document, &said, &mut problems);
    document.insert("schema".into(), SCHEMA.into());
    Gathered {
        document,
        problems,
        said,
    }
}

/// Refuses what a rule of a pack's mode may not do as it is made: one made from a template of the pack is looked at
/// with the values the pack gives it, so that a value is refused for the field it fills, as one written there is. A
/// template refused already is not looked at again in the rules made from it. A mode's rule reads no counter.
fn made_rules(
    document: &Map<String, Value>,
    said: &BTreeMap<String, BTreeMap<String, usize>>,
    problems: &mut Vec<Refused>,
) {
    let refused: Vec<String> = (problems.iter())
        .filter_map(|refused| refused.path.strip_prefix(&format!("{TEMPLATES}.")))
        .filter_map(|inside| inside.split('.').next())
        .map(String::from)
        .collect();
    let mut made = document.clone();
    let expanded = templates::expand(&mut made);
    let modes = made.get("modes").and_then(Value::as_object);
    for (mode, written) in modes.into_iter().flatten() {
        let number = said.get("modes").and_then(|modes| modes.get(mode));
        let (Some(&number), Some(Value::Object(rules))) = (number, written.get("rules")) else {
            continue;
        };
        let mut problem = |path: String, message: String| {
            problems.push(Refused {
                document: number,
                path,
                message,
            });
        };
        for (key, rule) in rules {
            let at = format!("modes.{mode}.rules.{key}");
            if expanded
                .made
                .get(key)
                .is_some_and(|template| !refused.contains(template))
            {
                actions(rule, &at, false, &mut problem);
            }
            if let Some(condition) = rule.get("if") {
                read_counters(condition, &format!("{at}.if"), &mut problem);
            }
        }
    }
}

/// Refuses a condition of a pack's mode, at `path`, that reads a counter.
fn read_counters(condition: &Value, path: &str, problem: &mut impl FnMut(String, String)) {
    let Value::Object(condition) = condition else {
        return;
    };
    if condition.contains_key("counter") {
        let message = "a pack's mode reads no counter: a counter is the household's, kept by its rules, and the \
                       rules of a mode keep none";
        problem(format!("{path}.counter"), message.into());
    }
    for field in ["all", "any"] {
        if let Some(Value::Array(inner)) = condition.get(field) {
            for (number, inner) in inner.iter().enumerate() {
                read_counters(inner, &format!("{path}.{field}.{number}"), problem);
            }
        }
    }
    if let Some(inner) = condition.get("not") {
        read_counters(inner, &format!("{path}.not"), problem);
    }
}

/// Refuses the names of counters and webhooks that a pack's template, written at `path`, gives itself: a counter and
/// a webhook are the household's, so the template names them only by a hole, which the household's rule made from it
/// fills (`$rule` names the rule's own counter), and such a hole's parameter has no default.
fn holes_only(template: &Value, path: &str, problem: &mut impl FnMut(String, String)) {
    let Some(rule) = template.get("rule") else {
        return;
    };
    let parameters = template.get("parameters").and_then(Value::as_object);
    let mut hole_at = |value: &Value, at: String, fixed: &str, what: &str| {
        let Some(written) = value.as_str() else {
            return;
        };
        match templates::hole(written) {
            None => problem(at, fixed.into()),
            Some(name) => {
                let parameter = parameters.and_then(|parameters| parameters.get(name));
                if parameter.is_some_and(|parameter| parameter.get("default").is_some()) {
                    let message = format!(
                        "`{name}` names {what}, which is the household's: in a pack's template it has no default"
                    );
                    problem(format!("{path}.parameters.{name}.default"), message);
                }
            }
        }
    };
    if let Some(name) = rule.get("counter").and_then(|counter| counter.get("name")) {
        let fixed = "a pack's template names the counter its rule keeps by a hole, as `$rule`, which the \
                     household's rule made from it fills: a counter is the household's";
        hole_at(
            name,
            format!("{path}.rule.counter.name"),
            fixed,
            "a counter",
        );
    }
    if let Some(webhook) = rule.get("when").and_then(|when| when.get("webhook"))
        && webhook.as_str().and_then(templates::hole).is_some()
    {
        hole_at(
            webhook,
            format!("{path}.rule.when.webhook"),
            "",
            "a webhook",
        );
    }
    let mut conditions = vec![(rule.get("if"), format!("{path}.rule.if"))];
    while let Some((condition, at)) = conditions.pop() {
        let Some(Value::Object(condition)) = condition else {
            continue;
        };
        if let Some(counter) = condition.get("counter") {
            let fixed = "a pack's template reads a counter by a hole, which the household's rule made from it \
                         fills: a counter is the household's";
            hole_at(counter, format!("{at}.counter"), fixed, "a counter");
        }
        for field in ["all", "any"] {
            if let Some(Value::Array(inner)) = condition.get(field) {
                for (number, inner) in inner.iter().enumerate() {
                    conditions.push((Some(inner), format!("{at}.{field}.{number}")));
                }
            }
        }
        conditions.push((condition.get("not"), format!("{at}.not")));
    }
}

/// Refuses a hole in the `source` of an item or a container in the rule of a pack's template, written at `path`: the
/// rule a household makes from the template would fill it with a source of the household's, not with the plugin that
/// the pack names and the node binds.
fn source_holes(template: &Value, path: &str, problem: &mut impl FnMut(String, String)) {
    fn walk(value: &Value, at: &str, problem: &mut impl FnMut(String, String)) {
        match value {
            Value::Object(map) => {
                let at_source = map.contains_key("path") || map.contains_key("uri");
                if at_source
                    && let Some(source) = map.get("source").and_then(Value::as_str)
                    && templates::hole(source).is_some()
                {
                    let message = "a pack writes the plugin of an item's source itself: the rule a household makes \
                                   from the template would put a source of the household's in a hole";
                    problem(format!("{at}.source"), message.into());
                }
                for (key, inner) in map {
                    walk(inner, &format!("{at}.{key}"), problem);
                }
            }
            Value::Array(values) => {
                for (number, inner) in values.iter().enumerate() {
                    walk(inner, &format!("{at}.{number}"), problem);
                }
            }
            _ => {}
        }
    }
    if let Some(rule) = template.get("rule") {
        walk(rule, &format!("{path}.rule"), problem);
    }
}

/// Refuses the nodes of sources' trees that the nodes of a pack's tree, written at `path`, list (`from`), and takes them
/// out: a source's tree is the household's library, and of a source a pack reaches only the items and the containers it
/// writes.
fn tree_from(tree: &mut Value, path: &str, problem: &mut impl FnMut(String, String)) {
    fn node(written: &mut Value, at: &str, problem: &mut impl FnMut(String, String)) {
        let Value::Object(written) = written else {
            return;
        };
        if written.remove("from").is_some() {
            let message = "a pack's tree lists no node of a source's tree: a source's tree is the household's \
                           library, and of a source a pack reaches only the items and the containers it names";
            problem(format!("{at}.from"), message.into());
        }
        if let Some(Value::Array(children)) = written.get_mut("children") {
            for (number, child) in children.iter_mut().enumerate() {
                node(child, &format!("{at}.children.{number}"), problem);
            }
        }
    }
    if let Some(Value::Array(roots)) = tree.get_mut("roots") {
        for (number, root) in roots.iter_mut().enumerate() {
            node(root, &format!("{path}.roots.{number}"), problem);
        }
    }
}

/// Why a key of a pack's entity cannot be written so: one with a namespace.
fn namespaced(key: &str) -> Option<String> {
    let (_, name) = key.rsplit_once('/')?;
    Some(format!(
        "a pack writes its keys without a namespace, as '{name}': the node puts them in the pack's own"
    ))
}

/// The keyed entities inside an entity of a pack's section, by the field that has them: the rules of a mode.
pub(crate) const NESTED: [(&str, &str); 1] = [("modes", "rules")];

/// Refuses the keys with a namespace among the entities inside a value of a pack's section written at `path`, and
/// takes them out, as [`gather`] does with the section's own.
fn nested(section: &str, value: &mut Value, path: &str, problem: &mut impl FnMut(String, String)) {
    for (_, field) in NESTED.iter().filter(|(nesting, _)| *nesting == section) {
        let Some(Value::Object(entities)) = value.get_mut(*field) else {
            continue;
        };
        entities.retain(|key, _| match namespaced(key) {
            Some(message) => {
                problem(format!("{path}.{field}.{key}"), message);
                false
            }
            None => true,
        });
    }
}

/// Takes the removal markers out of a value of a pack, each a problem, so that the model is not also given a key it
/// does not know.
fn markers(value: &mut Value, path: &str, problem: &mut impl FnMut(String, String)) {
    match value {
        Value::Object(map) => {
            if map.remove(REMOVE).is_some() {
                problem(format!("{path}.{REMOVE}"), MARKER.into());
            }
            for (key, inner) in map {
                markers(inner, &format!("{path}.{key}"), problem);
            }
        }
        Value::Array(elements) => {
            for (number, inner) in elements.iter_mut().enumerate() {
                markers(inner, &format!("{path}.{number}"), problem);
            }
        }
        _ => {}
    }
}

/// The actions a rule of a template of a pack may not do, whatever values a household gives it, and why.
const REFUSED_IN_TEMPLATES: [(&str, &str); 2] = [
    (
        "http.request",
        "a pack's template cannot send an HTTP request: a pack sends nothing over the network, and the requests are the \
         household's",
    ),
    (
        "profile.switch",
        "a pack's template cannot switch the profile: the profiles are the household's",
    ),
];

/// The behaviours a pack sets, wherever it sets them (ADR 0010): they change how the station plays and shows what it
/// has, and spend or publish nothing of the household's, as an account's favourites or the account an item is heard
/// with would. Where the core takes each of them is its own rule: a mode's values are those of the whole household
/// while it is on, and a label, an icon and `core.hidden` are set on items only, so in a pack on its own collections.
const BEHAVIOURS: [&str; 10] = [
    behaviour::ON_ENTER,
    behaviour::SORT,
    behaviour::NEXT,
    behaviour::RESUMES,
    behaviour::SERIES_MODE,
    behaviour::LONG_PRESS,
    behaviour::LETTER_GROUPS,
    behaviour::LABEL,
    behaviour::ICON,
    behaviour::HIDDEN,
];

/// Refuses every behaviour not of [`BEHAVIOURS`] in the `behaviours` of a value written at `path`, at any depth: by
/// its name, which has a dot, among maps by item type or by profile, which have none.
fn behaviours(value: &Value, path: &str, problem: &mut impl FnMut(String, String)) {
    fn set(values: &Map<String, Value>, path: &str, problem: &mut impl FnMut(String, String)) {
        for (name, value) in values {
            let at = format!("{path}.{name}");
            match (name.contains('.'), value) {
                (true, _) if BEHAVIOURS.contains(&name.as_str()) => {}
                (true, _) => problem(
                    at,
                    format!(
                        "a pack sets only the behaviours {}, which spend and publish nothing of the household's",
                        BEHAVIOURS.join(", ")
                    ),
                ),
                (false, Value::Object(inner)) => set(inner, &at, problem),
                (false, _) => {}
            }
        }
    }
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                let at = format!("{path}.{key}");
                match (key.as_str(), inner) {
                    ("behaviours", Value::Object(values)) => set(values, &at, problem),
                    _ => behaviours(inner, &at, problem),
                }
            }
        }
        Value::Array(elements) => {
            for (number, inner) in elements.iter().enumerate() {
                behaviours(inner, &format!("{path}.{number}"), problem);
            }
        }
        _ => {}
    }
}

/// Refuses the actions a pack may not do in a value written at `path`: in a template's rule (`templated`), those of
/// [`REFUSED_IN_TEMPLATES`]; anywhere, a `mode.stop` without its mode, which stops whatever mode is on, the
/// household's too, and a rule that listens to a webhook. An action is a map that names it in `do`, as a step does, or
/// in `action`.
fn actions(value: &Value, path: &str, templated: bool, problem: &mut impl FnMut(String, String)) {
    match value {
        Value::Object(map) => {
            // A webhook's name and token are the household's; where a hole names it, the household's rule does.
            let webhook = (map.get("when").and_then(|when| when.get("webhook")))
                .filter(|webhook| webhook.as_str().and_then(templates::hole).is_none());
            if webhook.is_some() {
                let message = "a pack's rule listens to no webhook: an incoming webhook is the household's, called \
                               with a token the node keeps for it";
                problem(format!("{path}.when.webhook"), message.into());
            }
            for field in ["do", "action"] {
                let Some(name) = map.get(field).and_then(Value::as_str) else {
                    continue;
                };
                let at = format!("{path}.{field}");
                let with = |field: &str| map.get("with").and_then(|with| with.get(field));
                let refused = REFUSED_IN_TEMPLATES
                    .iter()
                    .find(|(refused, _)| *refused == name);
                if let (true, Some((_, why))) = (templated, refused) {
                    problem(at, String::from(*why));
                } else if name == "mode.stop" && with("mode").is_none() {
                    let message = "a pack stops a mode of its own, named in `mode`: without it, `mode.stop` stops \
                                   whatever mode is on, the household's too";
                    problem(at, message.into());
                }
            }
            for (key, inner) in map {
                actions(inner, &format!("{path}.{key}"), templated, problem);
            }
        }
        Value::Array(elements) => {
            for (number, inner) in elements.iter().enumerate() {
                actions(inner, &format!("{path}.{number}"), templated, problem);
            }
        }
        _ => {}
    }
}

/// Where a value did not fit the model, as the keys that lead there, and why: what a host's reader says when a
/// document cannot be made into the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    pub keys: Vec<String>,
    pub message: String,
}

/// What is wrong with what a pack defines: `document`, from [`gather`], read as a configuration of its own with the
/// rules its templates make in place (`templates::expand`) and a rule of each template made with a value in every
/// hole, by `read` into the model and then validated (see [`validate`]).
///
/// An item or a container at a source names one of `plugins`, those the pack requires, which a source of the
/// household's plays from once the node binds it ([`bind`]); here a source of each stands in for the household's. One
/// that names another is refused.
///
/// Where `read` finds a value that does not fit, that is said, and the entity it is in is left out and the rest read
/// again, until the rest fits: a pack that cannot be read whole is never valid, and what else is wrong with it is
/// still said. A reference to an entity left out is not said again as one to something that is not there.
pub fn defined(
    mut document: Map<String, Value>,
    plugins: &[Slug],
    mut read: impl FnMut(&Value) -> Result<Document, Misfit>,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut unrequired = Vec::new();
    for (section, value) in document.iter_mut() {
        sources::each(value, section, &mut |source, at| {
            if plugins.iter().any(|plugin| plugin.as_str() == source) {
                *source = sources::stand_in(source);
                return;
            }
            unrequired.push(source.clone());
            let message = format!(
                "the pack requires no plugin '{source}': a pack names the plugin of an item's source, one that its \
                 manifest requires (`requires.plugins`), and the node plays the item from the household's source of it"
            );
            problems.push(Problem { path: at, message });
        });
    }
    let stand_ins: Map<String, Value> = (plugins.iter())
        .map(|plugin| {
            let source = Map::from_iter([("plugin".into(), Value::from(plugin.as_str()))]);
            (sources::stand_in(plugin.as_str()), Value::Object(source))
        })
        .collect();
    if !stand_ins.is_empty() {
        document.insert("sources".into(), Value::Object(stand_ins));
    }
    let sampled = sample_templates(&mut document);
    let expanded = templates::expand(&mut document);
    problems
        .extend((expanded.problems.into_iter()).filter_map(|problem| placed(&sampled, problem)));
    let mut document = Value::Object(document);
    // The entities left out, by the word a reference to one of their kind is said with, and their keys.
    let mut left_out: Vec<(Option<&str>, String)> = Vec::new();
    loop {
        match read(&document) {
            Ok(model) => {
                let names_left_out = |problem: &Problem| {
                    (left_out.iter()).any(|(one, key)| match one {
                        Some(one) => problem.message.contains(&format!("{one} '{key}'")),
                        None => problem.message.contains(&format!("'{key}'")),
                    })
                };
                problems.extend(
                    (validate(&model).into_iter())
                        .filter(|problem| !names_left_out(problem))
                        // A plugin refused already is not said again as a source that is not there, wherever the
                        // templates put it.
                        .filter(|problem| {
                            !(unrequired.iter())
                                .any(|source| problem.message == in_pack(&super::no_source(source)))
                        })
                        .filter_map(|problem| placed(&sampled, problem)),
                );
                break;
            }
            Err(Misfit { keys, message }) => {
                let path = keys.join(".");
                problems.push(misshapen(&sampled, Problem { path, message }));
                let [section, key, ..] = keys.as_slice() else {
                    break;
                };
                let entities = document.get_mut(section).and_then(Value::as_object_mut);
                if entities.and_then(|entities| entities.remove(key)).is_none() {
                    break;
                }
                // Nothing names the rule of a template.
                // A reference says the last word of the entity's kind, as "there is no template 'x'" of a layout
                // template.
                if section != SAMPLED {
                    let one = entity(section).and_then(|one| one.rsplit(' ').next());
                    left_out.push((one, key.clone()));
                }
            }
        }
    }
    problems
}

/// The rules that a pack's templates were made into by [`sample_templates`]: for each template, by its name, the
/// holes of its rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Sampled {
    holes: BTreeMap<String, Vec<templates::Hole>>,
}

/// The section the rules of [`sample_templates`] are put in: a pack has no rules of its own.
const SAMPLED: &str = "rules";

/// The namespace of the keys of the rules of [`sample_templates`]. A pack writes its keys without one, so these
/// take none of its own, as the key of a mode's rule, which shares the household's keys of rules.
const SAMPLE: &str = "template";

/// Puts into a pack's document a rule for each of its templates, made with a value in every hole, under `rules`,
/// which a pack does not otherwise have, by the template's name in the namespace [`SAMPLE`]. Validated with the rest of the pack, these rules
/// show what each template itself refers to: within the pack only, as everything else of a pack. A default is the
/// template's own value too. What a hole without a default stands for is the household's to give in the rule it
/// makes from the template, and is checked there. [`placed`] takes a problem of such a rule back to its template.
fn sample_templates(document: &mut Map<String, Value>) -> Sampled {
    let mut rules = Map::new();
    let mut holes = BTreeMap::new();
    for sampled in templates::sampled(document) {
        // A template's name that is no key is said by the expansion of the templates.
        if sampled
            .template
            .parse::<jukelet_domain::id::ConfigKey>()
            .is_err()
        {
            continue;
        }
        let mut rule = sampled.rule;
        // The household's rule writes its own scope; the whole household's stands for any.
        rule.insert("scope".into(), Value::from("household"));
        let mut rule = Value::Object(rule);
        harmless(&mut rule);
        rules.insert(format!("{SAMPLE}/{}", sampled.template), rule);
        holes.insert(sampled.template, sampled.holes);
    }
    if !rules.is_empty() {
        document.insert(SAMPLED.into(), Value::Object(rules));
    }
    Sampled { holes }
}

/// Puts a step that refers to nothing in the place of each action of [`REFUSED_IN_TEMPLATES`], which [`gather`]
/// refused already: what it would refer to is not said again, and the steps keep their places.
fn harmless(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for field in ["do", "action"] {
                let name = map.get(field).and_then(Value::as_str);
                if name.is_some_and(|name| {
                    REFUSED_IN_TEMPLATES
                        .iter()
                        .any(|(refused, _)| *refused == name)
                }) {
                    *map = Map::from_iter([(String::from(field), Value::from("playback.stop"))]);
                    return;
                }
            }
            map.values_mut().for_each(harmless);
        }
        Value::Array(elements) => elements.iter_mut().for_each(harmless),
        _ => {}
    }
}

/// The template and the keys inside its rule that `path` leads to, when it is in a rule of [`sample_templates`].
fn in_sampled<'a>(
    sampled: &'a Sampled,
    path: &'a str,
) -> Option<(&'a str, &'a str, &'a [templates::Hole])> {
    let rest = (path.strip_prefix(SAMPLED)?.strip_prefix('.')?)
        .strip_prefix(SAMPLE)?
        .strip_prefix('/')?;
    let (template, inside) = rest.split_once('.').unwrap_or((rest, ""));
    let holes = sampled.holes.get(template)?;
    Some((template, inside, holes))
}

/// Whether what is at `inside` is the hole at `hole`, inside the value it was filled with, or around it, where the
/// values given together may be what is wrong, as a window of time that ends when it starts.
fn near(inside: &str, hole: &str) -> bool {
    inside == hole
        || inside.starts_with(&format!("{hole}."))
        || (!inside.is_empty() && hole.starts_with(&format!("{inside}.")))
}

/// Where in a template a path inside its rule is.
fn in_template(template: &str, inside: &str) -> String {
    match inside {
        "" => format!("{TEMPLATES}.{template}.rule"),
        inside => format!("{TEMPLATES}.{template}.rule.{inside}"),
    }
}

/// A problem of what a pack defines, at the template it is about when it is about a rule of [`sample_templates`]: at
/// a parameter's default when it is about the value the default put in a hole; and nothing when it is about a value a
/// hole without a default stood for, which the rule a household makes is checked for.
fn placed(sampled: &Sampled, problem: Problem) -> Option<Problem> {
    let Some((template, inside, holes)) = in_sampled(sampled, &problem.path) else {
        return Some(problem);
    };
    let mut near = (holes.iter()).filter(|hole| near(inside, &hole.at));
    if near.clone().any(|hole| !hole.default) {
        return None;
    }
    let within =
        |hole: &&templates::Hole| inside == hole.at || inside.starts_with(&format!("{}.", hole.at));
    if let Some(hole) = near.find(within) {
        return Some(Problem {
            path: format!(
                "{TEMPLATES}.{template}.parameters.{}.default",
                hole.parameter
            ),
            message: format!(
                "{} (where the default is put, at rule.{})",
                problem.message, hole.at
            ),
        });
    }
    Some(Problem {
        path: in_template(template, inside),
        ..problem
    })
}

/// A value of a rule of [`sample_templates`] that does not fit the model, at its template, with what the check put
/// in the holes at it: that a template cannot be made into a rule is said whatever its holes hold.
fn misshapen(sampled: &Sampled, problem: Problem) -> Problem {
    let Some((template, inside, holes)) = in_sampled(sampled, &problem.path) else {
        return problem;
    };
    let put: Vec<String> = (holes.iter())
        .filter(|hole| inside.is_empty() || near(inside, &hole.at))
        .map(|hole| {
            let value = serde_json::to_string(&hole.value).unwrap_or_default();
            match (hole.default, hole.kind) {
                (true, _) => format!("its default {value} in `${}`", hole.parameter),
                (false, Some(kind)) => format!("{value}, a {kind}, in `${}`", hole.parameter),
                (false, None) => format!("the template's name in `${}`", hole.parameter),
            }
        })
        .collect();
    let message = match put.is_empty() {
        true => problem.message,
        false => format!("{} (checked with {})", problem.message, put.join(", ")),
    };
    Problem {
        path: in_template(template, inside),
        message,
    }
}

/// What is wrong with what a pack defines, read as a configuration of its own: the document of [`gather`], with the
/// rules its templates make in place (`templates::expand`), as the host made it into the model. It is validated as a
/// household's configuration is, so every reference is resolved among the pack's own entities: one to what the
/// household defines, as a screen, a source or a profile, is refused as one to something that is not there.
///
/// A node needs a station, and that is the household's, which a pack does not bring: that it has none is not the
/// pack's problem.
///
/// A pack names no source but by its plugin in an item or a container, and explores no source's tree: what names a
/// source otherwise is said so.
#[must_use]
pub fn validate(document: &Document) -> Vec<Problem> {
    match super::validate(document) {
        Ok(_) => Vec::new(),
        Err(problems) => (problems.into_iter())
            .filter(|problem| !(problem.path == "stations" && document.stations.is_empty()))
            .map(|problem| Problem {
                message: in_pack(&problem.message),
                ..problem
            })
            .collect(),
    }
}

/// A message of the validation of a pack as it is said of a pack: what names a source otherwise than a pack does.
fn in_pack(message: &str) -> String {
    if let Some(name) = name_in(message, |name| super::no_source_or_tree(name)) {
        return format!(
            "there is no tree '{name}' in the pack: a pack explores only its own trees, as a source's tree is the \
             household's library"
        );
    }
    if let Some(name) = name_in(message, |name| super::no_source(name)) {
        return format!(
            "there is no source '{name}': a pack names a source only as the plugin of an item or a container it \
             writes, one it requires"
        );
    }
    String::from(message)
}

/// The name in `message` if it is what `said` says of a name, and nothing otherwise.
fn name_in(message: &str, said: fn(&str) -> String) -> Option<&str> {
    const NAME: char = '\u{0}';
    let wording = said(&String::from(NAME));
    let (before, after) = wording.split_once(NAME)?;
    message.strip_prefix(before)?.strip_suffix(after)
}

/// What is wrong with the list of what a pack provides: an entity it names that the pack does not define.
#[must_use]
pub fn provided(manifest: &Manifest, gathered: &Gathered) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (section, keys) in &manifest.provides {
        let Some(one) = entity(section) else {
            continue;
        };
        for (number, key) in keys.iter().enumerate() {
            if !gathered.defines(section, key.as_str()) {
                problems.push(Problem {
                    path: format!("provides.{section}.{number}"),
                    message: format!("the pack defines no {one} '{key}'"),
                });
            }
        }
    }
    problems
}
