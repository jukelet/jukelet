//! Screens of the library, as the household shares them between profiles (F-SCR-1).

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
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
