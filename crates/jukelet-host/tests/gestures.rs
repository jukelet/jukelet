//! Gestures through the node (F-ACT-7, row E1 of the plan for 0.2): a device reports a key going down and coming up,
//! the node tells the core the time that passes, and a client of the API says which gesture it means.

mod common;

use common::*;
use jukelet_api::surface::{Gesture, Press};
use jukelet_core::Event;
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
use std::time::Duration;

/// The household of the tests, with a double press on the story that goes home, a long press on the radio that opens
/// the switcher, and the household's times written out.
fn document() -> String {
    let with_gestures = HOUSEHOLD
        .replacen(
            "icon: { emoji: \"🚒\" } }",
            "icon: { emoji: \"🚒\" }, gestures: { double-press: { action: nav.home } } }",
            1,
        )
        .replacen(
            "label: \"Radio\" }",
            "label: \"Radio\", gestures: { long-press: { action: profile.switcher } } }",
            1,
        );
    assert_ne!(with_gestures, HOUSEHOLD);
    format!(
        "household:\n  gestures: {{ long-press-after: 600ms, double-press-within: 300ms }}\n{}",
        with_gestures.trim_start_matches('\n')
    )
}

fn shows_switcher(events: &[Event]) -> bool {
    (events.iter()).any(|event| {
        matches!(
            event,
            Event::ScreenShown {
                screen: ScreenId::Profiles,
                ..
            }
        )
    })
}

fn requests_play(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
}

#[test]
fn a_key_held_on_the_device_does_its_long_press_while_it_is_held() {
    let mut home = household(&document());
    home.node.take_events();
    home.surface.borrow_mut().hold("deck", 0, 1).unwrap();
    home.node.pump();
    assert!(!shows_switcher(&home.node.take_events()));
    home.node.advance(Duration::from_millis(300));
    assert!(!shows_switcher(&home.node.take_events()));
    home.node.advance(Duration::from_millis(300));
    assert!(shows_switcher(&home.node.take_events()));
    home.surface.borrow_mut().release("deck", 0, 1).unwrap();
    home.node.pump();
    assert!(
        !requests_play(&home.node.take_events()),
        "the release does nothing more"
    );
}

#[test]
fn a_key_with_a_double_press_shows_the_press_at_once_and_plays_when_the_window_passes() {
    let mut home = household(&document());
    home.node.take_events();
    home.surface.borrow_mut().press("deck", 0, 0).unwrap();
    home.node.pump();
    assert!(!requests_play(&home.node.take_events()));
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Pressed),
        "the key is drawn pressed while it waits"
    );
    home.node.advance(Duration::from_millis(300));
    assert!(requests_play(&home.node.take_events()));
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Starting)
    );
}

#[test]
fn a_client_asks_for_a_long_or_a_double_press_and_the_key_acts_at_once() {
    let mut home = household(&document());
    home.node.take_events();
    let press = |key, gesture| Press {
        surface: "deck".parse().unwrap(),
        key,
        gesture,
    };
    home.node
        .press(&Caller::local(), &press(1, Gesture::LongPress))
        .unwrap();
    assert!(shows_switcher(&home.node.take_events()));
    // Back on the stories: the radio has no double press, so its double press is a press, once.
    home.node
        .press(&Caller::local(), &press(0, Gesture::Press))
        .unwrap();
    home.node.take_events();
    let mut home = household(&document());
    home.node.take_events();
    home.node
        .press(&Caller::local(), &press(1, Gesture::DoublePress))
        .unwrap();
    let events = home.node.take_events();
    assert_eq!(
        (events.iter())
            .filter(|event| matches!(event, Event::PlayRequested { .. }))
            .count(),
        1
    );
}

#[test]
fn the_api_names_the_gestures_as_the_configuration_does() {
    let press: Press = serde_json::from_value(serde_json::json!({
        "surface": "deck",
        "key": 1,
        "gesture": "long-press"
    }))
    .unwrap();
    assert_eq!(press.gesture, Gesture::LongPress);
    let press: Press = serde_json::from_value(serde_json::json!({
        "surface": "deck",
        "key": 1,
        "gesture": "double-press"
    }))
    .unwrap();
    assert_eq!(press.gesture, Gesture::DoublePress);
}

#[test]
fn a_long_press_keeps_its_time_whatever_else_the_node_waits_for() {
    let mut home = household(&document());
    // The story's start is under way, so the node counts time for it, in tenths of a second.
    home.surface.borrow_mut().press("deck", 0, 0).unwrap();
    home.node.pump();
    home.node.advance(Duration::from_millis(300));
    assert!(requests_play(&home.node.take_events()));
    home.node.advance(Duration::from_millis(90));
    // The 90 ms before the radio's key went down do not count towards its long press.
    home.surface.borrow_mut().hold("deck", 0, 1).unwrap();
    home.node.pump();
    for _ in 0..29 {
        home.node.advance(Duration::from_millis(20));
    }
    assert!(
        !shows_switcher(&home.node.take_events()),
        "580 ms is not a long press"
    );
    home.node.advance(Duration::from_millis(20));
    assert!(shows_switcher(&home.node.take_events()));
    home.surface.borrow_mut().release("deck", 0, 1).unwrap();
    home.node.pump();
}

#[test]
fn the_api_says_the_households_times_and_a_change_of_them() {
    use jukelet_api::surface::Screen;
    use jukelet_host::config::parse;
    let mut home = household(&document());
    let screen = |home: &Household| {
        let shown = home.node.screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        );
        let shown = shown.unwrap();
        (
            shown.long_press_ms,
            shown.double_press_ms,
            shown.keys[0].double_press,
        )
    };
    assert_eq!(screen(&home), (600, 300, true));
    let changed = document().replace(
        "long-press-after: 600ms, double-press-within: 300ms",
        "long-press-after: 1s, double-press-within: 450ms",
    );
    let config = parse(&changed, "home.yaml").unwrap();
    assert_eq!(home.node.apply(&config, &home.plugins), Ok(true));
    assert_eq!(screen(&home), (1000, 450, true));
}
