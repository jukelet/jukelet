//! Signing in and out (ADR 0023): how a person in a browser becomes a user of the node, and stops being one.
//!
//! A user signs in with a name and a password. The node answers with a cookie, [`COOKIE`], which the browser sends
//! with every request after: HTTP-only, so that no script of a page reads it, and same-site, so that no page of another
//! site makes the browser send it. A command of a signed-in user also carries the session's anti-forgery token in the
//! header [`ANTI_FORGERY`], which `session.status` gives a page of the node's own and no other site can read, and an
//! `Origin` of the node's own address.
//!
//! A program on the node's own machine needs no session: what it asks without one, it asks as that machine.

use crate::user::Role;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The name of the cookie of a session.
pub const COOKIE: &str = "jukelet-session";

/// The name of the header that carries a session's anti-forgery token with each of its commands.
pub const ANTI_FORGERY: &str = "jukelet-anti-forgery";

/// The name of the cookie that names the browser a user signed in on, which the browser sends with `session.sign-in`
/// only.
pub const DEVICE_COOKIE: &str = "jukelet-device";

/// `session.sign-in`: signs a user in with its name and its password, and sets the session's cookie and the cookie
/// [`DEVICE_COOKIE`], which names the browser as one the user signed in on. Refused with `authentication` when the name
/// or the password is wrong (`sign-in-failed`, which does not say which), and with `throttled` after too many failed
/// tries (`too-many-attempts`), with the seconds to wait in the header `Retry-After`. Failed tries are counted for the
/// browser where it brings the cookie of a user it signed in on, and only for it; else for the name and for the
/// sender, so that the tries of strangers keep no one from signing in where it signed in before.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SessionSignIn {
    pub name: String,
    pub password: String,
}

/// The password is not shown: a command that is printed, as in a log or a failed assertion, does not give it away.
impl core::fmt::Debug for SessionSignIn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionSignIn")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Operation for SessionSignIn {
    const NAME: &'static str = "session.sign-in";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Anyone;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Session;
}

/// `session.sign-out`: ends the session the request carries, if it carries one, and takes its cookie away.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SessionSignOut {}

impl Operation for SessionSignOut {
    const NAME: &'static str = "session.sign-out";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::Anyone;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Session;
}

/// `session.status`: who the node takes the caller for, and whether the node waits for its first administrator.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SessionStatus {}

impl Operation for SessionStatus {
    const NAME: &'static str = "session.status";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Anyone;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Session;
}

/// Who the node takes the caller of a request for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Session {
    pub caller: SessionCaller,
    /// The signed-in user's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// The signed-in user's role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// The session's anti-forgery token: every command of the session sends it in the header `jukelet-anti-forgery`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anti_forgery: Option<String>,
    /// Whether the node has no user yet: `setup.finish` makes the first, an administrator.
    pub setup_needed: bool,
    /// The operations the caller may call, by name, in the order of their names, as far as their permission says
    /// before a call is read: what the caller's grants give and, for a call made with a token, what a token may call
    /// without a person's confirmation. One about a profile is among them only for a caller that may view, or act as,
    /// some profile, and may still be refused for the profile, the station or the section of the configuration it
    /// names. Given by `session.status` alone, and not to a caller who has not signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operations: Option<Vec<String>>,
}

/// Whom the node takes a caller for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SessionCaller {
    /// A signed-in user.
    User,
    /// A program on the node's own machine, which needs no sign-in.
    Local,
    /// Nobody the node knows: a caller who has not signed in.
    Nobody,
}
