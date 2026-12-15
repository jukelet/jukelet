//! Tiles of a screen of the library, changed one at a time (F-SCR-4, F-MCP-3, ADR 0011).
//!
//! A tile is a key of a screen: what it shows and what a press on it does. The configuration writes it as a
//! placement of its screen (`screens.<screen>.placements.<tile>`). Each command here makes its change in the
//! household's documents as `config.change` would, checked as a whole, as one step of the configuration's history that
//! `config.undo` takes back; with `dry-run` it answers what it would change and changes nothing.

use crate::config::Edited;
use crate::surface::Gesture;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a tile stands for: what a press on it plays, opens or does. Exactly one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TileContent {
    /// An item, which a press plays or, for a container, enters as `core.on-enter` says.
    Item(TileItem),
    /// A collection of the configuration, by its key.
    Collection(String),
    /// A series of the configuration, by its key: a press plays the entry that comes next for whoever listens.
    Series(String),
    /// The entries of a series, by its key: a press opens their list.
    SeriesEntries(String),
    /// Another screen of the library, by its key: a press opens it.
    Screen(String),
    /// A node of a source's tree, `<source>/<node key>`, or the top of its tree, `<source>`: a press opens it.
    Explore(String),
    /// A bare action, as a key without an item does it: `nav.back`, `volume.step` with `{ by: 5 }`,
    /// `playback.play-pause`, `say.time` and the others the configuration takes for a placement.
    Action(ActionStep),
}

/// An item of a tile: as `source.search` answers it, by its `source` and `path`, or by its Jukelet identifier
/// (`itm_…`) where the node knows where it is at its source, as for an item already on a screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TileItem {
    AtSource(ItemAtSource),
    Identifier(String),
}

/// An item by its source and the source's own identifier of it, as `source.search` answers them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ItemAtSource {
    /// The source's key in the configuration.
    pub source: String,
    /// The source's identifier of the item: a file's path, or a service's address as `spotify:artist:…`.
    pub path: String,
}

/// One action: what to do and what with, as rules, scenes and gestures write a step. Only the actions the node knows
/// are taken; one it does not, or one with arguments it does not take, is refused with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ActionStep {
    /// The action, as `volume.set`, `play`, `scene.run` or `tile.default` (what the tile does without the binding).
    #[serde(rename = "do")]
    pub action: String,
    /// What the action is done with, as `{ percent: 20 }` for `volume.set`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Value>,
}

/// A tile's icon: an emoji, a picture file relative to the configuration's folder, or both, the emoji standing in
/// while the picture cannot be had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TileIcon {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Where a tile goes on its screen (F-SCR-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TilePosition {
    /// After the screen's last tile.
    End,
    /// Before the first tile whose label, or key where it has none, comes after this tile's in the alphabet, ignoring
    /// case.
    Alphabetical,
    /// On a screen with a fixed layout, the first key that no tile and no slot of its template takes, in each variant
    /// that has one free; it also goes after the last tile, where it flows on any other grid. On a screen with the
    /// automatic layout, after the last tile.
    FirstFree,
    /// Just before the tile with this key.
    Before(#[schemars(with = "String")] Slug),
    /// Just after the tile with this key.
    After(#[schemars(with = "String")] Slug),
    /// A key of one variant of a fixed layout, as `{ "variant": "8x4", "row": 1, "column": 3 }`; refused with
    /// `not-fixed` on a screen laid out automatically.
    Cell(GridCell),
}

/// A key of a variant of a fixed layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GridCell {
    /// The grid the variant is for, as its columns and rows: `8x4` for a Stream Deck XL, `5x3`, `3x2`.
    pub variant: String,
    /// Counted from 1 at the top.
    pub row: u8,
    /// Counted from 1 at the left.
    pub column: u8,
}

/// What of a tile `tile.update` can take away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TilePart {
    /// The tile's own label: it is named after what it stands for again.
    Label,
    /// The tile's own icon.
    Icon,
    /// What it stands for: it only shows its label and icon.
    Content,
}

/// What a gesture on a tile does: one action, or a list of steps done in their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Binding {
    One(ActionStep),
    Steps(Vec<ActionStep>),
}

/// `tile.add`: put a new tile on a screen of the library, standing for an item (as `source.search` found it), a
/// collection, a series or its entries, another screen, a node of a source's tree, or a bare action. It goes where
/// `at` says, or at the end. Without `tile`, its key is made from its label or what it stands for, and the answer
/// says it.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the tile is added as one step of
/// the configuration's history, which `config.undo` takes back. A change the configuration would not take is refused
/// with the path and the reason, and nothing is changed.
///
/// A token's call that makes a key do `profile.switch`, `mode.start`, `mode.stop` or `http.request`, or run a scene
/// that does one, at any depth of the scenes it runs, waits for a signed-in person to confirm it, and nothing is changed
/// until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AddTile {
    /// The screen's key.
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    /// The new tile's key, unique on its screen: lower-case letters, digits and hyphens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub tile: Option<Slug>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<TileContent>,
    /// The name the tile shows; without it, the name of what it stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// Where it goes; without it, at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<TilePosition>,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it: `config.undo` with the same session
    /// takes back this session's steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for AddTile {
    const NAME: &'static str = "tile.add";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.update`: change a tile's label, icon or what it stands for, or take them away with `unset`. What is not
/// given stays as it is.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// A token's call that makes a key do `profile.switch`, `mode.start`, `mode.stop` or `http.request`, or run a scene
/// that does one, at any depth of the scenes it runs, waits for a signed-in person to confirm it, and nothing is changed
/// until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<TileContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// What to take away from the tile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<TilePart>,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for UpdateTile {
    const NAME: &'static str = "tile.update";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.move`: put a tile elsewhere on its screen (F-SCR-4): before or after another tile, at the end, in the
/// alphabet's order, or on a key of a fixed layout's variant. The other tiles keep their order; where there is no room
/// between two tiles' orders, the screen's tiles are numbered anew in tens.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MoveTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    pub at: TilePosition,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for MoveTile {
    const NAME: &'static str = "tile.move";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.remove`: take a tile off its screen, with where the variants of a fixed layout put it. A tile that a pack
/// or the defaults put there is removed with the removal marker, so that it stays away. It is refused (`tile-in-use`,
/// which names the rule) while a rule, the household's or a mode's, is started by a press on it; the rule is changed
/// first.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for RemoveTile {
    const NAME: &'static str = "tile.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}

/// `tile.bind`: what a gesture on a tile does (F-ACT-7, F-ACT-15): one action, or a list of steps done in their order,
/// in place of what the gesture did before. The step `tile.default` does what the tile does without the binding. A
/// press, a long press and a double press can be bound.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// A token's call that makes a key do `profile.switch`, `mode.start`, `mode.stop` or `http.request`, or run a scene
/// that does one, at any depth of the scenes it runs, waits for a signed-in person to confirm it, and nothing is changed
/// until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct BindTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    pub gesture: Gesture,
    pub action: Binding,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for BindTile {
    const NAME: &'static str = "tile.bind";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.unbind`: a gesture on a tile does again what it does without a binding: a press what the tile stands for, a
/// long press what `core.gesture.long-press` says. A binding that a pack or the defaults made is removed with the
/// removal marker.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UnbindTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    pub gesture: Gesture,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for UnbindTile {
    const NAME: &'static str = "tile.unbind";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.hide-for`: a profile no longer sees a tile of a screen attached to it (`hidden-placements`). A profile that
/// has every screen of the library, without a list of its screens, is refused (`screens-list-needed`): the tiles it
/// hides are written in that list, and a list made up of today's screens would keep it from every screen made later.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// With a token, it changes a profile's list of screens, and waits for a signed-in person to confirm it; nothing is
/// changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct HideTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for HideTile {
    const NAME: &'static str = "tile.hide-for";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `tile.show-for`: a profile sees a tile again that `tile.hide-for` hid from it. A tile the profile sees already
/// changes nothing.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// With a token, it changes a profile's list of screens, and waits for a signed-in person to confirm it; nothing is
/// changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ShowTile {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "String")]
    pub tile: Slug,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for ShowTile {
    const NAME: &'static str = "tile.show-for";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}
