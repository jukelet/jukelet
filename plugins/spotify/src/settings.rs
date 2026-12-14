//! The settings of an instance of the source `spotify` and of the output `spotify-connect`, as the configuration
//! writes them, and their JSON Schemas.

use crate::sign_in::{App, REDIRECT};
use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the source's settings, generated from [`SourceSettings`]: what the plugin declares to the node.
pub const SOURCE_SETTINGS_SCHEMA: &str = include_str!("../schema/spotify.json");

/// The JSON Schema of the output's settings, generated from [`ConnectSettings`]: what the plugin declares to the node.
pub const CONNECT_SETTINGS_SCHEMA: &str = include_str!("../schema/spotify-connect.json");

/// The settings of the Spotify source: the app the household registered with the service, which its accounts sign
/// in to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SourceSettings {
    /// The client ID of the app the household registered with the service, letters and digits as the service's
    /// dashboard shows it. It is no secret.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[A-Za-z0-9]+$")))]
    pub client_id: String,
    /// The redirect address registered for the app, exactly as registered, where it is not the project's.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "String", extend("default" = REDIRECT)))]
    pub redirect: Option<String>,
    /// Whether the market of the household's accounts has audiobooks.
    #[serde(default)]
    pub audiobooks: bool,
}

impl SourceSettings {
    /// Reads and checks the settings of an instance: the app, and whether there are audiobooks. The message names
    /// the setting at fault.
    pub fn read(written: &Settings) -> Result<(App, bool), String> {
        if !written.contains_key("client-id") {
            return Err(
                "the setting 'client-id' is missing: the client ID of the app the household registered with \
                 the service, which `jukelet accounts spotify-app` walks through"
                    .into(),
            );
        }
        let document: SourceSettings = settings::read(written)?;
        let app = App {
            client_id: document.client_id,
            redirect: document.redirect.unwrap_or_else(|| REDIRECT.to_owned()),
        };
        app.check()?;
        Ok((app, document.audiobooks))
    }
}

/// The settings of the Spotify Connect output: the Spotify Connect devices that a Spotify source's signed-in
/// accounts see.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ConnectSettings {
    /// The key of the source `spotify` whose accounts' devices the output plays on.
    pub source: String,
}

impl ConnectSettings {
    /// Reads the settings of an instance and gives the source's key, as written; the message names the setting at
    /// fault.
    pub fn read(written: &Settings) -> Result<String, String> {
        if !written.contains_key("source") {
            return Err(
                "the setting 'source' is missing: the key of the source `spotify` whose accounts play".into(),
            );
        }
        let document: ConnectSettings = settings::read(written)?;
        Ok(document.source)
    }
}
