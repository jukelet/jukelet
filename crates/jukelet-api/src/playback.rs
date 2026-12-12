//! Playback: what an output plays.

use crate::{Kind, Operation, Permission};
use alloc::string::String;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `playback.now-playing`: what Jukelet is playing on an output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct NowPlaying {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for NowPlaying {
    const NAME: &'static str = "playback.now-playing";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    type Output = Playing;
}

/// The playback of an output. Only what Jukelet started is reported: a speaker that someone started from a
/// phone plays nothing here (F-SES-8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Playing {
    #[schemars(with = "String")]
    pub output: ConfigKey,
    /// The item and its state, or nothing if the output plays nothing of Jukelet's.
    pub now: Option<Now>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Now {
    #[schemars(with = "String")]
    pub item: ItemId,
    pub title: String,
    pub state: State,
    /// The profile that owns the session: the one that was active on the station when it started (F-SES-1). A private
    /// profile reads `private` to a caller that may not see it (F-PRF-3, C-04), and so does one that the household no
    /// longer has, which may have been private.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub owner: Option<ConfigKey>,
    /// The address of the stream the output was handed, if it was handed one. An output that is a browser
    /// plays this address itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
}

/// `playback.stop`: stop what Jukelet plays on an output. Succeeds also when the output is silent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Stop {
    #[schemars(with = "String")]
    pub output: ConfigKey,
}

impl Operation for Stop {
    const NAME: &'static str = "playback.stop";
    const KIND: Kind = Kind::Command;
    const PERMISSION: Permission = Permission::ControlPlayback;
    type Output = ();
}

/// The state of what is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Asked for, not audible yet.
    Starting,
    Playing,
    Paused,
}
