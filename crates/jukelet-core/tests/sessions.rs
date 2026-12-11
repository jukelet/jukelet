//! Sessions with an owner (ADR 0014; F-SES-1, F-SES-6, F-PRF-12): what an output plays of Jukelet's belongs to the
//! profile that was active when it started, whoever pauses it; the now-playing widget shows the owner where it is not
//! the active profile; and a profile may keep the station while its own session plays.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, SessionInfo, SessionState, Setup, StationSetup,
    SurfaceId, Switch, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Replay, Screen, Target};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, OwnerMark, Tile, Widget};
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
        stations: vec![StationSetup::new(
            "home".parse().unwrap(),
            Profiles::new(selectable, &key("family")).unwrap(),
            key("speaker"),
        )],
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
        ..Default::default()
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

fn switch(profile: &str) -> Input {
    Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key(profile),
    }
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

fn owner(name: &str, mark: OwnerMark) -> Vec<Badge> {
    vec![Badge {
        kind: BadgeKind::Owner {
            name: name.into(),
            mark,
        },
        corner: Corner::TopRight,
    }]
}

#[test]
fn a_session_belongs_to_the_profile_that_started_it_whoever_pauses_it() {
    let mut core = start(vec![family(), leo()]);
    let started = play(&mut core);
    assert_eq!(
        session(&core),
        Some((key("family"), SessionState::Starting))
    );
    assert_eq!(
        core.session(&key("speaker"))
            .map(|session| (session.item, session.surface)),
        Some((story(), Some(DECK)))
    );
    core.step(report(started, Transport::Playing));
    core.step(switch("leo"));
    // Leo pauses the family's story: it stays the family's.
    let paused = core.step(press(1));
    assert!(paused.contains(&Output::Effect(Effect::Pause {
        output: key("speaker")
    })));
    core.step(report(started, Transport::Paused));
    assert_eq!(session(&core), Some((key("family"), SessionState::Paused)));
    // Leo plays it again from the start: a new session, his.
    let again = play(&mut core);
    assert_ne!(again, started);
    assert_eq!(session(&core), Some((key("leo"), SessionState::Starting)));
    // A session that ends is no session.
    core.step(report(again, Transport::Playing));
    core.step(report(again, Transport::Stopped));
    assert_eq!(session(&core), None);
}

/// The badge says whose session it is wherever that is not the active profile, and the active profile's own session
/// has none.
#[test]
fn the_now_playing_widget_shows_whose_session_it_is() {
    let mut core = start(vec![family(), leo()]);
    let outputs = core.step(press(0));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, []);
    let play = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .unwrap();
    core.step(report(play, Transport::Playing));
    let outputs = core.step(switch("leo"));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, owner("Family", OwnerMark::Emoji("🏠".into())));
    let outputs = core.step(press(0));
    // The family's session was replaced by Leo's, who is active.
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, []);
    let outputs = core.step(switch("family"));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, owner("Leo", OwnerMark::Letter('L')));
}

/// A public owner the station no longer offers is named by its badge as one it offers is, and a session of the
/// household's profile has none, as it is nobody's.
#[test]
fn the_badge_names_an_owner_the_station_does_not_offer_and_not_the_household() {
    let mut core = start(vec![family(), leo()]);
    core.step(switch("leo"));
    core.step(press(0));
    // Leo stays a profile of the household, which the station no longer offers: it goes back to the family.
    let mut without = setup(vec![family()]);
    without.profiles = BTreeMap::from([(key("family"), family()), (key("leo"), leo())]);
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(without),
    });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, owner("Leo", OwnerMark::Letter('L')));

    let us = Profile::new(key("household"), "Us", key("home"));
    let mut core = start(vec![family(), us]);
    assert_eq!(core.household_profile().key, key("household"));
    core.step(switch("household"));
    core.step(press(0));
    assert_eq!(
        session(&core).map(|(owner, _)| owner),
        Some(key("household"))
    );
    // The widget is drawn as it was, without a badge, if it is drawn again at all.
    let outputs = core.step(switch("family"));
    assert!(
        widget(&outputs).is_none_or(|shown| shown.badges.is_empty()),
        "{outputs:?}"
    );
}

#[test]
fn a_profile_that_stays_while_its_session_plays_counts_from_when_it_stops() {
    let mut core = start(vec![
        family(),
        leo().returning_after(60).staying_while_playing(),
    ]);
    core.step(switch("leo"));
    let started = play(&mut core);
    core.step(report(started, Transport::Playing));
    // Ten minutes of a story without a press: Leo stays.
    for _ in 0..10 {
        core.step(Input::TimePassed { millis: 60_000 });
    }
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("leo")
    );
    // Paused, the minute counts.
    core.step(report(started, Transport::Paused));
    core.step(Input::TimePassed { millis: 59_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("leo")
    );
    let outputs = core.step(Input::TimePassed { millis: 1_000 });
    assert!(outputs.contains(&Output::Event(Event::ProfileSwitched {
        station: "home".parse().unwrap(),
        profile: key("family"),
        from: key("leo"),
        why: Switch::Returned,
    })));
}

#[test]
fn only_the_profile_s_own_session_keeps_it_and_only_when_it_asks() {
    // Leo stays only while his own session plays: the family's does not keep him.
    let mut core = start(vec![
        family(),
        leo().returning_after(60).staying_while_playing(),
    ]);
    let started = play(&mut core);
    core.step(report(started, Transport::Playing));
    core.step(switch("leo"));
    core.step(Input::TimePassed { millis: 60_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );

    // Without the option, his own session does not keep him either.
    let mut core = start(vec![family(), leo().returning_after(60)]);
    core.step(switch("leo"));
    let started = play(&mut core);
    core.step(report(started, Transport::Playing));
    core.step(Input::TimePassed { millis: 60_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
}

#[test]
fn a_starting_session_keeps_the_profile_and_one_that_ends_lets_the_time_count() {
    let mut core = start(vec![
        family(),
        leo().returning_after(60).staying_while_playing(),
    ]);
    core.step(switch("leo"));
    let started = play(&mut core);
    // The output has not said anything yet: the session starts, and Leo stays.
    core.step(Input::TimePassed { millis: 10_000 });
    core.step(Input::TimePassed { millis: 60_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("leo")
    );
    core.step(report(started, Transport::Playing));
    core.step(report(started, Transport::Stopped));
    assert_eq!(session(&core), None);
    core.step(Input::TimePassed { millis: 59_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("leo")
    );
    core.step(Input::TimePassed { millis: 1_000 });
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
}

#[test]
fn a_name_that_starts_with_no_letter_is_marked_by_its_first_letter() {
    let bear = Profile::new(key("bear"), "🐻 2 miśki", key("home"));
    let mut core = start(vec![family(), bear]);
    core.step(switch("bear"));
    core.step(press(0));
    let outputs = core.step(switch("family"));
    let shown = widget(&outputs).expect("the widget changed");
    assert_eq!(shown.badges, owner("🐻 2 miśki", OwnerMark::Letter('M')));
}
