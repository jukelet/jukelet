//! Rules of the household made from the built-in rule templates, changed one at a time (ADR 0009, F-RULE-1,
//! F-MCP-3): limits, quiet hours, a ceiling of the volume by the time of day, a schedule, a return to the default
//! profile and a sleep timer.
//!
//! Each command here makes its change in the household's documents as `config.change` would, checked as a whole, as
//! one step of the configuration's history that `config.undo` takes back; with `dry-run` it answers what it would
//! change and changes nothing. A rule written by hand, or made from a template of the household's own, is not changed
//! here (`not-from-a-template`), and a template is not made here: a person writes those.
//!
//! A change of a rule is an edit of the section `rules`, or of a mode's, which needs the permission to edit rules and
//! limits; with a token a signed-in person confirms it first, as it changes what a profile may hear.

use crate::config::Edited;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The built-in rule templates, whose parameters `config.schema` (`rule-templates`) and `config.get` of the section
/// `rule-templates` say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuleTemplate {
    /// A number of items a day (`limit`; optional `items`, `types`, `grace`, `automatic-starts`, `say`).
    DailyCountLimit,
    /// Minutes a day (`minutes`; optional `items`, `types`, `overrun`, `fade`, `automatic-starts`, `say`).
    DailyTimeLimit,
    /// Nothing of the items plays between two times of day (`from`, `until`; optional `items`, `types`, `say`).
    QuietHours,
    /// The volume goes no higher than `percent` between `from` and `until`.
    VolumeCeilingByTime,
    /// An item plays at a time of day (`at`, `item`; optional `days`, `catch-up`).
    Schedule,
    /// A station goes back to a profile at a time of day (`at`, `profile`; optional `days`).
    ReturnToDefaultProfile,
    /// What plays stops once nobody pressed a key for a while (optional `after`, `fade`).
    SleepTimer,
}

impl RuleTemplate {
    /// Every built-in template.
    pub const ALL: [RuleTemplate; 7] = [
        RuleTemplate::DailyCountLimit,
        RuleTemplate::DailyTimeLimit,
        RuleTemplate::QuietHours,
        RuleTemplate::VolumeCeilingByTime,
        RuleTemplate::Schedule,
        RuleTemplate::ReturnToDefaultProfile,
        RuleTemplate::SleepTimer,
    ];

    /// The template's name, as `rule-templates` keys it.
    pub fn name(self) -> &'static str {
        match self {
            RuleTemplate::DailyCountLimit => "daily-count-limit",
            RuleTemplate::DailyTimeLimit => "daily-time-limit",
            RuleTemplate::QuietHours => "quiet-hours",
            RuleTemplate::VolumeCeilingByTime => "volume-ceiling-by-time",
            RuleTemplate::Schedule => "schedule",
            RuleTemplate::ReturnToDefaultProfile => "return-to-default-profile",
            RuleTemplate::SleepTimer => "sleep-timer",
        }
    }
}

/// Whom a rule binds: the whole household, a profile, a station or an output (`<output>/<device>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuleScope {
    Household,
    Profile(#[schemars(with = "String")] ConfigKey),
    Station(#[schemars(with = "String")] ConfigKey),
    Output(String),
}

/// `rule.add`: make a rule from a built-in template, with whom it binds (`scope`) and the values of the template's
/// parameters (`with`), as `{ limit: 3 }` for `daily-count-limit`. With `mode`, the rule is the mode's own, which binds
/// only where the mode is active. Without `rule`, its key is made from the template's name, and the answer says it. A
/// value the template does not take is refused with the path and the reason.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct AddRule {
    /// The new rule's key: lower-case letters, digits and hyphens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub rule: Option<ConfigKey>,
    pub template: RuleTemplate,
    pub scope: RuleScope,
    /// The values of the template's parameters, by their names.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub with: Map<String, Value>,
    /// A mode, by its key, whose own rule it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub mode: Option<ConfigKey>,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for AddRule {
    const NAME: &'static str = "rule.add";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}

/// `rule.update`: change whom a rule made from a built-in template binds, or the values of its parameters: each value
/// of `with` is put in place of the rule's, the others stay, and `unset` takes values away so that the template's
/// defaults apply. Its template is not changed: a rule of another template is added, and this one removed.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct UpdateRule {
    #[schemars(with = "String")]
    pub rule: ConfigKey,
    /// The mode whose own rule it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub mode: Option<ConfigKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<RuleScope>,
    /// Values of the template's parameters, by their names.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub with: Map<String, Value>,
    /// The names of parameters whose values to take away.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<String>,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for UpdateRule {
    const NAME: &'static str = "rule.update";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}

/// `rule.remove`: take a rule made from a built-in template out of the household or out of a mode. It is refused
/// (`rule-in-use`, which names the rule) while another rule counts with its counter. A rule that a pack or the defaults
/// have is removed with the removal marker.
///
/// With `dry-run` the node answers what would change and changes nothing; without it the change is one step of the
/// configuration's history, which `config.undo` takes back. With a token, a signed-in person confirms it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RemoveRule {
    #[schemars(with = "String")]
    pub rule: ConfigKey,
    /// The mode whose own rule it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub mode: Option<ConfigKey>,
    /// Only answer what would change.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub dry_run: bool,
    /// The editing session the change belongs to, as `config.change` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What the change does, in a few words for the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Operation for RemoveRule {
    const NAME: &'static str = "rule.remove";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::EditConfiguration;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = Edited;
}
