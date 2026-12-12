//! The users of a node (F-USR-1, ADR 0023): the people who manage the household's jukebox through the WebUI, the API
//! and MCP, each with a role of ADR 0013, as ADR 0036 names them. The first of them, an administrator, is made with
//! the setup code ([`crate::setup`]); the others by a user. No operation gives a password or its hash back.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a user may do (ADR 0013, ADR 0036). The node checks it on each operation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Everything: also users, tokens, plugins, sources, secrets and updates. A node always has one at least, once
    /// it is set up.
    Administrator,
    /// Plays from the remote, edits screens, series, cards, rules and limits, corrects progress and counters, views
    /// the history of the profiles it is permitted, activates its own private profile, overrides standing
    /// restrictions and manages public profiles. It does not manage users, tokens, plugins, sources, secrets or
    /// updates.
    Member,
    /// Plays within the limits of a party, which are not built yet; nothing else.
    Guest,
}

/// A user as the API tells it: everything but the password, which the node never gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct User {
    /// The name the user signs in with, which never changes: 1 to 32 lower-case letters, digits and hyphens, starting
    /// with a letter.
    pub name: String,
    pub role: Role,
    /// The profile that owns what the user plays from the remote; none for the household's profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub acting_profile: Option<ConfigKey>,
    /// The user's own private profiles.
    #[schemars(with = "Vec<String>")]
    pub own_profiles: Vec<ConfigKey>,
    /// The profiles the user is permitted besides its own, whose history it may view.
    #[schemars(with = "Vec<String>")]
    pub permitted_profiles: Vec<ConfigKey>,
}

/// `user.list`: every user of the node, in the order of their names.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ListUsers {}

impl Operation for ListUsers {
    const NAME: &'static str = "user.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = UserList;
}

/// The users of a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UserList {
    pub users: Vec<User>,
}

/// `user.create`: makes a user, with no acting profile and no profiles of its own or permitted. Refused with
/// `validation` for a name or a password that breaks the rules (`invalid-name`, `invalid-password`), and with
/// `conflict` for a name a user has (`user-exists`) and before the first administrator is set up (`setup-needed`),
/// which `setup.finish` makes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CreateUser {
    pub name: String,
    pub role: Role,
    /// 8 to 128 characters, any characters. The node keeps a hash of it and never gives it back.
    pub password: String,
}

/// The password is not shown: a command that is printed, as in a log or a failed assertion, does not give it away.
impl core::fmt::Debug for CreateUser {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CreateUser")
            .field("name", &self.name)
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl Operation for CreateUser {
    const NAME: &'static str = "user.create";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = User;
}

/// `user.remove`: takes a user away. Refused with `validation` for a name that is no user's (`no-such-user`), and
/// with `conflict` for the node's last administrator (`last-administrator`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveUser {
    pub name: String,
}

impl Operation for RemoveUser {
    const NAME: &'static str = "user.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `user.set-role`: gives a user another role. Refused with `validation` for a name that is no user's
/// (`no-such-user`), and with `conflict` when the user is the node's last administrator and the role another
/// (`last-administrator`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetRole {
    pub name: String,
    pub role: Role,
}

impl Operation for SetRole {
    const NAME: &'static str = "user.set-role";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `user.set-password`: gives a user a new password in place of the one it had. Refused with `validation` for a name
/// that is no user's (`no-such-user`) or a password that breaks the rules (`invalid-password`). A password that is
/// lost is not replaced this way, but on the device (`jukeletd user password`).
///
/// A user who sets its own password, an administrator too, gives the one it has in `current-password`, so that whoever
/// has its session, as a browser left signed in, cannot take the user over: refused with `validation` without it
/// (`current-password-needed`) and with `authentication` for a wrong one (`current-password-wrong`), which is counted
/// as a failed sign-in is. An administrator who sets another user's password does not give one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetPassword {
    pub name: String,
    /// 8 to 128 characters, any characters.
    pub password: String,
    /// The password the user has now, when it sets its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_password: Option<String>,
}

/// The password is not shown, as for [`CreateUser`].
impl core::fmt::Debug for SetPassword {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SetPassword")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Operation for SetPassword {
    const NAME: &'static str = "user.set-password";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::AdministerOrSelf;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}
