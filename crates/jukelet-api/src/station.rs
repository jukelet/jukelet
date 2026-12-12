//! Stations: a place in the home with its surfaces, its output and the profile that listens there (ADR 0013).

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `station.profile`: which profile is active on a station, and which can be chosen there. A private profile active on
/// the station reads `private`, as key and as name, to a caller that may not see it (F-PRF-3, C-04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profile {
    #[schemars(with = "String")]
    pub station: ConfigKey,
}

impl Operation for Profile {
    const NAME: &'static str = "station.profile";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Profiles;
}

/// The profiles of a station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Profiles {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    /// The profile that listens on the station now.
    pub active: Named,
    /// The profile the station starts with.
    #[schemars(with = "String")]
    pub default: ConfigKey,
    /// The profiles that can be chosen on the station, in the order it offers them; the default is among them, and so
    /// is the active one unless it is a private profile, which no station offers (F-PRF-3).
    pub selectable: Vec<Named>,
}

/// A profile, by its key and its name as people read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Named {
    #[schemars(with = "String")]
    pub key: ConfigKey,
    pub name: String,
}

/// `station.switch-profile`: make a profile the active one of a station (F-PRF-2). Every surface of the station goes to
/// the first page of that profile's home screen. Switching to the profile that is active already changes nothing and
/// succeeds. A profile that cannot be chosen on the station is refused with `not-selectable`. A private profile, which
/// no station offers, is made active only by a caller permitted to activate it (F-PRF-3). A caller that may view its
/// history but not activate it is refused with the kind `permission` and the reason `not-permitted`; to any other
/// caller it is a key that is no profile, refused with `not-selectable` in the same words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SwitchProfile {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
}

impl Operation for SwitchProfile {
    const NAME: &'static str = "station.switch-profile";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = ();
}

/// `station.mode`: the mode active on a station, if one is, and the modes of the configuration, which can be started
/// there (F-PRF-13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Mode {
    #[schemars(with = "String")]
    pub station: ConfigKey,
}

impl Operation for Mode {
    const NAME: &'static str = "station.mode";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Modes;
}

/// The modes of a station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Modes {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    /// The mode active on the station now; none when no mode is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveMode>,
    /// Every mode of the configuration, in the order of their keys.
    pub modes: Vec<Named>,
}

/// The mode active on a station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ActiveMode {
    #[schemars(with = "String")]
    pub key: ConfigKey,
    pub name: String,
    /// When it ends by itself, in UTC as RFC 3339 writes it; none when it ends only when it is stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

/// `station.start-mode`: make a mode the active one of a station, in place of the one active there, as a rule's
/// `mode.start` does. It ends `until` the household's time of day, as `HH:MM`, or after the time `for` gives, as
/// `2h`, or else only when it is stopped. Every surface of the station goes to the first page of the mode's first
/// screen, unless the mode was active already: then it only takes the new end. A mode the configuration does not have
/// is refused with `no-such-mode`, `until` and `for` together with `malformed`, and a mode with an end before the node
/// has read a clock with `no-clock`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StartMode {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub mode: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub lasting: Option<String>,
}

impl Operation for StartMode {
    const NAME: &'static str = "station.start-mode";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::OverrideRestrictions;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `station.stop-mode`: end the mode active on a station, as a rule's `mode.stop` does. Every surface of the
/// station goes to the first page of the active profile's home screen. A station without an active mode changes
/// nothing, and the command succeeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct StopMode {
    #[schemars(with = "String")]
    pub station: ConfigKey,
}

impl Operation for StopMode {
    const NAME: &'static str = "station.stop-mode";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::OverrideRestrictions;
    const BY_TOKEN: ByToken = ByToken::Confirmed;
    type Output = ();
}

/// `station.blocked`: the interactions a station blocked (S-09, F-RULE-5): wrong PINs, the
/// locks they set and the presses refused while switching was locked, oldest first, as the node journals them with
/// the time service's time and its confidence. A node keeps every one of the last 90 days
/// and older ones only while it has no more than a thousand in all, and keeps them only with a state folder. `after`
/// gives only those after a position an earlier answer gave; at most a hundred come in one answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Blocked {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

impl Operation for Blocked {
    const NAME: &'static str = "station.blocked";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::ViewEveryProfile;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = Interactions;
}

/// The interactions a station blocked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Interactions {
    #[schemars(with = "String")]
    pub station: ConfigKey,
    pub blocked: Vec<Interaction>,
}

/// An interaction the station blocked: its position in the journal; when, as the time service had it, in UTC as RFC
/// 3339 writes it, with the confidence of that time, which is missing for the system's time before the node read a
/// clock and for entries a node wrote before 0.3; and what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Interaction {
    pub position: u64,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<crate::rules::Confidence>,
    pub what: Blocking,
}

/// What was blocked. A surface is named as the node names its devices; it is missing when the device has left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Blocking {
    /// Digits entered for a profile were not its PIN; `failures` wrong ones came in a row.
    WrongPin {
        #[schemars(with = "String")]
        profile: ConfigKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<String>,
        failures: u32,
    },
    /// Wrong PINs locked the switching to profiles with a PIN for this many seconds.
    Locked { seconds: u32 },
    /// A press asked for a profile with a PIN while the switching to it was locked.
    Refused {
        #[schemars(with = "String")]
        profile: ConfigKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<String>,
    },
}
