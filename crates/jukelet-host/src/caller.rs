//! Who asks the node: the caller of an operation of the API, and what it may do (ADR 0013, ADR 0023, ADR 0036).
//!
//! Every operation of the node's API is asked by a [`Caller`]: a user with a role, or whoever uses the API on the
//! machine the node runs on. The caller names the profile it acts as and holds the grants its role gives. An
//! operation decides from its caller what it may do, as ADR 0023 says every command handler does; what carries a
//! request to the node, the HTTP server, the page of the demo or a program of the machine, only says who asks, so
//! that every way in passes the same check.
//!
//! The grants are worked out from the role in one place, [`Grants::of`], which is ADR 0013's table of permissions.
//! A caller never holds more than its role gives: a narrower one, as a token whose scopes leave something out, is
//! made with [`Caller::within`], which can only take grants away.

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

/// What a caller may do: the permissions of ADR 0013 that operations of the API check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grants {
    /// May play, pause, stop and change the volume from the remote.
    pub control_playback: bool,
    /// The private profiles the caller may make the active profile of a station (F-PRF-3).
    pub activate_private: Access,
    /// May lift a standing restriction until a time it chooses: an override (F-RULE-7, C-01).
    pub override_restrictions: bool,
    /// The profiles whose history and statistics the caller may view (F-STAT-4). A query of history covers these
    /// profiles and no other.
    pub see_profiles: Access,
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
    /// | activate private profiles | own and permitted | own | none |
    /// | override standing restrictions | yes | yes | no |
    /// | see profiles (view history and statistics) | every | permitted | none |
    /// | administer (manage users, tokens, plugins, sources, secrets, updates; read the audit trail) | yes | no | no |
    ///
    /// The other rows of ADR 0013's table become grants when an operation checks them.
    pub fn of(role: Role, own: &Access, permitted: &Access) -> Self {
        match role {
            Role::Administrator => Self {
                control_playback: true,
                activate_private: own.or(permitted),
                override_restrictions: true,
                see_profiles: Access::Every,
                administer: true,
            },
            Role::Member => Self {
                control_playback: true,
                activate_private: own.clone(),
                override_restrictions: true,
                see_profiles: permitted.clone(),
                administer: false,
            },
            Role::Guest => Self::none(),
        }
    }

    /// Nothing.
    pub fn none() -> Self {
        Self {
            control_playback: false,
            activate_private: Access::none(),
            override_restrictions: false,
            see_profiles: Access::none(),
            administer: false,
        }
    }

    /// Everything: as a limit, it takes nothing away.
    pub fn every() -> Self {
        Self {
            control_playback: true,
            activate_private: Access::Every,
            override_restrictions: true,
            see_profiles: Access::Every,
            administer: true,
        }
    }

    /// Whether a caller with these grants may act as a profile: one whose history it may view, or a private one it
    /// may activate. What a caller plays goes into its acting profile's history.
    fn may_act_as(&self, profile: &ConfigKey) -> bool {
        self.see_profiles.allows(profile) || self.activate_private.allows(profile)
    }

    /// What these grants and `limit` both give.
    fn and(&self, limit: &Self) -> Self {
        Self {
            control_playback: self.control_playback && limit.control_playback,
            activate_private: self.activate_private.and(&limit.activate_private),
            override_restrictions: self.override_restrictions && limit.override_restrictions,
            see_profiles: self.see_profiles.and(&limit.see_profiles),
            administer: self.administer && limit.administer,
        }
    }
}

/// Who asks for an operation of the API: a user, or whoever uses the API on this machine; the profile it acts as;
/// and what it may do.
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
}

impl Caller {
    /// Whoever uses the API on the machine the node runs on, where the API listens until users can sign in: the
    /// administrator's role without a user, permitted every profile, so it may do everything. Who has the machine
    /// has the configuration and the identity data too, which the API could not keep from them. It acts as no
    /// profile of its own, so what it plays belongs to the household's profile.
    pub fn local() -> Self {
        Self {
            user: None,
            integration: None,
            acting_profile: None,
            grants: Grants::of(Role::Administrator, &Access::none(), &Access::Every),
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
        })
    }

    /// The same caller with only what both its grants and `limit` give, as for a request made with a token whose
    /// scopes leave something out. A caller can never gain a grant this way. An acting profile that the narrower
    /// caller may neither view nor activate does not stay: the narrower caller acts as the household's profile.
    #[must_use]
    pub fn within(mut self, limit: &Grants) -> Self {
        self.grants = self.grants.and(limit);
        if (self.acting_profile.as_ref()).is_some_and(|profile| !self.grants.may_act_as(profile)) {
            self.acting_profile = None;
        }
        self
    }

    /// The user who asks; none for whoever uses the API on this machine.
    pub fn user_name(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// The key of the integration that asks; none for a person.
    pub fn integration_key(&self) -> Option<&ConfigKey> {
        self.integration.as_ref()
    }

    /// The profile the caller acts as, which owns what it plays; none for the household's profile.
    pub fn acting_profile(&self) -> Option<&ConfigKey> {
        self.acting_profile.as_ref()
    }

    /// What the caller may do.
    pub fn grants(&self) -> &Grants {
        &self.grants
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
