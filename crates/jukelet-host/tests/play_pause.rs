//! The key of play and pause (F-ACT-3, row C9): read from the configuration, and pressed on a node whose output plays
//! the radio.

mod common;

use common::Simulators;
use jukelet_host::caller::Caller;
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
        (node.now_playing(&Caller::local(), &query).unwrap().now).map(|now| now.state)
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

/// A request the output refuses at once never reached the device, where someone else plays on: the key pauses that
/// rather than playing the radio again (found by the second reading of row D4).
#[test]
fn what_someone_else_plays_is_kept_after_a_request_refused_at_once() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    state.borrow_mut().refuses = true;
    press(&mut node, &surface, 0);
    state.borrow_mut().refuses = false;
    node.take_log();
    press(&mut node, &surface, 1);
    assert_eq!(
        state.borrow().played,
        [] as [u64; 0],
        "the radio is not played again"
    );
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line.contains("did not pause")),
        "the output is asked to pause what someone else plays: {log:?}"
    );
}

/// A report of someone else's playback that the core passed over, as it came while Jukelet's request was on the
/// output, is not told to the core again after a later start that failed: the key plays Jukelet's last item rather
/// than pausing what no longer plays (found by the third reading of row D4).
#[test]
fn a_report_passed_over_is_not_told_again_after_a_request_refused_at_once() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    press(&mut node, &surface, 0);
    let play = *state
        .borrow()
        .played
        .last()
        .expect("the radio was asked for");
    // Sent before the request arrived, so the core passes it over.
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    state
        .borrow_mut()
        .report(play, jukelet_plugin_api::output::Transport::Playing);
    node.pump();
    state
        .borrow_mut()
        .report(play, jukelet_plugin_api::output::Transport::Stopped);
    node.pump();
    state.borrow_mut().refuses = true;
    press(&mut node, &surface, 0);
    state.borrow_mut().refuses = false;
    node.take_log();
    let asked = state.borrow().played.len();
    press(&mut node, &surface, 1);
    let log = node.take_log();
    assert!(
        !log.iter().any(|line| line.contains("did not pause")),
        "nothing of someone else's is paused: {log:?}"
    );
    assert_eq!(
        state.borrow().played.len(),
        asked + 1,
        "the key plays Jukelet's last item: {log:?}"
    );
}

/// An output that refuses to pause leaves the key marked as refused, and the log says why (found by the review of
/// C9).
#[test]
fn a_pause_the_output_refuses_marks_the_key() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    node.take_log();
    let surface = plugins.surface.borrow().clone().unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();

    press(&mut node, &surface, 0);
    let play = *state
        .borrow()
        .played
        .last()
        .expect("the radio was asked for");
    state
        .borrow_mut()
        .report(play, jukelet_plugin_api::output::Transport::Playing);
    node.pump();
    press(&mut node, &surface, 1);
    let shown = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(shown.keys[1].live, jukelet_api::surface::Live::Refused);
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line.contains("did not pause")),
        "{log:?}"
    );
}

/// What the key plays again is read from its `with`, and a `with` that does not fit is refused at its line.
#[test]
fn what_the_key_plays_again_is_read_from_the_configuration() {
    let read = |placement: &str| {
        let document = HOUSEHOLD.replace(
            "      pause: { order: 20, action: playback.play-pause }",
            &format!("      pause: {{ order: 20, action: playback.play-pause{placement} }}"),
        );
        parse(&document, "home.yaml").map_err(|problems| {
            problems
                .iter()
                .map(|problem| problem.to_string())
                .collect::<Vec<_>>()
        })
    };
    use jukelet_domain::screen::{Action, Replay, SlotContent, Target};
    let start: jukelet_domain::id::ConfigKey = "start".parse().unwrap();
    let key_of = |config: &jukelet_host::config::Config| {
        let screen = &config.screens[&start];
        let pause = (screen.placements().iter())
            .find(|placement| placement.key.as_str() == "pause")
            .unwrap();
        (pause.target.clone(), screen.slots()[0].content)
    };
    for (written, replay) in [
        ("always", Replay::Always),
        ("after-stop", Replay::AfterStop),
        ("never", Replay::Never),
    ] {
        let config = read(&format!(", with: {{ replay: {written} }}")).unwrap();
        assert_eq!(
            key_of(&config).0,
            Some(Target::Action(Action::PlayPause { replay })),
            "{written}"
        );
    }
    // Without `with` it plays again always; in a template's slot it is read as on a placement.
    let slot = HOUSEHOLD.replace(
        "toggle: { anchor: \"row 1, column 3\", action: playback.play-pause }",
        "toggle: { anchor: \"row 1, column 3\", action: playback.play-pause, with: { replay: after-stop } }",
    );
    let (placement, slot) = key_of(&parse(&slot, "home.yaml").unwrap());
    assert_eq!(
        placement,
        Some(Target::Action(Action::PlayPause {
            replay: Replay::Always
        }))
    );
    assert_eq!(
        slot,
        SlotContent::Action(Action::PlayPause {
            replay: Replay::AfterStop
        })
    );
    let wrong = read(", with: { by: 5 }").unwrap_err();
    assert!(
        wrong
            .iter()
            .any(|problem| problem.contains("takes `replay` in `with`, not `by`")),
        "{wrong:?}"
    );
    let unknown = read(", with: { replay: sometimes }").unwrap_err();
    assert!(
        unknown.iter().any(|problem| problem.contains("sometimes")),
        "{unknown:?}"
    );
}

/// An output that says the same of someone else's playback again and again, as a speaker that is polled says it at
/// every poll, adds one line to the log; a change of what it says adds another.
#[test]
fn someone_elses_playback_said_again_adds_no_line_to_the_log() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let state = plugins.fickle.borrow().clone().unwrap();
    node.take_lines();
    let said = |log: &[String]| {
        log.iter()
            .filter(|line| line.contains("someone else's"))
            .count()
    };
    for _ in 0..5 {
        state.borrow_mut().elsewhere(Some("Blue in Green"));
        node.pump();
    }
    let log = node.take_lines();
    assert_eq!(said(&log), 1, "said once: {log:?}");
    state.borrow_mut().elsewhere(None);
    node.pump();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    let log = node.take_lines();
    assert_eq!(
        said(&log),
        2,
        "the end of it is said, and so is its return: {log:?}"
    );
}

/// An output that goes and comes back, as a speaker that drops off the network does, starts again with nothing said
/// of it: the log says what it reports of someone else's playback after it is back, also when it is what it said
/// before it went.
#[test]
fn someone_elses_playback_is_said_again_after_the_output_comes_back() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let state = plugins.fickle.borrow().clone().unwrap();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    node.take_lines();
    let said = |log: &[String]| {
        log.iter()
            .filter(|line| line.contains("someone else's playback is"))
            .count()
    };
    state.borrow_mut().unplugged = true;
    state.borrow_mut().declare(&[]);
    node.pump();
    state.borrow_mut().unplugged = false;
    state.borrow_mut().declare(&[]);
    node.pump();
    node.take_lines();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    let log = node.take_lines();
    assert_eq!(said(&log), 1, "said again once it is back: {log:?}");
}

/// What someone else plays on the output is reported as nothing of Jukelet's, with no owner, and a call pauses it as
/// the key does: a guard that keeps a key from a private profile's session has no session to keep it from.
#[test]
fn a_call_pauses_what_someone_else_plays_which_is_no_session_of_jukelet_s() {
    let household = HOUSEHOLD.replace("plugin: simulated-output", "plugin: fickle-output");
    let config = parse(&household, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.pump();
    let state = plugins.fickle.borrow().clone().unwrap();
    state.borrow_mut().elsewhere(Some("Blue in Green"));
    node.pump();
    let output = || "browser/tab".parse().unwrap();
    let query = jukelet_api::playback::NowPlaying { output: output() };
    let playing = node.now_playing(&Caller::local(), &query).unwrap();
    assert_eq!(playing.now, None);
    node.take_log();
    let pause = jukelet_api::playback::Pause { output: output() };
    assert_eq!(node.pause_playback(&Caller::local(), &pause), Ok(()));
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line.contains("pause")),
        "the output is asked to pause what someone else plays: {log:?}"
    );
}
