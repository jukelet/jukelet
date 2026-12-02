//! The node itself: what it has.

use crate::{Kind, Operation};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `node.overview`: the surfaces and outputs of the node, for a client that does not know their names yet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overview {}

impl Operation for Overview {
    const NAME: &'static str = "node.overview";
    const KIND: Kind = Kind::Query;
    type Output = Described;
}

/// What a node has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Described {
    /// The attached surfaces that can be named in the API, in the order of their names, each name once.
    #[schemars(with = "Vec<String>")]
    pub surfaces: Vec<ConfigKey>,
    /// The stations of the node, in the order of their names.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub stations: Vec<ConfigKey>,
    /// The attached outputs, in the order of their names.
    #[schemars(with = "Vec<String>")]
    pub outputs: Vec<ConfigKey>,
    /// The output that presses on the surfaces of the node's first station play on, as `station-details` names each
    /// station's. It is named also while it is not attached.
    #[schemars(with = "String")]
    pub default_output: ConfigKey,
    /// Each station of `stations`, in that order, with its output and its attached surfaces, so that a client shows a
    /// surface and follows the output its presses play on (row A5 of the plan of 0.2).
    #[serde(default)]
    pub station_details: Vec<StationDetails>,
    /// Whether the node has a place to keep changes of its configuration (ADR 0005). Without one,
    /// `config.change` and `config.overrides` are refused, and a client need not offer or ask them.
    #[serde(default)]
    pub keeps_changes: bool,
}

/// A station of the node, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StationDetails {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    /// The output that presses on its surfaces play on. It is named also while it is not attached.
    #[schemars(with = "String")]
    pub output: ConfigKey,
    /// Its attached surfaces that can be named in the API, in the order of their names.
    #[schemars(with = "Vec<String>")]
    pub surfaces: Vec<ConfigKey>,
}
