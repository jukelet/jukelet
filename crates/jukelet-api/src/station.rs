//! Stations: a place in the home with its surfaces, its output and the profile that listens there (ADR 0013).

use crate::{Kind, Operation};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `station.profile`: which profile is active on a station, and which can be chosen there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profile {
    #[schemars(with = "String")]
    pub station: ConfigKey,
}

impl Operation for Profile {
    const NAME: &'static str = "station.profile";
    const KIND: Kind = Kind::Query;
    type Output = Profiles;
}

/// The profiles of a station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profiles {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    /// The profile that listens on the station now.
    pub active: Named,
    /// The profile the station starts with.
    #[schemars(with = "String")]
    pub default: ConfigKey,
    /// The profiles that can be chosen on the station, in the order it offers them; the default and the active one
    /// are among them.
    pub selectable: Vec<Named>,
}

/// A profile, by its key and its name as people read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Named {
    #[schemars(with = "String")]
    pub key: ConfigKey,
    pub name: String,
}

/// `station.switch-profile`: make a profile the active one of a station (F-PRF-2). Every surface of the station goes to
/// the first page of that profile's home screen. Switching to the profile that is active already changes nothing and
/// succeeds. A profile that cannot be chosen on the station is refused with `not-selectable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SwitchProfile {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for SwitchProfile {
    const NAME: &'static str = "station.switch-profile";
    const KIND: Kind = Kind::Command;
    type Output = ();
}
