//! The rule log (F-RULE-6, D104): what the rules did, kept as the journal [`JOURNAL`] through the storage effects, each
//! entry stamped with the time service's time and its confidence.
//!
//! It keeps the rules that fired and on which station, each of their actions with what became of it (done, held to a
//! ceiling, or refused and why), the schedules skipped and why, the chains of rules cut, the timers that ran out, and
//! the commands of a press that a rule refused or held: a `play` a rule denies and a volume key at a rule's ceiling,
//! and the queues that went on by themselves into an item a rule denies; and what came of the HTTP requests that rules
//! sent, the status of the answer or why there was none, without the secrets they name.
//! The entries are JSON; the host keeps the journal as it keeps that of blocked interactions (D83 of the plan of 0.2)
//! and serves it.

use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use serde::{Deserialize, Serialize};

use crate::schedule::Skipped;
use crate::storage::Write;
use crate::time::{Confidence, Now};

/// The journal of the rule log.
pub const JOURNAL: &str = "rules";

/// An entry of the rule log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Entry {
    /// When, in milliseconds since 1970 in UTC, as the time service reported it; none before the node read a clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// How far that time can be relied on; none with no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Confidence>,
    pub what: What,
}

/// What a rule did, or what was done to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum What {
    /// A rule's trigger fired on the station.
    Fired { rule: ConfigKey, station: ConfigKey },
    /// One action of a rule that fired, by its name in the configuration (`volume.set`), and what became of it. A
    /// scene the rule ran (`scene.run`) is one entry, with the scene and what became of each of its steps (D130).
    Acted {
        rule: ConfigKey,
        station: ConfigKey,
        action: String,
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scene: Option<ConfigKey>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        steps: Vec<Step>,
    },
    /// A rule's schedule did not fire at the moment, in milliseconds since 1970 in UTC.
    ScheduleSkipped {
        rule: ConfigKey,
        moment: u64,
        why: Skipped,
    },
    /// A rule set off by too many rules in a row was not fired (D100).
    ChainCut { rule: ConfigKey, station: ConfigKey },
    /// A timer of the station ran out (D102).
    TimerRanOut {
        station: ConfigKey,
        timer: ConfigKey,
    },
    /// The overrun of the rule's `play: deny` on the station was over: what it denies that played there faded out and
    /// stopped (D132).
    OverrunOver { rule: ConfigKey, station: ConfigKey },
    /// A queue that went on by itself on the station met a rule that denies its next item, and ended there.
    QueueRefused {
        rule: ConfigKey,
        station: ConfigKey,
        item: ItemId,
    },
    /// A press on the station asked for something a rule restricts.
    Restricted {
        rule: ConfigKey,
        station: ConfigKey,
        command: Command,
    },
    /// What came of the HTTP request `request` that the rule sent when it fired on the station (F-ACT-4).
    RequestDone {
        rule: ConfigKey,
        station: ConfigKey,
        request: ConfigKey,
        outcome: crate::RequestOutcome,
    },
}

/// A step of a scene that a rule ran, by its name in the configuration, and what became of it (D130).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Step {
    pub action: String,
    pub outcome: Outcome,
}

/// What became of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum Outcome {
    /// It was done.
    Done,
    /// A volume was held to a ceiling: that of `rule`, or of the active profile without one.
    Held {
        to: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rule: Option<ConfigKey>,
    },
    /// It was not done: why, and the rule that refused it, if one did.
    Refused {
        reason: Reason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rule: Option<ConfigKey>,
    },
}

/// Why an action was not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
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
    /// A timer, or a mode with an end, needs the time, and the node has not read a clock.
    NoClock,
    /// The timer to cancel does not run, or the mode to stop is not the active one.
    NotRunning,
    /// The profile is not one of the station's selectable profiles.
    Unselectable,
    /// The profile asks for a PIN, and wrong PINs locked switching to it for a while.
    Locked,
    /// The rule is set off by the clock, and the item's source does not let it play by itself at a set time.
    NoAlarm,
    /// The account the item would stream with streams on another output (F-OUT-6).
    AccountBusy,
    /// The rule plays for a private profile, which is no longer active on the station (F-PRF-3).
    OwnerNotActive,
}

/// What a press asked for that a rule restricted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum Command {
    /// To play the item, which the rule denies.
    Play { item: ItemId },
    /// To raise the volume, which the rule's ceiling refused, or held to `to`.
    Volume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<u8>,
    },
    /// To explore the node of a tree, `<source>` or `<source>/<node key>`, which the rule denies (D123).
    Explore { node: String },
    /// To open the screen of the library, whose items the rule's limit all denies (D145).
    Open { screen: String },
    /// To go on with what someone else plays on the output, which the rule denies as it denies everything that plays
    /// (F-SES-2).
    Resume { output: String },
}

/// The writes that add the entries to the log, stamped with `now`.
pub(crate) fn append(now: Option<&Now>, entries: Vec<What>) -> Vec<Write> {
    (entries.into_iter())
        .map(|what| {
            let entry = Entry {
                at: now.map(|now| now.unix_ms),
                confidence: now.map(|now| now.confidence),
                what,
            };
            Write::Append {
                journal: JOURNAL.into(),
                entry: serde_json::to_vec(&entry)
                    .expect("an entry of the rule log is written as JSON"),
            }
        })
        .collect()
}
