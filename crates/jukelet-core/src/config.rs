//! Configuration: the document model and its validation (ADR 0005).
//!
//! A configuration **document** is plain data in the JSON data model. Hosts read it from YAML; the Embedded
//! variant will read the same model from a binary encoding. [`Document`] is that model as far as it is built,
//! and [`validate`] turns a document into a [`Config`] the node can run, or into the list of everything that
//! is wrong with it. A document is applied whole or not at all.
//!
//! This is the walking skeleton's part of `docs/config-schema.md`: sources, outputs, one station, profiles
//! with a home screen, and library screens with placements that play an item, open another screen or go back
//! or home, laid out automatically or with a fixed variant per grid. What the schema describes and this model
//! does not know yet is refused with an error instead of being ignored, so a document never means less than it
//! says.
//!
//! A configuration is written in several documents in layers; [`layers`] merges them into the one effective
//! document that is read into this model. Change sets are milestone 0.1.

pub mod layers;

use crate::light::{Dim, Light};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::layout::{self, Grid, Position};
use jukelet_domain::screen::{Action, Layout, Placement, Screen, Target, Variant};
use jukelet_domain::tile::Icon;
use serde::Deserialize;

/// The schema version this program reads.
pub const SCHEMA: u32 = 1;

/// A configuration document, as written.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Document {
    pub schema: u32,
    #[serde(default)]
    pub sources: BTreeMap<ConfigKey, PluginInstance>,
    #[serde(default)]
    pub outputs: BTreeMap<ConfigKey, PluginInstance>,
    #[serde(default)]
    pub stations: BTreeMap<ConfigKey, StationDocument>,
    #[serde(default)]
    pub profiles: BTreeMap<ConfigKey, ProfileDocument>,
    #[serde(default)]
    pub screens: BTreeMap<ConfigKey, ScreenDocument>,
}

/// An instance of a source or output plugin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PluginInstance {
    pub plugin: Slug,
    /// Settings that only the plugin understands.
    #[serde(default)]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StationDocument {
    /// The control surfaces of the station: an instance of a surface plugin each, with every device it reports.
    /// Choosing among a plugin's devices (`match` in the schema draft) is not supported yet.
    #[serde(default)]
    pub surfaces: Vec<PluginInstance>,
    /// `<output instance>/<device>`.
    pub output: String,
    pub default_profile: ConfigKey,
    /// How bright the station's surfaces are, in per cent. Without it, and without `dim`, they are left as
    /// they are.
    #[serde(default)]
    pub brightness: Option<u8>,
    /// Dimming the station's surfaces when nobody presses them (F-CS-6).
    #[serde(default)]
    pub dim: Option<DimDocument>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DimDocument {
    /// How long without a press: a whole number and `s`, `m` or `h`, as in `90s` or `2m`.
    pub after_inactivity: String,
    /// The brightness of a dimmed surface, in per cent.
    pub to: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProfileDocument {
    pub name: String,
    /// The screen the profile starts on.
    pub home: ConfigKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScreenDocument {
    pub name: String,
    #[serde(default)]
    pub placements: BTreeMap<Slug, PlacementDocument>,
    /// Without it, the layout is automatic.
    #[serde(default)]
    pub layout: Option<LayoutDocument>,
}

/// A screen's layout, as written: `automatic`, or `fixed` with a variant per grid.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LayoutDocument {
    #[serde(default)]
    pub mode: LayoutMode,
    /// The variants of a fixed layout, by the grid each is for, written as its columns and rows (`8x4`). A
    /// variant gives placements, by their keys, a key of the first page as `[row, column]`, both counted from 1
    /// from the top left. An automatic layout's variants are checked and not used.
    #[serde(default)]
    pub variants: Option<BTreeMap<String, BTreeMap<Slug, [u8; 2]>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutMode {
    #[default]
    Automatic,
    Fixed,
}

/// A placement stands for at most one thing: an `item`, a `screen` that a press opens, or a bare `action`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct PlacementDocument {
    #[serde(default)]
    pub order: i32,
    #[serde(default)]
    pub item: Option<ItemReference>,
    /// The key of the screen a press opens.
    #[serde(default)]
    pub screen: Option<ConfigKey>,
    #[serde(default)]
    pub action: Option<ActionDocument>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<IconDocument>,
}

/// A bare action of a placement, as written. Only navigation is read so far; the other actions of the schema
/// come with their features and are refused until then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum ActionDocument {
    #[serde(rename = "nav.back")]
    Back,
    #[serde(rename = "nav.home")]
    Home,
}

/// An item, by its Jukelet identifier or by where a source has it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ItemReference {
    Identifier(ItemId),
    AtSource(SourceReference),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceReference {
    pub source: ConfigKey,
    /// The item's identifier at the source, written as `path` for files and as `uri` for services. Exactly
    /// one of the two.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum IconDocument {
    Emoji(String),
}

/// A configuration that passed validation: what a node runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub sources: BTreeMap<ConfigKey, PluginInstance>,
    pub outputs: BTreeMap<ConfigKey, PluginInstance>,
    pub station: Station,
    /// The screens, with every item reference resolved to an identifier.
    pub screens: BTreeMap<ConfigKey, Screen>,
    /// The items that placements refer to at a source, each once. The host asks the sources for them.
    pub items: Vec<ItemAtSource>,
}

/// The one station of the node. Several stations come with profiles (ADR 0013).
#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    pub key: ConfigKey,
    pub surfaces: Vec<PluginInstance>,
    /// The output instance and the device of it that the station plays on.
    pub output: ConfigKey,
    pub device: String,
    pub profile: ConfigKey,
    /// The home screen of the station's default profile.
    pub home: ConfigKey,
    /// How bright the station's surfaces are and whether they dim; nothing leaves them as they are.
    pub light: Option<Light>,
}

/// An item as a source knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemAtSource {
    /// Derived from the kind of the source and the external identifier (ADR 0020).
    pub id: ItemId,
    pub source: ConfigKey,
    pub external: String,
}

/// A time span as configuration writes it, in seconds: a whole number and `s`, `m` or `h`. Whether spans and
/// times of day stay text is an open point of the schema; this reads the form its draft uses.
fn seconds(written: &str) -> Option<u32> {
    let unit = written.chars().last()?;
    let digits = written.strip_suffix(unit)?;
    // Digits only: the number parser would also take a sign.
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    let factor = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    number.checked_mul(factor)
}

/// Reads the layout of a screen, written at `at`, or says everything that is wrong with it.
///
/// A fixed layout has at least one variant. An automatic layout may have variants too, which are checked and not
/// used, so that a layer above the one that arranged a screen by hand can turn it back to automatic with `mode`
/// alone, and back to fixed by dropping that value (ADR 0005). A variant is named after its
/// grid (`8x4`, [`Grid`]'s form) and positions placements of its screen at keys of the grid, each key at most
/// once. It must leave two keys free for paging when the placements it does not position do not fit on the
/// first page, as [`layout::Pinned`] lays them out; otherwise it would not be used.
fn layout(
    at: &str,
    screen: &ScreenDocument,
    written: &LayoutDocument,
) -> Result<Layout, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });
    let variants = match (written.mode, &written.variants) {
        (LayoutMode::Automatic, None) => return Ok(Layout::Automatic),
        // Kept and not used: one value in a higher layer turns a fixed layout back to automatic.
        (LayoutMode::Automatic, Some(variants)) => variants,
        (LayoutMode::Fixed, Some(variants)) if !variants.is_empty() => variants,
        (LayoutMode::Fixed, _) => {
            problem(
                at.into(),
                "a fixed layout has a variant for at least one grid, such as '8x4'".into(),
            );
            return Err(problems);
        }
    };

    let mut resolved = Vec::new();
    for (name, positions) in variants {
        let at = format!("{at}.variants.{name}");
        let Ok(grid) = name.parse::<Grid>() else {
            problem(
                at,
                format!(
                    "a variant is named after its grid, as its columns and rows, such as '8x4' or '3x2'; \
                     found '{name}'"
                ),
            );
            continue;
        };
        let mut taken: BTreeMap<Position, &Slug> = BTreeMap::new();
        let mut placed = BTreeMap::new();
        for (placement, &[row, column]) in positions {
            let at = format!("{at}.{placement}");
            if !screen.placements.contains_key(placement) {
                problem(at, format!("the screen has no placement '{placement}'"));
                continue;
            }
            let (rows, columns) = (grid.rows(), grid.columns());
            let position = match (row, column) {
                (0, _) | (_, 0) => {
                    problem(
                        at,
                        format!(
                            "a key is written as [row, column], both counted from 1; found [{row}, {column}]"
                        ),
                    );
                    continue;
                }
                (row, _) if row > rows => {
                    problem(
                        at,
                        format!("row {row} is outside the grid {grid}, which has {rows} rows"),
                    );
                    continue;
                }
                (_, column) if column > columns => {
                    problem(
                        at,
                        format!(
                            "column {column} is outside the grid {grid}, which has {columns} columns"
                        ),
                    );
                    continue;
                }
                (row, column) => Position {
                    row: row - 1,
                    column: column - 1,
                },
            };
            if let Some(other) = taken.insert(position, placement) {
                problem(
                    at,
                    format!(
                        "the key at row {row}, column {column} is given to '{other}' already; a key shows \
                         one placement"
                    ),
                );
                taken.insert(position, other);
                continue;
            }
            placed.insert(placement.clone(), position);
        }
        let flowing = screen.placements.len() - placed.len();
        let free = grid.keys() - placed.len();
        if !layout::fits(grid.keys(), 0, free, flowing) {
            problem(
                at,
                format!(
                    "the variant leaves {free} of its {keys} keys free, and the {flowing} placements it does not \
                     position need more than that; it has to leave two keys free for turning the pages",
                    keys = grid.keys()
                ),
            );
        }
        resolved.push(Variant {
            grid,
            positions: placed,
        });
    }
    match written.mode {
        _ if !problems.is_empty() => Err(problems),
        LayoutMode::Automatic => Ok(Layout::Automatic),
        LayoutMode::Fixed => Ok(Layout::Fixed(resolved)),
    }
}

/// Something wrong with a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where, as the keys that lead to the value: `screens.stories.placements.sam.item.source`.
    pub path: String,
    pub message: String,
}

/// Checks a document as a whole and returns the configuration it describes, or everything that is wrong with
/// it, so that an author can fix a file in one go.
pub fn validate(document: &Document) -> Result<Config, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut problem = |path: String, message: String| problems.push(Problem { path, message });

    if document.schema != SCHEMA {
        let found = document.schema;
        problem(
            "schema".into(),
            format!("this program reads schema {SCHEMA}, the document says {found}"),
        );
    }

    // Screens, with their items resolved.
    let mut screens = BTreeMap::new();
    let mut items: BTreeMap<ItemId, ItemAtSource> = BTreeMap::new();
    for (key, screen) in &document.screens {
        let mut placements = Vec::new();
        for (placement_key, placement) in &screen.placements {
            let at = format!("screens.{key}.placements.{placement_key}");
            let item = match &placement.item {
                None => None,
                Some(ItemReference::Identifier(id)) => Some(*id),
                Some(ItemReference::AtSource(reference)) => {
                    let source = document.sources.get(&reference.source);
                    if source.is_none() {
                        let name = &reference.source;
                        problem(
                            format!("{at}.item.source"),
                            format!("there is no source '{name}'"),
                        );
                    }
                    let external = match (&reference.path, &reference.uri) {
                        (Some(external), None) | (None, Some(external)) => Some(external),
                        _ => {
                            problem(
                                format!("{at}.item"),
                                "an item at a source has either a path or a uri".into(),
                            );
                            None
                        }
                    };
                    source.zip(external).map(|(source, external)| {
                        let id = ItemId::derive(&source.plugin, external);
                        items.entry(id).or_insert_with(|| ItemAtSource {
                            id,
                            source: reference.source.clone(),
                            external: external.clone(),
                        });
                        id
                    })
                }
            };
            if let Some(to) = &placement.screen
                && !document.screens.contains_key(to)
            {
                problem(format!("{at}.screen"), format!("there is no screen '{to}'"));
            }
            let targets = [
                placement.item.is_some(),
                placement.screen.is_some(),
                placement.action.is_some(),
            ];
            if targets.into_iter().filter(|&target| target).count() > 1 {
                problem(
                    at.clone(),
                    "a placement has an item, a screen or an action, not several".into(),
                );
            }
            let target = match (&placement.screen, placement.action) {
                (Some(to), _) => Some(Target::Screen(to.clone())),
                (None, Some(ActionDocument::Back)) => Some(Target::Action(Action::Back)),
                (None, Some(ActionDocument::Home)) => Some(Target::Action(Action::Home)),
                (None, None) => item.map(Target::Item),
            };
            placements.push(Placement {
                key: placement_key.clone(),
                order: placement.order,
                label: placement.label.clone().unwrap_or_default(),
                icon: placement
                    .icon
                    .as_ref()
                    .map(|IconDocument::Emoji(emoji)| Icon::Emoji(emoji.clone())),
                target,
            });
        }
        let layout = match &screen.layout {
            Some(written) => self::layout(&format!("screens.{key}.layout"), screen, written)
                .unwrap_or_else(|found| {
                    for Problem { path, message } in found {
                        problem(path, message);
                    }
                    Layout::Automatic
                }),
            None => Layout::Automatic,
        };
        // Keys of a map are distinct, so a screen cannot have two placements with one key.
        if let Ok(resolved) = Screen::new(key.clone(), screen.name.clone(), placements) {
            screens.insert(key.clone(), resolved.with_layout(layout));
        }
    }

    for (key, profile) in &document.profiles {
        if !document.screens.contains_key(&profile.home) {
            let home = &profile.home;
            problem(
                format!("profiles.{key}.home"),
                format!("there is no screen '{home}'"),
            );
        }
    }

    // The station.
    let mut stations = document.stations.iter();
    let station = match (stations.next(), stations.next()) {
        (Some((key, station)), None) => {
            let at = format!("stations.{key}");
            let output = match station.output.split_once('/') {
                Some((instance, device)) if !device.is_empty() => {
                    match instance.parse::<ConfigKey>() {
                        Ok(instance) if document.outputs.contains_key(&instance) => {
                            Some((instance, device))
                        }
                        _ => {
                            problem(
                                format!("{at}.output"),
                                format!("there is no output '{instance}'"),
                            );
                            None
                        }
                    }
                }
                _ => {
                    let written = &station.output;
                    problem(
                        format!("{at}.output"),
                        format!("an output is written as '<output>/<device>'; found '{written}'"),
                    );
                    None
                }
            };
            let awake = station.brightness.unwrap_or(100);
            if awake > 100 {
                problem(
                    format!("{at}.brightness"),
                    format!("a brightness is from 0 to 100 per cent; found {awake}"),
                );
            }
            let dim = station.dim.as_ref().and_then(|dim| {
                let after = seconds(&dim.after_inactivity).filter(|after| *after > 0);
                if after.is_none() {
                    let written = &dim.after_inactivity;
                    problem(
                        format!("{at}.dim.after-inactivity"),
                        format!(
                            "a time is a whole number above 0 and 's', 'm' or 'h', as in '90s' or '2m'; \
                             found '{written}'"
                        ),
                    );
                }
                if dim.to >= awake.min(100) {
                    let to = dim.to;
                    problem(
                        format!("{at}.dim.to"),
                        format!(
                            "a dimmed surface is darker than one in use, which is {awake} per cent; found {to}"
                        ),
                    );
                }
                after.map(|after| Dim { after, to: dim.to })
            });
            let light = (station.brightness.is_some() || station.dim.is_some())
                .then_some(Light { awake, dim });
            let profile = document.profiles.get(&station.default_profile);
            if profile.is_none() {
                let name = &station.default_profile;
                problem(
                    format!("{at}.default-profile"),
                    format!("there is no profile '{name}'"),
                );
            }
            output
                .zip(profile)
                .map(|((instance, device), profile)| Station {
                    key: key.clone(),
                    surfaces: station.surfaces.clone(),
                    output: instance,
                    device: device.to_string(),
                    profile: station.default_profile.clone(),
                    home: profile.home.clone(),
                    light,
                })
        }
        (None, _) => {
            problem("stations".into(), "a node needs a station".into());
            None
        }
        (Some(_), Some(_)) => {
            problem(
                "stations".into(),
                "several stations are not supported yet; keep one".into(),
            );
            None
        }
    };

    match station {
        Some(station) if problems.is_empty() => Ok(Config {
            sources: document.sources.clone(),
            outputs: document.outputs.clone(),
            station,
            screens,
            items: items.into_values().collect(),
        }),
        _ => Err(problems),
    }
}
