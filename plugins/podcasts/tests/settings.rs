//! The JSON Schema the plugin declares for its settings is that of the type it reads them into (ADR 0004).

use jukelet_plugin_podcasts::{SETTINGS_SCHEMA, SettingsDocument};
use jukelet_sdk::settings::{self, json};

fn schema() -> settings::Value {
    settings::schema::<SettingsDocument>("podcasts")
}

#[test]
fn the_schema_of_the_settings_is_up_to_date() {
    settings::keep(
        env!("CARGO_MANIFEST_DIR"),
        "schema/podcasts.json",
        SETTINGS_SCHEMA,
        &schema(),
    );
}

#[test]
fn the_schema_takes_what_the_plugin_reads_and_refuses_what_it_refuses() {
    let feed =
        json!({ "key": "stories", "url": "https://feeds.example/stories.xml", "name": "Stories" });
    settings::check(
        &schema(),
        SettingsDocument::read,
        &[
            json!({ "feeds": [] }),
            json!({ "feeds": [feed], "every": "30m" }),
            json!({ "feeds": [{ "key": "news", "url": "http://feeds.example/news.xml" }], "every": "2h" }),
        ],
        &[
            json!({}),
            json!({ "feeds": feed }),
            json!({ "feeds": [{ "key": "news" }] }),
            json!({ "feeds": [{ "key": "news", "url": "https://feeds.example/news.xml", "title": "News" }] }),
            json!({ "feeds": [{ "key": "News", "url": "https://feeds.example/news.xml" }] }),
            json!({ "feeds": [{ "key": "news", "url": "https://feeds.example/news.xml", "name": null }] }),
            json!({ "feeds": [], "every": 30 }),
            json!({ "feeds": [], "every": "half an hour" }),
            json!({ "feeds": [], "every": "-30m" }),
        ],
    );
}
