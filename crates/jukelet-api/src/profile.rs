//! Profiles of the household, changed one thing at a time (F-PRF-1, F-MCP-3): who listens, with their name, voice,
//! ceiling of the volume and screens.
//!
//! Each command here makes its change in the household's documents as `config.change` would, checked as a whole, as
//! one step of the configuration's history that `config.undo` takes back; with `dry-run` it answers what it would
//! change and changes nothing. A profile the caller may not be told of is answered as one there is not.
//!
//! A change of a profile is an edit of the section `profiles`, which needs the permission to manage profiles (every
//! profile, for a private one); with a token a signed-in person confirms it first, and nothing is changed until then.

use crate::config::Edited;
use crate::tile::TileIcon;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// When a station goes back from a profile to its default one (F-PRF-8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProfileReturn {
    /// How long nobody touches a surface of the station: a whole number and `s`, `m` or `h`, as `30m` or `4h`.
    pub after_inactivity: String,
    /// Whether the time does not count while the profile's own session on the station's output starts or plays.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub stay_while_own_session_plays: bool,
}

/// What of a profile `profile.update` can take away, so that the household's value applies again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ProfilePart {
    /// The icon beside its name.
    Icon,
    /// Its language: the household's applies.
    Language,
    /// Its voice: the household's applies.
    Voice,
    /// The ceiling of the volume keys: they go up to 100.
    VolumeMax,
    /// Whether its history is kept: as the household and its visibility say.
    History,
    /// Whether its interactions are recorded for statistics: on, where history is kept.
    Statistics,
    /// The return to the station's default profile: a public profile stays until someone switches.
    Return,
}

/// `profile.create`: make a new profile of the household, with its name and its home screen. Without `screens` it has
/// every screen of the library, those made later too; with them, it has those, its home among them. Without
/// `profile`, its key is made from its name, and the answer says it; a key in use, or kept by a pack or the defaults,
/// is refused with `key-taken`, whoever has it. A new profile is public: whether it is offered on a station is the
/// station's to say, which an administrator changes.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first, and
/// nothing is changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CreateProfile {
    /// The new profile's key: lower-case letters, digits and hyphens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// The name shown to people.
    pub name: String,
    /// The screen the profile starts on, by its key.
    #[schemars(with = "String")]
    pub home: ConfigKey,
    /// The screens of the library it has, by their keys; its home is put first where it is not among them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<String>>")]
    pub screens: Option<Vec<ConfigKey>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// A language tag, as `pl`; without it, the household's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A voice of the household's speech, by its key; without it, the household's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub voice: Option<ConfigKey>,
    /// The highest volume the volume keys go to for it, in per cent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_max: Option<u8>,
    /// Whether its history is kept, where the household keeps history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<bool>,
    /// Whether its interactions are recorded for statistics, where its history is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statistics: Option<bool>,
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_to_default: Option<ProfileReturn>,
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

impl Operation for CreateProfile {
    const NAME: &'static str = "profile.create";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `profile.update`: change a profile's name, icon, language, voice, ceiling of the volume keys, whether its history
/// and statistics are kept and when a station goes back from it to its default profile, or take them away with
/// `unset`. What is not given stays as it is. Its PIN and whether it is private are not changed here.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first, and
/// nothing is changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateProfile {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<TileIcon>,
    /// A language tag, as `pl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A voice of the household's speech, by its key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub voice: Option<ConfigKey>,
    /// The highest volume the volume keys go to for it, in per cent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_max: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statistics: Option<bool>,
    #[serde(default, rename = "return", skip_serializing_if = "Option::is_none")]
    pub return_to_default: Option<ProfileReturn>,
    /// What to take away from the profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<ProfilePart>,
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

impl Operation for UpdateProfile {
    const NAME: &'static str = "profile.update";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `profile.remove`: take a profile out of the household. Its values for screens, tiles, items and modes
/// (`behaviours.profiles.<profile>`) go with it, in the same step, as edits of those sections are checked. It is refused
/// (`profile-in-use`, which says what names it) while anything else names it: a station, a rule's scope, a key that
/// switches to it, the household's profile; those are changed first. What the node keeps of it, its history and
/// progress, is not deleted. A profile that a pack or the defaults have is removed with the removal marker.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveProfile {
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

impl Operation for RemoveProfile {
    const NAME: &'static str = "profile.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}

/// `profile.attach-screen`: a profile has a screen of the library, at the end of its list of screens. A profile
/// without a list has every screen already, and one that has the screen changes nothing.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AttachScreen {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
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

impl Operation for AttachScreen {
    const NAME: &'static str = "profile.attach-screen";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `profile.detach-screen`: a profile no longer has a screen of the library, with the tiles it hid on it. Its home
/// screen is refused (`screen-in-use`): another is made its home first. A profile without a list of its screens is
/// refused (`screens-list-needed`), as a list made of today's screens would keep it from every screen made later. A
/// screen it does not have changes nothing.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DetachScreen {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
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

impl Operation for DetachScreen {
    const NAME: &'static str = "profile.detach-screen";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `profile.set-home`: the screen a profile starts on. A profile with a list of its screens takes only one of them
/// (`screen-not-attached`): `profile.attach-screen` attaches it first.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetHome {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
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

impl Operation for SetHome {
    const NAME: &'static str = "profile.set-home";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}
