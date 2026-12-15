//! Static collections of the household, changed one thing at a time (F-COL-1, F-MCP-3): lists of items the household
//! makes, which a tile stands for.
//!
//! Each command here makes its change in the household's documents as `config.change` would, checked as a whole, as
//! one step of the configuration's history that `config.undo` takes back; with `dry-run` it answers what it would
//! change and changes nothing. A collection made by a rule (`smart`) is not changed here (`not-static`). A position in
//! a collection is counted from 1, as `config.get` lists its items.

use crate::config::Edited;
use crate::tile::TileItem;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `collection.create`: make a new static collection, with its name and, as wished, its first items, each as
/// `source.search` answers it, by its `source` and `path`, or by its identifier where the node knows the item. Without
/// `collection`, its key is made from its name, and the answer says it. A tile stands for it with
/// `content: { collection: <key> }`.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CreateCollection {
    /// The new collection's key: lower-case letters, digits and hyphens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub collection: Option<ConfigKey>,
    /// The name shown to people.
    pub name: String,
    /// Its items, in their order: at least one, as a static collection lists.
    #[schemars(length(min = 1))]
    pub items: Vec<TileItem>,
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

impl Operation for CreateCollection {
    const NAME: &'static str = "collection.create";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `collection.add`: put an item into a static collection, at `position` (counted from 1) or at its end.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AddToCollection {
    #[schemars(with = "String")]
    pub collection: ConfigKey,
    pub item: TileItem,
    /// Where it goes, counted from 1; without it, at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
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

impl Operation for AddToCollection {
    const NAME: &'static str = "collection.add";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `collection.remove-item`: take the item at `position` (counted from 1) out of a static collection. A static
/// collection holds at least one item, so its last item is refused (`last-item`): `collection.remove` takes the
/// collection away instead.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveFromCollection {
    #[schemars(with = "String")]
    pub collection: ConfigKey,
    /// The item's position, counted from 1.
    pub position: u32,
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

impl Operation for RemoveFromCollection {
    const NAME: &'static str = "collection.remove-item";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `collection.move-item`: move the item at `from` to `to` in a static collection, both counted from 1; the others keep
/// their order.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MoveInCollection {
    #[schemars(with = "String")]
    pub collection: ConfigKey,
    /// The item's position now, counted from 1.
    pub from: u32,
    /// Its position after the move, counted from 1.
    pub to: u32,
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

impl Operation for MoveInCollection {
    const NAME: &'static str = "collection.move-item";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `collection.remove`: take a static collection out of the household. It is refused (`collection-in-use`, which says
/// what names it) while a tile stands for it or anything else names it; those are changed first. A collection that a
/// pack or the defaults have is removed with the removal marker.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveCollection {
    #[schemars(with = "String")]
    pub collection: ConfigKey,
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

impl Operation for RemoveCollection {
    const NAME: &'static str = "collection.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}
