//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_local_output::{SETTINGS_SCHEMA, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("local-output")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/local-output.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    settings::check(
        &schema(),
        SettingsDocument::read,
        &[json!({}), json!({ "volume": 0 }), json!({ "volume": 100 })],
        &[
            json!({ "volume": 101 }),
            json!({ "volume": -1 }),
            json!({ "volume": "loud" }),
        ],
    );
}
