//! The audit trail (ADR 0017, ADR 0023): what callers of the API did on the node that an administrator would want
//! traced, who did it and to what, never with the content.

use crate::node::InstanceKind;
use crate::rules::Confidence;
use crate::token::Scope;
use crate::user::Role;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `audit.log`: the audit trail, oldest first: who changed the configuration, who signed accounts of sources in and
/// out, who set up the node and made, changed and took away its users, who cleared what the node said of a damaged
/// state database it replaced, and who had a plugin instance that failed made anew. Each entry says what was done and to what,
/// never the content: no value of the configuration, nothing a person brought back from a sign-in, not who the service
/// knows an account as, no password and no setup code. The node journals each entry with the time
/// service's time and its confidence. A node keeps every entry of the last 90 days and older ones only while
/// it has no more than a thousand in all, and keeps them only with a state folder. Only a caller that may administer
/// the node reads it. `after` gives only those after a position an earlier answer gave; at most a hundred come in
/// one answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditLog")]
pub struct Log {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for Log {
    const NAME: &'static str = "audit.log";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::Administer;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Trail;
}

/// Entries of the audit trail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditTrail")]
pub struct Trail {
    pub entries: Vec<Entry>,
    /// The position to ask `after` to read on from, when the trail may have more than this answer gave. A further
    /// answer may then be empty. Missing when the answer read the trail to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
}

/// An entry of the audit trail: its position in the journal; when, as the time service had it, in UTC as RFC 3339
/// writes it, with the confidence of that time, which is missing for the system's time before the node read a
/// clock; who; and what, to what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditEntry")]
pub struct Entry {
    pub position: u64,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    pub who: Who,
    pub what: Audited,
}

/// Who did what an entry says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditWho")]
pub enum Who {
    /// Whoever used the API on the node's own machine, without a user, a program of that machine beside the node, as
    /// `jukeletd user password`, or the node itself.
    Local,
    /// A user, by name, and the token it called with, by the token's name, if it called with one.
    User {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// An integration of the configuration (F-ACT-12), by its key.
    Integration {
        #[schemars(with = "String")]
        key: ConfigKey,
    },
}

/// What was done, and to what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditWhat")]
pub enum Audited {
    /// The household's configuration documents were changed (`config.change`): its edits, in their order, by the path
    /// each set or dropped, without the values set. The entry is written once the change is found valid, before the
    /// node runs it; a change the trail cannot record is not made. Should the change then not be made after all, an
    /// entry `config-not-changed` follows.
    ConfigChanged { edits: Vec<Edited> },
    /// The change of the configuration that the entry at the position `entry` says was not made after all: the node
    /// could not run it, or could not keep it and went back. The documents are as they were before it.
    ConfigNotChanged { entry: u64 },
    /// A caller's step of the history of the configuration was taken back (`config.undo`), by the step's identifier.
    /// Written as `config-changed` is.
    ConfigUndone { step: String },
    /// A step of the history of the configuration was taken back (`config.revert`). Written as `config-changed` is.
    ConfigReverted { step: String },
    /// The configuration was brought back to what it was before a step (`config.restore`). Written as `config-changed`
    /// is.
    ConfigRestored { before: String },
    /// The history of the configuration was deleted (`config.history-delete`). Written before it is deleted; a
    /// deletion the trail cannot record is not made.
    ConfigHistoryDeleted,
    /// An account of a source was signed in, by the account's name in the configuration.
    SignedIn {
        #[schemars(with = "String")]
        source: ConfigKey,
        account: String,
    },
    /// An account of a source was signed out.
    SignedOut {
        #[schemars(with = "String")]
        source: ConfigKey,
        account: String,
    },
    /// The node's first administrator was made with the setup code (`setup.finish`), by its name: not the code, not
    /// the password. This entry and those of users are written once the change is found possible, before it is kept: a
    /// change the trail cannot record is not made, and one that then cannot be kept is followed by `users-not-changed`.
    SetupFinished { user: String },
    /// The node has no user and made a setup code, with which whoever enters it makes the node's first administrator:
    /// at a start without users, and when all its users are gone while it runs. Written by the node itself before the
    /// code is made and said, never the code; a code the trail cannot record is not made.
    SetupCodeMade,
    /// The setup code was entered wrong `wrong` times, which made it void, and the node made a new one in its place.
    /// Written as `setup-code-made` is; while the trail cannot record it, the node has no code.
    SetupCodeReplaced { wrong: u32 },
    /// A user was made (`user.create`), by its name and its role: not its password.
    UserCreated { user: String, role: Role },
    /// A user was taken away (`user.remove`).
    UserRemoved { user: String },
    /// A user was given a role (`user.set-role`).
    UserRoleSet { user: String, role: Role },
    /// A user was given a new password (`user.set-password`): not the password.
    UserPasswordSet { user: String },
    /// A token was made for its user (`token.make`), by its name, its scopes, its profiles and when it ends, in UTC as
    /// RFC 3339 writes it: not its secret.
    TokenMade {
        user: String,
        name: String,
        scopes: Vec<Scope>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<Vec<String>>")]
        profiles: Option<Vec<ConfigKey>>,
        expires: String,
    },
    /// A token was revoked (`token.revoke`).
    TokenRevoked { user: String, name: String },
    /// A command of the API was called `calls` times with a token, which the entry's `who` names, since the time
    /// `since` (RFC 3339, UTC): each call is counted before the node checks and reads it, whatever then becomes of it,
    /// so that the trail shows what a token tried as well as what it did. The calls of one token to one command are
    /// written as one entry an hour after the first of them, when the trail is read, and when the node stops, so that
    /// a program that calls often does not fill the trail. A command that is traced itself has its own entries.
    TokenUsed {
        operation: String,
        calls: u64,
        since: String,
    },
    /// The change of the users or their tokens that the entry at the position `entry` says was not made after all: it
    /// was written to the trail once it was found possible, and the users could then not be kept. They are as they were
    /// before it.
    UsersNotChanged { entry: u64 },
    /// What `state-replaced` of `node.overview` said was cleared (`node.clear-state-replaced`): the file that said it
    /// is deleted from the state folder. Written before it is deleted; a file that then cannot be deleted is followed
    /// by `state-replaced-not-cleared`.
    StateReplacedCleared,
    /// The clearing that the entry at the position `entry` says was not made after all: the file could not be deleted,
    /// and `node.overview` still says the replacement.
    StateReplacedNotCleared { entry: u64 },
    /// A plugin instance that failed was asked to be made anew (`plugin.restart`), named as `failed` of
    /// `node.overview` names it: what it is, its name, and the station of a surface. Written before the node makes it
    /// anew; a restart the trail cannot record is not made.
    PluginRestarted {
        instance: InstanceKind,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        station: Option<ConfigKey>,
    },
    /// A command called with a token waits for a person's confirmation (`confirmation-pending`), by the confirmation's
    /// identifier and the command's name: never its arguments. `who` is the token. Written before the call is kept; a
    /// call the trail cannot record is refused, not kept.
    ConfirmationAsked { id: String, operation: String },
    /// A signed-in person, whom `who` names, approved a call that waited (`confirmation.approve`). Written before the
    /// node makes it; an approval the trail cannot record is refused, and the call waits on. What the call then did is
    /// traced as the command traces it, with the token as `who`.
    ConfirmationApproved { id: String, operation: String },
    /// A signed-in person denied a call that waited (`confirmation.deny`); nothing of it was made.
    ConfirmationDenied { id: String, operation: String },
    /// A call that waited was not answered in time, or its token ended first; nothing of it was made. `who` is the
    /// node.
    ConfirmationExpired { id: String, operation: String },
    /// A profile's history was deleted (`history.delete`): of the plays that started on the household dates from `from`
    /// to `to` and the totals of those dates, or all of it without them; never what it held. Written in the batch of
    /// the deletion's first part, so that a deletion the trail cannot record is not made. It marks where a deletion
    /// began, which is made in parts: one left half-way keeps it, and a part asked more than a minute after the one
    /// before has its own.
    HistoryDeleted {
        #[schemars(with = "String")]
        profile: ConfigKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
}

/// One edit of a change of the configuration, by its path alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "AuditEdit")]
pub enum Edited {
    /// A value was put at the path.
    Set { path: Vec<String> },
    /// What the household's documents said at the path was taken out of them.
    Drop { path: Vec<String> },
}
