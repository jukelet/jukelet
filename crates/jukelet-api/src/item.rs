//! Items of the household's sources as the household names and shows them, changed one at a time (F-SRC-6,
//! F-MCP-3).

use crate::config::Edited;
use crate::tile::TileIcon;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What of an item `item.update` can take away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ItemPart {
    /// Its own name: its source's applies again.
    Label,
    /// Its own icon.
    Icon,
    /// Whether it is hidden: it is shown again.
    Hidden,
}

/// `item.update`: the name and icon an item is shown with wherever a tile gives none, and whether it is hidden, for
/// everyone or, with `profile`, for one profile (the behaviours `core.label`, `core.icon` and `core.hidden` of the
/// item). What is not given stays as it is; `unset` takes a value away. The item is named by its identifier, of one the
/// node knows: on a screen, among the entries of a series or a collection, or with values of its own already; another
/// is refused with `unknown-item`.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateItem {
    /// The item's Jukelet identifier (`itm_…`).
    pub item: String,
    /// The profile the values are for; without it, everyone's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// The name it is shown with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// Whether it is left out of the screens it is placed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// What to take away from the item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<ItemPart>,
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

impl Operation for UpdateItem {
    const NAME: &'static str = "item.update";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}
