//! Errors of the application API. They are typed, so that a client can act on the kind without reading the
//! message.

use alloc::string::String;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Why an operation was not carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Error {
    pub kind: ErrorKind,
    /// An explanation for a person, in English. Clients show their own text for the kind and the reason.
    pub message: String,
    /// A stable word for the exact cause within the kind, where there is one: `service-not-supported`,
    /// `unknown-item`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The kinds of error (ADR 0007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    /// The input is malformed or names something that does not exist.
    Validation,
    /// The caller may not do this.
    Permission,
    /// A rule refused it.
    Restriction,
    /// The item cannot be played on the output.
    NotPlayable,
    /// The state changed under the caller.
    Conflict,
    /// The operation waits for a confirmation outside the conversation (F-MCP-7).
    ConfirmationPending,
    /// What the operation needs is not there now: an output, a surface, a plugin.
    Unavailable,
}
