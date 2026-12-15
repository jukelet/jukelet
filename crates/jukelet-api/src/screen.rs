//! Screens of the library, as the household shares them between profiles (F-SCR-1), and the commands that make,
//! change and remove one (F-MCP-3).

use crate::config::Edited;
use crate::tile::{TileContent, TileIcon};
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `screen.users`: the profiles that use a screen of the library (F-SCR-1): those that can
/// be chosen on a station of the node and have the screen, attached to them or, without a list of screens, as every
/// one of the library. A change to the screen shows for all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Users {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
}

impl Operation for Users {
    const NAME: &'static str = "screen.users";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Used;
}

/// The profiles that use a screen, in the order of their keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Used {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[schemars(with = "Vec<String>")]
    pub profiles: Vec<ConfigKey>,
}

/// `screen.list`: the screens of the library, in the order of their keys, each with its name and how many tiles it has.
/// A screen's tiles are read with `screen.get`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ListScreens {}

impl Operation for ListScreens {
    const NAME: &'static str = "screen.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ScreenList;
}

/// The screens of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScreenList {
    pub screens: Vec<ListedScreen>,
}

/// A screen of the library, in short.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ListedScreen {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    pub name: String,
    pub tiles: u32,
}

/// `screen.get`: a screen of the library with its tiles in the screen's order, each with its key, which the commands
/// `tile.*` name it by, its order, its label and what it stands for: what to read before adding, moving or changing a
/// tile. Which profiles hide a tile is not said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct GetScreen {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
}

impl Operation for GetScreen {
    const NAME: &'static str = "screen.get";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ScreenDetails;
}

/// A screen of the library and its tiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ScreenDetails {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    pub name: String,
    /// `automatic` or `fixed`.
    pub layout: String,
    /// The grids a fixed layout has variants for, as `8x4`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    /// The tiles in the screen's order.
    pub tiles: Vec<TileDetails>,
}

/// A tile of a screen, as the configuration says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TileDetails {
    #[schemars(with = "String")]
    pub tile: Slug,
    /// Where it comes in the screen's order; lower is earlier, and tiles of one order come by their keys.
    pub order: i32,
    /// Its own label, where it has one; otherwise it is named after what it stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// What it stands for, as `tile.add` takes it; nothing for a tile that only shows its label and icon, or a
    /// widget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<TileContent>,
    /// The gestures that it binds to actions of their own: `press`, `long-press`, `double-press`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound: Vec<String>,
    /// Where the variants of a fixed layout put it, by the grid, as `[row, column]` counted from 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<TileCell>,
    /// The profiles it names, as a key that switches to one does, or its behaviours for one. A profile the caller may
    /// not be told of reads `private`, here and wherever the tile names it, as `config.get` shows it; the tile is
    /// listed under its own key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
}

/// Where a variant of a fixed layout puts a tile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TileCell {
    pub variant: String,
    pub row: u8,
    pub column: u8,
}

/// How a screen lays its tiles out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutMode {
    /// In the screen's order, flowed along the rows and paged, on every grid.
    Automatic,
    /// As the variants of the layout say for their grids, which `tile.add` and `tile.move` fill with `cell`, and
    /// automatically on any other grid.
    Fixed,
}

/// A screen's layout template: a template's key, or `false` for none, not even the household's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TemplateChoice {
    Template(String),
    None(bool),
}

/// What of a screen `screen.update` can take away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenPart {
    /// The screen's own template: it has the household's or its profile's again.
    Template,
    /// The screen's own layout: it is automatic again, with the variants it had kept for a later `fixed`.
    Layout,
}

/// `screen.create`: make a new screen of the library, with its name and, as wished, a layout template and its
/// layout. It has no tiles yet: `tile.add` puts them on it, and one tile of another screen opens it
/// (`content: { screen: <key> }`). A profile with a list of its screens sees it once the screen is attached to it.
/// Without `screen`, its key is made from its name, and the answer says it.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CreateScreen {
    /// The new screen's key: lower-case letters, digits and hyphens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub screen: Option<ConfigKey>,
    /// The name shown to people.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateChoice>,
    /// Without it, automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LayoutMode>,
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

impl Operation for CreateScreen {
    const NAME: &'static str = "screen.create";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `screen.update`: change a screen's name, layout template or layout, or take the template or the layout away
/// with `unset`. What is not given stays as it is. A layout turned `automatic` keeps the variants of its
/// fixed layout, for when it is turned `fixed` again. A screen without variants made `fixed` is given its first ones
/// around the slots of its template, so a change of its template in the same call is refused
/// (`template-and-layout`): the template is changed first, and the layout made fixed in a second call.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateScreen {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<LayoutMode>,
    /// What to take away from the screen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<ScreenPart>,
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

impl Operation for UpdateScreen {
    const NAME: &'static str = "screen.update";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `screen.remove`: take a screen out of the library, with its tiles. The lists that attach it, a profile's `screens`
/// and a mode's, give it up in the same step, which needs what `config.change` needs to edit them: the permission to
/// edit rules for a mode's, to manage the profile for a profile's; a refusal names the list. It is refused
/// (`screen-in-use`, which says what needs it) while it is a profile's home, a mode's or a profile's only screen,
/// opened by a tile of another screen or pressed by a rule; those are changed first. A screen that a pack or the
/// defaults have is removed with the removal marker, so that it stays away.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveScreen {
    #[schemars(with = "String")]
    pub screen: ConfigKey,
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

impl Operation for RemoveScreen {
    const NAME: &'static str = "screen.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}
