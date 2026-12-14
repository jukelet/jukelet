//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_sonos::{SETTINGS_SCHEMA, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("sonos")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/sonos.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    settings::check::<SettingsDocument>(
        &schema(),
        SettingsDocument::read,
        &[
            json!({}),
            json!({ "hosts": ["192.0.2.20", "speaker.example"], "spotify": false }),
        ],
        &[
            json!({ "hosts": "192.0.2.20" }),
            json!({ "hosts": [20] }),
            json!({ "hosts": ["192.0.2.20:1400"] }),
            json!({ "spotify": "no" }),
        ],
    );
}
