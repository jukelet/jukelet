//! Configuration: what was changed through the program, and changing it (ADR 0005).
//!
//! A household's configuration is layers of documents. What a person wrote in files the program only reads;
//! what is changed through this API goes to the layer `managed`, which lies over the files and overrides them
//! value by value. A change here never rewrites a file.

use crate::{Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `config.change`: change the managed layer. All edits are made together; the configuration that results is
/// validated as a whole and applied without a restart, or nothing is changed and the error says what is wrong. What
/// each section takes, with its options, patterns, ranges and defaults, is in `config.schema`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Change {
    /// The edits, made in this order.
    pub edits: Vec<Edit>,
}

impl Operation for Change {
    const NAME: &'static str = "config.change";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    type Output = ();
}

/// One edit of the managed layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    /// Put a value at a path, in place of what the managed layer has there. The value overrides what the
    /// layers below say; a map merges with theirs, and the map `{ "$remove": true }` removes what they say.
    Set {
        /// The keys that lead to the value: `["screens", "stories", "placements", "sam", "label"]`.
        path: Vec<String>,
        value: Value,
    },
    /// Take what the managed layer has at a path out of it, so that the layers below show again. Dropping
    /// what is not there changes nothing.
    Drop { path: Vec<String> },
}

/// `config.overrides`: what the managed layer overrides in the layers below it, value by value. A caller is shown the
/// overrides of the sections it may edit, as `config.change` lets it, and none of a profile it may not be told of.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overrides {}

impl Operation for Overrides {
    const NAME: &'static str = "config.overrides";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::EditAny;
    type Output = Overridden;
}

/// `config.schema`: the JSON Schema of the configuration as this node reads it, whole or one section: what each
/// section takes, with its options, patterns, ranges and defaults. It is the node's program's, and names nothing of
/// the household; its keyword `x-jukelet-version`, which a validator passes over, names the program's version.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Schema {
    /// One section of a document, as `rules`: its schema alone, with the definitions it uses. A section the
    /// configuration does not have is refused with those it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl Operation for Schema {
    const NAME: &'static str = "config.schema";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    /// A JSON Schema of draft 2020-12.
    type Output = Value;
}

/// The overrides of the managed layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Overridden {
    pub overrides: Vec<Override>,
}

/// One value that the managed layer says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Override {
    /// The keys that lead to the value.
    pub path: Vec<String>,
    pub effect: Effect,
    /// What the layers below say there, if they say anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// What the managed layer puts there; nothing where it removes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
    /// Where the value below is written, if there is one: the panel shows that it is defined in a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined: Option<Place>,
}

/// What an override does to the layers below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    /// There was nothing below.
    Adds,
    Changes,
    Removes,
    /// It says what the layers below say already.
    ChangesNothing,
    /// It removes what is not there.
    RemovesNothing,
}

/// Where a value of the configuration is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Place {
    /// The layer: `defaults`, `packs`, `files` or `managed`.
    pub layer: String,
    /// The document: a file's path on the node.
    pub document: String,
    /// The line and the column in the document, counted from 1, where they are known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u64>,
}
