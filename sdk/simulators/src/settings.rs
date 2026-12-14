//! The settings of an instance of each simulator, as the configuration writes them, and their JSON Schemas.

use jukelet_plugin_api::settings::{self, Settings};
use serde::Deserialize;

/// The JSON Schema of the simulated output's settings, generated from [`SimulatedOutputSettings`].
pub const SIMULATED_OUTPUT_SETTINGS_SCHEMA: &str = include_str!("../schema/simulated-output.json");

/// The JSON Schema of the virtual surface's settings, generated from [`VirtualSurfaceSettings`].
pub const VIRTUAL_SURFACE_SETTINGS_SCHEMA: &str = include_str!("../schema/virtual-surface.json");

/// The JSON Schema of the simulated integration's settings, generated from [`SimulatedIntegrationSettings`].
pub const SIMULATED_INTEGRATION_SETTINGS_SCHEMA: &str =
    include_str!("../schema/simulated-integration.json");

/// The fastest the simulated output's position may move, in times real time.
pub const FASTEST: u16 = 1000;

/// The most rows and columns of keys a virtual surface may have.
pub const MOST_KEYS: u8 = 16;

/// The settings of the simulated output: one device, `browser`, that plays in a web browser.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SimulatedOutputSettings {
    /// How many times as fast as real time the position moves while the device plays, for tests that need progress.
    /// Without it the position stays where it started.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "u16", range(min = 1, max = FASTEST)))]
    pub speed: Option<u16>,
}

impl SimulatedOutputSettings {
    /// Reads and checks the settings of an instance; the message names the setting at fault.
    pub fn read(written: &Settings) -> Result<SimulatedOutputSettings, String> {
        const SPEED: &str = "'speed' is a whole number from 1 to 1000";
        let document: SimulatedOutputSettings =
            settings::read(written).map_err(|reason| match reason.starts_with("'speed'") {
                true => SPEED.to_owned(),
                false => reason,
            })?;
        match document.speed {
            Some(speed) if !(1..=FASTEST).contains(&speed) => Err(SPEED.into()),
            _ => Ok(document),
        }
    }
}

/// The settings of a virtual surface: one device with a grid of square keys, drawn in a web browser.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct VirtualSurfaceSettings {
    /// How many rows of keys the device has.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = MOST_KEYS)))]
    pub rows: u8,
    /// How many keys a row has.
    #[cfg_attr(feature = "schema", schemars(range(min = 1, max = MOST_KEYS)))]
    pub columns: u8,
    /// The side of a key, in pixels.
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub size: u16,
    /// The device's name, a word of lower-case letters, digits and hyphens, so that two virtual surfaces of a node can
    /// be told apart.
    #[serde(default, deserialize_with = "settings::present")]
    #[cfg_attr(
        feature = "schema",
        schemars(
            with = "String",
            regex(pattern = "^[a-z0-9][a-z0-9-]*$"),
            extend("default" = "deck")
        )
    )]
    pub id: Option<String>,
}

impl VirtualSurfaceSettings {
    /// Reads and checks the settings of an instance, whose keys are at most `largest` pixels; the message names the
    /// setting at fault. The device's name is checked by the program, which knows the names of the configuration.
    pub fn read(written: &Settings, largest: u16) -> Result<VirtualSurfaceSettings, String> {
        for name in ["rows", "columns", "size"] {
            if !written.contains_key(name) {
                return Err(format!("the setting '{name}' is missing: a whole number"));
            }
        }
        let document: VirtualSurfaceSettings = settings::read(written)?;
        let within = |name: &str, value: u64, most: u64| match (1..=most).contains(&value) {
            true => Ok(()),
            false => Err(format!("'{name}' is between 1 and {most}; found {value}")),
        };
        within("rows", document.rows.into(), MOST_KEYS.into())?;
        within("columns", document.columns.into(), MOST_KEYS.into())?;
        within("size", document.size.into(), largest.into())?;
        Ok(document)
    }
}

/// The simulated integration has no settings: its service is the test that drives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SimulatedIntegrationSettings {}

impl SimulatedIntegrationSettings {
    /// Reads the settings of an instance, which are none.
    pub fn read(written: &Settings) -> Result<SimulatedIntegrationSettings, String> {
        settings::read(written).map_err(|_| {
            let unknown = written.keys().next().map_or("", String::as_str);
            format!("'simulated-integration' has no settings; found '{unknown}'")
        })
    }
}
