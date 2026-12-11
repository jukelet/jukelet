//! Core scenarios for the key of play and pause (F-ACT-3, row C9 of the plan for 0.1): it pauses what the station's
//! output plays of Jukelet's, goes on with what it paused, shows which of the two a press does, plays again the item
//! last asked for when there is neither (D19), and changes nothing while an item still starts.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Replay, Screen, Target};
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
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A deck of 1 × 2 keys: the radio and play and pause.
fn setup() -> Setup {
    setup_with(Replay::Always)
}

/// The deck, with a key of play and pause that plays again as `replay` says.
fn setup_with(replay: Replay) -> Setup {
    let placements = [
        Target::Item(radio().id),
        Target::Action(Action::PlayPause { replay }),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, target)| Placement {
        key: format!("key-{index}").parse().unwrap(),
        order: index as i32,
        label: String::new(),
        icon: None,
        target: Some(target),
        gestures: Default::default(),
    });
    let screens = BTreeMap::from([(
        "home".parse().unwrap(),
        Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
    )]);
    Setup {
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
        screens,
        items: vec![radio()],
        transformers: vec![],
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

fn node() -> Core {
    node_with(Replay::Always)
}

fn node_with(replay: Replay) -> Core {
    let mut core = Core::new(setup_with(replay));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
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

/// With nothing playing or paused, the key plays again the item last asked for: after it stopped, and after a start
/// that did not play, as a stream that was busy (decided by the owner on 2026-12-01).
#[test]
fn with_nothing_to_pause_the_key_plays_the_last_item_again() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Stopped));
    let again = core.step(press(PLAY_PAUSE));
    let played = (again.iter()).find_map(|output| match output {
        Output::Effect(Effect::Play { item, play, .. }) => Some((*item, *play)),
        _ => None,
    });
    assert_eq!(played, Some((radio().id, PlayId(2))));
    let shown = tiles(&again).unwrap();
    assert_eq!(shown[RADIO].live, Live::Starting);
    assert_ne!(shown[PLAY_PAUSE].live, Live::Refused);
    // A start that did not play is played again too.
    let timeout = jukelet_core::STARTING_TIMEOUT.as_millis() as u32;
    core.step(Input::TimePassed { millis: timeout });
    let again = core.step(press(PLAY_PAUSE));
    let played = (again.iter()).find_map(|output| match output {
        Output::Effect(Effect::Play { item, play, .. }) => Some((*item, *play)),
        _ => None,
    });
    assert_eq!(played, Some((radio().id, PlayId(3))));
    assert_eq!(tiles(&again).unwrap()[RADIO].live, Live::Starting);
}

/// An item that ended by itself, as a story does, or that Jukelet stopped, is played again too, as the owner decided
/// (D19): the core does not know what others play on the output, and a press may take it from them.
#[test]
fn an_item_that_ended_or_was_stopped_is_played_again() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(reported(Transport::Stopped));
    let again = core.step(press(PLAY_PAUSE));
    assert!(
        again
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    );
    core.step(Input::TransportChanged {
        output: speaker(),
        play: PlayId(2),
        state: Transport::Playing,
    });
    let stopped = core.step(Input::StopRequested { output: speaker() });
    assert!(stopped.contains(&Output::Effect(Effect::Stop { output: speaker() })));
    core.step(Input::TransportChanged {
        output: speaker(),
        play: PlayId(2),
        state: Transport::Stopped,
    });
    let again = core.step(press(PLAY_PAUSE));
    let played = (again.iter()).find_map(|output| match output {
        Output::Effect(Effect::Play { item, play, .. }) => Some((*item, *play)),
        _ => None,
    });
    assert_eq!(played, Some((radio().id, PlayId(3))));
}

/// What was asked for on another output is not played on the station's new one.
#[test]
fn an_item_of_another_output_is_not_played_again() {
    let mut core = node();
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(reported(Transport::Stopped));
    let mut moved = setup();
    moved.stations[0].output = "kitchen".parse().unwrap();
    core.step(Input::SetupChanged {
        setup: Box::new(moved),
    });
    core.step(Input::OutputAttached {
        output: "kitchen".parse().unwrap(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let pressed = core.step(press(PLAY_PAUSE));
    assert!(
        !pressed
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    );
    assert_eq!(tiles(&pressed).unwrap()[PLAY_PAUSE].live, Live::Refused);
}

#[test]
fn an_item_gone_from_the_configuration_is_not_played_again() {
    let mut core = node();
    core.step(press(RADIO));
    let timeout = jukelet_core::STARTING_TIMEOUT.as_millis() as u32;
    core.step(Input::TimePassed { millis: timeout });
    // The same screens, without the radio among the items.
    let mut setup = setup();
    setup.items.clear();
    core.step(Input::SetupChanged {
        setup: Box::new(setup),
    });
    let pressed = core.step(press(PLAY_PAUSE));
    assert!(
        pressed
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayRefused { .. })))
    );
    assert_eq!(tiles(&pressed).unwrap()[PLAY_PAUSE].live, Live::Refused);
}

/// A key with `replay: after-stop` plays again what did not play or what Jukelet stopped, and not what the output
/// stopped by itself; one with `replay: never` plays nothing again (the owner asked on 2026-12-01 for this to be set
/// per household).
#[test]
fn what_a_key_plays_again_is_set_by_its_replay() {
    let ended = |replay| {
        let mut core = node_with(replay);
        core.step(press(RADIO));
        core.step(reported(Transport::Playing));
        core.step(reported(Transport::Stopped));
        core.step(press(PLAY_PAUSE))
    };
    let stopped = |replay| {
        let mut core = node_with(replay);
        core.step(press(RADIO));
        core.step(reported(Transport::Playing));
        core.step(Input::StopRequested { output: speaker() });
        core.step(reported(Transport::Stopped));
        core.step(press(PLAY_PAUSE))
    };
    let failed = |replay| {
        let mut core = node_with(replay);
        core.step(press(RADIO));
        core.step(reported(Transport::Stopped));
        core.step(press(PLAY_PAUSE))
    };
    let plays = |outputs: Vec<Output>| {
        outputs
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    };
    assert!(plays(ended(Replay::Always)));
    assert!(!plays(ended(Replay::AfterStop)));
    assert!(plays(stopped(Replay::AfterStop)));
    assert!(plays(failed(Replay::AfterStop)));
    for case in [ended, stopped, failed] {
        let refused = case(Replay::Never);
        assert!(!plays(refused.clone()));
        assert_eq!(tiles(&refused).unwrap()[PLAY_PAUSE].live, Live::Refused);
    }
}

/// A report sent before Jukelet's stop arrived does not make the stop the output's own; an output that leaves while
/// it plays ends the item as by itself.
#[test]
fn a_stale_report_keeps_the_stop_jukelet_s_and_a_leave_is_an_end() {
    let plays = |outputs: Vec<Output>| {
        outputs
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
    };
    let mut core = node_with(Replay::AfterStop);
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(Input::StopRequested { output: speaker() });
    core.step(reported(Transport::Playing));
    core.step(reported(Transport::Stopped));
    assert!(plays(core.step(press(PLAY_PAUSE))));

    let mut core = node_with(Replay::AfterStop);
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(Input::OutputDetached { output: speaker() });
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    assert!(!plays(core.step(press(PLAY_PAUSE))));
}

/// A key that turns the page never looks like the key of play and pause, which shows ▶️ or ⏸ (D22, found by the
/// review of the change).
#[test]
fn paging_keys_do_not_look_like_play_and_pause() {
    let placements = (0..4).map(|index| Placement {
        key: format!("key-{index}").parse().unwrap(),
        order: index,
        label: String::new(),
        icon: None,
        target: Some(Target::Action(Action::PlayPause {
            replay: Replay::Always,
        })),
        gestures: Default::default(),
    });
    let mut setup = setup();
    setup.screens = BTreeMap::from([(
        "home".parse().unwrap(),
        Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
    )]);
    let mut core = Core::new(setup);
    let first = tiles(&core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    }))
    .unwrap();
    let second = tiles(&core.step(press(2))).unwrap();
    // The two pages show both paging keys and the key of play and pause, three signs that stay apart also when
    // drawn without the selector that asks for an emoji's colours.
    let signs: std::collections::BTreeSet<String> = (first.iter().chain(&second))
        .filter_map(icon)
        .map(|sign| sign.replace('\u{fe0f}', ""))
        .collect();
    assert_eq!(signs.len(), 3, "{signs:?}");
    assert!(signs.contains("➡") && signs.contains("⬅"), "{signs:?}");
}

/// A press on play and pause waits for its answer through items that only their sources changed (D20), and not
/// through a change of the station's output, which was not asked (found by the review of C5).
#[test]
fn a_press_waits_for_its_answer_while_its_output_stays() {
    let unanswered = |change: fn(&mut Setup)| {
        let mut core = node();
        core.step(press(RADIO));
        core.step(reported(Transport::Playing));
        core.step(press(PLAY_PAUSE));
        let mut changed = setup();
        change(&mut changed);
        core.step(Input::SetupChanged {
            setup: Box::new(changed),
        });
        let waited = jukelet_core::TOGGLE_ANSWER.as_millis() as u32;
        let outputs = core.step(Input::TimePassed { millis: waited });
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayPauseUnanswered { .. })))
    };
    assert!(unanswered(|setup| setup.items[0].title = "Retagged".into()));
    assert!(!unanswered(|setup| {
        setup.stations[0].output = "kitchen".parse().unwrap()
    }));
}

/// Another listener takes the station while a press on play and pause waits for its answer: the keys may mean
/// something else now, as an item hidden for one profile closes them up, so the press no longer waits and its answer
/// marks no key (found by the review of C2).
#[test]
fn a_press_does_not_wait_for_its_answer_through_a_profile_switch() {
    let mut setup = setup();
    let family = Profile::new("family".parse().unwrap(), "Family", "home".parse().unwrap());
    let mia = Profile::new("mia".parse().unwrap(), "Mia", "home".parse().unwrap());
    setup.stations[0].profiles =
        Profiles::new(vec![family, mia], &"family".parse().unwrap()).unwrap();
    let mut core = Core::new(setup);
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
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
    core.step(press(RADIO));
    core.step(reported(Transport::Playing));
    core.step(press(PLAY_PAUSE));
    core.step(Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: "mia".parse().unwrap(),
    });
    let waited = jukelet_core::TOGGLE_ANSWER.as_millis() as u32;
    let outputs = core.step(Input::TimePassed { millis: waited });
    assert!(
        !(outputs.iter())
            .any(|output| matches!(output, Output::Event(Event::PlayPauseUnanswered { .. }))),
        "{outputs:?}"
    );
}
