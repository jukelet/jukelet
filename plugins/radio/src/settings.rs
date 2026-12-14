//! The settings of an instance of the source, as the configuration writes them, and their JSON Schema.

use crate::{RADIO_BROWSER, Station, web_address};
use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;
use std::fmt;

/// The JSON Schema of the settings, generated from [`SettingsDocument`]: what the plugin declares to the node.
pub const SETTINGS_SCHEMA: &str = include_str!("../schema/radio.json");

/// What a key of a station is: lower-case letters, digits and hyphens, as [`Station::check`] takes it.
pub const KEY: &str = "^[a-z0-9-]+$";

/// The settings of the radio source: stations named here, and the stations of a radio-browser directory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SettingsDocument {
    /// The household's stations, each the item `station/<key>`, listed in this order.
    #[serde(default)]
    pub stations: Vec<Station>,
    /// Whether the stations of a radio-browser directory are offered: `true`, `false`, or the `https` address of a
    /// radio-browser server to read them from, without a query.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "DirectoryChoice", extend("default" = true)))]
    pub directory: Option<DirectoryChoice>,
}

/// Whether the directory is used, and at which server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectoryChoice {
    /// `true` for the project's default server, `false` for none.
    Used(bool),
    /// The address of a radio-browser server.
    At(String),
}

impl<'de> Deserialize<'de> for DirectoryChoice {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<DirectoryChoice, D::Error> {
        struct Choice;

        impl serde::de::Visitor<'_> for Choice {
            type Value = DirectoryChoice;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("true, false, or the https address of a radio-browser server")
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<DirectoryChoice, E> {
                Ok(DirectoryChoice::Used(value))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<DirectoryChoice, E> {
                Ok(DirectoryChoice::At(value.to_owned()))
            }
        }

        deserializer.deserialize_any(Choice)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for DirectoryChoice {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Directory".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "boolean" },
                { "type": "string", "pattern": "^https://[^?#]+$" }
            ]
        })
    }
}

/// What the settings say, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configured {
    pub stations: Vec<Station>,
    /// The address of the directory's server; none without a directory.
    pub directory: Option<String>,
}

impl SettingsDocument {
    /// Reads and checks the settings of an instance; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<Configured, String> {
        let document: SettingsDocument = settings::read(written)?;
        let mut stations: Vec<Station> = Vec::new();
        for station in document.stations {
            station
                .check()
                .map_err(|reason| format!("'stations': {reason}"))?;
            if stations.iter().any(|other| other.key == station.key) {
                return Err(format!(
                    "'stations': the key '{}' is given twice",
                    station.key
                ));
            }
            stations.push(station);
        }
        let directory = match document.directory {
            None | Some(DirectoryChoice::Used(true)) => Some(RADIO_BROWSER.to_owned()),
            Some(DirectoryChoice::Used(false)) => None,
            Some(DirectoryChoice::At(address))
                if address.starts_with("https://")
                    && web_address(&address)
                    && !address.contains(['?', '#']) =>
            {
                Some(address)
            }
            Some(DirectoryChoice::At(_)) => {
                return Err(
                    "'directory' is true, false, or the https address of a radio-browser \
                            server, without a query"
                        .into(),
                );
            }
        };
        Ok(Configured {
            stations,
            directory,
        })
    }
}
