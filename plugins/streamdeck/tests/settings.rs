//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_streamdeck::{SETTINGS_SCHEMA, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("streamdeck")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/streamdeck.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    settings::check(
        &schema(),
        SettingsDocument::read,
        &[json!({})],
        &[json!({ "brightness": 60 })],
    );
}
