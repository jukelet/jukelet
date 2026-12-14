//! The settings of a plugin's instance: the map under `settings` in the configuration, which only the plugin
//! understands (ADR 0004).
//!
//! A plugin reads them into a type of its own that refuses a setting it does not have, and declares their JSON Schema
//! generated from that type, so that what an editor or a form is told and what the plugin reads are one definition.
//! The node puts the schema into its answer to `config.schema` under every instance of the plugin. The contract of the
//! WIT does not carry the schema: a packaged plugin's manifest names it as a file, and a linked plugin offers the same
//! file as text.

use alloc::format;
use alloc::string::{String, ToString};
use serde::de::{Deserialize, DeserializeOwned, Deserializer};
use serde_json::{Map, Value};

/// The settings of an instance as the configuration writes them, after the host filled in the secrets they name.
pub type Settings = Map<String, Value>;

/// Reads `settings` into `T`. What is wrong is said with the setting at fault, as `'hosts[0]': invalid type: …`; a
/// setting `T` does not have is named by serde, with those it has, as `unknown field `colour`, expected …`.
pub fn read<T: DeserializeOwned>(settings: &Settings) -> Result<T, String> {
    let value = Value::Object(settings.clone());
    serde_path_to_error::deserialize(&value).map_err(|error| {
        let path = error.path().to_string();
        let said = error.inner().to_string();
        let unknown_here = said.starts_with("unknown field") && !path.contains(['.', '[']);
        match path.as_str() {
            "." => said,
            _ if unknown_here => said,
            _ => format!("'{path}': {said}"),
        }
    })
}

/// Reads a setting that may be left out, as `#[serde(default, deserialize_with = "settings::present")]` on a field of
/// type `Option<T>`: a setting written is read as `T`, so one written without a value, null as `directory:` is in
/// YAML, is refused as a value of the wrong type, and not taken for one left out.
pub fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}
