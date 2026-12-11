//! What someone else plays on an output (ADR 0014, F-SES-8, D196, D197): the now-playing widget shows it without an
//! owner, the key of play and pause pauses it and goes on with it through the output instead of playing Jukelet's
//! last item again, a request of Jukelet's takes the output from it for good, nothing of it is recorded, and an
//! announcement over it is only an overlay.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Foreign, Input, Output, PlayId, SessionInfo, SessionState, Setup,
    StationSetup, SurfaceId, TOGGLE_ANSWER, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Replay, Screen, Target};
use jukelet_domain::tile::{Icon, Live, Tile, Widget};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const STORY: &str = "itm_0000000000000000000000000a";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn story() -> ItemId {
    STORY.parse().unwrap()
}

fn placement(key: &str, order: i32, target: Target) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: String::new(),
        icon: None,
        target: Some(target),
        gestures: Default::default(),
    }
}

/// One home for everyone: the story, play and pause, and the now-playing widget.
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let home = [
        placement("story", 0, Target::Item(story())),
        placement(
            "play-pause",
            1,
            Target::Action(Action::PlayPause {
                replay: Replay::Always,
            }),
        ),
        placement("now", 2, Target::Widget(Widget::NowPlaying)),
    ];
    BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", home).unwrap())])
}

fn family() -> Profile {
    Profile::new(key("family"), "Family", key("home")).with_icon(Icon::Emoji("🏠".into()))
}

/// Leo has no icon: his badge is his initial.
fn leo() -> Profile {
    Profile::new(key("leo"), "Leo", key("home"))
}

fn setup(selectable: Vec<Profile>) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::new(selectable, &key("family")).unwrap(),
            output: key("speaker"),
            light: None,
        }],
        screens: screens(),
        items: vec![Item {
            id: story(),
            title: "Wielki pożar".into(),
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: "http://files.example/story.mp3".into(),
                encoding: Encoding::default(),
                live: false,
            }],
            item_type: None,
            has_children: false,
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        }],
        transformers: Vec::new(),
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

fn start(selectable: Vec<Profile>) -> Core {
    let mut core = Core::new(setup(selectable));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 2).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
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

/// Presses the story and returns the request the output was given.
fn play(core: &mut Core) -> PlayId {
    let outputs = core.step(press(0));
    (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the story was asked to play")
}

fn report(play: PlayId, state: Transport) -> Input {
    Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    }
}

fn session(core: &Core) -> Option<(ConfigKey, SessionState)> {
    (core.session(&key("speaker"))).map(|SessionInfo { owner, state, .. }| (owner, state))
}

/// The now-playing widget as last sent to the deck in these outputs.
fn widget(outputs: &[Output]) -> Option<Tile> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[2].clone()),
        _ => None,
    })
}

/// Someone else plays, or paused, on the speaker; none when that is over.
fn elsewhere(state: Option<Transport>, title: Option<&str>, artist: Option<&str>) -> Input {
    Input::ForeignChanged {
        output: key("speaker"),
        playing: state.map(|state| Foreign {
            state,
            title: title.map(Into::into),
            artist: artist.map(Into::into),
        }),
    }
}

fn plays_elsewhere() -> Input {
    elsewhere(
        Some(Transport::Playing),
        Some("Blue in Green"),
        Some("Miles Davis"),
    )
}

fn effects(outputs: &[Output]) -> Vec<&Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(effect) => Some(effect),
            _ => None,
        })
        .collect()
}

fn asked_to_play(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
}

#[test]
fn what_someone_else_plays_is_shown_without_an_owner() {
    let mut core = start(vec![family(), leo()]);
    let shown = widget(&core.step(plays_elsewhere())).expect("the widget changed");
    assert_eq!(
        (shown.label.as_str(), shown.live, shown.badges.as_slice()),
        ("Blue in Green", Live::Playing, &[][..])
    );
    assert_eq!(session(&core), None, "it is no session of Jukelet's");
    let shown = widget(&core.step(elsewhere(
        Some(Transport::Paused),
        Some("Blue in Green"),
        None,
    )))
    .expect("the widget changed");
    assert_eq!(
        (shown.label.as_str(), shown.live),
        ("Blue in Green", Live::Paused)
    );
    // Without a title, its artist; while it starts, the busy indicator.
    let shown = widget(&core.step(elsewhere(
        Some(Transport::Transitioning),
        Some("  "),
        Some("Miles Davis"),
    )))
    .expect("the widget changed");
    assert_eq!(
        (shown.label.as_str(), shown.live),
        ("Miles Davis", Live::Starting)
    );
    // Over, as none or as stopped: the widget is empty again.
    let shown = widget(&core.step(elsewhere(None, None, None))).expect("the widget changed");
    assert_eq!((shown.label.as_str(), shown.live), ("", Live::Idle));
    core.step(plays_elsewhere());
    let shown = widget(&core.step(elsewhere(
        Some(Transport::Stopped),
        Some("Blue in Green"),
        None,
    )))
    .expect("the widget changed");
    assert_eq!(shown.live, Live::Idle);
}

/// D197: the key pauses what someone else plays and goes on with it, and does not play Jukelet's last item again over
/// it; once it is over, the key plays that item again as before (D19).
#[test]
fn the_key_pauses_what_someone_else_plays_and_goes_on_with_it() {
    let mut core = start(vec![family()]);
    // The story plays, and someone else takes the speaker: the story is over, as taken over.
    let story = play(&mut core);
    core.step(report(story, Transport::Playing));
    core.step(report(story, Transport::Stopped));
    core.step(plays_elsewhere());

    let outputs = core.step(press(1));
    assert_eq!(
        effects(&outputs),
        [&Effect::Pause {
            output: key("speaker")
        }]
    );
    assert!(outputs.contains(&Output::Event(Event::PauseAsked {
        output: key("speaker")
    })));
    // Its answer lets the next press through.
    core.step(elsewhere(
        Some(Transport::Paused),
        Some("Blue in Green"),
        None,
    ));
    let outputs = core.step(press(1));
    assert_eq!(
        effects(&outputs)
            .iter()
            .filter(|effect| !matches!(effect, Effect::ShowTiles { .. }))
            .collect::<Vec<_>>(),
        [&&Effect::Resume {
            output: key("speaker")
        }]
    );
    assert!(
        !asked_to_play(&outputs),
        "nothing of Jukelet's is played over it"
    );
    core.step(elsewhere(
        Some(Transport::Playing),
        Some("Blue in Green"),
        None,
    ));

    // Over: the key plays the story again.
    core.step(elsewhere(None, None, None));
    assert!(asked_to_play(&core.step(press(1))));
}

/// The output's next report after a press over what someone else plays answers it (contract 0.12): the state it had
/// is a refusal, which marks the key at once, before [`TOGGLE_ANSWER`] has passed, as a speaker that did not pause
/// says; with no answer at all the key is marked as refused after a while; and its end answers a press too.
#[test]
fn a_pause_of_what_someone_else_plays_that_does_not_come_marks_the_key() {
    let mut core = start(vec![family()]);
    core.step(plays_elsewhere());
    core.step(press(1));
    let refused = core.step(plays_elsewhere());
    assert!(refused.contains(&Output::Event(Event::PlayPauseRefused {
        surface: DECK,
        output: key("speaker"),
    })));

    // A press that nothing answers.
    core.step(press(1));
    assert!(
        core.step(press(1))
            .contains(&Output::Event(Event::PlayPauseRefused {
                surface: DECK,
                output: key("speaker"),
            })),
        "a second press waits for the first's answer"
    );
    let outputs = core.step(Input::TimePassed {
        millis: TOGGLE_ANSWER.as_millis() as u32,
    });
    assert!(outputs.contains(&Output::Event(Event::PlayPauseUnanswered {
        output: key("speaker"),
    })));

    // Its end answers a press too: the next press, over what someone plays then, is not refused.
    core.step(press(1));
    core.step(elsewhere(None, None, None));
    core.step(plays_elsewhere());
    assert!(core.step(press(1)).contains(&Output::Effect(Effect::Pause {
        output: key("speaker")
    })));
}

/// A press on the story takes the speaker from whoever played there, and Jukelet does not start that again: when the
/// story is over, the widget is empty and the key plays the story again.
#[test]
fn a_request_of_jukelet_s_takes_the_output_from_someone_else_for_good() {
    let mut core = start(vec![family()]);
    core.step(plays_elsewhere());
    let story = play(&mut core);
    core.step(report(story, Transport::Playing));
    assert_eq!(session(&core), Some((key("family"), SessionState::Playing)));
    let outputs = core.step(report(story, Transport::Stopped));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!((shown.label.as_str(), shown.live), ("", Live::Idle));
    let outputs = core.step(press(1));
    assert!(
        asked_to_play(&outputs),
        "the story plays again: {outputs:?}"
    );
    assert!(!outputs.contains(&Output::Effect(Effect::Resume {
        output: key("speaker")
    })));
}

/// Nothing of what someone else plays is Jukelet's: no session, no event of an item's playback, and nothing kept in
/// the store, where history, progress and the counters of limits go, while it plays for an hour, is paused and goes
/// on.
#[test]
fn nothing_of_what_someone_else_plays_is_recorded() {
    let mut core = start(vec![family()]);
    let mut outputs = core.step(plays_elsewhere());
    for _ in 0..60 {
        outputs.extend(core.step(Input::TimePassed { millis: 60_000 }));
    }
    outputs.extend(core.step(press(1)));
    outputs.extend(core.step(elsewhere(
        Some(Transport::Paused),
        Some("Blue in Green"),
        None,
    )));
    outputs.extend(core.step(Input::TimePassed { millis: 60_000 }));
    outputs.extend(core.step(press(1)));
    outputs.extend(core.step(plays_elsewhere()));
    outputs.extend(core.step(Input::TimePassed { millis: 60_000 }));
    outputs.extend(core.step(elsewhere(None, None, None)));
    assert!(
        !(outputs.iter()).any(|output| matches!(
            output,
            Output::Event(Event::PlaybackChanged { .. } | Event::PlayRequested { .. })
                | Output::Effect(Effect::Store { .. })
        )),
        "{outputs:?}"
    );
    assert_eq!(session(&core), None);

    // The same steps over a story of Jukelet's keep where it is.
    let story = play(&mut core);
    let mut outputs = core.step(report(story, Transport::Playing));
    outputs.extend(core.step(Input::PositionChanged {
        output: key("speaker"),
        play: story,
        elapsed_ms: 60_000,
        duration_ms: Some(600_000),
    }));
    for _ in 0..60 {
        outputs.extend(core.step(Input::TimePassed { millis: 60_000 }));
    }
    assert!(
        (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Store { .. }))),
        "{outputs:?}"
    );
}

/// A report of what someone else played that the output sent before a request of Jukelet's took it, and that comes
/// after the request, is passed over: when the request ends, the widget is empty and the key plays it again, rather
/// than showing and pausing what was over (found by the review of row D4).
#[test]
fn a_report_of_someone_else_that_comes_after_jukelet_s_request_is_passed_over() {
    let mut core = start(vec![family()]);
    core.step(plays_elsewhere());
    let story = play(&mut core);
    core.step(plays_elsewhere());
    core.step(report(story, Transport::Playing));
    core.step(plays_elsewhere());
    let outputs = core.step(report(story, Transport::Stopped));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!((shown.label.as_str(), shown.live), ("", Live::Idle));
    let outputs = core.step(press(1));
    assert!(
        asked_to_play(&outputs),
        "the story plays again: {outputs:?}"
    );
    assert!(!outputs.contains(&Output::Effect(Effect::Pause {
        output: key("speaker")
    })));
}

/// A request the output refused before it changed anything there leaves what someone else plays as it was, and the
/// output says so again after the request's end (contract 0.12): it is shown, and the key pauses it rather than
/// playing the story again (found by the review of row D4).
#[test]
fn what_someone_else_plays_is_kept_again_after_a_start_that_failed() {
    let mut core = start(vec![family()]);
    core.step(plays_elsewhere());
    let request = play(&mut core);
    let outputs = core.step(report(request, Transport::Stopped));
    assert!(outputs.contains(&Output::Event(Event::StartFailed {
        output: key("speaker"),
        item: story(),
    })));
    core.step(plays_elsewhere());
    let outputs = core.step(press(1));
    assert!(
        effects(&outputs).contains(&&Effect::Pause {
            output: key("speaker")
        }),
        "{outputs:?}"
    );
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.label.as_str(), "Blue in Green");
}
