//! The settings of an instance of the surface, as the configuration writes them, and their JSON Schema.

use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/streamdeck.json");

/// The Stream Deck surface has no settings: it is every Stream Deck attached to the node's machine, and how bright
/// its keys are is the station's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SettingsDocument {}

impl SettingsDocument {
    /// Reads the settings of an instance, which are none.
    pub fn read(written: &Settings) -> Result<SettingsDocument, String> {
        settings::read(written).map_err(|_| {
            let unknown = written.keys().next().map_or("", String::as_str);
            format!("'streamdeck' has no settings; found '{unknown}'. Brightness is the station's")
        })
    }
}
