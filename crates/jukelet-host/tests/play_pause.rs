//! The key of play and pause (F-ACT-3, row C9): read from the configuration, and pressed on a node whose output plays
//! the radio.

mod common;

use common::Simulators;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_plugin_simulators::VirtualSurface;
use std::cell::RefCell;
use std::rc::Rc;

const HOUSEHOLD: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 1, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: start }
templates:
  player:
    slots:
      toggle: { anchor: "row 1, column 3", action: playback.play-pause }
screens:
  start:
    name: Start
    template: player
    placements:
      radio: { order: 10, item: { source: catalogue, path: trojka }, label: "Radio" }
      pause: { order: 20, action: playback.play-pause }
"#;

fn press(node: &mut Node, surface: &Rc<RefCell<VirtualSurface>>, column: u8) {
    surface.borrow_mut().press("deck", 0, column).unwrap();
    node.pump();
}

/// A press pauses the radio and the next goes on, from a placement and from a template's slot alike.
#[test]
fn the_key_pauses_the_output_and_goes_on() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output = plugins.output.borrow().clone().unwrap();
    let state = |node: &Node| {
        let query = jukelet_api::playback::NowPlaying {
            output: "browser/tab".parse().unwrap(),
        };
        (node.now_playing(&query).unwrap().now).map(|now| now.state)
    };

    press(&mut node, &surface, 0);
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    assert_eq!(state(&node), Some(jukelet_api::playback::State::Playing));
    press(&mut node, &surface, 1);
    assert_eq!(state(&node), Some(jukelet_api::playback::State::Paused));
    press(&mut node, &surface, 2);
    assert_eq!(state(&node), Some(jukelet_api::playback::State::Playing));
    let log = node.take_log();
    assert!(log.is_empty(), "{log:?}");
}
