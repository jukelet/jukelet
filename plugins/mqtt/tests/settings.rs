//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_mqtt::{SETTINGS_SCHEMA, Settings, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("mqtt")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/mqtt.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    settings::check(
        &schema(),
        Settings::read,
        &[
            json!({ "broker": "mqtt://broker.example" }),
            json!({
                "broker": "mqtt://[2001:db8::1]:1884",
                "user": "jukelet",
                "password": "made-up-secret",
                "base": "home/jukelet",
                "discovery": "ha",
            }),
        ],
        &[
            json!({}),
            json!({ "broker": 1883 }),
            json!({ "broker": "broker.example" }),
            json!({ "broker": "mqtt://user:made-up@broker.example" }),
            json!({ "broker": "mqtt://broker.example", "port": 1883 }),
            json!({ "broker": "mqtt://broker.example", "user": "jukelet", "password": 4321 }),
        ],
    );
}

/// A password is marked as a value that grants access, which a form does not show, and may name a secret of the node.
#[test]
fn the_password_is_write_only_and_may_name_a_secret() {
    let schema = schema();
    assert_eq!(schema["properties"]["password"]["writeOnly"], json!(true));
    let judge = settings::Judge::new(&schema);
    let named = json!({ "broker": "mqtt://broker.example", "user": "jukelet", "password": { "secret": "broker" } });
    assert_eq!(judge.judge(&named), Ok(()));
    let wrong = json!({ "broker": "mqtt://broker.example", "user": "jukelet", "password": { "secret": 1 } });
    assert!(judge.judge(&wrong).is_err());
}
