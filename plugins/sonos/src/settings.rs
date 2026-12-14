//! The settings of an instance of the plugin, as the configuration writes them, and their JSON Schema.

use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/sonos.json");

/// What an address of `hosts` is: an IPv4 address or a host name, of letters, digits, `.` and `-`, as
/// [`check_host`](super::check_host) takes it.
pub const HOST: &str = "^[A-Za-z0-9.-]+$";

/// The settings of the Sonos output: every Sonos speaker the node finds on the local network, each named by its room
/// as a word.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// Addresses of speakers to use besides those a search of the network finds, for a network or a machine where
    /// the search finds none: IPv4 addresses or host names, without a port.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(inner(regex(pattern = HOST))))]
    pub hosts: Vec<String>,
    /// Whether the household's speakers have the Spotify service. With `false` no speaker says that it plays the
    /// service's items, so such an item is shown as unavailable there before a press.
    #[serde(default = "with_spotify")]
    pub spotify: bool,
}

fn with_spotify() -> bool {
    true
}

impl SettingsDocument {
    /// Reads and checks the settings of an instance; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<SettingsDocument, String> {
        let document: SettingsDocument = settings::read(written)?;
        for host in &document.hosts {
            super::check_host(host).map_err(|reason| format!("'hosts': {reason}"))?;
        }
        Ok(document)
    }
}
