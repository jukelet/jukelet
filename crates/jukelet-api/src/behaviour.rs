//! Behaviours (ADR 0010, F-BEH-1): which value of a behaviour applies, and where it comes from.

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
