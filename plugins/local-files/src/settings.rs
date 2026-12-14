//! The settings of an instance of the source, as the configuration writes them, and their JSON Schema.

use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/local-files.json");

/// The settings of the local files source: the folder whose audio files it offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// The folder whose audio files and folders the source offers, in a list of one: a source offers one folder.
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 1)))]
    pub roots: Vec<String>,
}

impl SettingsDocument {
    /// Reads and checks the settings of an instance, and gives the folder; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<String, String> {
        if !written.contains_key("roots") {
            return Err("the setting 'roots' is missing: a list with the folder to offer".into());
        }
        let document: SettingsDocument = settings::read(written)?;
        match <[String; 1]>::try_from(document.roots) {
            Ok([root]) => Ok(root),
            Err(_) => Err("'roots' holds exactly one folder for now".into()),
        }
    }
}
