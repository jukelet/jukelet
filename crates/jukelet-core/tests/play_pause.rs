//! Core scenarios for the key of play and pause (F-ACT-3, row C9 of the plan for 0.1): it pauses what the station's
//! output plays of Jukelet's, goes on with what it paused, shows which of the two a press does, and changes nothing
//! while there is nothing to pause or to go on with.

use jukelet_core::{Core, Effect, Event, Input, Output, PlayId, Setup, SurfaceId, Transport};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use jukelet_domain::tile::{Icon, Live, Tile};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const RADIO: usize = 0;
const PLAY_PAUSE: usize = 1;

fn speaker() -> ConfigKey {
    "living-room".parse().unwrap()
}

fn radio() -> Item {
    Item {
        id: ItemId::derive(&"radio".parse().unwrap(), "trojka"),
        title: "Trójka".into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: "//stream.example/trojka.aac".into(),
            encoding: Encoding::default(),
            live: true,
        }],
    }
}

/// A deck of 1 × 2 keys: the radio and play and pause.
fn node() -> Core {
    let placements = [Target::Item(radio().id), Target::Action(Action::PlayPause)]
        .into_iter()
        .enumerate()
        .map(|(index, target)| Placement {
            key: format!("key-{index}").parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            target: Some(target),
        });
    let screens = BTreeMap::from([(
        "home".parse().unwrap(),
        Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
    )]);
    let mut core = Core::new(Setup {
        screens,
        home: "home".parse().unwrap(),
        items: vec![radio()],
        default_output: speaker(),
        transformers: vec![],
        light: None,
        volume_ceiling: 100,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
        name: "deck".into(),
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

fn reported(state: Transport) -> Input {
    Input::TransportChanged {
        output: speaker(),
        play: PlayId(1),
        state,
    }
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn icon(tile: &Tile) -> Option<&str> {
    match &tile.icon {
        Some(Icon::Emoji(emoji)) => Some(emoji.as_str()),
        _ => None,
    }
}

fn effects(outputs: &[Output]) -> Vec<Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(effect @ (Effect::Pause { .. } | Effect::Resume { .. })) => {
                Some(effect.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_key_pauses_what_plays_and_goes_on_with_what_was_paused() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Transitioning));
    let playing = core.step(reported(Transport::Playing));
    // A press now pauses: the key says so.
    assert_eq!(icon(&tiles(&playing).unwrap()[PLAY_PAUSE]), Some("⏸"));

    let pressed = core.step(press(PLAY_PAUSE));
    assert!(pressed.contains(&Output::Event(Event::PauseAsked { output: speaker() })));
    assert_eq!(effects(&pressed), [Effect::Pause { output: speaker() }]);
    let paused = core.step(reported(Transport::Paused));
    let shown = tiles(&paused).unwrap();
    assert_eq!(icon(&shown[PLAY_PAUSE]), Some("▶️"), "a press now goes on");
    assert_eq!(shown[RADIO].live, Live::Paused);

    let pressed = core.step(press(PLAY_PAUSE));
    assert!(pressed.contains(&Output::Event(Event::ResumeAsked { output: speaker() })));
    assert_eq!(effects(&pressed), [Effect::Resume { output: speaker() }]);
    let going_on = core.step(reported(Transport::Playing));
    assert_eq!(icon(&tiles(&going_on).unwrap()[PLAY_PAUSE]), Some("⏸"));
}

#[test]
fn with_nothing_to_pause_the_key_changes_nothing_and_says_so() {
    let mut core = node();
    let pressed = core.step(press(PLAY_PAUSE));
    assert!(pressed.contains(&Output::Event(Event::PlayPauseRefused {
        surface: DECK,
        output: speaker(),
    })));
    assert_eq!(effects(&pressed), []);
    assert_eq!(tiles(&pressed).unwrap()[PLAY_PAUSE].live, Live::Refused);
    // Nor while what was asked for still starts: there is no sound to hold yet.
    core.step(press(RADIO));
    let pressed = core.step(press(PLAY_PAUSE));
    assert_eq!(effects(&pressed), []);
    assert!(
        pressed
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayPauseRefused { .. })))
    );
}

/// An output that did not pause leaves the key marked as refused, so that a press that did nothing says so (found
/// by the review of C9).
#[test]
fn a_pause_the_output_did_not_make_marks_the_key() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(press(PLAY_PAUSE));
    let refused = core.step(Input::PlayPauseNotDone { output: speaker() });
    assert!(refused.contains(&Output::Event(Event::PlayPauseRefused {
        surface: DECK,
        output: speaker(),
    })));
    assert_eq!(tiles(&refused).unwrap()[PLAY_PAUSE].live, Live::Refused);
    // Said once: a second report finds no press to mark.
    assert_eq!(core.step(Input::PlayPauseNotDone { output: speaker() }), []);
}

/// A second press before the output said what came of the first is refused, rather than asking the same again; an
/// output that says it still plays has refused the pause; one that says nothing has, after a while (found by the
/// second review of C9).
#[test]
fn a_press_waits_for_the_output_to_say_what_came_of_the_last() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    assert_eq!(
        effects(&core.step(press(PLAY_PAUSE))),
        [Effect::Pause { output: speaker() }]
    );
    let again = core.step(press(PLAY_PAUSE));
    assert_eq!(effects(&again), []);
    assert_eq!(tiles(&again).unwrap()[PLAY_PAUSE].live, Live::Refused);

    // The output says it still plays: the pause was refused, and the key says so.
    let still = core.step(reported(Transport::Playing));
    assert!(still.contains(&Output::Event(Event::PlayPauseRefused {
        surface: DECK,
        output: speaker(),
    })));

    // An output that says nothing: refused after a while, and the key is free again.
    assert_eq!(
        effects(&core.step(press(PLAY_PAUSE))),
        [Effect::Pause { output: speaker() }]
    );
    assert!(core.waits());
    let millis = jukelet_core::TOGGLE_ANSWER.as_millis() as u32;
    let late = core.step(Input::TimePassed { millis });
    assert!(late.contains(&Output::Event(Event::PlayPauseRefused {
        surface: DECK,
        output: speaker(),
    })));
    assert_eq!(
        effects(&core.step(press(PLAY_PAUSE))),
        [Effect::Pause { output: speaker() }]
    );
}

/// Going on may take a while, as a station that is opened again does: a transition answers it. A report about another
/// request answers nothing (found by the third review of C9).
#[test]
fn a_transition_answers_going_on_and_another_request_answers_nothing() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(press(PLAY_PAUSE));
    // A late report of a request from before is not the answer.
    let other = core.step(Input::TransportChanged {
        output: speaker(),
        play: PlayId(99),
        state: Transport::Playing,
    });
    assert!(
        !other
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayPauseRefused { .. })))
    );
    core.step(reported(Transport::Paused));
    assert_eq!(
        effects(&core.step(press(PLAY_PAUSE))),
        [Effect::Resume { output: speaker() }]
    );
    core.step(reported(Transport::Transitioning));
    let millis = jukelet_core::TOGGLE_ANSWER.as_millis() as u32;
    let later = core.step(Input::TimePassed { millis });
    assert!(
        !later
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayPauseRefused { .. })))
    );
}
