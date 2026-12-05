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
    /// The sources whose services ask for a sign-in, in the order of their names: those that the configuration gives
    /// accounts, each with its accounts and whether they are signed in (F-SRC-9, F-SRC-10), and those that refuse
    /// for want of a sign-in without any, so that a client says which sign-in is missing.
    #[serde(default)]
    pub sources: Vec<SourceDetails>,
}

/// A source whose service asks for a sign-in, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceDetails {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// Its accounts, in the order of their keys.
    pub accounts: Vec<AccountDetails>,
    /// Whether the source last answered a call that it needs a sign-in. While it does and none of `accounts` is
    /// signed out, the tiles of all its items show "authorisation needed", whoever listens: the source has no
    /// accounts in the configuration, or reports as signed in an account that its service refuses.
    pub refuses: bool,
}

/// An account at a source's service, as `node.overview` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AccountDetails {
    /// Its key in the configuration, which the behaviour `core.account.<source>` names it by.
    pub account: String,
    /// What people call it: the configuration's label, or its key.
    pub label: String,
    /// Whether it is the account of those for whom nothing names another.
    pub default: bool,
    /// Whether its source says that it is signed in. While it is not, the tiles of the source's items show
    /// "authorisation needed" for the profiles that listen with it, and a press on one plays nothing. An account whose
    /// source has not said yet counts as signed in.
    pub signed_in: bool,
    /// Whether the source names the account. One it does not name is not signed in and no sign-in mends it: the
    /// configuration names an account the source does not have, or a source that has no accounts at all.
    pub known: bool,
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
