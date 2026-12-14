//! Confirmations outside the conversation (ADR 0023, F-MCP-7): what a call made with a token waits for before the node
//! makes it.
//!
//! A command that a person confirms first ([`crate::ByToken::Confirmed`], and the calls the node finds to need it once
//! it has read them, as a press that would start a mode) is not made when a token calls it. The node keeps the call as
//! it was sent, with who sent it, and answers `confirmation-pending` with the confirmation's identifier as the reason.
//! A signed-in person who may make the command approves or denies it in the WebUI, which lists what waits; approved,
//! the node makes the call exactly as it was sent, as the token's user within the token, and keeps what came of it.
//! The token that asked reads that with `confirmation.list`.
//!
//! No token approves or denies anything, and neither does a program of the node's own machine that has not signed in:
//! a person signs in and confirms. The node keeps a confirmation in its memory only, for a while: one that waits ends
//! unanswered after a quarter of an hour, and what came of one is kept for an hour after.

use crate::error::Error;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// For how many minutes a call waits for a person before it ends unanswered.
pub const PENDING_MINUTES: u32 = 15;

/// For how many minutes the node keeps what came of a confirmation once it was answered or ended.
pub const KEPT_MINUTES: u32 = 60;

/// How many confirmations the node keeps at most, of every token together, and how many may wait for one token and
/// for all tokens of one user together: so that one user's tokens do not fill the table and keep every other user's
/// calls from waiting.
pub const KEPT_MOST: usize = 64;
pub const PENDING_MOST_A_TOKEN: usize = 8;
pub const PENDING_MOST_A_USER: usize = 16;

/// The longest body of a call that waits for a confirmation, in bytes. A longer one is refused, and made signed in.
pub const BODY_MOST: usize = 64 * 1024;

/// `confirmation.list`: the confirmations the caller may see, the oldest first. A token sees those it asked for, with
/// what came of each; a signed-in user those of its own tokens, and one that may administer the node those of every
/// token; a program of the node's machine every one. Only the token that asked is given the answer of a call that was
/// made (`result`), as it may hold what only it is to have, as a token's secret. `id` gives only that one; a
/// confirmation the caller may not see, or that the node no longer keeps, is not among them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfirmationList")]
pub struct List {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl Operation for List {
    const NAME: &'static str = "confirmation.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Confirmations;
}

/// Confirmations, the oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Confirmations {
    pub confirmations: Vec<Confirmation>,
}

/// A call made with a token that waits, or waited, for a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Confirmation {
    /// What names it: `confirmation-pending` gives it as its reason.
    pub id: String,
    /// The command, by its name.
    pub operation: String,
    /// The body of the call, as the token sent it: what the node makes, if a person approves it.
    pub arguments: Value,
    /// The user of the token that asked.
    pub user: String,
    /// The token that asked, by its name.
    pub token: String,
    /// When it was asked, in UTC as RFC 3339 writes it.
    pub asked: String,
    /// When it ends unanswered, in UTC as RFC 3339 writes it.
    pub expires: String,
    /// For `token.make`: when the token it makes would end, in UTC as RFC 3339 writes it, as the node worked it out
    /// when the call was asked. A token's token without `days` ends with the token that asked, if that is sooner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_ends: Option<String>,
    pub state: State,
    /// The user who approved or denied it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    /// When it was approved, denied or ended, in UTC as RFC 3339 writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<String>,
    /// What the call answered, once it was made: given to the token that asked alone, as it may hold what only the
    /// token is to have, as the secret of a token it made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Why the call was not made after it was approved: the node refused it then, in the words of its API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
}

/// Where a confirmation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "ConfirmationState")]
pub enum State {
    /// It waits for a person.
    Pending,
    /// A person approved it, and the node is making it.
    Approved,
    /// It was approved and made; `result` is what it answered.
    Done,
    /// It was approved, and the node refused it then; `error` says why.
    Failed,
    /// A person denied it; nothing was made.
    Denied,
    /// Nobody answered it in time, or the token that asked ended; nothing was made.
    Expired,
}

/// `confirmation.approve`: makes a call that waits for a person, exactly as the token sent it, as the token's user
/// within the token and within what the person may do, and answers the confirmation with what came of it, without the
/// call's own answer, which is the token's. Only a signed-in user approves, never with a
/// token: the user of the token that asked, or one that may administer the node, who may make the command itself.
/// Refused with `validation` for one the caller may not see or the node does not keep (`no-such-confirmation`), with
/// `conflict` for one that no longer waits (`not-pending`), with `permission` for a caller that is no signed-in person
/// (`person-needed`) and for one that may not make the command (the permission it lacks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfirmationApprove")]
pub struct Approve {
    pub id: String,
}

impl Operation for Approve {
    const NAME: &'static str = "confirmation.approve";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Never;
    type Output = Confirmation;
}

/// `confirmation.deny`: says no to a call that waits for a person; nothing of it is made. Who may, and the refusals, as
/// for `confirmation.approve`, but for the permission of the command, which denying it does not need.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "ConfirmationDeny")]
pub struct Deny {
    pub id: String,
}

impl Operation for Deny {
    const NAME: &'static str = "confirmation.deny";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Never;
    type Output = Confirmation;
}
