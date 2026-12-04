//! Rules (ADR 0009): which restrictions hold now, why a command is refused (D96), and the counters of limits (D108).

use crate::{Kind, Operation};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `rules.explain`: what the household's rules say now on a station for a profile: every restriction that applies,
/// the ceiling of the volume keys and the rule it comes from, and, for an item, whether a press on it would be refused
/// and by which rule. The answer is what the node itself checks a command against, at the time of day it knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "RulesExplain")]
pub struct Explain {
    /// The station; without it, the node's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    /// The profile that acts, one that can be chosen on the station; without it, the station's active profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// An item to check, by its Jukelet identifier: one the node knows, of the configuration or listed by a source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub item: Option<ItemId>,
}

impl Operation for Explain {
    const NAME: &'static str = "rules.explain";
    const KIND: Kind = Kind::Query;
    type Output = Explained;
}

/// What the rules say now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "RulesExplained")]
pub struct Explained {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// The household's time of day the conditions were evaluated at, `HH:MM`; none before the node has read a clock,
    /// when no condition on the time of day holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_of_day: Option<String>,
    /// Every restriction that applies now, in the order of the rules' keys. When several set one key, the strictest
    /// wins: any `play: deny` that selects an item, the lowest `volume.max`.
    pub restrictions: Vec<Restriction>,
    /// How high the volume keys of the station go for the profile, in per cent.
    pub volume_ceiling: u8,
    /// The rule whose `volume.max` the ceiling is; none when it is the profile's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub volume_ceiling_rule: Option<ConfigKey>,
    /// For the item asked about: whether a press on it would play, or be refused and by which rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemVerdict>,
    /// The household's counters, with what the profile has played today of each (D108): "today 0 of 1".
    pub counters: Vec<CounterCount>,
}

/// A counter's count for the profile today (F-RULE-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CounterCount {
    pub counter: String,
    /// The rule that keeps it.
    #[schemars(with = "String")]
    pub rule: ConfigKey,
    /// How many items the profile has played today that counted: each once it was heard for the rule's grace period.
    pub count: u32,
    /// The counts the rules' conditions compare it with (`at-least`), lowest first: the first is a limit, when a rule
    /// denies at it.
    pub at_least: Vec<u32>,
}

/// `counters.reset`: sets a profile's count of a counter to 0 for today, as a parent who gives one more does (D108).
/// Refused for a counter or a profile the household does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "CountersReset")]
pub struct Reset {
    pub counter: String,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for Reset {
    const NAME: &'static str = "counters.reset";
    const KIND: Kind = Kind::Command;
    type Output = ();
}

/// A restriction that applies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "RuleRestriction")]
pub struct Restriction {
    /// The rule that sets it.
    #[schemars(with = "String")]
    pub rule: ConfigKey,
    /// The restriction key: `play` or `volume.max`.
    pub key: String,
    /// Its value: `deny`, or the ceiling in per cent.
    pub value: Value,
    /// The badge of its feedback: `limit`, `lock` or `max`.
    pub badge: String,
}

/// Whether an item would play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ItemVerdict {
    #[schemars(with = "String")]
    pub item: ItemId,
    /// The rule that denies it; none when no rule does. Whether the station's output can play it is another matter,
    /// which a press finds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub denied_by: Option<ConfigKey>,
    /// The badge of the denying restriction's feedback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}
