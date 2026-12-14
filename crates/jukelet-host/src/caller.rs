//! Who asks the node: the caller of an operation of the API, and what it may do (ADR 0013, ADR 0023, ADR 0036).
//!
//! Every operation of the node's API is asked by a [`Caller`]: a user with a role, whoever uses the API on the machine
//! the node runs on, or someone who has not signed in. The caller names the profile it acts as and holds the grants
//! its role gives. An operation decides from its caller what it may do, as ADR 0023 says every command handler does,
//! with [`crate::permissions`]; what carries a request to the node, the HTTP server, the page of the demo or a program
//! of the machine, only says who asks, so that every way in passes the same check.
//!
//! The grants are worked out from the role in one place, [`Grants::of`], which is ADR 0013's table of permissions.
//! A caller never holds more than its role gives: a narrower one is made with [`Caller::within`], which can only take
//! grants away, and a token's with [`Caller::with_token`], within what its scopes give ([`Grants::of_token`]).

use jukelet_api::token::Scope;
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// The role of a user (ADR 0013; ADR 0036 names the role Member). The identity data keep it by the name of its
/// variant in lower case, as the API names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Manages the node: everything a member may, and users, tokens, plugins, sources, secrets and updates.
    Administrator,
    /// Plays from the remote, edits screens and rules, overrides restrictions, activates its own private profiles
    /// and views the history of the profiles permitted to it.
    Member,
    /// Plays within the limits of a party (ADR 0013). Parties do not exist, so a guest is granted nothing.
    Guest,
}

/// The profiles a grant covers: every profile of the household, or only some.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Every profile, also one configured later.
    Every,
    /// These profiles and no other; none if the set is empty.
    Only(BTreeSet<ConfigKey>),
}

impl Access {
    /// No profile.
    pub fn none() -> Self {
        Self::Only(BTreeSet::new())
    }

    /// Whether a profile is covered.
    pub fn allows(&self, profile: &ConfigKey) -> bool {
        match self {
            Self::Every => true,
            Self::Only(profiles) => profiles.contains(profile),
        }
    }

    /// The profiles covered by this or by `other`.
    fn or(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Every, _) | (_, Self::Every) => Self::Every,
            (Self::Only(these), Self::Only(those)) => Self::Only(these | those),
        }
    }

    /// The profiles covered by this and by `limit`.
    fn and(&self, limit: &Self) -> Self {
        match (self, limit) {
            (Self::Every, other) | (other, Self::Every) => other.clone(),
            (Self::Only(these), Self::Only(those)) => Self::Only(these & those),
        }
    }
}

/// Which profiles a caller may manage (ADR 0013): create, change and remove in the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileScope {
    /// None.
    None,
    /// The public ones: every profile that is no user's own private profile.
    Public,
    /// Every profile, private ones too.
    Every,
}

/// What a caller may do: the permissions of ADR 0013 that operations of the API check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grants {
    /// May play, pause, stop and change the volume from the remote.
    pub control_playback: bool,
    /// May edit screens, series and cards: what the surfaces show and what their keys do.
    pub edit_screens: bool,
    /// May edit rules and limits, and correct progress and counters.
    pub edit_rules: bool,
    /// The private profiles the caller may make the active profile of a station (F-PRF-3).
    pub activate_private: Access,
    /// May lift a standing restriction until a time it chooses: an override (F-RULE-7, C-01).
    pub override_restrictions: bool,
    /// The profiles whose history and statistics the caller may view (F-STAT-4). A query of history covers these
    /// profiles and no other.
    pub see_profiles: Access,
    /// The profiles the caller may manage.
    pub manage_profiles: ProfileScope,
    /// May manage users, tokens, plugins, sources, secrets and updates, and read the audit trail, which says who did
    /// what on the node.
    pub administer: bool,
}

impl Grants {
    /// What a role grants a user whose own private profiles are `own` and who is permitted the profiles `permitted`
    /// (ADR 0013's table, with Member for Parent):
    ///
    /// | Grant | Administrator | Member | Guest |
    /// |---|---|---|---|
    /// | control playback | yes | yes | no, as parties do not exist |
    /// | edit screens, series and cards | yes | yes | no |
    /// | edit rules and limits; correct progress and counters | yes | yes | no |
    /// | activate private profiles | own and permitted | own | none |
    /// | override standing restrictions | yes | yes | no |
    /// | see profiles (view history and statistics) | every | permitted | none |
    /// | manage profiles | every | public | none |
    /// | administer (manage users, tokens, plugins, sources, secrets, updates; read the audit trail) | yes | no | no |
    pub fn of(role: Role, own: &Access, permitted: &Access) -> Self {
        match role {
            Role::Administrator => Self {
                activate_private: own.or(permitted),
                see_profiles: Access::Every,
                ..Self::every()
            },
            Role::Member => Self {
                control_playback: true,
                edit_screens: true,
                edit_rules: true,
                activate_private: own.clone(),
                override_restrictions: true,
                see_profiles: permitted.clone(),
                manage_profiles: ProfileScope::Public,
                administer: false,
            },
            Role::Guest => Self::none(),
        }
    }

    /// Nothing.
    pub fn none() -> Self {
        Self {
            control_playback: false,
            edit_screens: false,
            edit_rules: false,
            activate_private: Access::none(),
            override_restrictions: false,
            see_profiles: Access::none(),
            manage_profiles: ProfileScope::None,
            administer: false,
        }
    }

    /// Everything: as a limit, it takes nothing away.
    pub fn every() -> Self {
        Self {
            control_playback: true,
            edit_screens: true,
            edit_rules: true,
            activate_private: Access::Every,
            override_restrictions: true,
            see_profiles: Access::Every,
            manage_profiles: ProfileScope::Every,
            administer: true,
        }
    }

    /// Whether a caller with these grants may act as a profile: one whose history it may view, or a private one it
    /// may activate. What a caller plays goes into its acting profile's history.
    pub fn may_act_as(&self, profile: &ConfigKey) -> bool {
        self.see_profiles.allows(profile) || self.activate_private.allows(profile)
    }

    /// Whether these grants let a caller change some part of the configuration.
    pub fn may_edit(&self) -> bool {
        self.edit_screens
            || self.edit_rules
            || self.manage_profiles != ProfileScope::None
            || self.administer
    }

    /// The most a token of the scopes `scopes` gives (ADR 0023), for a user whose own private profiles are `own`:
    /// `read` views the history of profiles; `control` controls playback and activates the user's own private
    /// profiles, never another user's; `administration` edits screens, series, cards, rules and limits, manages
    /// profiles and administers the node. Where the token names `profiles`, it views and acts as these alone, and
    /// manages none. A user's grants [`within`](Caller::within) this limit are the token's.
    pub fn of_token(
        scopes: &[Scope],
        profiles: Option<&BTreeSet<ConfigKey>>,
        own: &BTreeSet<ConfigKey>,
    ) -> Self {
        let read = scopes.contains(&Scope::Read);
        let control = scopes.contains(&Scope::Control);
        let administration = scopes.contains(&Scope::Administration);
        let only = |all: Access| match profiles {
            Some(profiles) => all.and(&Access::Only(profiles.clone())),
            None => all,
        };
        Self {
            control_playback: control,
            edit_screens: administration,
            edit_rules: administration,
            activate_private: match control {
                true => only(Access::Only(own.clone())),
                false => Access::none(),
            },
            override_restrictions: control,
            see_profiles: match read {
                true => only(Access::Every),
                false => Access::none(),
            },
            manage_profiles: match (administration, profiles) {
                (true, None) => ProfileScope::Every,
                _ => ProfileScope::None,
            },
            administer: administration,
        }
    }

    /// Whether these grants give everything `other` gives: a token that `other` limits gives no more than one these
    /// limit.
    pub fn covers(&self, other: &Self) -> bool {
        let access = |these: &Access, those: &Access| match (these, those) {
            (Access::Every, _) => true,
            (Access::Only(_), Access::Every) => false,
            (Access::Only(these), Access::Only(those)) => those.is_subset(these),
        };
        (self.control_playback || !other.control_playback)
            && (self.edit_screens || !other.edit_screens)
            && (self.edit_rules || !other.edit_rules)
            && access(&self.activate_private, &other.activate_private)
            && (self.override_restrictions || !other.override_restrictions)
            && access(&self.see_profiles, &other.see_profiles)
            && self.manage_profiles >= other.manage_profiles
            && (self.administer || !other.administer)
    }

    /// What these grants and `limit` both give.
    fn and(&self, limit: &Self) -> Self {
        Self {
            control_playback: self.control_playback && limit.control_playback,
            edit_screens: self.edit_screens && limit.edit_screens,
            edit_rules: self.edit_rules && limit.edit_rules,
            activate_private: self.activate_private.and(&limit.activate_private),
            override_restrictions: self.override_restrictions && limit.override_restrictions,
            see_profiles: self.see_profiles.and(&limit.see_profiles),
            manage_profiles: self.manage_profiles.min(limit.manage_profiles),
            administer: self.administer && limit.administer,
        }
    }
}

/// Who asks for an operation of the API: a user, whoever uses the API on this machine, or someone who has not signed
/// in; the profile it acts as; and what it may do.
///
/// A caller does not answer as its role: its role decides its grants when it is made, and an operation decides from
/// the grants. A narrower caller, as a token's, has fewer grants and the same role, so a decision taken from the role
/// would let it do what its scopes leave out (ADR 0023: a token can never exceed its user's permissions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    user: Option<String>,
    /// The integration of the configuration that asks, by its key; none for a person.
    integration: Option<ConfigKey>,
    acting_profile: Option<ConfigKey>,
    grants: Grants,
    /// Whether the caller has not signed in: no user, and not this machine.
    anonymous: bool,
    /// The session the user asks in, by the hash the node keeps it under, if it asks in one.
    session: Option<String>,
    /// Whether the grants were narrowed, as for a token's scopes.
    narrowed: bool,
    /// The name of the token the user calls with, if it calls with one.
    token: Option<String>,
    /// The most the token gives, by its scopes and profiles, whatever its user may now: a token asks for another token
    /// that gives no more.
    token_limit: Option<Grants>,
    /// The signed-in user who confirmed the one call this caller makes with its token (F-MCP-7), if one did.
    confirmed_by: Option<String>,
    /// What the call this caller makes, once confirmed, would have done when it was kept for the person, as the node
    /// gives it ([`crate::node::Node::target`]): a confirmed call is made only while it would do the same.
    confirmed_target: Option<String>,
}

impl Caller {
    /// Whoever uses the API on the machine the node runs on without signing in: the administrator's role without a
    /// user, permitted every profile, so it may do everything. Who has the machine has the configuration and the
    /// identity data too, which the API could not keep from them. It acts as no profile of its own, so what it plays
    /// belongs to the household's profile.
    pub fn local() -> Self {
        Self {
            user: None,
            integration: None,
            acting_profile: None,
            grants: Grants::of(Role::Administrator, &Access::none(), &Access::Every),
            anonymous: false,
            session: None,
            narrowed: false,
            token: None,
            token_limit: None,
            confirmed_by: None,
            confirmed_target: None,
        }
    }

    /// Someone who reached the API from another machine and has not signed in: no user, granted nothing, and refused
    /// every operation but those open to anyone (ADR 0023).
    pub fn anonymous() -> Self {
        Self {
            user: None,
            integration: None,
            acting_profile: None,
            grants: Grants::none(),
            anonymous: true,
            session: None,
            narrowed: false,
            token: None,
            token_limit: None,
            confirmed_by: None,
            confirmed_target: None,
        }
    }

    /// The integration of the configuration with the key `key`, which asks the node through the plugin contract
    /// (contract 0.17): no user, acting as the household's profile, granted only to control playback. It may not make
    /// a private profile active, lift a restriction or view history: whoever reaches the integration's service, as
    /// anyone with access to a home automation system's broker, would otherwise have them. The operations an
    /// integration may ask at all are fewer still: the node allows it only some.
    pub fn integration(key: ConfigKey) -> Self {
        Self {
            user: None,
            integration: Some(key),
            acting_profile: None,
            grants: Grants {
                control_playback: true,
                ..Grants::none()
            },
            anonymous: false,
            session: None,
            narrowed: false,
            token: None,
            token_limit: None,
            confirmed_by: None,
            confirmed_target: None,
        }
    }

    /// A signed-in user, by the name the node knows the user by, with the role, the profile the user acts as (none
    /// for the household's profile), the user's own private profiles and the profiles the user is permitted.
    ///
    /// A user may act only as a profile whose history it may view or a private profile it may activate: what it
    /// plays would otherwise go into the history of a listener it may not see, such as another user's private
    /// profile.
    pub fn user(
        name: impl Into<String>,
        role: Role,
        acting_profile: Option<ConfigKey>,
        own: BTreeSet<ConfigKey>,
        permitted: BTreeSet<ConfigKey>,
    ) -> Result<Self, NotPermittedToAct> {
        let grants = Grants::of(role, &Access::Only(own), &Access::Only(permitted));
        if let Some(profile) = acting_profile.as_ref()
            && !grants.may_act_as(profile)
        {
            return Err(NotPermittedToAct(profile.clone()));
        }
        Ok(Self {
            user: Some(name.into()),
            integration: None,
            acting_profile,
            grants,
            anonymous: false,
            session: None,
            narrowed: false,
            token: None,
            token_limit: None,
            confirmed_by: None,
            confirmed_target: None,
        })
    }

    /// The same caller, asking in the session the node keeps under the hash `session`.
    #[must_use]
    pub fn in_session(mut self, session: impl Into<String>) -> Self {
        self.session = Some(session.into());
        self
    }

    /// The same caller with only what both its grants and `limit` give, as for a request made with a token whose
    /// scopes leave something out. A caller can never gain a grant this way. An acting profile that the narrower
    /// caller may neither view nor activate does not stay: the narrower caller acts as the household's profile.
    #[must_use]
    pub fn within(mut self, limit: &Grants) -> Self {
        self.grants = self.grants.and(limit);
        self.narrowed = true;
        if (self.acting_profile.as_ref()).is_some_and(|profile| !self.grants.may_act_as(profile)) {
            self.acting_profile = None;
        }
        self
    }

    /// The same caller calling with the token `name`, whose scopes and profiles give `limit`: [`within`](Self::within)
    /// the limit, but refused where the narrower caller could not act as the user's acting profile. What it played
    /// would otherwise go into the household's profile, not the one its user chose.
    pub fn with_token(
        self,
        name: impl Into<String>,
        limit: &Grants,
    ) -> Result<Self, NotPermittedToAct> {
        let acting = self.acting_profile.clone();
        let mut narrower = self.within(limit);
        if let Some(profile) = acting
            && narrower.acting_profile.is_none()
        {
            return Err(NotPermittedToAct(profile));
        }
        narrower.token = Some(name.into());
        narrower.token_limit = Some(limit.clone());
        Ok(narrower)
    }

    /// The same caller with a token, making the one call that the signed-in user `person` confirmed (ADR 0023,
    /// F-MCP-7): what a person confirms first is no longer refused to it, and it has only what both it and `person`
    /// may do, so that a person approves no more than the person could do. Refused where the narrower caller could not
    /// act as its user's acting profile, as [`with_token`](Self::with_token) refuses it. A caller made this way is made
    /// for one call, which the person saw, and is not kept.
    pub fn confirmed_by(self, person: &Caller) -> Result<Self, NotPermittedToAct> {
        let acting = self.acting_profile.clone();
        let mut narrower = self.within(person.grants());
        if let Some(profile) = acting
            && narrower.acting_profile.is_none()
        {
            return Err(NotPermittedToAct(profile));
        }
        narrower.confirmed_by = person.user.clone();
        Ok(narrower)
    }

    /// The caller, with what the call it makes would have done when it was kept for the person who confirmed it.
    pub fn confirming(mut self, target: Option<String>) -> Self {
        self.confirmed_target = target;
        self
    }

    /// What the call this caller makes would have done when it was kept for the person who confirmed it, if it is one
    /// whose effect the node tells apart ([`crate::node::Node::target`]).
    pub fn confirmed_target(&self) -> Option<&str> {
        self.confirmed_target.as_deref()
    }

    /// The most the token this caller calls with gives by its scopes and profiles, if it calls with one.
    pub fn token_limit(&self) -> Option<&Grants> {
        self.token_limit.as_ref()
    }

    /// Whether a signed-in person confirmed the call this caller makes with its token.
    pub fn confirmed(&self) -> bool {
        self.confirmed_by.is_some()
    }

    /// The user who asks; none for whoever uses the API on this machine, and for someone who has not signed in.
    pub fn user_name(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// The key of the integration that asks; none for a person.
    pub fn integration_key(&self) -> Option<&ConfigKey> {
        self.integration.as_ref()
    }

    /// Whether the caller has not signed in: neither a user nor this machine.
    pub fn is_anonymous(&self) -> bool {
        self.anonymous
    }

    /// The hash of the session the user asks in, if it asks in one.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// The name of the token the user calls with, if it calls with one.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    /// The profile the caller acts as, which owns what it plays; none for the household's profile.
    pub fn acting_profile(&self) -> Option<&ConfigKey> {
        self.acting_profile.as_ref()
    }

    /// What the caller may do.
    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    /// Whether the caller's call of an operation that cannot be undone, as deleting a history, stands as confirmed by
    /// a person: one who uses this machine or a signed-in user, whose program asks before it calls. An integration is
    /// not, nor a caller narrowed as for a token ([`Caller::within`]) or calling with one ([`Caller::with_token`]), as
    /// a program may hold the token without a person, unless a signed-in person confirmed the call
    /// ([`Caller::confirmed_by`]).
    pub fn confirms(&self) -> bool {
        (!self.narrowed || self.confirmed()) && self.integration.is_none()
    }
}

/// A user's acting profile that the user may neither view nor activate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotPermittedToAct(pub ConfigKey);

impl fmt::Display for NotPermittedToAct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the user may neither view nor activate the profile '{}', so it cannot act as it",
            self.0
        )
    }
}

impl std::error::Error for NotPermittedToAct {}
