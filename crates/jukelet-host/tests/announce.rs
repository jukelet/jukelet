//! Announcements through a node (ADR 0021, F-OUT-7): the simulated output declares its strategies, plays a clip in
//! the place of a story and the story again from where it was, or over it when it ducks; one it cannot speak is said
//! in the log.

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_core::announce::{Clip, Request, Strategy};
use jukelet_domain::playback::{Encoding, Form, Scheme};

const DEVICE: &str = "tab";

fn request() -> Request {
    Request {
        output: "browser/tab".parse().unwrap(),
        clip: Clip {
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: "http://node.example/hello.wav".into(),
                encoding: Encoding::default(),
                live: false,
            }],
            title: "Hello".into(),
        },
        kind: "hello".into(),
        priority: 1,
        within_ms: 10_000,
        surface: None,
    }
}

/// Presses the story and lets the output play it, 30 s in.
fn story_plays(home: &mut Household) -> u64 {
    home.press(0, 0);
    home.tick();
    home.tick();
    let (play, plays) = home
        .output
        .borrow()
        .current(DEVICE)
        .expect("the story plays");
    assert!(plays);
    home.output
        .borrow_mut()
        .report_position(DEVICE, 30_000, Some(600_000));
    home.node.pump();
    play
}

#[test]
fn the_clip_takes_the_story_s_place_and_the_story_plays_again_from_where_it_was() {
    let mut home = household(HOUSEHOLD);
    let story = story_plays(&mut home);
    home.node.take_events();

    home.node.announce(request());
    let events = home.node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::Announcing {
                strategy: Strategy::PauseResume,
                ..
            }
        )),
        "{events:?}"
    );
    let taken = home.output.borrow().taken(DEVICE).cloned().unwrap();
    assert_eq!(taken.title, "Hello");
    assert_eq!(taken.start_ms, 0);
    home.tick();
    home.tick();

    home.output.borrow_mut().finish(DEVICE).unwrap();
    home.node.pump();
    let taken = home.output.borrow().taken(DEVICE).cloned().unwrap();
    assert_eq!(
        (taken.title.as_str(), taken.start_ms),
        ("Wielki pożar", 30_000)
    );
    assert_ne!(taken.play, story, "played again as a new request");
    home.tick();
    let events = home.tick();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::SessionRestored { .. })),
        "{events:?}"
    );
    assert_eq!(
        home.output.borrow().current(DEVICE),
        Some((taken.play, true))
    );
}

#[test]
fn a_device_that_ducks_plays_the_clip_over_the_story() {
    let document = HOUSEHOLD.replace(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { announce: [duck, pause-resume] } }",
    );
    let mut home = household(&document);
    let story = story_plays(&mut home);
    home.node.announce(request());
    let clip = home
        .output
        .borrow()
        .clip(DEVICE)
        .cloned()
        .expect("the clip plays over the story");
    assert_eq!(clip.title, "Hello");
    home.tick();
    home.output.borrow_mut().finish_clip(DEVICE).unwrap();
    home.node.pump();
    let events = home.node.take_events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Announced { .. })),
        "{events:?}"
    );
    assert_eq!(home.output.borrow().current(DEVICE), Some((story, true)));
}

#[test]
fn an_announcement_that_cannot_be_spoken_is_said_in_the_log() {
    let document = HOUSEHOLD.replace(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { announce: [when-silent] } }",
    );
    let mut home = household(&document);
    story_plays(&mut home);
    home.node.take_log();
    home.node.announce(request());
    let said = home.node.take_log();
    assert!(
        said.iter().any(|line| line
            .contains("cannot speak now on the output 'browser/tab': the output has no way")),
        "{said:?}"
    );
}
