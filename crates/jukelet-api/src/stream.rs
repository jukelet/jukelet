//! The event stream: one WebSocket per client at `/api/v1/stream`, with JSON text messages.
//!
//! A client sends [`Subscribe`] to say what it wants to follow; the server answers each topic with its current
//! state and then sends a [`Message`] whenever that state changes. Every message has a position. A client that
//! reconnects names the last position it saw and receives what it missed or, if that is no longer kept, the
//! current state again.

use crate::playback::Playing;
use crate::station::{Modes, Profiles};
use crate::surface::Shown;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// From the client: follow these topics. A new subscription replaces the client's earlier one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Subscribe {
    pub topics: Vec<Topic>,
    /// The position of the last message the client received before it lost the connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// Something a client can follow.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "topic", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Topic {
    /// The screen of a surface.
    Surface {
        #[schemars(with = "String")]
        surface: ConfigKey,
    },
    /// The playback of an output.
    Playback {
        #[schemars(with = "String")]
        output: ConfigKey,
    },
    /// The active profile of a station.
    Station {
        #[schemars(with = "String")]
        station: ConfigKey,
    },
    /// The mode active on a station.
    Mode {
        #[schemars(with = "String")]
        station: ConfigKey,
    },
}

/// From the server: something the client follows has changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Message {
    /// Grows by at least one with every message of the node; never repeats while the node runs.
    pub position: u64,
    pub event: Event,
}

/// A change, with the new state in full, so that a client needs no earlier message to show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Event {
    /// The surface shows this now.
    SurfaceChanged {
        #[schemars(with = "String")]
        surface: ConfigKey,
        screen: Shown,
    },
    /// The output's playback is this now.
    PlaybackChanged { playing: Playing },
    /// The station's profiles are these now: another profile became active, or the configuration changed which can
    /// be chosen.
    ProfileChanged { profiles: Profiles },
    /// The station's modes are these now: another mode became active, the active one ended or took another end, or
    /// the configuration changed which there are. A mode belongs to the station, whichever profile listens there.
    ModeChanged { modes: Modes },
}
