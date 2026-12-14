//! The tokens of the users (ADR 0023, F-USR-2), kept in the identity data beside their sessions, by the hash of the
//! secret: the user, the name, the scopes, the profiles, when the token was made, when it ends and the day it was last
//! used. The secret is given once, when the token is made, and kept nowhere.
//!
//! A token is its user's: what it may do is worked out from the user as the user is when the token is used, so a user
//! who loses a permission loses it in its tokens too, and a user taken away takes its tokens with it.
//!
//! Whether a token has ended is judged by the node's time ([`TokenTime`]), not by the system's clock: a board whose
//! clock jumps ahead would otherwise find every token ended. A token that ended is refused at once, and taken away only
//! while the node's time is trusted (ADR 0018, ADR 0033), so that a clock that was wrong ends none for good.

use super::{
    DAY_SECONDS, Refused, Sessions, Trace, User, Users, new_token, session_hash, token_form,
    untraced, valid_name,
};
use crate::caller::Grants;
use crate::node::utc;
use jukelet_api::token::{SECRET_PREFIX, Scope, Token};
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How many tokens a user has at most.
pub const TOKENS_PER_USER: usize = 32;

/// The hash a token is kept under, SHA-256 of its secret, for what keeps asking about the token without keeping its
/// secret.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hashed(String);

impl Hashed {
    pub fn of(secret: &str) -> Self {
        Self(session_hash(secret))
    }
}

/// Not the hash itself, which a log has no use for.
impl core::fmt::Debug for Hashed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Hashed(..)")
    }
}

/// The time a token is judged by: the node's, in seconds since 1970, and whether the node trusts it. While the node's
/// time is uncertain it is the last trusted time moved on by the time the node ran, where the node had one, as the
/// time the node reports may be ahead of it then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenTime {
    pub now: u64,
    pub trusted: bool,
}

impl TokenTime {
    /// A trusted time, `now` seconds since 1970.
    pub fn trusted(now: u64) -> Self {
        Self { now, trusted: true }
    }

    /// An uncertain time, `now` seconds since 1970: a token that ended by it is refused, and kept.
    pub fn uncertain(now: u64) -> Self {
        Self {
            now,
            trusted: false,
        }
    }
}

/// A token as the identity data keep it, by the hash of its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TokenRecord {
    /// The name of the user the token is of.
    pub(crate) user: String,
    pub(crate) name: String,
    scopes: BTreeSet<Scope>,
    /// The only profiles the token views and acts as; none: every profile its user may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profiles: Option<BTreeSet<ConfigKey>>,
    /// When it was made, in seconds since 1970.
    made: u64,
    /// When it ends, in seconds since 1970.
    expires: u64,
    /// When it was last used, in seconds since 1970, to the day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used: Option<u64>,
}

impl TokenRecord {
    /// Whether the record is one this program keeps: a name it takes, of a user's name, and a scope at least.
    pub(crate) fn invalid(&self) -> Option<&'static str> {
        match () {
            () if valid_name(&self.user).is_err() => Some("its user's name is not one a user has"),
            () if valid_token_name(&self.name).is_err() => Some("its name is not one a token has"),
            () if self.scopes.is_empty() => Some("it has no scope"),
            () => None,
        }
    }

    /// Whether the token has not ended at `now`.
    fn alive(&self, now: u64) -> bool {
        now < self.expires
    }

    fn token(&self) -> Token {
        Token {
            user: self.user.clone(),
            name: self.name.clone(),
            scopes: self.scopes.iter().copied().collect(),
            profiles: (self.profiles.as_ref()).map(|profiles| profiles.iter().cloned().collect()),
            made: utc(self.made.saturating_mul(1000)),
            expires: utc(self.expires.saturating_mul(1000)),
            used: (self.used).map(|used| utc(used.saturating_mul(1000))),
        }
    }
}

/// What a token is to be: its name, its scopes, its profiles and when it ends, in seconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub name: &'a str,
    pub scopes: &'a [Scope],
    pub profiles: Option<&'a [ConfigKey]>,
    pub expires: u64,
    /// The token that asks for this one, where a token asks: the new token gives no more than it, and ends no later
    /// (ADR 0023: a token cannot grant itself rights, and a token that outlived it would be one).
    pub within: Option<Asking<'a>>,
}

/// The token that asks for a new token: its name, of the same user, and the most it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asking<'a> {
    pub name: &'a str,
    pub limit: &'a Grants,
}

/// A token a request carries, as the node found it: its user as the user is now, its name, and the most it gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub user: User,
    pub name: String,
    pub limit: Grants,
}

/// Checks that `name` can name a token: as a user's name, 1 to 32 lower-case ASCII letters, digits and hyphens,
/// starting with a letter.
pub fn valid_token_name(name: &str) -> Result<(), String> {
    valid_name(name).map_err(|_| {
        format!(
            "'{name}' cannot name a token: 1 to 32 lower-case letters, digits and hyphens, starting with a letter, \
             as `assistant` or `kitchen-2`"
        )
    })
}

/// Whether `secret` has the form of a token's secret, which is all a header that is not one is checked against.
pub fn secret_form(secret: &str) -> bool {
    secret.strip_prefix(SECRET_PREFIX).is_some_and(token_form)
}

/// Takes away the tokens of a name that is no user's and, when the time `at` is trusted, those that ended by it.
pub(super) fn prune_tokens(
    users: &super::BTreeMap<String, super::Record>,
    sessions: &mut Sessions,
    at: TokenTime,
) {
    (sessions.tokens)
        .retain(|_, token| users.contains_key(&token.user) && (!at.trusted || token.alive(at.now)));
}

/// Takes away the tokens of a name that is no user's, whatever the time: what the sessions do, by the system's clock.
pub(super) fn forget_tokens_of_no_user(
    users: &super::BTreeMap<String, super::Record>,
    sessions: &mut Sessions,
) {
    (sessions.tokens).retain(|_, token| users.contains_key(&token.user));
}

/// Takes away every token of the user `name`.
pub(super) fn forget_tokens_of(sessions: &mut Sessions, name: &str) {
    sessions.tokens.retain(|_, token| token.user != name);
}

impl Users {
    /// Makes the token `wanted` for the user `user` at the time `at`, once `trace` took it, and returns it with its
    /// secret; the tokens that ended by a trusted time are taken away first. Refused for a user that is none, a name the user has a token of, a user with
    /// [`TOKENS_PER_USER`] tokens already, and a token that could not act as the profile the user acts as: what it
    /// played would go into another profile's history. What the token may do is not checked further: it never does
    /// more than its user may when it is used.
    pub fn make_token_traced(
        &self,
        user: &str,
        wanted: &Wanted<'_>,
        at: TokenTime,
        trace: Trace<'_>,
    ) -> Result<(Token, String), Refused> {
        valid_token_name(wanted.name).map_err(Refused::Name)?;
        let secret = format!("{SECRET_PREFIX}{}", new_token()?);
        let hash = session_hash(&secret);
        let scopes: BTreeSet<Scope> = wanted.scopes.iter().copied().collect();
        let profiles: Option<BTreeSet<ConfigKey>> =
            (wanted.profiles).map(|profiles| profiles.iter().cloned().collect());
        let made = self.change_sessions(trace, |users, sessions| {
            let record = users.get(user).ok_or(Refused::NoSuchUser)?;
            let limit = Grants::of_token(
                &scopes.iter().copied().collect::<Vec<_>>(),
                profiles.as_ref(),
                &record.own_profiles,
            );
            if let Some(asking) = wanted.within {
                // The asking token as it is kept: one that is gone by now gives nothing.
                let ends = (sessions.tokens.values())
                    .find(|token| token.user == user && token.name == asking.name)
                    .filter(|token| token.alive(at.now))
                    .map(|token| token.expires);
                if !asking.limit.covers(&limit) || ends.is_none_or(|ends| wanted.expires > ends) {
                    return Err(Refused::TokenGivesMore);
                }
            }
            let caller = (record.user(user).caller())
                .and_then(|caller| caller.with_token(wanted.name, &limit));
            if let Err(cannot) = caller {
                return Err(Refused::TokenCannotAct(cannot.0));
            }
            prune_tokens(users, sessions, at);
            let own = (sessions.tokens.values()).filter(|token| token.user == user);
            if own.clone().any(|token| token.name == wanted.name) {
                return Err(Refused::TokenExists);
            }
            if own.count() >= TOKENS_PER_USER {
                return Err(Refused::TooManyTokens);
            }
            let record = TokenRecord {
                user: user.to_owned(),
                name: wanted.name.to_owned(),
                scopes: scopes.clone(),
                profiles: profiles.clone(),
                made: at.now,
                expires: wanted.expires,
                used: None,
            };
            let token = record.token();
            sessions.tokens.insert(hash, record);
            Ok((token, true))
        })?;
        Ok((made, secret))
    }

    /// When the token `name` of the user `user` ends, in seconds since 1970; none for a token that is none or ended at
    /// `now`.
    pub fn token_ends(&self, user: &str, name: &str, now: u64) -> Result<Option<u64>, Refused> {
        self.read_sessions(|_, sessions| {
            (sessions.tokens.values())
                .find(|token| token.user == user && token.name == name && token.alive(now))
                .map(|token| token.expires)
        })
    }

    /// The tokens that have not ended at `now`, of the user `user` or, for none, of every user, in the order of their
    /// users and names.
    pub fn tokens(&self, user: Option<&str>, now: u64) -> Result<Vec<Token>, Refused> {
        self.read_sessions(|users, sessions| {
            let mut tokens: Vec<Token> = (sessions.tokens.values())
                .filter(|token| users.contains_key(&token.user) && token.alive(now))
                .filter(|token| user.is_none_or(|user| token.user == user))
                .map(TokenRecord::token)
                .collect();
            tokens.sort_by(|a, b| (&a.user, &a.name).cmp(&(&b.user, &b.name)));
            tokens
        })
    }

    /// Ends the token `name` of the user `user` at once, once `trace` took it. Refused for a token that is none.
    pub fn revoke_token_traced(
        &self,
        user: &str,
        name: &str,
        trace: Trace<'_>,
    ) -> Result<(), Refused> {
        self.change_sessions(trace, |_, sessions| {
            let before = sessions.tokens.len();
            (sessions.tokens).retain(|_, token| token.user != user || token.name != name);
            match sessions.tokens.len() < before {
                true => Ok(((), true)),
                false => Err(Refused::NoSuchToken),
            }
        })
    }

    /// The token whose secret is `secret` at `now`, if it has not ended and its user is one, with its user as the user
    /// is now. When it was last used on another day, the day it is used now is written.
    pub fn token(&self, secret: &str, now: u64) -> Result<Option<Carried>, Refused> {
        if !secret_form(secret) {
            return Ok(None);
        }
        self.token_hashed(&Hashed::of(secret), now)
    }

    /// [`Users::token`] by the hash of the secret, for what asks about a token for longer than a request and keeps no
    /// secret, as a stream.
    pub fn token_hashed(&self, hashed: &Hashed, now: u64) -> Result<Option<Carried>, Refused> {
        let hash = &hashed.0;
        let found = |users: &super::BTreeMap<String, super::Record>, sessions: &Sessions| {
            let token = sessions.tokens.get(hash).filter(|token| token.alive(now))?;
            let record = users.get(&token.user)?;
            let scopes: Vec<Scope> = token.scopes.iter().copied().collect();
            let carried = Carried {
                user: record.user(&token.user),
                name: token.name.clone(),
                limit: Grants::of_token(&scopes, token.profiles.as_ref(), &record.own_profiles),
            };
            Some((carried, token.used))
        };
        let Some((carried, used)) = self.read_sessions(found)? else {
            return Ok(None);
        };
        if used.is_some_and(|used| now.saturating_sub(used) < DAY_SECONDS) {
            return Ok(Some(carried));
        }
        // Written as the file has it when held, as another program may have revoked the token meanwhile.
        self.change_sessions(&mut untraced, |users, sessions| {
            let Some((carried, _)) = found(users, sessions) else {
                return Ok((None, false));
            };
            if let Some(token) = sessions.tokens.get_mut(hash) {
                token.used = Some(now);
            }
            Ok((Some(carried), true))
        })
    }
}
