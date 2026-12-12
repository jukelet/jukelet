//! Tokens (ADR 0023, F-USR-2): what a program carries to call the API as a user, never with more than the user may do.
//!
//! A signed-in user makes a token with a name, scopes and a time it lasts. The node answers with the token's secret
//! once and keeps only its hash; a program sends the secret with each request in the header `Authorization` as
//! `Bearer <secret>`. What a call made with a token may do is what its user may do now and its scopes give: a user
//! who loses a permission loses it in each of its tokens too. A token's profiles, where it names some, are the only
//! profiles it views and acts as.
//!
//! A call made with a token is refused for the operations that a person confirms first (ADR 0023), as each says
//! ([`crate::Operation::BY_TOKEN`]), and for an edit of the configuration other than of its screens, templates,
//! series, collections, trees, items, behaviours and cards: rules, limits, modes, profiles and the node's settings.
//! A token whose user acts as a profile that the token may not act as is refused, rather than acting as another
//! profile.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the secret of every token begins with, so that it is told from other secrets where it is found.
pub const SECRET_PREFIX: &str = "jukelet-";

/// For how many days a token lasts when the call that makes it does not say.
pub const DAYS: u32 = 90;

/// For how many days a token lasts at most.
pub const DAYS_MOST: u32 = 365;

/// What a token may do, as far as its user may.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "TokenScope")]
pub enum Scope {
    /// View the history and statistics of profiles.
    Read,
    /// Control playback, act as profiles and activate the user's own private profiles.
    Control,
    /// Edit screens, series and cards, and administer the node, but for what a person confirms first: among it an edit of
    /// rules, limits, modes, profiles or the node's settings.
    Administration,
}

/// A token as the API tells it: everything but its secret, which the node gives once, when it makes the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Token {
    /// The user the token belongs to.
    pub user: String,
    /// The token's name, which no other token of its user has.
    pub name: String,
    pub scopes: Vec<Scope>,
    /// The only profiles the token views and acts as; none: every profile its user may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<String>>")]
    pub profiles: Option<Vec<ConfigKey>>,
    /// When the token was made, in UTC as RFC 3339 writes it.
    pub made: String,
    /// When the token ends, in UTC as RFC 3339 writes it.
    pub expires: String,
    /// When the token was first used on the last day it was used, in UTC as RFC 3339 writes it; none if it was never
    /// used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<String>,
}

/// `token.make`: makes a token for the caller's user, and answers with its secret, which no other call gives.
/// Refused with `validation` for a caller without a user (`no-user`), a name that cannot name a token
/// (`invalid-name`), no scope or a time out of bounds (`invalid-token`), and a token that could not act as the profile
/// its user acts as (`acting-profile-left-out`) or names a profile the user may not act as (`no-such-profile`); with
/// `conflict` for a name the user has a token of (`token-exists`) and for a user with as many tokens as a user may have
/// (`too-many-tokens`, 32).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MakeToken {
    /// 1 to 32 lower-case letters, digits and hyphens, starting with a letter.
    pub name: String,
    /// One scope at least.
    pub scopes: Vec<Scope>,
    /// The only profiles the token may view and act as; none: every profile its user may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<String>>")]
    pub profiles: Option<Vec<ConfigKey>>,
    /// For how many days the token lasts: 1 to 365; 90 if not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
}

impl Operation for MakeToken {
    const NAME: &'static str = "token.make";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = MadeToken;
}

/// A token just made, with its secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MadeToken {
    pub token: Token,
    /// What a program sends as `Authorization: Bearer <secret>`. The node keeps only its hash and never gives it again.
    pub secret: String,
}

/// The secret is not shown: an answer that is printed, as in a log or a failed assertion, does not give it away.
impl core::fmt::Debug for MadeToken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MadeToken")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// `token.list`: the tokens the caller may see that have not ended, in the order of their users and names: those of
/// the caller's user, or every user's for a caller that may administer the node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ListTokens {}

impl Operation for ListTokens {
    const NAME: &'static str = "token.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = TokenList;
}

/// The tokens a caller may see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TokenList {
    pub tokens: Vec<Token>,
}

/// `token.revoke`: ends a token at once. Refused with `validation` for a token that is no user's (`no-such-token`), and
/// for a caller without a user that names none (`no-user`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RevokeToken {
    /// The user whose token it is; none: the caller's own user. Another user's token needs the permission to
    /// administer the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub name: String,
}

impl Operation for RevokeToken {
    const NAME: &'static str = "token.revoke";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::AdministerOrSelf;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}
