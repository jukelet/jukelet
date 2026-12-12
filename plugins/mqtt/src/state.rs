//! What the plugin publishes of the node's state: one retained message for each station and each output, which the
//! broker keeps for every later subscriber.
//!
//! - `<base>/station/<station>`: `{"profile":{"key":…,"name":…},"selectable":[…]}`, the profile active on the station
//!   and those that can be chosen there.
//! - `<base>/output/<output>`: `{"state":"playing","title":…,"item":…,"owner":…}`, with the state `starting`,
//!   `playing` or `paused` and the profile whose session it is, or `{"state":"idle"}` while it plays nothing of the
//!   node's.
//!
//! An output's key has a `/` between its instance and its device, so its topic has a level for each.
//!
//! What is published is what the node hands the integration, as it hands it, and nothing is left out here: the node
//! hands an integration `private` in place of a private profile, and of the title and the owner of what its session
//! plays, with an item that names none (section 14 of `plugin-api.md`), so the broker gets `private` there too.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The kinds of change the plugin publishes, read leniently, as the API adds fields within its major version; every
/// other kind is passed over.
#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
enum Change {
    PlaybackChanged {
        playing: Playing,
    },
    ProfileChanged {
        profiles: Profiles,
    },
    #[serde(other)]
    Other,
}

/// What an output plays, as `playback-changed` says it.
#[derive(Deserialize)]
struct Playing {
    output: String,
    now: Option<Now>,
}

/// What an output plays, as far as it is published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Now {
    state: String,
    title: String,
    item: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
}

/// A station's profiles, as `profile-changed` says them.
#[derive(Deserialize)]
struct Profiles {
    station: String,
    active: Named,
    selectable: Vec<Named>,
}

/// A profile, by its key and its name, as the API gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub key: String,
    pub name: String,
}

/// What the node handed of its stations and outputs, as the broker is to keep it.
#[derive(Debug, Default)]
pub struct State {
    /// The payload of each station's topic, by the station.
    stations: BTreeMap<String, String>,
    /// The payload of each output's topic, by the output.
    outputs: BTreeMap<String, String>,
}

impl State {
    /// Takes a change of the node's stream, the JSON the node hands; one the plugin does not read changes nothing.
    pub fn changed(&mut self, event: &str) {
        match serde_json::from_str::<Change>(event) {
            Ok(Change::ProfileChanged { profiles }) => {
                let payload = serde_json::json!({
                    "profile": profiles.active,
                    "selectable": profiles.selectable,
                });
                (self.stations).insert(profiles.station, payload.to_string());
            }
            Ok(Change::PlaybackChanged { playing }) => {
                let payload = match playing.now {
                    Some(now) => serde_json::to_string(&now).expect("what plays is data"),
                    None => r#"{"state":"idle"}"#.into(),
                };
                self.outputs.insert(playing.output, payload);
            }
            Ok(Change::Other) | Err(_) => {}
        }
    }

    /// What the broker is to keep for every station and output the node handed anything of, by the topic below the
    /// base.
    pub fn retained(&self) -> impl Iterator<Item = (String, &String)> {
        let stations = (self.stations.iter())
            .map(|(station, payload)| (format!("station/{station}"), payload));
        let outputs =
            (self.outputs.iter()).map(|(output, payload)| (format!("output/{output}"), payload));
        stations.chain(outputs)
    }
}
