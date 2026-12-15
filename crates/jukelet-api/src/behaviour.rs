//! Behaviours (ADR 0010, F-BEH-1): which value of a behaviour applies, and where it comes from.

use crate::config::Edited;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `behaviour.explain`: the value of a behaviour for a profile, an item and the screen and placement it is shown on,
/// with every place of the cascade that sets one. What is left out is not known, and the places that need it are
/// passed over: without a placement, no placement's value applies.
///
/// Without a profile it is the station's active one. When that is a private profile the caller may not see, the query
/// is refused with the kind `permission` and the reason `private-profile`, which do not name it (F-PRF-3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Explain {
    /// The behaviour's key: `core.next`.
    pub behaviour: String,
    /// The listener's profile; without it, the active profile of `station`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// The station whose active profile is the listener without `profile`, and whose active mode, if it has one, sets
    /// the values of rung 10; without it, the node's first station.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    /// The screen the item is shown on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub screen: Option<ConfigKey>,
    /// A placement of the screen. Its item is the item, unless one is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub placement: Option<Slug>,
    /// The item, by its Jukelet identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub item: Option<ItemId>,
    /// The item's type, as configuration writes it: `album`, `folder`. A behaviour that does not apply to it has its
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
}

impl Operation for Explain {
    const NAME: &'static str = "behaviour.explain";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Explained;
}

/// The value of a behaviour and where it comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Explained {
    pub behaviour: String,
    /// The profile the value is for, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// The value that applies: the first of `found`.
    pub value: Value,
    /// Every value that applies here, from the highest rung down, ending with the behaviour's default. Each is what
    /// would apply if the places above it were cleared.
    pub found: Vec<Found>,
}

/// A value of a behaviour at one place of the cascade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Found {
    /// The rung of ADR 0010, from 1 for the behaviour's default to 10 for the station's active mode; the higher one
    /// wins.
    pub rung: u8,
    pub value: Value,
    /// Where the configuration sets it, as the keys that lead to the value joined with dots
    /// (`screens.stories.behaviours.core.next`); none for the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Where a behaviour's value is set: the rung of ADR 0010 follows from what is named. Nothing named is the
/// household's value (rung 2); `item-type` alone, or with `profile`, a value by item type (rungs 3 and 5); `profile`
/// alone a profile's value (rung 4); `screen` a screen's (rung 6), with `tile` a tile's of it (rung 8); `item` an
/// item's wherever it is shown (rung 8). `profile` with a screen, a tile or an item makes it that profile's value there
/// (rungs 7 and 9). An item type goes with nothing but a profile, and an item with nothing but a profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BehaviourPlace {
    pub profile: Option<ConfigKey>,
    /// An item type as the configuration writes it: `album`, `folder`, `podcast`.
    pub item_type: Option<String>,
    pub screen: Option<ConfigKey>,
    /// A tile of `screen`.
    pub tile: Option<Slug>,
    /// An item, by its Jukelet identifier.
    pub item: Option<ItemId>,
}

/// `behaviour.set`: set a behaviour's value at one place of the cascade (ADR 0010, F-BEH-1), as `core.next: shuffle`
/// on a screen or `core.on-enter: play` for albums. The place is named as `behaviour.explain` names it; the value is
/// checked against the behaviour's definition, and one it does not take is refused with the reason. A behaviour the
/// node does not have, as a key that names a place rather than a behaviour (`profiles.mia`), is refused with
/// `no-such-behaviour`, as `behaviour.explain` refuses it. `behaviour.explain` says afterwards which value applies and
/// where it comes from.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// A token's call at a profile's own place (the profile, or an item type of the profile) changes the profile's
/// section, and waits for a signed-in person to confirm it; nothing is changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SetBehaviour {
    /// The behaviour's key: `core.next`.
    pub behaviour: String,
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// An item type as the configuration writes it: `album`, `folder`, `podcast`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub screen: Option<ConfigKey>,
    /// A tile of `screen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub tile: Option<Slug>,
    /// An item, by its Jukelet identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub item: Option<ItemId>,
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

impl SetBehaviour {
    /// Where the value is set.
    pub fn place(&self) -> BehaviourPlace {
        BehaviourPlace {
            profile: self.profile.clone(),
            item_type: self.item_type.clone(),
            screen: self.screen.clone(),
            tile: self.tile.clone(),
            item: self.item,
        }
    }
}

impl Operation for SetBehaviour {
    const NAME: &'static str = "behaviour.set";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}

/// `behaviour.clear`: take a behaviour's value away from one place of the cascade (ADR 0010), named as
/// `behaviour.set` names it, so that the value of the place below applies there again. A value that a pack or the
/// defaults set there is removed with the removal marker. A behaviour the node does not have is refused with
/// `no-such-behaviour`, as by `behaviour.set`.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back.
///
/// A token's call at a profile's own place (the profile, or an item type of the profile) changes the profile's
/// section, and waits for a signed-in person to confirm it; nothing is changed until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ClearBehaviour {
    /// The behaviour's key: `core.next`.
    pub behaviour: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// An item type as the configuration writes it: `album`, `folder`, `podcast`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub screen: Option<ConfigKey>,
    /// A tile of `screen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub tile: Option<Slug>,
    /// An item, by its Jukelet identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub item: Option<ItemId>,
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

impl ClearBehaviour {
    /// Where the value is taken away.
    pub fn place(&self) -> BehaviourPlace {
        BehaviourPlace {
            profile: self.profile.clone(),
            item_type: self.item_type.clone(),
            screen: self.screen.clone(),
            tile: self.tile.clone(),
            item: self.item,
        }
    }
}

impl Operation for ClearBehaviour {
    const NAME: &'static str = "behaviour.clear";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Edited;
}
