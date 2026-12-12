//! Rules (ADR 0009): which restrictions hold now, why a command is refused, and the counters of limits.

use crate::{ByToken, Kind, Operation, Permission};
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
    const PERMISSION: Permission = Permission::ViewProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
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
    /// wins: any `play: deny` that selects an item, the lowest `volume.max`, any `explore: deny` that selects a node of
    /// a tree, any `unlock` that names a series.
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
    /// The household's counters, with what the profile has played today of each: "today 0 of 1".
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
    /// How many items the profile has played today that counted: each once it was heard for the rule's grace period;
    /// for a counter of time, the whole minutes heard.
    pub count: u32,
    /// The counts the rules' conditions compare it with (`at-least`, or `at-least-minutes` for a counter of time),
    /// lowest first: the first is a limit, when a rule denies at it.
    pub at_least: Vec<u32>,
    /// Whether it counts minutes heard rather than items.
    #[serde(default)]
    pub minutes: bool,
}

/// `counters.reset`: sets a profile's count of a counter to 0 for today, as a user who allows one more does.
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
    const PERMISSION: Permission = Permission::EditRules;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `scene.run`: run a scene of the configuration, a pack's too, on a station, as a key of the station that runs it
/// does (F-ACT-5): its steps are first checked as that key's would be, for the station's active profile, and if one
/// would be refused, none runs and the call is refused with `step-refused`, saying which step and why. A scene that no
/// key runs is refused with `not-for-a-key` before any step: one that starts or stops a mode, switches the profile
/// before its last step, switches to a profile that asks for its PIN, switches while the station's active profile
/// keeps its devices from switching, or plays for a profile that its `play` names, as a key plays for the station's
/// active profile. A station or a scene the configuration does not have is refused with `no-such-station` or
/// `no-such-scene`. A fade and a sleep timer are treated as `playback.set-volume` treats them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RunScene {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub scene: ConfigKey,
}

impl Operation for RunScene {
    const NAME: &'static str = "scene.run";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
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
    /// The restriction key: `play`, `volume.max`, `explore` or `unlock`.
    pub key: String,
    /// Its value: `deny`, the ceiling in per cent, or for `unlock` the keys of the series whose entries after the first
    /// one the profile has not finished are kept from it.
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

/// `rules.log`: what the household's rules did (F-RULE-6), oldest first, as the node journals it with the time
/// service's time and its confidence: the rules that fired, each action and what became of it, the schedules
/// skipped, the chains of rules cut, the timers that ran out, and the presses a rule restricted. A node keeps every
/// entry of the last 90 days and older ones only while it has no more than a thousand in all, and keeps them only with
/// a state folder. `after` gives only those after a position an earlier answer gave; `station` gives only
/// those of that station, one the configuration no longer has too; `rule` gives those of that rule, as the rule that
/// acted or the one that held or refused an action. At most a hundred come in one answer, and one answer reads at most
/// a thousand entries of the journal, so that a rare rule's entries may take several answers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[schemars(rename = "RulesLog")]
pub struct Log {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub rule: Option<ConfigKey>,
}

impl Operation for Log {
    const NAME: &'static str = "rules.log";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewEveryProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Logged;
}

/// Entries of the rule log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Logged {
    pub entries: Vec<LogEntry>,
    /// The position to ask `after` to read on from, when the journal may have more than this answer gave: the answer
    /// is full, or read as many entries as one answer reads. A further answer may then be empty. Missing when the
    /// answer read the journal to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_after: Option<u64>,
}

/// An entry of the rule log: its position in the journal; when, in UTC as RFC 3339 writes it, with the confidence of
/// that time, both missing for what happened before the node read a clock; and what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LogEntry {
    pub position: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    pub what: RuleDid,
}

/// How far a time can be relied on (ADR 0018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    /// From a synchronised clock.
    Trusted,
    /// The last known time moved on by running time, or a clock that is not synchronised.
    Uncertain,
}

/// A step of a scene that a rule ran, by its name in the configuration, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SceneStep {
    pub action: String,
    pub outcome: Outcome,
}

/// What a rule did, or what was done to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RuleDid {
    /// A rule's trigger fired on the station.
    Fired {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
    },
    /// One action of a rule that fired, by its name in the configuration (`volume.set`), and what became of it. A
    /// scene the rule ran (`scene.run`) is one entry, with the scene and what became of each of its steps.
    Acted {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
        action: String,
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        scene: Option<ConfigKey>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        steps: Vec<SceneStep>,
    },
    /// A rule's schedule did not fire at the moment, in UTC as RFC 3339 writes it: the time was `uncertain`, or the
    /// moment was longer ago than its `catch-up` (`late`).
    ScheduleSkipped {
        #[schemars(with = "String")]
        rule: ConfigKey,
        moment: String,
        why: Skipped,
    },
    /// A rule set off by too many rules in a row was not fired.
    ChainCut {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
    },
    /// A timer of the station ran out.
    TimerRanOut {
        #[schemars(with = "String")]
        station: ConfigKey,
        timer: String,
    },
    /// The overrun of the rule's `play: deny` on the station was over: what it denies that played there faded out and
    /// stopped.
    OverrunOver {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
    },
    /// A queue that went on by itself on the station met a rule that denies its next item, and ended there.
    QueueRefused {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
        #[schemars(with = "String")]
        item: ItemId,
    },
    /// A press on the station asked for something a rule restricts.
    Restricted {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
        command: Restricted,
    },
    /// What came of the HTTP request `request` that the rule sent when it fired on the station: the status of the
    /// answer, or why there was none, without the secrets the request names.
    RequestDone {
        #[schemars(with = "String")]
        rule: ConfigKey,
        #[schemars(with = "String")]
        station: ConfigKey,
        #[schemars(with = "String")]
        request: ConfigKey,
        outcome: RequestOutcome,
    },
}

/// What came of an HTTP request a rule sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RequestOutcome {
    /// The server answered with this status, whichever it is.
    Answered { status: u16 },
    /// There was no answer, or the request could not be sent, for this reason.
    Failed { reason: String },
}

/// Why a schedule did not fire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Skipped {
    Uncertain,
    Late,
}

/// What became of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Outcome {
    /// It was done.
    Done,
    /// A volume was held to a ceiling: that of `rule`, or of the active profile without one.
    Held {
        to: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        rule: Option<ConfigKey>,
    },
    /// It was not done: why, and the rule that refused it, if one did.
    Refused {
        reason: RefusedBecause,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<String>")]
        rule: Option<ConfigKey>,
    },
}

/// Why an action was not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RefusedBecause {
    /// A rule denies it to the active profile.
    Restricted,
    /// The item is not one the node knows.
    UnknownItem,
    /// The output is not attached.
    OutputUnavailable,
    /// The item cannot reach the output.
    NotPlayable,
    /// The item needs a connection that is away.
    Offline,
    /// The item needs an account of its source that is not signed in.
    AuthorisationNeeded,
    /// The volume is at the ceiling already.
    AtCeiling,
    /// The volume is at 0 already.
    Silent,
    /// The output has not said its volume.
    VolumeUnknown,
    /// A timer needs the time, and the node has not read a clock.
    NoClock,
    /// The timer to cancel does not run.
    NotRunning,
    /// The profile is not one of the station's selectable profiles.
    Unselectable,
    /// The profile asks for a PIN, and wrong PINs locked switching to it for a while.
    Locked,
    /// The rule is set off by the clock, and the item's source does not let it play by itself at a set time
    /// (`no-alarm`).
    NoAlarm,
    /// The item would stream with an account of its source that streams on another output, and one account of a
    /// service streams in one place at a time (F-OUT-6).
    AccountBusy,
    /// The rule plays for a private profile, and plays for one only on a station where it is active, which it no
    /// longer is (F-PRF-3).
    OwnerNotActive,
}

/// What a press asked for that a rule restricted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Restricted {
    /// To play the item, which the rule denies.
    Play {
        #[schemars(with = "String")]
        item: ItemId,
    },
    /// To raise the volume, which the rule's ceiling refused, or held to `to`.
    Volume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u8>,
    },
    /// To explore the node of a tree, `<source>` or `<source>/<node key>`, which the rule denies.
    Explore { node: String },
    /// To open the screen of the library, whose items the rule's limit all denies.
    Open { screen: String },
    /// To go on with what someone else plays on the output, which the rule denies as it denies everything that plays.
    Resume { output: String },
}
