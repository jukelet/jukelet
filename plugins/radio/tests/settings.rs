//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_radio::{SETTINGS_SCHEMA, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("radio")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/radio.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    let station = json!({ "key": "jazz", "name": "Jazz", "url": "https://radio.example/jazz" });
    settings::check(
        &schema(),
        SettingsDocument::read,
        &[
            json!({}),
            json!({ "stations": [station], "directory": false }),
            json!({ "directory": true }),
            json!({ "directory": "https://directory.example" }),
        ],
        &[
            json!({ "stations": station }),
            json!({ "stations": [{ "key": "jazz", "name": "Jazz" }] }),
            json!({ "stations": [{ "key": "jazz", "name": "Jazz", "url": "https://radio.example/jazz", "genre": "jazz" }] }),
            json!({ "stations": [{ "key": "Jazz", "name": "Jazz", "url": "https://radio.example/jazz" }] }),
            json!({ "directory": "yes" }),
            json!({ "directory": "https://directory.example/?country=pl" }),
            json!({ "directory": 1 }),
        ],
    );
}
