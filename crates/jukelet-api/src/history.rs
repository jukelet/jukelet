//! The history of what each profile listened to (ADR 0017, F-STAT-2, F-STAT-4, F-STAT-7): read through the API, never
//! shown on a device.

use crate::rules::Confidence;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `history.list`: what a profile listened to, oldest first, a play to an entry. A play starts when its item was first
/// heard and ends when it stopped, was replaced, the profile's history was switched off or the node shut down. Its
/// date is the household date it started on, and a period of `from` and `to`, both household dates as ISO 8601 writes
/// them and both in it, gives only the plays that started on those dates; `from` after `to` is refused. A play from
/// before the node first read a clock has no date: it is left out of every period, and the answer counts those it
/// left out, while it comes in an answer without a period. `after` gives only the plays after a position an earlier
/// answer gave. One answer gives at most a hundred plays and reads at most a part of the history, so that it holds
/// the node for a short time whatever the period: it may give fewer plays, or none, and say where to read on. Only a
/// caller that may view the profile reads its history; anyone else is answered `no-such-profile`, as for a profile the
/// household does not have. A profile whose history is not kept answers `not-recorded`, with what was recorded before
/// it was switched off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryList")]
pub struct List {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for List {
    const NAME: &'static str = "history.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Listened;
}

/// `history.delete`: delete what a profile listened to, of a period or whole, and the totals of those days (F-STAT-5,
/// NF-PRIV-1, ADR 0017). `from` and `to` are household dates as in `history.list`, and a play goes with the period it
/// started in, its start and its end; an end that comes more than 500 entries after the last entry a part reads stays,
/// and a reader passes it over. A play without a date is in no period, and only a deletion without one takes it. A
/// deletion without a period takes the whole history and all its totals, and with them the record that the profile has
/// one; a play of the profile that is playing now is recorded no further. The history of a profile the configuration
/// no longer has may be deleted too.
///
/// One call deletes a bounded part, so that it holds the node for a short time: a call that leaves more to delete, of
/// the plays or of their totals, answers where to go on, and the next call asks with `after`. Each part is written to
/// the store in one batch, with its entry in the audit trail (the profile and the period, never what was deleted), that
/// a purge is owed, and that the automatic snapshots taken before it are to be replaced. A part that goes on from the
/// call before it, by the same caller, after the position that call answered, within a minute, needs no entry of its
/// own; every other call has one. The node purges once it is idle, or at its next start for a large database; until
/// then what was deleted may be read back from the database file. Backups and exports made before keep what they hold:
/// whoever deletes a history deletes those too.
///
/// Whoever may correct the profile's progress and counters may delete its history: an administrator, a member, or a
/// program on the node's machine, of a profile whose history it may view or a private profile of its own. Any other
/// caller is refused with `permission` whatever profile it names, also one acting for a token, as a deletion cannot be
/// undone, so that the answer tells nothing of which profiles have a history. A profile the caller may not act as is
/// answered `no-such-profile`, as one the household does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryDelete")]
pub struct Delete {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for Delete {
    const NAME: &'static str = "history.delete";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Deleted;
}

/// What a part of a deletion did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryDeleted")]
pub struct Deleted {
    /// How many entries of the history this part deleted: a play is a start and an end.
    pub entries: u64,
    /// How many days' totals this part deleted; missing where it deleted none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u64>,
    /// The position to ask `after` to go on from, when the history may hold more of what is deleted. Missing when the
    /// deletion is done. It grows from part to part, but for a part that deleted totals alone and read no entry, which
    /// answers the position it was asked after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
}

/// What a profile listened to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryListed")]
pub struct Listened {
    /// Whether the node records the profile's history now.
    pub state: Recording,
    pub plays: Vec<Play>,
    /// The position to ask `after` to read on from, when the history may have more than this answer gave. A further
    /// answer may then be empty. Missing when the answer read the history to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
    /// How many plays without a date this answer left out of the period asked for, of the part of the history it read;
    /// missing when it left none out. An answer without a period gives them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undated: Option<u64>,
}

/// Whether the node records a profile's history (F-STAT-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "HistoryRecording")]
pub enum Recording {
    /// What the profile listens to is recorded.
    Recorded,
    /// Nothing is recorded for the profile: the household's history is off, or the profile's.
    NotRecorded,
}

/// One play: its position in the profile's history; the item and its title as it was asked for; the speaker and the
/// station; what started it; when it started, as the time service had it, in UTC as RFC 3339 writes it, with the
/// confidence of that time and the household date; and, once it ended, when, how long it was heard and whether the
/// profile finished the item with it. A play without an end has not ended yet; or its end was lost, as to a power cut
/// or a write the store did not take; or its end comes so far on in the history that the answer did not read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryPlay")]
pub struct Play {
    pub position: u64,
    /// The identifier of the play's session, which names it in the history.
    pub session: String,
    #[schemars(with = "String")]
    pub item: ItemId,
    pub title: String,
    #[schemars(with = "String")]
    pub output: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
}

/// What started a play (F-STAT-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryOrigin")]
pub enum Origin {
    /// A press on a surface of a station.
    Device,
    /// A user of the remote.
    Remote,
    /// A rule, by its name in the configuration.
    Rule {
        #[schemars(with = "String")]
        rule: ConfigKey,
    },
    /// A queue that went on by itself after the item before.
    Queue,
}

/// How a play ended: when, in UTC as RFC 3339 writes it (missing before the node first read a clock), how long its item
/// was heard in milliseconds, pauses and announcements left out, and whether the profile finished the item with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "HistoryEnd")]
pub struct End {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    pub heard_ms: u64,
    pub finished: bool,
}
