//! Core scenarios for the busy indicator and its timeout: flow 1 from the press to sound, and what happens when the
//! sound does not come (requirements, section 2: "a starting indicator until sound is actually audible, with a
//! timeout"; `docs/architecture/flows.md`, flow 1).
//!
//! The core has no clock: time passes when a test says so, which makes the timeout exact to the millisecond.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, STARTING_TIMEOUT, Setup, StationSetup, SurfaceId,
    Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Placement, Screen, Target};
use jukelet_domain::tile::Live;
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);

fn speaker() -> ConfigKey {
    "living-room".parse().unwrap()
}

fn radio(name: &str) -> Item {
    Item {
        id: ItemId::derive(&"radio".parse().unwrap(), name),
        title: name.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://stream.example/{name}.aac"),
            encoding: Encoding::default(),
            live: true,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A deck of 2 × 3 keys with two radio stations on the first two, and a speaker that fetches plain HTTP.
fn node() -> Core {
    let placements = ["trojka", "jazz"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| Placement {
            key: name.parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            target: Some(Target::Item(radio(name).id)),
            gestures: Default::default(),
        });
    let mut core = Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                "home".parse().unwrap(),
            )),
            output: speaker(),
            light: None,
        }],
        screens: BTreeMap::from([(
            "home".parse().unwrap(),
            Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
        )]),
        items: vec![radio("trojka"), radio("jazz")],
        transformers: Vec::new(),
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: jukelet_core::Timings {
            oops_ms: 1,
            ..Default::default()
        },
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn report(play: u64, state: Transport) -> Input {
    Input::TransportChanged {
        output: speaker(),
        play: PlayId(play),
        state,
    }
}

fn pass(millis: u64) -> Input {
    Input::TimePassed {
        millis: u32::try_from(millis).unwrap(),
    }
}

const TIMEOUT: u64 = STARTING_TIMEOUT.as_millis() as u64;

/// Whether the core waits for nothing but the press kept for "oops", which it forgets after the household's time,
/// 1 ms here (D70, D71), so that no other timer runs out meanwhile.
fn waits_for_nothing(core: &Core) -> bool {
    let mut later = core.clone();
    later.step(pass(2));
    !later.waits()
}

/// The live states of the two stations' tiles, if these outputs send the deck tiles.
fn lives(outputs: &[Output]) -> Option<[Live; 2]> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: DECK,
            tiles,
            ..
        }) => Some([tiles[0].live, tiles[1].live]),
        _ => None,
    })
}

fn events(outputs: &[Output]) -> Vec<Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event.clone()),
            Output::Effect(_) => None,
        })
        .collect()
}

fn plays(outputs: &[Output]) -> usize {
    (outputs.iter())
        .filter(|output| matches!(output, Output::Effect(Effect::Play { .. })))
        .count()
}

#[test]
fn the_busy_indicator_shows_at_once_and_ends_when_the_sound_comes() {
    let mut core = node();
    assert!(!core.waits(), "nothing starts, so time does not matter");

    // Feedback is in the step of the press, before the request to the output.
    let outputs = core.step(press(0));
    assert_eq!(lives(&outputs), Some([Live::Starting, Live::Idle]));
    assert!(core.waits(), "a start may time out");

    // Transitioning is still starting; time that passes changes no tile.
    assert_eq!(lives(&core.step(report(1, Transport::Transitioning))), None);
    let outputs = core.step(pass(TIMEOUT - 1));
    assert_eq!(outputs, Vec::new(), "no tile, no event, no effect");

    // Sound: the indicator goes, and the core waits for nothing.
    let outputs = core.step(report(1, Transport::Playing));
    assert_eq!(lives(&outputs), Some([Live::Playing, Live::Idle]));
    assert!(waits_for_nothing(&core));
    assert_eq!(core.step(pass(10 * TIMEOUT)), Vec::new());
}

/// The failure B5 exists to prevent: a busy indicator that never ends.
#[test]
fn a_start_that_is_not_audible_in_time_is_given_up_and_says_so() {
    let mut core = node();
    core.step(press(0));
    core.step(report(1, Transport::Transitioning));
    assert_eq!(core.step(pass(TIMEOUT - 100)), Vec::new());

    let outputs = core.step(pass(100));
    assert_eq!(
        events(&outputs),
        [Event::StartTimedOut {
            output: speaker(),
            item: radio("trojka").id
        }]
    );
    // The tile says that it did not play, and the output is told to stop, so that nothing sounds later unseen.
    assert_eq!(lives(&outputs), Some([Live::Failed, Live::Idle]));
    assert!(outputs.contains(&Output::Effect(Effect::Stop { output: speaker() })));
    assert!(core.waits(), "the mark goes after a while");

    // The output's report that it stopped closes the request; nothing of it is recorded as playing. A late start is
    // in `a_late_start_of_an_ended_request_is_stopped_again_a_few_times`.
    assert_eq!(core.step(report(1, Transport::Stopped)), Vec::new());
    assert_eq!(core.step(report(1, Transport::Playing)), Vec::new());

    // The mark goes by itself after a while, so that it is not taken for what plays (decided by the owner on
    // 2026-12-01); a press takes it away sooner, and may start the item again.
    let shown = jukelet_core::FAILED_SHOWN.as_millis() as u64;
    assert_eq!(core.step(pass(shown - 1)), Vec::new());
    assert_eq!(lives(&core.step(pass(1))), Some([Live::Idle, Live::Idle]));
    assert!(waits_for_nothing(&core));
    let outputs = core.step(press(0));
    assert_eq!(plays(&outputs), 1);
    assert_eq!(lives(&outputs), Some([Live::Starting, Live::Idle]));
}

#[test]
fn an_output_that_never_reports_times_out_too() {
    let mut core = node();
    core.step(press(1));
    let outputs = core.step(pass(TIMEOUT));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Failed]));
    assert_eq!(
        events(&outputs),
        [Event::StartTimedOut {
            output: speaker(),
            item: radio("jazz").id
        }]
    );
}

#[test]
fn a_second_press_on_a_starting_tile_is_dropped() {
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT / 2));
    let outputs = core.step(press(0));
    assert_eq!(outputs, Vec::new(), "no request, no event, no tile");
    // The timeout still counts from the first press.
    let outputs = core.step(pass(TIMEOUT / 2));
    assert_eq!(lives(&outputs), Some([Live::Failed, Live::Idle]));

    // Once the item plays, a press asks for it again, as before.
    core.step(press(0));
    core.step(report(2, Transport::Playing));
    assert_eq!(plays(&core.step(press(0))), 1);
}

#[test]
fn another_item_replaces_a_start_and_has_its_own_time() {
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT - 1000));
    let outputs = core.step(press(1));
    assert_eq!(plays(&outputs), 1);
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Starting]));
    assert_eq!(core.step(pass(TIMEOUT - 1)), Vec::new());
    let outputs = core.step(pass(1));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Failed]));
}

#[test]
fn transitioning_after_it_was_audible_is_not_a_start_and_is_never_given_up() {
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT - 1000));
    core.step(report(1, Transport::Playing));
    // A stream that buffers, or a speaker between the tracks of its queue: the tile stays as it was, no timer runs,
    // and the core does not stop the output however long it lasts (found by the review of B5, which had it stopped
    // after 15 s; ADR 0014 has no way back from playing to starting).
    let outputs = core.step(report(1, Transport::Transitioning));
    assert_eq!(lives(&outputs), None, "the tiles are as they were");
    assert!(waits_for_nothing(&core));
    assert_eq!(core.step(pass(10 * TIMEOUT)), Vec::new());
    assert_eq!(lives(&core.step(report(1, Transport::Playing))), None);

    // Paused, then transitioning: still paused.
    let outputs = core.step(report(1, Transport::Paused));
    assert_eq!(lives(&outputs), Some([Live::Paused, Live::Idle]));
    assert_eq!(lives(&core.step(report(1, Transport::Transitioning))), None);
    assert_eq!(core.step(pass(10 * TIMEOUT)), Vec::new());
}

#[test]
fn a_paused_item_does_not_time_out() {
    let mut core = node();
    core.step(press(0));
    core.step(report(1, Transport::Paused));
    assert!(waits_for_nothing(&core));
    assert_eq!(core.step(pass(10 * TIMEOUT)), Vec::new());
}

#[test]
fn an_output_that_leaves_while_starting_takes_the_indicator_with_it() {
    let mut core = node();
    core.step(press(0));
    let outputs = core.step(Input::OutputDetached { output: speaker() });
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Idle]));
    assert!(waits_for_nothing(&core));
}

#[test]
fn a_press_elsewhere_takes_the_mark_of_a_timeout_away() {
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT));
    // An empty key: nothing to do, but the press is a new moment.
    let outputs = core.step(press(5));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Idle]));
}

/// A stop asked for while the item starts ends the start at once and without a mark: a person asked for it, so it
/// is no failure, and the timeout does not come (found by the review of B5, where 15 s later the tiles said "did not
/// play" and a second stop was sent).
#[test]
fn a_stop_asked_for_while_starting_ends_the_start_without_a_mark() {
    let mut core = node();
    core.step(press(0));
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(
        events(&outputs),
        [Event::StartCancelled {
            output: speaker(),
            item: radio("trojka").id
        }]
    );
    assert!(outputs.contains(&Output::Effect(Effect::Stop { output: speaker() })));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Idle]));
    assert!(waits_for_nothing(&core));
    assert_eq!(
        core.step(pass(TIMEOUT)),
        Vec::new(),
        "no timeout, no second stop"
    );
    assert_eq!(core.step(report(1, Transport::Stopped)), Vec::new());

    // A stop of an item that plays still waits for the output to say it stopped.
    core.step(press(1));
    core.step(report(2, Transport::Playing));
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(events(&outputs), []);
    assert_eq!(lives(&outputs), None);
    let outputs = core.step(report(2, Transport::Stopped));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Idle]));
}

/// A start that the output reports stopped before it was ever audible did not play: the tile is marked as after the
/// timeout, and an event says that the start failed, apart from the timeout (found by the review of B5, where the
/// tile went back to idle without a word). One that played and ended, or that another item replaced, did not fail.
#[test]
fn a_start_that_stops_before_it_is_audible_failed() {
    let mut core = node();
    core.step(press(0));
    core.step(report(1, Transport::Transitioning));
    let outputs = core.step(report(1, Transport::Stopped));
    assert_eq!(
        events(&outputs),
        [
            Event::PlaybackChanged {
                output: speaker(),
                item: radio("trojka").id,
                state: Transport::Stopped
            },
            Event::StartFailed {
                output: speaker(),
                item: radio("trojka").id
            }
        ]
    );
    assert_eq!(lives(&outputs), Some([Live::Failed, Live::Idle]));
    assert!(core.waits(), "the mark goes after a while");

    // Replaced: the end of the first request is not even recorded.
    core.step(press(0));
    core.step(press(1));
    assert_eq!(core.step(report(2, Transport::Stopped)), Vec::new());
    // Played and ended.
    core.step(report(3, Transport::Playing));
    let outputs = core.step(report(3, Transport::Stopped));
    assert_eq!(lives(&outputs), Some([Live::Idle, Live::Idle]));
    assert_eq!(events(&outputs).len(), 1);
}

/// After the core gave a start up, or ended it on a stop asked for, it keeps the request until the output reports
/// that it stopped: a late start is told to stop again, a few times at most and not in a loop, and a stop asked for
/// reaches the output while it stays attached (found by the review of B5, where a late start could neither be seen
/// nor stopped).
#[test]
fn a_late_start_of_an_ended_request_is_stopped_again_a_few_times() {
    use jukelet_core::STOPS_AFTER_END;
    let stops = |outputs: &[Output]| {
        (outputs.iter())
            .filter(|output| matches!(output, Output::Effect(Effect::Stop { .. })))
            .count()
    };
    let late = |stopped| Event::PlaysAfterEnd {
        output: speaker(),
        item: radio("trojka").id,
        stopped,
    };
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT));
    // The output ignored the stop and plays at 16 s.
    for _ in 0..STOPS_AFTER_END {
        let outputs = core.step(report(1, Transport::Playing));
        assert_eq!(events(&outputs), [late(true)]);
        assert_eq!(stops(&outputs), 1);
        assert_eq!(
            lives(&outputs),
            None,
            "the tiles still say that it did not play"
        );
    }
    let outputs = core.step(report(1, Transport::Playing));
    assert_eq!(events(&outputs), [late(false)]);
    assert_eq!(stops(&outputs), 0, "not a loop");
    // Said once that it is no longer answered, then not again, however often it reports (found by the second round
    // of the review of B5).
    for state in [Transport::Playing, Transport::Paused, Transport::Playing] {
        assert_eq!(core.step(report(1, state)), Vec::new());
    }
    // A person's stop reaches it, however often it was told.
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(stops(&outputs), 1);
    // Once it reports that it stopped, the request is forgotten, and nothing is left to stop.
    assert_eq!(core.step(report(1, Transport::Stopped)), Vec::new());
    assert_eq!(core.step(report(1, Transport::Playing)), Vec::new());
    assert_eq!(
        core.step(Input::StopRequested { output: speaker() }),
        Vec::new()
    );

    // The same after a stop asked for while it started; another request ends what is kept.
    core.step(press(1));
    core.step(Input::StopRequested { output: speaker() });
    let outputs = core.step(report(2, Transport::Playing));
    assert_eq!(stops(&outputs), 1);
    core.step(press(0));
    assert_eq!(core.step(report(2, Transport::Playing)), Vec::new());
}

/// An output that leaves takes the request the core ended with it: when it comes back it starts with nothing of
/// Jukelet's, and a stop asked for then sends nothing, because what it plays may not be Jukelet's.
#[test]
fn an_ended_request_is_forgotten_when_its_output_leaves() {
    let mut core = node();
    core.step(press(0));
    core.step(pass(TIMEOUT));
    core.step(Input::OutputDetached { output: speaker() });
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    assert_eq!(core.step(report(1, Transport::Playing)), Vec::new());
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Stop { .. }))),
        "{outputs:?}"
    );
}
