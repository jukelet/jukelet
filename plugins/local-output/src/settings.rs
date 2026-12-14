//! The settings of an instance of the output, as the configuration writes them, and their JSON Schema.

use crate::START_VOLUME;
use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/local-output.json");

/// The loudest volume the settings may start at, in per cent.
pub const LOUDEST: u8 = 100;

/// The settings of the local output: the default sound device of the node's machine, the device `speaker`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// The volume the output starts at, in per cent.
    #[serde(default = "start_volume")]
    #[cfg_attr(feature = "schema", schemars(range(max = LOUDEST)))]
    pub volume: u8,
}

fn start_volume() -> u8 {
    START_VOLUME
}

impl SettingsDocument {
    /// Reads and checks the settings of an instance; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<SettingsDocument, String> {
        const VOLUME: &str = "'volume' is a whole number of per cent, from 0 to 100";
        let document: SettingsDocument =
            settings::read(written).map_err(|reason| match reason.starts_with("'volume'") {
                true => VOLUME.to_owned(),
                false => reason,
            })?;
        match document.volume <= LOUDEST {
            true => Ok(document),
            false => Err(VOLUME.into()),
        }
    }
}
