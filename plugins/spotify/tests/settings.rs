//! The JSON Schemas the plugin declares for the settings of its source and its output are those of the types it reads
//! them into (ADR 0004).

use jukelet_plugin_spotify::settings::{
    CONNECT_SETTINGS_SCHEMA, ConnectSettings, SOURCE_SETTINGS_SCHEMA, SourceSettings,
};
use jukelet_sdk::settings::{self, json};

fn source() -> settings::Value {
    settings::schema::<SourceSettings>("spotify")
}

fn connect() -> settings::Value {
    settings::schema::<ConnectSettings>("spotify-connect")
}

#[test]
fn the_schemas_of_the_settings_are_up_to_date() {
    let folder = env!("CARGO_MANIFEST_DIR");
    settings::keep(
        folder,
        "schema/spotify.json",
        SOURCE_SETTINGS_SCHEMA,
        &source(),
    );
    settings::keep(
        folder,
        "schema/spotify-connect.json",
        CONNECT_SETTINGS_SCHEMA,
        &connect(),
    );
}

#[test]
fn the_schemas_take_what_the_plugin_reads_and_refuse_what_it_refuses() {
    let app = "0123456789abcdef0123456789abcdef";
    settings::check(
        &source(),
        SourceSettings::read,
        &[
            json!({ "client-id": app }),
            json!({ "client-id": app, "redirect": "https://jukebox.example/callback", "audiobooks": true }),
        ],
        &[
            json!({}),
            json!({ "client-id": 12 }),
            json!({ "client-id": "an app" }),
            json!({ "client-id": app, "client-secret": "made-up" }),
            json!({ "client-id": app, "audiobooks": "yes" }),
        ],
    );
    settings::check(
        &connect(),
        ConnectSettings::read,
        &[json!({ "source": "music" })],
        &[json!({}), json!({ "source": 1 })],
    );
}
