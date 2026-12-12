//! Series and listening progress (ADR 0012; F-PRG-2, F-PRG-5, F-PRG-7): what a series has and how far a
//! profile got in it, and the commands with which a user corrects that progress or has a series listed again.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `series.entries`: a series' list, after the corrections of its configuration, and, for a profile, how far it got
/// in each entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Entries {
    #[schemars(with = "String")]
    pub series: ConfigKey,
    /// The profile whose progress the answer has; without it, the answer has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
}

impl Operation for Entries {
    const NAME: &'static str = "series.entries";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Series;
}

/// A series as the household sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Series {
    #[schemars(with = "String")]
    pub series: ConfigKey,
    pub name: String,
    /// When its source last listed it, in seconds since 1970 in UTC; nothing for a series never listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refreshed: Option<i64>,
    /// The names of its seasons, in their order.
    pub seasons: Vec<String>,
    pub entries: Vec<Entry>,
}

/// An entry of a series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Entry {
    #[schemars(with = "String")]
    pub item: ItemId,
    pub title: String,
    /// The index of its season in [`Series::seasons`].
    pub season: usize,
    /// Its source no longer lists it; it is kept so that its place and progress stay (ADR 0012).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub lost: bool,
    /// How far the profile asked about got in it; nothing if it never began it, or no profile was asked about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
}

/// How far a profile got in an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Progress {
    /// Where it was left, in milliseconds from its start.
    pub position_ms: u64,
    pub finished: bool,
}

/// `progress.finish`: mark an item finished for a profile (F-PRG-5). Where it was left stays. The item is one the node
/// knows, or an entry of a series that its source no longer lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Finish {
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    #[schemars(with = "String")]
    pub item: ItemId,
}

impl Operation for Finish {
    const NAME: &'static str = "progress.finish";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `series.step-back`: make the last entry of a series' list that a profile finished unfinished and from its start.
/// "Continue series" plays it next when the entries before it are finished and, in mode `resume`, no other entry
/// was left part-way, which it resumes first. Nothing changes when the profile finished none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StepBack {
    #[schemars(with = "String")]
    pub series: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for StepBack {
    const NAME: &'static str = "series.step-back";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `series.restart`: start a series again for a profile: every entry it began starts from its beginning,
/// unfinished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Restart {
    #[schemars(with = "String")]
    pub series: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for Restart {
    const NAME: &'static str = "series.restart";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `series.refresh`: have a series listed from its source now. It answers at once; what the source lists shows
/// in `series.entries` once it has answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Refresh {
    #[schemars(with = "String")]
    pub series: ConfigKey,
}

impl Operation for Refresh {
    const NAME: &'static str = "series.refresh";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditScreens;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}
