//! Core scenarios for announcements (ADR 0021, F-OUT-7, F-PRG-9, S-29): the strategy is the first the output
//! declares that what plays allows; `pause-resume` plays the session again from where it was, retried once and then
//! left paused; requests wait per output by priority, a newer one of a kind replaces one that waits, and one that
//! waited too long is dropped; an announcement that cannot be spoken says so. Over what someone else plays only an
//! overlay is heard.

use jukelet_core::announce::{Clip, HEARD_AT_MOST, Request, Strategies, Strategy, Unspoken};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Foreign, Input, Output, PlayId, STARTING_TIMEOUT, SessionState, Setup,
    StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, Policy};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Replay, Screen, Target};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const STORY: usize = 0;
const SONG: usize = 1;
const RADIO: usize = 2;
const PLAY_PAUSE: usize = 3;
/// A key of `volume.set` to 50.
const SET_50: usize = 4;

fn speaker() -> ConfigKey {
    "living-room".parse().unwrap()
}

fn item(id: &str, title: &str, live: bool, policy: Policy) -> Item {
    Item {
        id: ItemId::derive(&"files".parse().unwrap(), id),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("//media.example/{id}.mp3"),
            encoding: Encoding::default(),
            live,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy,
        ancestors: Vec::new(),
    }
}

/// A story of the household's own: nothing is asked of how it plays.
fn story() -> Item {
    item("story", "The Story", false, Policy::default())
}

/// A song of a service whose terms say that nothing is heard over it.
fn song() -> Item {
    item(
        "song",
        "The Song",
        false,
        Policy {
            no_overlap: true,
            ..Policy::default()
        },
    )
}

fn radio() -> Item {
    item("radio", "The Radio", true, Policy::default())
}

fn node(strategies: Strategies) -> Core {
    node_at(strategies, 100)
}

/// A node whose profile's volume ceiling is `ceiling`.
fn node_at(strategies: Strategies, ceiling: u8) -> Core {
    let placements = [
        Target::Item(story().id),
        Target::Item(song().id),
        Target::Item(radio().id),
        Target::Action(Action::PlayPause {
            replay: Replay::Always,
        }),
        Target::Action(Action::VolumeSet { percent: 50 }),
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
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(
                Profile::new("family".parse().unwrap(), "Family", "home".parse().unwrap())
                    .with_volume_ceiling(ceiling),
            ),
            output: speaker(),
            light: None,
        }],
        screens,
        items: vec![story(), song(), radio()],
        transformers: vec![],
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: Default::default(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 5).unwrap(),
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
    core.step(Input::OutputAnnounces {
        output: speaker(),
        strategies,
    });
    core
}

fn all() -> Strategies {
    Strategies {
        native_overlay: false,
        duck: true,
        pause_resume: true,
        when_silent: true,
    }
}

fn request(kind: &str, priority: u8) -> Request {
    Request {
        output: speaker(),
        clip: Clip {
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: format!("//node.example/{kind}.wav"),
                encoding: Encoding::default(),
                live: false,
            }],
            title: kind.into(),
        },
        kind: kind.into(),
        priority,
        within_ms: 10_000,
        surface: Some(DECK),
    }
}

fn announce(core: &mut Core, kind: &str, priority: u8) -> Vec<Output> {
    core.step(Input::Announce {
        request: request(kind, priority),
    })
}

fn reported(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: speaker(),
        play,
        state,
    })
}

/// Presses a key that plays an item, and lets the output make it audible at `position_ms`. Returns its request.
fn playing(core: &mut Core, key: usize, position_ms: u64) -> PlayId {
    let outputs = core.step(Input::KeyPressed { surface: DECK, key });
    let play = played(&outputs).expect("the item is played").0;
    reported(core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: speaker(),
        play,
        elapsed_ms: position_ms,
        duration_ms: Some(600_000),
    });
    play
}

/// The effects of the outputs on the output, without the tiles they show.
fn effects(outputs: &[Output]) -> Vec<&Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles { .. }) => None,
            Output::Effect(effect) => Some(effect),
            Output::Event(_) => None,
        })
        .collect()
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            Output::Effect(_) => None,
        })
        .collect()
}

/// The request and the start of an item the outputs play, if they play one.
fn played(outputs: &[Output]) -> Option<(PlayId, ItemId, u64)> {
    effects(outputs)
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Play {
                play,
                item,
                start_ms,
                ..
            } => Some((*play, *item, *start_ms)),
            _ => None,
        })
}

/// The clip the outputs hand to the speaker, how, and its request.
fn clip(outputs: &[Output]) -> Option<(PlayId, Option<Strategy>, String)> {
    effects(outputs)
        .into_iter()
        .find_map(|effect| match effect {
            Effect::PlayClip { play, title, .. } => Some((*play, None, title.clone())),
            Effect::Overlay {
                play,
                title,
                strategy,
                ..
            } => Some((*play, Some(*strategy), title.clone())),
            _ => None,
        })
}

fn not_spoken(outputs: &[Output]) -> Vec<Unspoken> {
    events(outputs)
        .into_iter()
        .filter_map(|event| match event {
            Event::NotSpoken { reason, .. } => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

fn state(core: &Core) -> Option<SessionState> {
    core.session(&speaker()).map(|session| session.state)
}

/// S-29: for content of the household's own the output ducks; the session is interrupted while the clip plays, goes
/// on as it was, and nothing plays it again.
#[test]
fn a_story_is_ducked_and_goes_on_by_itself() {
    let mut core = node(all());
    playing(&mut core, STORY, 30_000);
    let outputs = announce(&mut core, "now-playing", 1);
    let (play, strategy, title) = clip(&outputs).expect("the clip is handed over");
    assert_eq!(
        (strategy, title.as_str()),
        (Some(Strategy::Duck), "now-playing")
    );
    assert!(events(&outputs).contains(&&Event::Announcing {
        output: speaker(),
        strategy: Strategy::Duck,
    }));
    assert_eq!(state(&core), Some(SessionState::Interrupted));

    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(events(&outputs), [&Event::Announced { output: speaker() }]);
    assert_eq!(played(&outputs), None, "nothing is played again");
    assert_eq!(state(&core), Some(SessionState::Playing));
}

/// S-29: over a song whose source says that nothing is heard over it, the same output pauses and resumes: the clip
/// takes the song's place, and the song plays again from where it was. The speaker saying that the song stopped when
/// the clip replaced it is no end of the session.
#[test]
fn a_song_without_overlap_is_paused_and_played_again_from_where_it_was() {
    let mut core = node(all());
    let song_play = playing(&mut core, SONG, 30_000);
    let outputs = announce(&mut core, "now-playing", 1);
    let (play, strategy, _) = clip(&outputs).expect("the clip is handed over");
    assert_eq!(strategy, None, "played as a request: pause-resume");

    let outputs = reported(&mut core, song_play, Transport::Stopped);
    assert_eq!(outputs, []);
    assert_eq!(state(&core), Some(SessionState::Interrupted));
    reported(&mut core, play, Transport::Transitioning);
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    let (again, item, start_ms) = played(&outputs).expect("the song plays again");
    assert_eq!((item, start_ms), (song().id, 30_000));
    assert_eq!(state(&core), Some(SessionState::Interrupted));

    let outputs = reported(&mut core, again, Transport::Playing);
    assert!(events(&outputs).contains(&&Event::SessionRestored {
        output: speaker(),
        item: song().id,
    }));
    assert_eq!(state(&core), Some(SessionState::Playing));
    // Its reports are the session's again.
    let outputs = reported(&mut core, again, Transport::Paused);
    assert!(events(&outputs).iter().any(|event| matches!(
        event,
        Event::PlaybackChanged {
            state: Transport::Paused,
            ..
        }
    )));
}

/// A radio station is reconnected from its start, as a live stream has no position.
#[test]
fn a_radio_station_is_reconnected() {
    let mut core = node(Strategies {
        pause_resume: true,
        ..Strategies::default()
    });
    playing(&mut core, RADIO, 50_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    let outputs = reported(&mut core, play, Transport::Stopped);
    let (_, item, start_ms) = played(&outputs).expect("the station plays again");
    assert_eq!((item, start_ms), (radio().id, 0));
}

/// `when-silent` plays the clip only while nothing plays; with nothing else declared, an announcement over a story is
/// not spoken, and says so on the surface that asked.
#[test]
fn when_silent_speaks_only_while_nothing_plays() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let outputs = announce(&mut core, "hello", 1);
    let (play, strategy, _) = clip(&outputs).expect("nothing plays: the clip plays");
    assert_eq!(strategy, None);
    reported(&mut core, play, Transport::Playing);
    reported(&mut core, play, Transport::Stopped);

    playing(&mut core, STORY, 0);
    let outputs = announce(&mut core, "hello", 1);
    assert_eq!(clip(&outputs), None);
    assert_eq!(
        events(&outputs),
        [&Event::NotSpoken {
            output: speaker(),
            surface: Some(DECK),
            reason: Unspoken::NoStrategy,
        }]
    );
    assert_eq!(state(&core), Some(SessionState::Playing));
}

/// A paused story that a clip replaced on the output stays paused, and going on plays it again from where it was.
#[test]
fn a_paused_story_stays_paused_and_goes_on_from_where_it_was() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let story_play = playing(&mut core, STORY, 42_000);
    reported(&mut core, story_play, Transport::Paused);
    let (play, ..) = clip(&announce(&mut core, "hello", 1)).expect("paused: the clip plays");
    reported(&mut core, story_play, Transport::Stopped);
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(played(&outputs), None, "a paused story is not played");
    assert_eq!(state(&core), Some(SessionState::Paused));

    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: PLAY_PAUSE,
    });
    let (_, item, start_ms) = played(&outputs).expect("going on plays it again");
    assert_eq!((item, start_ms), (story().id, 42_000));
}

/// A restore that does not play is tried once more; then the session is left paused where it was, and going on plays
/// it again from there.
#[test]
fn a_restore_that_does_not_play_is_tried_once_more_and_then_left_paused() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    let (first, ..) = played(&outputs).unwrap();
    let outputs = reported(&mut core, first, Transport::Stopped);
    let (second, item, start_ms) = played(&outputs).expect("tried once more");
    assert_eq!((item, start_ms), (song().id, 30_000));

    // The second does not become audible in time.
    let outputs = core.step(Input::TimePassed {
        millis: STARTING_TIMEOUT.as_millis() as u32,
    });
    assert!(effects(&outputs).contains(&&Effect::Stop { output: speaker() }));
    assert!(events(&outputs).contains(&&Event::RestoreFailed {
        output: speaker(),
        item: song().id,
    }));
    assert_eq!(state(&core), Some(SessionState::Paused));
    // A late start of it is stopped, and not taken for the session.
    let outputs = reported(&mut core, second, Transport::Playing);
    assert!(effects(&outputs).contains(&&Effect::Stop { output: speaker() }));
    assert_eq!(state(&core), Some(SessionState::Paused));

    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: PLAY_PAUSE,
    });
    let (_, item, start_ms) = played(&outputs).expect("going on plays it again");
    assert_eq!((item, start_ms), (song().id, 30_000));
}

/// A press that plays something else while the clip replaces the song: the song is not played again after it.
#[test]
fn a_press_meanwhile_is_not_undone_by_the_restore() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: STORY,
    });
    assert_eq!(played(&outputs).map(|(_, item, _)| item), Some(story().id));
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(played(&outputs), None);
    assert_eq!(
        core.session(&speaker()).map(|session| session.item),
        Some(story().id)
    );
}

/// A stop meanwhile ends the session: the clip is stopped, and nothing plays again.
#[test]
fn a_stop_meanwhile_ends_the_session() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
    assert_eq!(state(&core), None);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(played(&outputs), None);
}

/// A press on play and pause while an announcement interrupts the session changes nothing, and says so.
#[test]
fn play_and_pause_is_refused_while_the_session_is_interrupted() {
    let mut core = node(all());
    playing(&mut core, STORY, 0);
    announce(&mut core, "now-playing", 1);
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: PLAY_PAUSE,
    });
    assert!(effects(&outputs).is_empty());
    assert!(
        events(&outputs)
            .iter()
            .any(|event| matches!(event, Event::PlayPauseRefused { .. }))
    );
}

/// Requests wait while one plays: the higher priority first, a newer one of a kind in the place of the one that
/// waited, and one that waited too long is dropped.
#[test]
fn requests_wait_by_priority_and_a_newer_of_a_kind_replaces_one_that_waits() {
    let mut core = node(all());
    let (first, ..) = clip(&announce(&mut core, "first", 1)).unwrap();
    assert_eq!(announce(&mut core, "low", 1), []);
    assert_eq!(announce(&mut core, "high", 5), []);
    let outputs = announce(&mut core, "low", 1);
    assert_eq!(not_spoken(&outputs), [Unspoken::Replaced]);

    let outputs = reported(&mut core, first, Transport::Stopped);
    assert_eq!(
        not_spoken(&outputs),
        [Unspoken::NotHeard],
        "the first was never said to play"
    );
    let (high, _, title) = clip(&outputs).expect("the next plays");
    assert_eq!(title, "high");
    reported(&mut core, high, Transport::Playing);

    // The one that waits ages while "high" plays.
    let outputs = core.step(Input::TimePassed { millis: 10_001 });
    assert_eq!(not_spoken(&outputs), [Unspoken::TooLate]);
    let outputs = reported(&mut core, high, Transport::Stopped);
    assert_eq!(clip(&outputs), None);
}

/// An announcement waits while a request of Jukelet's starts, and plays over it once it is audible.
#[test]
fn an_announcement_waits_while_a_request_starts() {
    let mut core = node(all());
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: STORY,
    });
    let (play, ..) = played(&outputs).unwrap();
    assert_eq!(announce(&mut core, "now-playing", 1), []);
    let outputs = reported(&mut core, play, Transport::Playing);
    assert_eq!(
        clip(&outputs).map(|(_, strategy, _)| strategy),
        Some(Some(Strategy::Duck))
    );
}

/// A clip the output does not make heard in time is given up and stopped, and the song plays again.
#[test]
fn a_clip_that_is_not_heard_is_given_up_and_the_song_plays_again() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    clip(&announce(&mut core, "now-playing", 1)).unwrap();
    let outputs = core.step(Input::TimePassed {
        millis: STARTING_TIMEOUT.as_millis() as u32,
    });
    assert_eq!(not_spoken(&outputs), [Unspoken::NotHeard]);
    assert!(effects(&outputs).contains(&&Effect::Stop { output: speaker() }));
    let (_, item, start_ms) = played(&outputs).expect("the song plays again");
    assert_eq!((item, start_ms), (song().id, 30_000));
}

/// An output that is gone, or that declares nothing, cannot speak.
#[test]
fn an_output_that_is_gone_or_declares_nothing_cannot_speak() {
    let mut core = node(Strategies::default());
    assert_eq!(
        not_spoken(&announce(&mut core, "hello", 1)),
        [Unspoken::NoStrategy]
    );
    core.step(Input::OutputDetached { output: speaker() });
    assert_eq!(
        not_spoken(&announce(&mut core, "hello", 1)),
        [Unspoken::OutputUnavailable]
    );
}

/// A stop asked for just before a clip takes the output's place is not undone: the session ends as stopped, and
/// nothing plays again after the clip.
#[test]
fn a_stop_asked_for_before_the_clip_is_not_undone() {
    let mut core = node(all());
    let song_play = playing(&mut core, SONG, 30_000);
    core.step(Input::StopRequested { output: speaker() });
    let outputs = announce(&mut core, "now-playing", 1);
    let (play, strategy, _) = clip(&outputs).expect("the clip is handed over");
    assert_eq!(strategy, None);
    assert!(events(&outputs).contains(&&Event::PlaybackChanged {
        output: speaker(),
        item: song().id,
        state: Transport::Stopped,
    }));
    assert_eq!(state(&core), None);
    reported(&mut core, song_play, Transport::Stopped);
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(played(&outputs), None);
}

/// A stop while the session is being played again after a clip ends it, and a late start of that request is stopped.
#[test]
fn a_stop_during_the_restore_stops_a_late_start_of_it() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    let (again, ..) = played(&reported(&mut core, play, Transport::Stopped)).unwrap();
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert!(effects(&outputs).contains(&&Effect::Stop { output: speaker() }));
    assert_eq!(state(&core), None);
    let outputs = reported(&mut core, again, Transport::Playing);
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
}

/// A paused session that cannot be played again says so on the surface that pressed, not on the one that started it.
#[test]
fn a_refused_resume_is_said_on_the_surface_that_pressed() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let other = SurfaceId(2);
    core.step(Input::SurfaceAttached {
        surface: other,
        grid: Grid::new(1, 5).unwrap(),
        name: "second deck".into(),
        station: "home".parse().unwrap(),
    });
    let story_play = playing(&mut core, STORY, 42_000);
    reported(&mut core, story_play, Transport::Paused);
    let (play, ..) = clip(&announce(&mut core, "hello", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    reported(&mut core, play, Transport::Stopped);
    // The output no longer takes what the story is had in.
    core.step(Input::OutputDeclared {
        output: speaker(),
        accepts: Accepts::default(),
    });
    let outputs = core.step(Input::KeyPressed {
        surface: other,
        key: PLAY_PAUSE,
    });
    assert!(events(&outputs).contains(&&Event::PlayPauseRefused {
        surface: other,
        output: speaker(),
    }));
    assert!(
        !events(&outputs)
            .iter()
            .any(|event| matches!(event, Event::ResumeAsked { .. })),
        "no resume was asked that did not happen"
    );
}

/// A stop over an overlay stops the output, which ends the clip too; the next announcement then plays.
#[test]
fn a_stop_over_an_overlay_lets_the_next_announcement_play() {
    let mut core = node(all());
    let story_play = playing(&mut core, STORY, 0);
    let (overlay, ..) = clip(&announce(&mut core, "first", 1)).unwrap();
    assert_eq!(announce(&mut core, "second", 1), []);
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
    reported(&mut core, story_play, Transport::Stopped);
    let outputs = reported(&mut core, overlay, Transport::Stopped);
    assert_eq!(
        clip(&outputs).map(|(.., title)| title),
        Some("second".into())
    );
}

/// A stop while only a clip sounds on the output stops it.
#[test]
fn a_stop_while_only_a_clip_sounds_stops_it() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let (play, ..) = clip(&announce(&mut core, "hello", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(events(&outputs), [&Event::Announced { output: speaker() }]);
}

/// A press that plays something in the place of a clip ends the clip, and nothing stops the new item later, though
/// the output never says that the clip stopped.
#[test]
fn a_press_in_the_place_of_a_clip_is_not_stopped_when_the_clip_times_out() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let (play, ..) = clip(&announce(&mut core, "hello", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: STORY,
    });
    assert!(events(&outputs).contains(&&Event::Announced { output: speaker() }));
    let (story_play, ..) = played(&outputs).unwrap();
    reported(&mut core, story_play, Transport::Playing);
    let outputs = core.step(Input::TimePassed {
        millis: 2 * HEARD_AT_MOST.as_millis() as u32,
    });
    assert!(effects(&outputs).is_empty(), "{outputs:?}");
    assert_eq!(state(&core), Some(SessionState::Playing));
}

/// A clip given up because it was not heard in time is stopped again when it starts late.
#[test]
fn a_clip_given_up_is_stopped_again_when_it_starts_late() {
    let mut core = node(Strategies {
        when_silent: true,
        ..Strategies::default()
    });
    let (play, ..) = clip(&announce(&mut core, "hello", 1)).unwrap();
    let outputs = core.step(Input::TimePassed {
        millis: STARTING_TIMEOUT.as_millis() as u32,
    });
    assert_eq!(not_spoken(&outputs), [Unspoken::NotHeard]);
    let outputs = reported(&mut core, play, Transport::Playing);
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
    reported(&mut core, play, Transport::Stopped);
    assert_eq!(
        effects(&reported(&mut core, play, Transport::Playing)),
        Vec::<&Effect>::new()
    );
}

/// A restore that the end of a clip starts in a long step of time is not charged that step.
#[test]
fn a_restore_begun_in_a_long_step_is_not_charged_for_it() {
    let mut core = node(all());
    playing(&mut core, SONG, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    reported(&mut core, play, Transport::Playing);
    let outputs = core.step(Input::TimePassed {
        millis: HEARD_AT_MOST.as_millis() as u32,
    });
    let plays: Vec<_> = (effects(&outputs).into_iter())
        .filter(|effect| matches!(effect, Effect::Play { .. }))
        .collect();
    assert_eq!(plays.len(), 1, "played again once: {outputs:?}");
    assert!(
        !events(&outputs)
            .iter()
            .any(|event| matches!(event, Event::RestoreFailed { .. }))
    );
}

/// The volumes the outputs ask the speaker for, in order.
fn volumes(outputs: &[Output]) -> Vec<u8> {
    effects(outputs)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::SetVolume { percent, .. } => Some(*percent),
            _ => None,
        })
        .collect()
}

fn volume(core: &mut Core, percent: u8) -> Vec<Output> {
    core.step(Input::VolumeChanged {
        output: speaker(),
        percent,
    })
}

/// A speaker at 60 under a ceiling of 30 that fell after the volume was set (F-RULE-3 does not lower it): an
/// announcement is heard at the ceiling, asked for before the clip, and the volume goes back to 60 after it.
#[test]
fn a_ducked_announcement_is_no_louder_than_the_ceiling() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let outputs = announce(&mut core, "now-playing", 1);
    let order: Vec<&str> = effects(&outputs)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::SetVolume { .. } => Some("volume"),
            Effect::Overlay { .. } => Some("clip"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["volume", "clip"]);
    assert_eq!(volumes(&outputs), [30]);
    let (play, ..) = clip(&outputs).unwrap();
    volume(&mut core, 30);
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(volumes(&outputs), [60]);
}

/// The same with `pause-resume`: the volume goes back to 60 with the session played again.
#[test]
fn a_clip_played_as_a_request_is_no_louder_than_the_ceiling() {
    let strategies = Strategies {
        pause_resume: true,
        ..Strategies::default()
    };
    let mut core = node_at(strategies, 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let outputs = announce(&mut core, "now-playing", 1);
    assert_eq!(volumes(&outputs), [30]);
    let (play, strategy, _) = clip(&outputs).unwrap();
    assert_eq!(strategy, None);
    volume(&mut core, 30);
    reported(&mut core, play, Transport::Playing);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(volumes(&outputs), [60]);
    assert!(played(&outputs).is_some(), "the story plays again");
    // The volume comes back before the story, so that it does not start at the ceiling and jump.
    let order: Vec<&str> = effects(&outputs)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::SetVolume { .. } => Some("volume"),
            Effect::Play { .. } => Some("story"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["volume", "story"]);
}

/// A volume changed while the announcement plays stays; one at or below the ceiling is not touched.
#[test]
fn a_volume_changed_meanwhile_stays_and_one_below_the_ceiling_is_not_touched() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 30);
    volume(&mut core, 20);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        Vec::<u8>::new()
    );

    let outputs = announce(&mut core, "again", 1);
    assert_eq!(volumes(&outputs), Vec::<u8>::new());
    let (play, ..) = clip(&outputs).unwrap();
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        Vec::<u8>::new()
    );
}

/// A `volume.set` while the announcement plays stays, also when the ceiling caps it to the volume the announcement
/// plays at.
#[test]
fn a_volume_set_during_an_announcement_stays_even_at_the_ceiling() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 30);
    core.step(Input::KeyPressed {
        surface: DECK,
        key: SET_50,
    });
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        Vec::<u8>::new()
    );
}

/// A speaker that answers the call with a volume on the way, as one with a limit of its own does, still gets its
/// volume back.
#[test]
fn a_speaker_that_stops_short_of_the_ceiling_gets_its_volume_back() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 35);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        [60]
    );
}

/// A clip played as a request that the core gave up on is stopped before the volume comes back, and the volume comes
/// back before the story plays again, without waiting for a report that may not come.
#[test]
fn a_clip_given_up_is_stopped_before_the_volume_comes_back() {
    let strategies = Strategies {
        pause_resume: true,
        ..Strategies::default()
    };
    let mut core = node_at(strategies, 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 30);
    let outputs = core.step(Input::TimePassed {
        millis: STARTING_TIMEOUT.as_millis() as u32,
    });
    let order: Vec<&str> = effects(&outputs)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Stop { .. } => Some("stop"),
            Effect::SetVolume { .. } => Some("volume"),
            Effect::Play { .. } => Some("story"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["stop", "volume", "story"]);
    assert_eq!(volumes(&outputs), [60]);
}

/// A speaker that reports more than once on its way down, or late, still gets its volume back; one set elsewhere
/// above the volume it had, even before the speaker answered, keeps it.
#[test]
fn reports_on_the_way_down_are_no_change_and_others_are() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 45);
    volume(&mut core, 30);
    volume(&mut core, 60);
    volume(&mut core, 30);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        [60]
    );

    let (play, ..) = clip(&announce(&mut core, "again", 1)).unwrap();
    volume(&mut core, 80);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        Vec::<u8>::new()
    );
}

/// A volume the output reports only after the announcement began is looked at then.
#[test]
fn a_volume_known_only_after_the_announcement_began_is_held_then() {
    let mut core = node_at(all(), 30);
    playing(&mut core, STORY, 30_000);
    let (play, ..) = clip(&announce(&mut core, "now-playing", 1)).unwrap();
    assert_eq!(volumes(&volume(&mut core, 60)), [30]);
    volume(&mut core, 30);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(
        volumes(&reported(&mut core, play, Transport::Stopped)),
        [60]
    );
}

/// A speaker that leaves and comes back while an announcement holds its volume down stays at the volume it was lowered
/// to: the core does not raise a volume it no longer knows to be the one it lowered.
#[test]
fn a_speaker_that_comes_back_stays_quiet() {
    let mut core = node_at(all(), 30);
    volume(&mut core, 60);
    playing(&mut core, STORY, 30_000);
    clip(&announce(&mut core, "now-playing", 1)).unwrap();
    volume(&mut core, 30);
    core.step(Input::OutputDetached { output: speaker() });
    let outputs = core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    assert_eq!(volumes(&outputs), Vec::<u8>::new());
    assert_eq!(volumes(&volume(&mut core, 30)), Vec::<u8>::new());
}

/// What someone else plays, or paused, is no silence, and a clip played as a request would take the output from it,
/// which Jukelet never starts again (D197): over it only an overlay is heard, and without one the announcement is not
/// spoken. Once it is over, the clip plays alone.
#[test]
fn over_what_someone_else_plays_only_an_overlay_is_heard() {
    let elsewhere = |state: Option<Transport>| Input::ForeignChanged {
        output: speaker(),
        playing: state.map(|state| Foreign {
            state,
            title: Some("Blue in Green".into()),
            artist: None,
        }),
    };
    let mut core = node(Strategies {
        pause_resume: true,
        when_silent: true,
        ..Strategies::default()
    });
    for state in [Transport::Playing, Transport::Paused] {
        core.step(elsewhere(Some(state)));
        let outputs = announce(&mut core, "hello", 1);
        assert_eq!(clip(&outputs), None, "{state:?}");
        assert_eq!(not_spoken(&outputs), [Unspoken::NoStrategy]);
    }
    core.step(elsewhere(None));
    let (_, strategy, _) = clip(&announce(&mut core, "hello", 1)).expect("the clip plays alone");
    assert_eq!(strategy, None);

    let mut core = node(all());
    core.step(elsewhere(Some(Transport::Playing)));
    let (_, strategy, _) = clip(&announce(&mut core, "hello", 1)).expect("the clip is ducked");
    assert_eq!(strategy, Some(Strategy::Duck));
}

/// A stop during a clip heard over what someone else plays ends the clip, and the output leaves what the other plays
/// alone (contract 0.12): the core still knows it, and the key of play and pause pauses it rather than playing
/// anything of Jukelet's (found by the review of row D4).
#[test]
fn a_stop_during_a_clip_over_what_someone_else_plays_leaves_that_alone() {
    let mut core = node(all());
    core.step(Input::ForeignChanged {
        output: speaker(),
        playing: Some(Foreign {
            state: Transport::Playing,
            title: Some("Blue in Green".into()),
            artist: None,
        }),
    });
    let (play, strategy, _) = clip(&announce(&mut core, "hello", 1)).unwrap();
    assert_eq!(strategy, Some(Strategy::Duck));
    reported(&mut core, play, Transport::Playing);
    let outputs = core.step(Input::StopRequested { output: speaker() });
    assert_eq!(effects(&outputs), [&Effect::Stop { output: speaker() }]);
    reported(&mut core, play, Transport::Stopped);
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: PLAY_PAUSE,
    });
    assert_eq!(effects(&outputs), [&Effect::Pause { output: speaker() }]);
}
