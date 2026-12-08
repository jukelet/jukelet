//! The node's log follows a press (NF-OBS-2): its gesture and what its key showed, what the core decided, what the
//! output was handed and whether it took it, and what the output said of the request afterwards, each a line, in
//! that order; with no secret of an address in any line, and with the lines of the detailed level only when asked.

mod common;

use common::*;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};

/// The lines in the order the needles are given, each the first after the one before that holds its needle; the
/// test fails with every line if one is missing.
fn in_order<'a>(lines: &'a [String], needles: &[&str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut from = 0;
    for needle in needles {
        let Some(at) = (lines[from..].iter()).position(|line| line.contains(needle)) else {
            panic!("no line with {needle:?} after {found:#?} in {lines:#?}");
        };
        found.push(lines[from + at].as_str());
        from += at + 1;
    }
    found
}

#[test]
fn a_press_is_followed_from_its_key_to_what_the_output_says() {
    let mut home = household(HOUSEHOLD);
    home.node.take_lines();
    home.press(0, 0);
    home.tick();
    home.tick();
    let first = home.node.take_lines();
    in_order(
        &first,
        &[
            "press on key 0 (row 1, column 1) of the surface 'deck'; it showed 'Wielki pożar' (itm_",
            "on the output 'browser/tab' as request 1, from the beginning",
            "the output 'browser/tab' took request 1: the stream http://files/sam-1.mp3, from the beginning",
            "the output 'browser/tab' says request 1 is transitioning",
            "the output 'browser/tab' says request 1 is playing",
        ],
    );
    // A second press on another key: the first request is replaced, and what the output says of it after is not of
    // its request now.
    home.press(0, 1);
    home.tick();
    home.tick();
    let second = home.node.take_lines();
    in_order(
        &second,
        &[
            "press on key 1 (row 1, column 2) of the surface 'deck'; it showed 'Radio' 'Trójka' (itm_",
            "the core: play 'Trójka'",
            "the output 'browser/tab' took request 2: the stream https://stream.example/trojka.aac",
            "the output 'browser/tab' says request 1 is stopped, which is not its request now (2)",
            "the output 'browser/tab' says request 2 is playing",
        ],
    );
    // None of it is what went wrong.
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// The catalogue with the story at an address that holds a token in its query and a sign-in before its host.
fn with_secrets() -> SimulatedSource {
    SimulatedSource::new(vec![Entry::folder(
        "sam",
        "Strażak Sam",
        vec![Entry::track(
            "sam/1",
            "Wielki pożar",
            stream("http://listener:pa55word@files.example/sam-1.mp3?token=s3cr3t-t0ken"),
        )],
    )])
}

#[test]
fn an_address_is_logged_without_what_grants_access_to_it() {
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_secrets));
    let mut home = household_with(HOUSEHOLD, plugins);
    home.node.log_in_detail(true);
    home.press(0, 0);
    home.tick();
    home.tick();
    let lines = home.node.take_lines();
    in_order(
        &lines,
        &[
            "the output 'browser/tab' took request 1: the stream http://…@files.example/sam-1.mp3?…, from",
        ],
    );
    for line in &lines {
        assert!(
            !line.contains("s3cr3t") && !line.contains("pa55word") && !line.contains("listener"),
            "{line}"
        );
    }
}

#[test]
fn the_detailed_level_adds_each_key_going_down_and_up_only_when_asked() {
    let mut home = household(HOUSEHOLD);
    home.node.take_lines();
    let moved = |lines: &[String]| {
        (lines.iter())
            .filter(|line| line.contains(" went "))
            .count()
    };
    home.press(0, 0);
    let plain = home.node.take_lines();
    assert_eq!(moved(&plain), 0, "{plain:#?}");
    home.node.log_in_detail(true);
    home.press(0, 0);
    let detailed = home.node.take_lines();
    in_order(
        &detailed,
        &[
            "key 0 (row 1, column 1) of the surface 'deck' went down",
            "key 0 (row 1, column 1) of the surface 'deck' went up",
            "press on key 0",
        ],
    );
    home.node.log_in_detail(false);
    home.press(0, 0);
    assert_eq!(moved(&home.node.take_lines()), 0);
}

#[test]
fn a_position_is_said_when_it_starts_goes_back_or_jumps_and_otherwise_only_in_detail() {
    let mut home = household(HOUSEHOLD);
    home.press(0, 0);
    home.tick();
    home.tick();
    home.node.take_lines();
    let at = |home: &mut Household, elapsed_ms: u64, passed_ms: u64| {
        home.node
            .advance(std::time::Duration::from_millis(passed_ms));
        home.output
            .borrow_mut()
            .report_position("tab", elapsed_ms, Some(300_000));
        home.node.pump();
        let lines = home.node.take_lines();
        (lines.into_iter())
            .filter(|line| line.contains(" is at "))
            .collect::<Vec<_>>()
    };
    // As it goes: nothing.
    assert_eq!(at(&mut home, 1_000, 1_000), Vec::<String>::new());
    assert_eq!(at(&mut home, 2_000, 1_000), Vec::<String>::new());
    // From the beginning again, as a speaker that fetched its stream anew.
    assert_eq!(
        at(&mut home, 0, 1_000),
        ["the output 'browser/tab' says request 1 is at 0:00.000 of 5:00.000, back from 0:02.000"]
    );
    // Ahead of the time that passed, as after a seek.
    assert_eq!(
        at(&mut home, 83_456, 1_000),
        ["the output 'browser/tab' says request 1 is at 1:23.456 of 5:00.000, ahead from 0:00.000"]
    );
    home.node.log_in_detail(true);
    assert_eq!(
        at(&mut home, 84_456, 1_000),
        ["the output 'browser/tab' says request 1 is at 1:24.456 of 5:00.000"]
    );
}
