//! The volume keys of a station (C2): read from the configuration, and pressed on a node whose output has a volume.

mod common;

use common::Simulators;
use jukelet_host::config::{Diagnostic, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_simulators::START_VOLUME;

const HOUSEHOLD: &str = r#"
schema: 1
outputs:
  browser: { plugin: simulated-output, settings: { volume: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 1, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: start, volume: { max: 45 } }
templates:
  quiet:
    slots:
      down: { anchor: "row 1, column 1", action: volume.step, with: { by: -5 } }
screens:
  start:
    name: Start
    template: quiet
    placements:
      up: { order: 10, action: volume.step, with: { by: 10 } }
      label: { order: 20, label: "Głośniej", action: volume.step, with: { by: 1 } }
"#;

#[test]
fn volume_keys_and_the_ceiling_are_read() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    assert_eq!(
        config.stations[0].profiles.default_profile().volume_ceiling,
        45
    );
    let without = HOUSEHOLD.replace(", volume: { max: 45 }", "");
    assert_eq!(
        parse(&without, "home.yaml").unwrap().stations[0]
            .profiles
            .default_profile()
            .volume_ceiling,
        100
    );
}

#[test]
fn a_volume_key_written_wrong_is_refused_at_its_line() {
    let problems = |document: &str| -> Vec<String> {
        parse(document, "home.yaml")
            .expect_err("the document is not valid")
            .iter()
            .map(Diagnostic::to_string)
            .collect()
    };
    let wrong = HOUSEHOLD
        .replace("with: { by: 10 }", "with: { by: 0 }")
        .replace(", with: { by: -5 }", "")
        .replace(
            "action: volume.step, with: { by: 1 }",
            "action: nav.home, with: { by: 1 }",
        )
        .replace("max: 45", "max: 120");
    let found = problems(&wrong);
    for expected in [
        "profiles.family.volume.max: a volume is from 0 to 100 per cent; found 120",
        "templates.quiet.slots.down.with: `volume.step` says how far a press goes",
        "screens.start.placements.up.with.by: a volume step is from -100 to 100 points, and not 0; found 0",
        "screens.start.placements.label.with: only the actions `volume.step`, `volume.set`, `playback.play-pause`, `profile.switch` and `say.left` take `with`",
    ] {
        assert!(
            found
                .iter()
                .any(|problem| problem.contains(expected) && problem.starts_with("home.yaml:")),
            "'{expected}' among {found:#?}"
        );
    }
}

/// Presses on the volume keys reach the output as one call, and the ceiling holds (requirements, section 2).
#[test]
fn presses_on_the_volume_keys_set_the_output_s_volume_within_the_ceiling() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output = plugins.output.borrow().clone().unwrap();
    let volume = || output.borrow_mut().volume("tab".into()).unwrap();
    assert_eq!(volume(), START_VOLUME);

    // The keys: "down" in the template's slot, then "up" and "Głośniej".
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    assert_eq!(volume(), 45, "30 and twice 10, held at 45");
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    assert_eq!(volume(), 40);
    let log = node.take_log();
    assert!(log.is_empty(), "{log:?}");
}

/// An output that has no volume to set leaves the keys doing nothing, and the log says why.
#[test]
fn a_volume_key_on_an_output_without_a_volume_is_said_in_the_log() {
    let without = HOUSEHOLD.replace("settings: { volume: true }", "settings: { volume: false }");
    let config = parse(&without, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    node.take_log();
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    assert_eq!(
        node.take_log(),
        [
            "the output 'browser/tab' has not said its volume, or has none to set; the volume key did nothing"
        ]
    );
}

/// A ceiling out of range is refused on every profile, not only on the station's default one.
#[test]
fn a_ceiling_out_of_range_is_refused_on_any_profile() {
    let document = HOUSEHOLD.replace(
        "  family: { name: Rodzina, home: start, volume: { max: 45 } }",
        "  family: { name: Rodzina, home: start, volume: { max: 45 } }\n  mia: { name: Mia, home: start, volume: { max: 350 } }",
    );
    let found: Vec<String> = parse(&document, "home.yaml")
        .expect_err("the document is not valid")
        .iter()
        .map(Diagnostic::to_string)
        .collect();
    assert!(
        found.iter().any(|problem| problem
            .contains("profiles.mia.volume.max: a volume is from 0 to 100 per cent; found 350")),
        "{found:#?}"
    );
}
