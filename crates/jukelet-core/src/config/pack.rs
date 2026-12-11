//! Content packs (F-COL-2; ADR 0005, ADR 0016; threat model 4.6): what a pack's manifest and documents may say.
//!
//! A pack is data that a household imports: screens, series, trees and the like that someone arranged to share. Its
//! manifest, `pack.yaml`, names it, and that name is the **namespace** of everything the pack defines. Its documents
//! are written as a household's are, with three differences:
//!
//! - They have only the sections of [`PERMITTED`]: what is arranged to be listened to and shown. The household's
//!   sources, outputs, stations, profiles, rules, HTTP requests and settings are its own, and a pack brings none.
//! - The keys of their entities are written without a namespace, and a reference names what the pack itself defines,
//!   or an item by its identifier. A node puts every key of a pack in the pack's namespace when it reads the pack as a
//!   layer, so that a pack can neither change nor name what the household or another pack defines.
//! - They remove nothing: the layers below a pack's are not its own.
//!
//! [`manifest`] checks a manifest as written; [`gather`] reads a pack's documents as one layer and refuses what a pack
//! may not say; [`validate`] checks what they define as a configuration is checked, once the host has made it into the
//! model; [`provided`] checks the manifest's list of what the pack provides against what it defines. Hosts read the
//! files.

use super::layers::REMOVE;
use super::{Document, Problem, SCHEMA};
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::Slug;
use semver::{Version, VersionReq};
use serde::Deserialize;
use serde_json::{Map, Value};

/// The name of a pack's manifest, at the top of the pack's folder.
pub const MANIFEST: &str = "pack.yaml";

/// The sections a pack's documents may have, each with the word for one of its entities. The entities of all but
/// `items` and `speech` have keys, which the pack's namespace is put in front of.
pub const PERMITTED: [(&str, &str); 10] = [
    ("screens", "screen"),
    ("templates", "layout template"),
    ("series", "series"),
    ("collections", "collection"),
    ("trees", "tree"),
    ("modes", "mode"),
    ("rule-templates", "rule template"),
    ("scenes", "scene"),
    // Behaviour values of single items, which are keyed by their identifiers and are nobody's namespace's.
    ("items", "item"),
    // Recorded speech only: a voice runs a program.
    ("speech", "speech"),
];

/// The sections whose entities have keys of their own: those a manifest may say the pack provides.
fn keyed(section: &str) -> bool {
    section != "items" && section != "speech"
}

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
                         sets behaviours on its own entities and on items"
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
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ManifestDocument {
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
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub requires: RequiresDocument,
    /// The keys of the entities a household is meant to use, by section: the screens it attaches to its profiles.
    #[serde(default)]
    pub provides: BTreeMap<String, Vec<Slug>>,
}

/// What a pack needs of the node it is imported on, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RequiresDocument {
    #[serde(default)]
    pub plugins: Vec<PluginRequirementDocument>,
    /// Host capabilities (ADR 0008), as `render.colour-emoji`.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// A plugin a pack needs, as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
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
        if (plugins.iter()).any(|plugin| plugin.plugin == required.id) {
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
        if entity(section).is_none() || !keyed(section) {
            let sections: Vec<&str> = (PERMITTED.iter())
                .map(|(name, _)| *name)
                .filter(|name| keyed(name))
                .collect();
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
        let entities = self.said.get(keys.next()?)?;
        match keys.next() {
            Some(key) => entities.get(key).copied(),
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
/// key with a namespace, a removal marker, a voice.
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
                if section == "speech" && key == "voices" {
                    problem(
                        at,
                        "a voice runs a program, and a pack is data: it brings recorded speech only".into(),
                    );
                    continue;
                }
                if keyed(section)
                    && let Some((_, name)) = key.rsplit_once('/')
                {
                    problem(
                        at,
                        format!(
                            "a pack writes its keys without a namespace, as '{name}': the node puts them in the \
                             pack's own"
                        ),
                    );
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
    document.insert("schema".into(), SCHEMA.into());
    Gathered {
        document,
        problems,
        said,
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

/// What is wrong with what a pack defines, read as a configuration of its own: the document of [`gather`], with the
/// rules its templates make in place (`templates::expand`), as the host made it into the model. It is validated as a
/// household's configuration is, so every reference is resolved among the pack's own entities: one to what the
/// household defines, as a screen, a source or a profile, is refused as one to something that is not there.
///
/// A node needs a station, and that is the household's, which a pack does not bring: that it has none is not the
/// pack's problem.
#[must_use]
pub fn validate(document: &Document) -> Vec<Problem> {
    match super::validate(document) {
        Ok(_) => Vec::new(),
        Err(problems) => (problems.into_iter())
            .filter(|problem| !(problem.path == "stations" && document.stations.is_empty()))
            .collect(),
    }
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
