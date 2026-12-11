//! Listening progress (ADR 0012; F-PRG-1, F-PRG-4, F-PRG-6, F-PRG-7): the position is sampled from the output, kept
//! for the session's owner when it pauses, ends, is replaced or the node shuts down, and every 30 s of playback; an
//! item starts where its owner left it, where the household sets `core.resume` (D234), and else from its start; the
//! household's rule decides when it is finished; tiles show it.

use jukelet_core::behaviour::Behaviours;
use jukelet_core::config::validate;
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::progress::{FinishedRule, Progress};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Replay, Screen, Target};
use jukelet_domain::tile::{Badge, BadgeKind, Corner};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const STORY: &str = "itm_0000000000000000000000000a";
const RADIO: &str = "itm_0000000000000000000000000b";
const MINUTE: u64 = 60_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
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

fn item(item: &str, title: &str, live: bool) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// The behaviours of a household that sets `core.resume`: every item starts where its listener left it.
fn resuming() -> Behaviours {
    let document = serde_json::json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "home": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": { "home": { "name": "Home" } },
        "behaviours": { "core.resume": true }
    });
    let document = serde_json::from_value(document).unwrap();
    validate(&document).expect("a valid household").behaviours
}

fn setup(rule: FinishedRule) -> Setup {
    let home = [
        placement("story", 0, Target::Item(id(STORY))),
        placement("radio", 1, Target::Item(id(RADIO))),
        placement(
            "play-pause",
            2,
            Target::Action(Action::PlayPause {
                replay: Replay::Always,
            }),
        ),
    ];
    let family = Profile::new(key("family"), "Family", key("home"));
    let leo = Profile::new(key("leo"), "Leo", key("home"));
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::new(vec![family, leo], &key("family")).unwrap(),
            output: key("speaker"),
            light: None,
        }],
        screens: BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", home).unwrap())]),
        items: vec![item(STORY, "story", false), item(RADIO, "radio", true)],
        transformers: Vec::new(),
        behaviours: resuming(),
        household_slots: Vec::new(),
        finished_rule: rule,
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

fn start(rule: FinishedRule) -> Core {
    let mut core = Core::new(setup(rule));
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

/// Presses a key and returns the request the output was given, and where it starts.
fn play(core: &mut Core, key: usize) -> (PlayId, u64) {
    let outputs = core.step(Input::KeyPressed { surface: DECK, key });
    (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, start_ms, .. }) => Some((*play, *start_ms)),
            _ => None,
        })
        .expect("the item was asked to play")
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    })
}

fn at(core: &mut Core, play: PlayId, elapsed_ms: u64, duration_ms: Option<u64>) -> Vec<Output> {
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms,
        duration_ms,
    })
}

/// The progress records a step asked to keep, without when they were played, which [`played`] checks.
fn kept(outputs: &[Output]) -> Vec<(String, Progress)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == "progress" => {
                let progress: Progress = serde_json::from_slice(value).unwrap();
                Some((
                    key.clone(),
                    Progress {
                        played: 0,
                        ..progress
                    },
                ))
            }
            _ => None,
        })
        .collect()
}

fn progress(position_ms: u64, duration_ms: Option<u64>, finished: bool) -> Progress {
    Progress {
        position_ms,
        duration_ms,
        finished,
        played: 0,
        generation: 0,
    }
}

fn story_key(profile: &str) -> String {
    format!("{profile}/{STORY}")
}

/// Plays the story until the output says it plays, at the start.
fn playing(core: &mut Core) -> PlayId {
    let (play, _) = play(core, 0);
    report(core, play, Transport::Playing);
    at(core, play, 0, Some(10 * MINUTE));
    play
}

#[test]
fn the_position_is_kept_every_30_seconds_and_on_a_pause() {
    let mut core = start(FinishedRule::default());
    let play = playing(&mut core);
    assert_eq!(kept(&at(&mut core, play, 29_000, None)), []);
    assert_eq!(
        kept(&at(&mut core, play, 30_000, None)),
        [(
            story_key("family"),
            progress(30_000, Some(10 * MINUTE), false)
        )]
    );
    assert_eq!(kept(&at(&mut core, play, 45_000, None)), []);
    assert_eq!(
        kept(&report(&mut core, play, Transport::Paused)),
        [(
            story_key("family"),
            progress(45_000, Some(10 * MINUTE), false)
        )]
    );
    assert_eq!(
        progress_of(&core, "family"),
        Some(progress(45_000, Some(10 * MINUTE), false))
    );
}

#[test]
fn an_item_starts_where_its_owner_left_it_and_another_profile_from_the_start() {
    let mut core = start(FinishedRule::default());
    let play_ = playing(&mut core);
    // Kept when it moved half a minute, and left ten seconds later.
    at(&mut core, play_, 3 * MINUTE - 10_000, None);
    at(&mut core, play_, 3 * MINUTE, None);
    // Stopped by someone: left at three minutes.
    let outputs = core.step(Input::StopRequested {
        output: key("speaker"),
    });
    assert!(outputs.contains(&Output::Effect(Effect::Stop {
        output: key("speaker")
    })));
    let outputs = report(&mut core, play_, Transport::Stopped);
    assert_eq!(
        kept(&outputs),
        [(
            story_key("family"),
            progress(3 * MINUTE, Some(10 * MINUTE), false)
        )]
    );
    let (again, start) = play(&mut core, 0);
    assert_eq!(start, 3 * MINUTE);
    report(&mut core, again, Transport::Playing);
    core.step(Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key("leo"),
    });
    // Leo has not begun it; the family's own session is replaced and kept where it was.
    let (_, start) = play(&mut core, 0);
    assert_eq!(start, 0);
}

#[test]
fn a_replaced_session_and_a_node_that_shuts_down_keep_where_they_were() {
    let mut core = start(FinishedRule::default());
    let story = playing(&mut core);
    at(&mut core, story, 20_000, None);
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 1,
    });
    assert_eq!(
        kept(&outputs),
        [(
            story_key("family"),
            progress(20_000, Some(10 * MINUTE), false)
        )]
    );
    // A live stream has no progress, also at shutdown.
    let radio = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .unwrap();
    report(&mut core, radio, Transport::Playing);
    at(&mut core, radio, 5 * MINUTE, None);
    assert_eq!(kept(&core.step(Input::ShuttingDown)), []);

    let mut core = start(FinishedRule::default());
    let story = playing(&mut core);
    at(&mut core, story, 20_000, None);
    assert_eq!(
        kept(&core.step(Input::ShuttingDown)),
        [(
            story_key("family"),
            progress(20_000, Some(10 * MINUTE), false)
        )]
    );
}

#[test]
fn an_item_left_near_its_end_is_finished_shown_so_and_starts_again_from_the_beginning() {
    let mut core = start(FinishedRule::default());
    let play_ = playing(&mut core);
    at(&mut core, play_, 9 * MINUTE, None);
    let outputs = report(&mut core, play_, Transport::Stopped);
    assert_eq!(
        kept(&outputs),
        [(
            story_key("family"),
            progress(9 * MINUTE, Some(10 * MINUTE), true)
        )]
    );
    let badges = (outputs.iter()).rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[0].badges.clone()),
        _ => None,
    });
    assert_eq!(
        badges,
        Some(vec![Badge {
            kind: BadgeKind::Finished,
            corner: Corner::TopLeft
        }])
    );
    assert_eq!(play(&mut core, 0).1, 0);
}

#[test]
fn the_rule_of_the_last_seconds_decides_too() {
    let rule = FinishedRule::Remaining { ms: 30_000 };
    let mut core = start(rule);
    let finished = |core: &Core| core.progress(&key("family"), id(STORY)).unwrap().finished;
    let play_ = playing(&mut core);
    at(&mut core, play_, 9 * MINUTE + 29_000, None);
    report(&mut core, play_, Transport::Stopped);
    assert!(!finished(&core));
    // It goes on from there, and is left a second later.
    let (play_, start) = play(&mut core, 0);
    assert_eq!(start, 9 * MINUTE + 29_000);
    report(&mut core, play_, Transport::Playing);
    at(&mut core, play_, 9 * MINUTE + 30_000, None);
    let outputs = report(&mut core, play_, Transport::Stopped);
    assert!(kept(&outputs)[0].1.finished);
    assert!(finished(&core));
}

#[test]
fn a_tile_shows_an_item_begun_and_progress_comes_back_after_a_restart() {
    let mut core = start(FinishedRule::default());
    let restored = vec![
        Record {
            key: story_key("family"),
            value: serde_json::to_vec(&progress(4 * MINUTE, Some(10 * MINUTE), false)).unwrap(),
        },
        Record {
            key: "family/not-an-item".into(),
            value: b"{}".to_vec(),
        },
    ];
    let outputs = core.step(Input::Restored {
        collection: "progress".into(),
        records: restored,
    });
    assert!(outputs.contains(&Output::Event(Event::StateNotRead {
        collection: "progress".into(),
        key: "family/not-an-item".into(),
    })));
    let badges = (outputs.iter()).rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[0].badges.clone()),
        _ => None,
    });
    assert_eq!(
        badges,
        Some(vec![Badge {
            kind: BadgeKind::InProgress,
            corner: Corner::TopLeft
        }])
    );
    assert_eq!(play(&mut core, 0).1, 4 * MINUTE);
}

#[test]
fn an_item_that_comes_to_its_end_is_finished_and_one_taken_over_midway_is_not() {
    // Last seen eight seconds before its end, below nine tenths: it came to its end all the same.
    let mut core = start(FinishedRule::Remaining { ms: 1_000 });
    let play_ = playing(&mut core);
    at(&mut core, play_, 10 * MINUTE - 8_000, None);
    report(&mut core, play_, Transport::Stopped);
    assert!(core.progress(&key("family"), id(STORY)).unwrap().finished);

    // Someone else played on the speaker at three minutes: where it was, not finished.
    let mut core = start(FinishedRule::default());
    let play_ = playing(&mut core);
    at(&mut core, play_, 3 * MINUTE, None);
    report(&mut core, play_, Transport::Stopped);
    assert_eq!(
        progress_of(&core, "family"),
        Some(progress(3 * MINUTE, Some(10 * MINUTE), false))
    );

    // Of unknown length, an end may be a failure: where it stopped is kept (found by the second review of D2).
    let mut core = start(FinishedRule::default());
    let (play_, _) = play(&mut core, 0);
    report(&mut core, play_, Transport::Playing);
    at(&mut core, play_, 3 * MINUTE, None);
    report(&mut core, play_, Transport::Stopped);
    assert_eq!(
        progress_of(&core, "family"),
        Some(progress(3 * MINUTE, None, false))
    );
    // Started again from there, it stops within seconds by itself: it was at its end, and is finished.
    let (play_, start) = play(&mut core, 0);
    assert_eq!(start, 3 * MINUTE);
    report(&mut core, play_, Transport::Playing);
    at(&mut core, play_, 3 * MINUTE + 2_000, None);
    report(&mut core, play_, Transport::Stopped);
    assert!(core.progress(&key("family"), id(STORY)).unwrap().finished);
    assert_eq!(play(&mut core, 0).1, 0);
}

#[test]
fn the_item_that_plays_asked_for_again_goes_on_from_where_it_is() {
    let mut core = start(FinishedRule::default());
    let play_ = playing(&mut core);
    at(&mut core, play_, 80_000, None);
    at(&mut core, play_, 100_000, None);
    let (again, start) = play(&mut core, 0);
    assert_eq!(start, 100_000);
    // Another profile's press on it starts that profile's own.
    report(&mut core, again, Transport::Playing);
    core.step(Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key("leo"),
    });
    assert_eq!(play(&mut core, 0).1, 0);
}

/// An item its source does not have now keeps its progress on its tile, beside the mark of an unavailable item (found
/// by the review of D2).
#[test]
fn an_unavailable_item_keeps_its_progress_badge() {
    let mut setup = setup(FinishedRule::default());
    setup.items.retain(|item| item.id != id(STORY));
    let mut core = Core::new(setup);
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 2).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let outputs = core.step(Input::Restored {
        collection: "progress".into(),
        records: vec![Record {
            key: story_key("family"),
            value: serde_json::to_vec(&progress(10 * MINUTE, Some(10 * MINUTE), true)).unwrap(),
        }],
    });
    let badges = (outputs.iter()).rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[0].badges.clone()),
        _ => None,
    });
    assert_eq!(
        badges,
        Some(vec![
            Badge {
                kind: BadgeKind::Finished,
                corner: Corner::TopLeft
            },
            Badge {
                kind: BadgeKind::Unavailable,
                corner: Corner::TopRight
            }
        ])
    );
}

/// How far `profile` got in the story, without when it was played, which the tests of "continue series" check.
fn progress_of(core: &Core, profile: &str) -> Option<Progress> {
    (core.progress(&key(profile), id(STORY))).map(|progress| Progress {
        played: 0,
        ..progress
    })
}

/// A node of a household that leaves `core.resume` as it is: only what is paused goes on from where it was left.
fn start_by_default() -> Core {
    let mut setup = setup(FinishedRule::default());
    setup.behaviours = Default::default();
    let mut core = Core::new(setup);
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

/// By default an item left midway starts from its start when it is pressed again, once something else played or it
/// was stopped; the item that is paused, pressed again, goes on from where it is (D234). Its progress is kept all the
/// same.
#[test]
fn by_default_an_item_left_midway_starts_from_its_start() {
    let mut core = start_by_default();
    let story = playing(&mut core);
    at(&mut core, story, 3 * MINUTE, None);
    report(&mut core, story, Transport::Paused);
    assert_eq!(play(&mut core, 0).1, 3 * MINUTE);
    let (radio, _) = play(&mut core, 1);
    report(&mut core, radio, Transport::Playing);
    assert_eq!(play(&mut core, 0).1, 0);
    assert_eq!(
        progress_of(&core, "family"),
        Some(progress(3 * MINUTE, Some(10 * MINUTE), false))
    );
}

/// The paused item pressed again goes on from where it was paused also after the speaker let go of it, as play and
/// pause does (D234; found by the review of the change).
#[test]
fn the_paused_item_pressed_again_goes_on_also_after_the_speaker_let_go_of_it() {
    let mut core = start_by_default();
    let story = playing(&mut core);
    at(&mut core, story, 3 * MINUTE, None);
    report(&mut core, story, Transport::Paused);
    report(&mut core, story, Transport::Stopped);
    assert_eq!(play(&mut core, 0).1, 3 * MINUTE);
}

/// An item the speaker reports paused at its end came to its end: play and pause plays it again from its start, not
/// its last seconds (found by the review of D234).
#[test]
fn play_and_pause_starts_again_what_was_paused_at_its_end() {
    let mut core = start_by_default();
    let story = playing(&mut core);
    at(&mut core, story, 10 * MINUTE - 1_000, Some(10 * MINUTE));
    report(&mut core, story, Transport::Paused);
    report(&mut core, story, Transport::Stopped);
    assert_eq!(play(&mut core, 2).1, 0);
}

/// Play and pause that plays again only what was stopped (`after-stop`) goes on all the same with what the speaker let
/// go of while it was paused, as with what is paused (found by the review of D234).
#[test]
fn play_and_pause_after_stop_goes_on_with_what_the_speaker_let_go_of_while_paused() {
    let mut setup = setup(FinishedRule::default());
    setup.behaviours = Default::default();
    let home = [
        placement("story", 0, Target::Item(id(STORY))),
        placement("radio", 1, Target::Item(id(RADIO))),
        placement(
            "play-pause",
            2,
            Target::Action(Action::PlayPause {
                replay: Replay::AfterStop,
            }),
        ),
    ];
    setup.screens =
        BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", home).unwrap())]);
    let mut core = Core::new(setup);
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
    let story = playing(&mut core);
    at(&mut core, story, 3 * MINUTE, None);
    report(&mut core, story, Transport::Paused);
    report(&mut core, story, Transport::Stopped);
    assert_eq!(play(&mut core, 2).1, 3 * MINUTE);
}

/// An output that leaves while it holds the item paused let go of it paused: when it is back, play and pause goes on
/// from where it was (D234; found by the review of the change).
#[test]
fn play_and_pause_goes_on_with_what_an_output_that_left_held_paused() {
    let mut core = start_by_default();
    let story = playing(&mut core);
    at(&mut core, story, 3 * MINUTE, None);
    report(&mut core, story, Transport::Paused);
    core.step(Input::OutputDetached {
        output: key("speaker"),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    assert_eq!(play(&mut core, 2).1, 3 * MINUTE);
}

/// What the speaker let go of while it was paused, as a speaker that drops a paused queue after a while, goes on from
/// where it was paused when play and pause is pressed; what was stopped starts from its start (D234).
#[test]
fn play_and_pause_goes_on_with_what_the_speaker_let_go_of_while_paused() {
    let mut core = start_by_default();
    let story = playing(&mut core);
    at(&mut core, story, 3 * MINUTE, None);
    report(&mut core, story, Transport::Paused);
    report(&mut core, story, Transport::Stopped);
    let (again, start) = play(&mut core, 2);
    assert_eq!(start, 3 * MINUTE);
    report(&mut core, again, Transport::Playing);
    at(&mut core, again, 4 * MINUTE, None);
    core.step(Input::StopRequested {
        output: key("speaker"),
    });
    report(&mut core, again, Transport::Stopped);
    assert_eq!(play(&mut core, 2).1, 0);
}
