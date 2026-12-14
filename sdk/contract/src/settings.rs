//! The settings of a plugin's instance and the JSON Schema the plugin declares for them (ADR 0004, "Manifest").
//!
//! A plugin reads the settings of an instance, the map under `settings` in the configuration, into a type of its own
//! that refuses a setting it does not have, and declares their JSON Schema, draft 2020-12, generated from that type,
//! so that what the schema allows and what the plugin reads cannot drift apart. The schema is a file of the plugin: a
//! linked plugin keeps it in its crate and offers it as text, which the program hands the node; a packaged plugin's
//! manifest names the same file. The node puts the schemas of the plugins it has into its answer to `config.schema`,
//! each under an instance that names its plugin. A setting that holds what grants access, as a password, says
//! `"writeOnly": true`, so that a form does not show it and a reader of the configuration knows it is withheld.
//!
//! The tests of a plugin keep the file in step with the type ([`keep`]) and feed the same settings to the type and to
//! the schema ([`check`]): a setting misspelt is refused by both.

pub use jukelet_plugin_api::settings::Settings;
pub use serde_json::{Value, json};
use std::path::Path;

/// The JSON Schema of the settings that `T` reads, for the plugin `plugin`, as the plugin's file holds it.
pub fn schema<T: schemars::JsonSchema>(plugin: &str) -> Value {
    let generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let mut schema = generator.into_root_schema_for::<T>();
    schema.insert(
        "title".into(),
        format!("Settings of the plugin `{plugin}`").into(),
    );
    let mut schema = schema.to_value();
    without_null_defaults(&mut schema);
    schema
}

/// Takes `"default": null` out of every schema in `value`: leaving a setting out says the same, and an editor would
/// offer to write `null`.
fn without_null_defaults(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.get("default") == Some(&Value::Null) {
                map.remove("default");
            }
            map.values_mut().for_each(without_null_defaults);
        }
        Value::Array(values) => values.iter_mut().for_each(without_null_defaults),
        _ => {}
    }
}

/// The schema as a plugin's file holds it: pretty-printed, with a newline at the end.
pub fn text(schema: &Value) -> String {
    let mut text = serde_json::to_string_pretty(schema).expect("a schema is JSON");
    text.push('\n');
    text
}

/// Holds the file `file` of the crate in `crate_folder` to the schema the code generates, and panics, as a test does,
/// when it differs; `declared` is the text the plugin offers, the file as the crate was built with it. With
/// `JUKELET_UPDATE_SCHEMAS` set it writes the file instead.
pub fn keep(crate_folder: &str, file: &str, declared: &str, generated: &Value) {
    let path = Path::new(crate_folder).join(file);
    let generated = text(generated);
    if std::env::var_os("JUKELET_UPDATE_SCHEMAS").is_some() {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    assert!(
        declared == generated,
        "{} is not what the code generates. If the change is intended, regenerate it with\n  \
         JUKELET_UPDATE_SCHEMAS=1 cargo test --workspace --test settings\nand commit it.",
        path.display()
    );
}

/// A schema compiled for validation.
pub struct Judge {
    schemas: boon::Schemas,
    index: boon::SchemaIndex,
}

impl Judge {
    /// Compiles `schema`; panics, as a test does, when it is not a schema of draft 2020-12.
    pub fn new(schema: &Value) -> Judge {
        const AT: &str = "file:///jukelet/plugin-settings.json";
        let mut schemas = boon::Schemas::new();
        let mut compiler = boon::Compiler::new();
        compiler.add_resource(AT, schema.clone()).unwrap();
        let index = (compiler.compile(AT, &mut schemas))
            .unwrap_or_else(|error| panic!("the schema compiles: {error:#}"));
        Judge { schemas, index }
    }

    /// What the schema finds wrong with `value`, if anything.
    pub fn judge(&self, value: &Value) -> Result<(), String> {
        (self.schemas.validate(value, self.index)).map_err(|error| format!("{error:#}"))
    }
}

/// Feeds settings to the plugin's reader `read`, the type it reads them into and the checks it makes of them, and to
/// the schema `schema` it declares for them, and panics, as a test does, where the two disagree: each of `taken` is read
/// and follows the schema, each of `refused` is refused by both. Of every settings taken, each setting misspelt, its
/// name without its last letter, is refused by both, and so is each setting written as null and a setting no plugin
/// has, `colour`. The settings taken name every optional setting at least once, so that each is written as null.
///
/// What the plugin refuses of a value beyond its shape, as an address it cannot reach, the schema may take; such
/// settings are in neither list.
pub fn check<T>(
    schema: &Value,
    read: impl Fn(&Settings) -> Result<T, String>,
    taken: &[Value],
    refused: &[Value],
) {
    let judge = Judge::new(schema);
    let map = |settings: &Value| match settings {
        Value::Object(map) => map.clone(),
        _ => panic!("settings are a map: {settings}"),
    };
    for settings in taken {
        if let Err(error) = read(&map(settings)) {
            panic!("the plugin reads {settings}: {error}");
        }
        (judge.judge(settings))
            .unwrap_or_else(|error| panic!("the schema takes {settings}: {error}"));
    }
    if let Some(Value::Object(properties)) = schema.get("properties") {
        for name in properties.keys() {
            let named = taken.iter().any(|settings| settings.get(name).is_some());
            assert!(named, "a settings taken names '{name}'");
        }
    }
    let mut misspelt = Vec::new();
    for settings in taken {
        let map = map(settings);
        for (name, value) in &map {
            let mut wrong_name = name.clone();
            wrong_name.pop();
            if map.contains_key(&wrong_name) {
                continue;
            }
            let mut wrong = map.clone();
            wrong.remove(name);
            wrong.insert(wrong_name, value.clone());
            misspelt.push(Value::Object(wrong));
            // A setting written without a value, as `directory:` in YAML, is null: refused, not taken for one
            // left out.
            let mut empty = map.clone();
            empty.insert(name.clone(), Value::Null);
            misspelt.push(Value::Object(empty));
        }
        let mut wrong = map.clone();
        wrong.insert("colour".into(), json!("blue"));
        misspelt.push(Value::Object(wrong));
    }
    for settings in refused.iter().chain(&misspelt) {
        assert!(
            read(&map(settings)).is_err(),
            "the plugin refuses {settings}"
        );
        assert!(
            judge.judge(settings).is_err(),
            "the schema refuses {settings}"
        );
    }
}
