//! The JSON Schemas the simulators declare for their settings are those of the types they are read into (ADR 0004).

use jukelet_plugin_simulators::settings::{
    SIMULATED_INTEGRATION_SETTINGS_SCHEMA, SIMULATED_OUTPUT_SETTINGS_SCHEMA,
    SimulatedIntegrationSettings, SimulatedOutputSettings, VIRTUAL_SURFACE_SETTINGS_SCHEMA,
    VirtualSurfaceSettings,
};
use jukelet_sdk::settings::{self, json};

/// The side of the largest key the programs draw, in pixels.
const LARGEST_KEY: u16 = 512;

fn output() -> settings::Value {
    settings::schema::<SimulatedOutputSettings>("simulated-output")
}

fn surface() -> settings::Value {
    settings::schema::<VirtualSurfaceSettings>("virtual-surface")
}

fn integration() -> settings::Value {
    settings::schema::<SimulatedIntegrationSettings>("simulated-integration")
}

#[test]
fn the_schemas_of_the_settings_are_up_to_date() {
    let folder = env!("CARGO_MANIFEST_DIR");
    let output_file = "schema/simulated-output.json";
    settings::keep(
        folder,
        output_file,
        SIMULATED_OUTPUT_SETTINGS_SCHEMA,
        &output(),
    );
    let surface_file = "schema/virtual-surface.json";
    settings::keep(
        folder,
        surface_file,
        VIRTUAL_SURFACE_SETTINGS_SCHEMA,
        &surface(),
    );
    let integration_file = "schema/simulated-integration.json";
    settings::keep(
        folder,
        integration_file,
        SIMULATED_INTEGRATION_SETTINGS_SCHEMA,
        &integration(),
    );
}

#[test]
fn the_schemas_take_what_the_simulators_read_and_refuse_what_they_refuse() {
    settings::check(
        &output(),
        SimulatedOutputSettings::read,
        &[json!({}), json!({ "speed": 1 }), json!({ "speed": 1000 })],
        &[
            json!({ "speed": 0 }),
            json!({ "speed": 1001 }),
            json!({ "speed": "fast" }),
        ],
    );
    settings::check(
        &surface(),
        |written| VirtualSurfaceSettings::read(written, LARGEST_KEY),
        &[
            json!({ "rows": 2, "columns": 3, "size": 96 }),
            json!({ "rows": 16, "columns": 1, "size": 72, "id": "kitchen-deck" }),
        ],
        &[
            json!({}),
            json!({ "rows": 2, "columns": 3 }),
            json!({ "rows": 0, "columns": 3, "size": 96 }),
            json!({ "rows": 17, "columns": 3, "size": 96 }),
            json!({ "rows": 2, "columns": 3, "size": 0 }),
            json!({ "rows": 2, "columns": 3, "size": 96, "id": 7 }),
        ],
    );
    settings::check(
        &integration(),
        SimulatedIntegrationSettings::read,
        &[json!({})],
        &[json!({ "speed": 1 })],
    );
}
