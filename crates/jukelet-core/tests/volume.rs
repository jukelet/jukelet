//! Core scenarios for the volume keys: presses summed, one call, a ceiling (requirements, section 2; S-15's first
//! two points).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId, VOLUME_ANSWER,
    VolumeRefusal,
};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::Accepts;
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use jukelet_domain::tile::{Icon, Live, Tile};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const QUIETER: usize = 0;
const LOUDER: usize = 1;

fn speaker() -> ConfigKey {
    "living-room".parse().unwrap()
}

/// A screen of two keys: quieter by 5 and louder by 10.
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let placements = [-5, 10]
        .into_iter()
        .enumerate()
        .map(|(index, by)| Placement {
            key: format!("volume-{index}").parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            target: Some(Target::Action(Action::Volume { by })),
            gestures: Default::default(),
        });
    BTreeMap::from([(
        "home".parse().unwrap(),
        Screen::new("home".parse().unwrap(), "Start", placements).unwrap(),
    )])
}

fn setup(ceiling: u8) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(
                Profile::new("family".parse().unwrap(), "Family", "home".parse().unwrap())
                    .with_volume_ceiling(ceiling),
            ),
            output: speaker(),
            light: None,
        }],
        screens: screens(),
        items: vec![],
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

/// A deck of 1 × 2 keys, quieter and louder, and a speaker, with this ceiling.
fn node(ceiling: u8) -> Core {
    let mut core = Core::new(setup(ceiling));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts::default(),
    });
    core
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn reported(percent: u8) -> Input {
    Input::VolumeChanged {
        output: speaker(),
        percent,
    }
}

/// The volumes the output was asked for.
fn asked(outputs: &[Output]) -> Vec<u8> {
    // The volumes, in order; none for a press that was summed or changed nothing.
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(*percent),
            _ => None,
        })
        .collect()
}

fn refused(outputs: &[Output]) -> Option<VolumeRefusal> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::VolumeRefused { reason, .. }) => Some(*reason),
        _ => None,
    })
}

#[test]
fn a_press_asks_for_the_known_volume_and_its_step() {
    let mut core = node(100);
    core.step(reported(30));
    assert_eq!(asked(&core.step(press(LOUDER))), [40]);
    core.step(reported(40));
    assert_eq!(asked(&core.step(press(QUIETER))), [35]);
}

/// A burst of presses while the first call is not answered is one more call with their sum.
#[test]
fn presses_while_a_call_is_not_answered_are_summed_into_one_call() {
    let mut core = node(100);
    core.step(reported(30));
    assert_eq!(asked(&core.step(press(LOUDER))), [40]);
    for _ in 0..3 {
        assert_eq!(
            asked(&core.step(press(LOUDER))),
            Vec::<u8>::new(),
            "summed, not sent"
        );
    }
    assert_eq!(asked(&core.step(press(QUIETER))), Vec::<u8>::new());
    // The answer comes: 40, and three louder and one quieter on top of it.
    assert_eq!(asked(&core.step(reported(40))), [65]);
    assert_eq!(
        asked(&core.step(reported(65))),
        Vec::<u8>::new(),
        "nothing left to ask"
    );
}

#[test]
fn the_ceiling_holds_the_keys_and_quieter_works_above_it() {
    let mut core = node(35);
    core.step(reported(30));
    assert_eq!(
        asked(&core.step(press(LOUDER))),
        [35],
        "up to the ceiling, not past it"
    );
    core.step(reported(35));
    let pressed = core.step(press(LOUDER));
    assert_eq!(
        (asked(&pressed), refused(&pressed)),
        (Vec::<u8>::new(), Some(VolumeRefusal::Ceiling))
    );
    // The key says so (F-RULE-5).
    let louder = (pressed.iter()).find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[LOUDER].live),
        _ => None,
    });
    assert_eq!(louder, Some(Live::Refused));
    // Set to 60 elsewhere (S-15): louder changes nothing; quieter lowers.
    core.step(reported(60));
    let pressed = core.step(press(LOUDER));
    assert_eq!(
        (asked(&pressed), refused(&pressed)),
        (Vec::<u8>::new(), Some(VolumeRefusal::Ceiling))
    );
    assert_eq!(asked(&core.step(press(QUIETER))), [55]);
}

#[test]
fn a_volume_that_is_not_known_or_silence_changes_nothing() {
    let mut core = node(100);
    let pressed = core.step(press(LOUDER));
    assert_eq!(
        (asked(&pressed), refused(&pressed)),
        (Vec::<u8>::new(), Some(VolumeRefusal::Unknown))
    );
    core.step(reported(3));
    assert_eq!(asked(&core.step(press(QUIETER))), [0]);
    core.step(reported(0));
    assert_eq!(
        refused(&core.step(press(QUIETER))),
        Some(VolumeRefusal::Silent)
    );
}

#[test]
fn a_call_that_is_never_answered_is_given_up_and_the_summed_presses_asked_for() {
    let mut core = node(100);
    core.step(reported(30));
    assert_eq!(asked(&core.step(press(LOUDER))), [40]);
    core.step(press(LOUDER));
    assert!(core.waits(), "the core waits for the answer");
    let millis = VOLUME_ANSWER.as_millis() as u32;
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: millis - 1 })),
        Vec::<u8>::new()
    );
    // Lost: what was pressed since is asked for from the volume the core knows.
    assert_eq!(asked(&core.step(Input::TimePassed { millis: 1 })), [40]);
}

#[test]
fn a_ceiling_changed_by_the_configuration_holds_at_once() {
    let mut core = node(100);
    core.step(reported(50));
    core.step(Input::SetupChanged {
        setup: Box::new(setup(40)),
    });
    assert_eq!(
        refused(&core.step(press(LOUDER))),
        Some(VolumeRefusal::Ceiling)
    );
    assert_eq!(asked(&core.step(press(QUIETER))), [45]);
}

#[test]
fn volume_keys_have_an_icon_of_their_own() {
    let mut core = node(100);
    let shown = core.step(Input::SurfaceAttached {
        surface: SurfaceId(2),
        grid: Grid::new(1, 2).unwrap(),
        name: "another".into(),
        station: "home".parse().unwrap(),
    });
    let tiles: Vec<Tile> = (shown.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(tiles[QUIETER].icon, Some(Icon::Emoji("🔉".into())));
    assert_eq!(tiles[LOUDER].icon, Some(Icon::Emoji("🔊".into())));
}

/// A press that would go past the ceiling while a call waits is refused at once, and its key says so (found by the
/// review of C2).
#[test]
fn a_press_past_the_ceiling_while_a_call_waits_is_refused_at_once() {
    let mut core = node(45);
    core.step(reported(40));
    assert_eq!(asked(&core.step(press(LOUDER))), [45]);
    let pressed = core.step(press(LOUDER));
    assert_eq!(refused(&pressed), Some(VolumeRefusal::Ceiling));
    // Quieter while waiting is summed, and asked for from the answer.
    assert_eq!(asked(&core.step(press(QUIETER))), Vec::<u8>::new());
    assert_eq!(asked(&core.step(reported(45))), [40]);
}

/// A report of another volume while a call waits, one that came late or was made elsewhere, is known, and the call goes
/// on waiting for its own answer (found by the review of C2).
#[test]
fn a_late_report_is_not_taken_for_the_answer() {
    let mut core = node(100);
    core.step(reported(26));
    assert_eq!(asked(&core.step(press(LOUDER))), [36]);
    core.step(press(LOUDER));
    // A late event of before: known, but no answer; nothing is asked yet.
    assert_eq!(asked(&core.step(reported(26))), Vec::<u8>::new());
    assert!(core.waits());
    assert_eq!(asked(&core.step(reported(36))), [46]);
}

/// A press while a call waits counts as far as it goes: what the ceiling cut off does not come back with a later press
/// (found by the second review of C2).
#[test]
fn what_a_ceiling_cut_off_does_not_come_back() {
    let mut core = node(45);
    core.step(reported(30));
    assert_eq!(asked(&core.step(press(LOUDER))), [40]);
    // +10 goes to 45 only; another +10 is refused; -5 then leads to 40.
    core.step(press(LOUDER));
    assert_eq!(
        refused(&core.step(press(LOUDER))),
        Some(VolumeRefusal::Ceiling)
    );
    core.step(press(QUIETER));
    assert_eq!(
        asked(&core.step(reported(40))),
        Vec::<u8>::new(),
        "40 is where the presses lead"
    );
}

/// An output that holds a limit of its own reports a volume short of the one asked for, on the way to it: that answers
/// the call, so that the next presses are not held back (found by the second review of C2).
#[test]
fn a_volume_on_the_way_to_the_one_asked_for_answers_the_call() {
    let mut core = node(100);
    core.step(reported(35));
    assert_eq!(asked(&core.step(press(LOUDER))), [45]);
    core.step(press(LOUDER));
    // The speaker stops at 40, its own limit.
    assert_eq!(asked(&core.step(reported(40))), [50]);
    assert!(core.waits());
}

/// What was pressed while a call that the output refused waited is asked for from the volume known.
#[test]
fn presses_while_a_refused_call_waited_are_asked_for_again() {
    let mut core = node(100);
    core.step(reported(30));
    assert_eq!(asked(&core.step(press(LOUDER))), [40]);
    core.step(press(LOUDER));
    assert_eq!(
        asked(&core.step(Input::VolumeNotSet { output: speaker() })),
        [40]
    );
}
