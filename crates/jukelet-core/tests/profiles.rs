//! Core scenarios for the station's active profile (ADR 0013; F-PRF-2, F-PRF-5, F-PRF-7, F-PRF-9): it starts as the
//! default, it can be switched to a selectable profile, and it decides the home screen and the volume ceiling.

use jukelet_core::config::{Config, validate};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId, Switch, SwitchRefusal,
    VolumeRefusal,
};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::Accepts;
use jukelet_domain::screen::ScreenId;
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile, Widget};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const REMOTE: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn placement(key: &str, order: i32, label: &str, target: Target) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: label.into(),
        icon: None,
        target: Some(target),
        gestures: Default::default(),
    }
}

/// The family's home "stories" opens "music"; Mia's home "mia" shows the active profile and has a louder key.
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let stories = [
        placement("music", 0, "Music", Target::Screen(key("music"))),
        placement("to-mia", 1, "Mia", Target::Profile(key("mia"))),
        placement("to-leo", 2, "Leo", Target::Profile(key("leo"))),
    ];
    let music = [placement("back", 0, "", Target::Action(Action::Back))];
    let mia = [
        placement("who", 0, "", Target::Widget(Widget::ActiveProfile)),
        placement("louder", 1, "", Target::Action(Action::Volume { by: 10 })),
    ];
    BTreeMap::from([
        (
            key("stories"),
            Screen::new(key("stories"), "Stories", stories).unwrap(),
        ),
        (
            key("music"),
            Screen::new(key("music"), "Music", music).unwrap(),
        ),
        (key("mia"), Screen::new(key("mia"), "Mia", mia).unwrap()),
    ])
}

fn family() -> Profile {
    Profile::new(key("family"), "Family", key("stories")).with_icon(Icon::Emoji("🏠".into()))
}

fn mia() -> Profile {
    Profile::new(key("mia"), "Mia", key("mia"))
        .with_icon(Icon::Emoji("🦄".into()))
        .with_volume_ceiling(30)
}

/// Mia, whom the station leaves after a minute alone.
fn mia_returning() -> Profile {
    mia().returning_after(60)
}

fn pass(millis: u32) -> Input {
    Input::TimePassed { millis }
}

/// A station whose default is the family and on which these profiles can be chosen.
fn setup(selectable: Vec<Profile>) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            "home".parse().unwrap(),
            Profiles::new(selectable, &key("family")).unwrap(),
            key("living-room"),
        )],
        screens: screens(),
        ..Default::default()
    }
}

fn attach(surface: SurfaceId) -> Input {
    Input::SurfaceAttached {
        surface,
        grid: Grid::new(2, 2).unwrap(),
        name: format!("{surface:?}"),
        station: "home".parse().unwrap(),
    }
}

fn switch(profile: &str) -> Input {
    Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key(profile),
    }
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// The screen and the tiles a surface was sent in these outputs.
fn sent(outputs: &[Output], surface: SurfaceId) -> Option<(ScreenId, Vec<Tile>)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: to,
            screen,
            tiles,
            ..
        }) if *to == surface => Some((screen.clone(), tiles.clone())),
        _ => None,
    })
}

#[test]
fn a_station_starts_with_its_default_profile_and_its_home() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    let outputs = core.step(attach(DECK));

    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
    assert_eq!(
        sent(&outputs, DECK).unwrap().0,
        ScreenId::from(key("stories"))
    );
}

#[test]
fn a_switch_takes_every_surface_to_the_new_home_and_forgets_its_history() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });

    let outputs = core.step(switch("mia"));

    assert_eq!(
        events(&outputs),
        [
            &Event::ProfileSwitched {
                station: "home".parse().unwrap(),
                profile: key("mia"),
                from: key("family"),
                why: Switch::Asked,
            },
            &Event::ScreenShown {
                surface: DECK,
                screen: ScreenId::from(key("mia")),
                page: 0,
            },
        ]
    );
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("mia")
    );
    let (screen, tiles) = sent(&outputs, DECK).unwrap();
    assert_eq!(screen, ScreenId::from(key("mia")));
    // The widget shows the new profile, whatever its placement says.
    assert_eq!(
        tiles[0],
        Tile {
            icon: Some(Icon::Emoji("🦄".into())),
            label: "Mia".into(),
            widget: Some(Widget::ActiveProfile),
            ..Tile::default()
        }
    );

    // Switching back takes the surface to the family's home, not to the screen it was on before.
    let outputs = core.step(switch("family"));
    assert_eq!(
        sent(&outputs, DECK).unwrap().0,
        ScreenId::from(key("stories"))
    );
}

#[test]
fn the_active_profile_sets_the_volume_ceiling() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(Input::OutputAttached {
        output: key("living-room"),
        accepts: Accepts::default(),
    });
    core.step(switch("mia"));
    core.step(Input::VolumeChanged {
        output: key("living-room"),
        percent: 30,
    });

    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 1,
    });

    assert_eq!(
        events(&outputs),
        [&Event::VolumeRefused {
            surface: Some(DECK),
            output: key("living-room"),
            reason: VolumeRefusal::Ceiling,
            rule: None,
        }]
    );
}

#[test]
fn asking_for_the_active_profile_changes_nothing() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));

    assert_eq!(core.step(switch("family")), []);
}

#[test]
fn a_profile_that_cannot_be_chosen_on_the_station_is_refused() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));

    let outputs = core.step(switch("leo"));

    assert_eq!(
        outputs,
        [Output::Event(Event::ProfileSwitchRefused {
            station: "home".parse().unwrap(),
            profile: key("leo"),
            why: SwitchRefusal::Unselectable,
            surface: None,
        })]
    );
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
}

#[test]
fn a_change_that_keeps_the_profile_selectable_keeps_it_active() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(switch("mia"));

    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![family(), mia()])),
    });

    assert_eq!(outputs, []);
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("mia")
    );
}

#[test]
fn a_change_that_takes_the_active_profile_away_goes_back_to_the_default() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(switch("mia"));

    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![family()])),
    });

    assert_eq!(
        events(&outputs),
        [
            &Event::ProfileSwitched {
                station: "home".parse().unwrap(),
                profile: key("family"),
                from: key("mia"),
                why: Switch::Unselectable,
            },
            &Event::ScreenShown {
                surface: DECK,
                screen: ScreenId::from(key("stories")),
                page: 0,
            },
        ]
    );
    assert_eq!(
        sent(&outputs, DECK).unwrap().0,
        ScreenId::from(key("stories"))
    );
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
}

#[test]
fn a_surface_that_left_comes_back_to_the_home_of_the_profile_active_now() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(REMOTE));
    core.step(Input::KeyPressed {
        surface: REMOTE,
        key: 0,
    });
    core.step(Input::SurfaceDetached { surface: REMOTE });

    core.step(switch("mia"));
    let outputs = core.step(attach(REMOTE));

    assert_eq!(
        sent(&outputs, REMOTE).unwrap().0,
        ScreenId::from(key("mia"))
    );
}

#[test]
fn profiles_are_refused_without_their_default_or_with_a_key_twice() {
    assert!(Profiles::new(vec![mia()], &key("family")).is_none());
    assert!(Profiles::new(vec![family(), family()], &key("family")).is_none());
}

#[test]
fn a_key_of_a_profile_switches_to_it_and_one_the_station_does_not_offer_is_refused() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    let outputs = core.step(attach(DECK));
    let (_, tiles) = sent(&outputs, DECK).unwrap();
    assert_eq!(tiles[1].label, "Mia");
    assert!(tiles[1].badges.is_empty());
    assert_eq!(
        tiles[2].badges,
        [Badge {
            kind: BadgeKind::Unavailable,
            corner: Corner::TopRight,
        }]
    );

    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 2,
    });
    assert_eq!(
        events(&outputs),
        [&Event::ProfileSwitchRefused {
            station: "home".parse().unwrap(),
            profile: key("leo"),
            why: SwitchRefusal::Unselectable,
            surface: Some(DECK),
        }]
    );
    assert_eq!(sent(&outputs, DECK).unwrap().1[2].live, Live::Refused);

    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 1,
    });

    assert_eq!(
        events(&outputs)[0],
        &Event::ProfileSwitched {
            station: "home".parse().unwrap(),
            profile: key("mia"),
            from: key("family"),
            why: Switch::Asked,
        }
    );
    assert_eq!(sent(&outputs, DECK).unwrap().0, ScreenId::from(key("mia")));
}

#[test]
fn a_station_left_alone_goes_back_to_its_default_profile() {
    let mut core = Core::new(setup(vec![family(), mia_returning()]));
    core.step(attach(DECK));
    assert!(!core.waits(), "the default profile does not return");
    core.step(switch("mia"));
    assert!(core.waits());

    // A press keeps the station Mia's: the minute starts again.
    core.step(pass(50_000));
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    assert_eq!(core.step(pass(50_000)), []);

    let outputs = core.step(pass(10_000));

    assert_eq!(
        events(&outputs),
        [
            &Event::ProfileSwitched {
                station: "home".parse().unwrap(),
                profile: key("family"),
                from: key("mia"),
                why: Switch::Returned,
            },
            &Event::ScreenShown {
                surface: DECK,
                screen: ScreenId::from(key("stories")),
                page: 0,
            },
        ]
    );
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("family")
    );
    assert!(!core.waits());
}

#[test]
fn a_profile_without_a_return_stays() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(switch("mia"));

    assert!(!core.waits());
    assert_eq!(core.step(pass(u32::MAX)), []);
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("mia")
    );
}

#[test]
fn a_return_that_a_change_brings_counts_from_the_change() {
    let mut core = Core::new(setup(vec![family(), mia()]));
    core.step(attach(DECK));
    core.step(switch("mia"));
    // An hour alone while Mia did not return (found by the review of A2).
    core.step(pass(3_600_000));

    core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![family(), mia_returning()])),
    });

    assert_eq!(core.step(pass(100)), []);
    assert_eq!(
        core.active_profile(&"home".parse().unwrap()).unwrap().key,
        key("mia")
    );
    let outputs = core.step(pass(60_000));
    assert!(
        events(&outputs).contains(&&Event::ProfileSwitched {
            station: "home".parse().unwrap(),
            profile: key("family"),
            from: key("mia"),
            why: Switch::Returned,
        }),
        "{outputs:?}"
    );
}

/// A household of three profiles, two of them offered on its station, with `household` as written.
fn household(household: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "mia",
            "selectable-profiles": ["mia", "dad"]
        } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "dad": { "name": "Dad", "home": "home" },
            "guest": { "name": "Guest", "home": "home" }
        },
        "screens": { "home": { "name": "Home", "placements": {} } },
        "household": household
    })
}

fn validated(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn problems(document: Json) -> Vec<(String, String)> {
    validate(&serde_json::from_value(document).unwrap())
        .expect_err("the document is not valid")
        .into_iter()
        .map(|problem| (problem.path, problem.message))
        .collect()
}

/// The setup of the configuration's station, with every profile and the household's.
fn setup_of(config: &Config) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            config.stations[0].key.clone(),
            config.stations[0].profiles.clone(),
            key("speaker/one"),
        )],
        profiles: config.profiles.clone(),
        household_profile: config.household_profile.clone(),
        screens: config.screens.clone(),
        ..Default::default()
    }
}

/// Every profile of the household is in the core, offered on a station or not (F-SES-1), and so is the household's
/// profile (F-SES-9): without `household.profile` the core makes one, which sees no screen and has no volume ceiling.
#[test]
fn the_core_knows_every_profile_and_makes_the_household_s() {
    let config = validated(household(json!({})));
    assert_eq!(
        config.profiles.keys().collect::<Vec<_>>(),
        [&key("dad"), &key("guest"), &key("mia")]
    );
    assert_eq!(config.household_profile, None);
    let core = Core::new(setup_of(&config));
    assert_eq!(
        core.profile(&key("guest")).map(|guest| guest.name.as_str()),
        Some("Guest")
    );
    let made = core.household_profile();
    assert_eq!(made, &Profile::household());
    assert_eq!(made.key, key("household"));
    assert!(!made.screens.sees(&key("home")));
    assert_eq!(made.volume_ceiling, jukelet_core::LOUDEST);
    assert_eq!(core.profile(&key("household")), Some(made));

    // A setup made in code that names no profile has those its stations offer.
    let core = Core::new(setup(vec![family(), mia()]));
    assert_eq!(core.profile(&key("mia")), Some(&mia()));
    assert_eq!(core.household_profile().key, key("household"));
}

/// `household.profile` makes one of the household's profiles the household's, also one that no station offers, and
/// the core makes none; a change of the configuration changes it.
#[test]
fn the_household_names_its_profile() {
    let config = validated(household(json!({ "profile": "guest" })));
    assert_eq!(config.household_profile, Some(key("guest")));
    let mut core = Core::new(setup_of(&config));
    assert_eq!(core.household_profile().key, key("guest"));
    assert_eq!(core.profile(&key("household")), None);

    let unnamed = validated(household(json!({})));
    core.step(Input::SetupChanged {
        setup: Box::new(setup_of(&unnamed)),
    });
    assert_eq!(core.household_profile(), &Profile::household());
}

/// A `household.profile` that is no profile of the household's is refused.
#[test]
fn a_household_profile_that_is_not_there_is_refused() {
    assert_eq!(
        problems(household(json!({ "profile": "nobody" }))),
        [(
            "household.profile".to_owned(),
            "there is no profile 'nobody'".to_owned()
        )]
    );
}

/// A profile of the household's own keyed `household` is the household's profile where `household.profile` names
/// none, as its key says, whether the configuration or a station of a setup made in code has it; the core makes none.
/// One that `household.profile` names comes first.
#[test]
fn a_profile_keyed_household_is_the_household_s() {
    let mut written = household(json!({}));
    written["profiles"]["household"] = json!({ "name": "Us", "home": "home" });
    let config = validated(written.clone());
    let core = Core::new(setup_of(&config));
    assert_eq!(core.household_profile().name, "Us");
    written["household"] = json!({ "profile": "guest" });
    let core = Core::new(setup_of(&validated(written)));
    assert_eq!(core.household_profile().key, key("guest"));
    assert_eq!(
        core.profile(&key("household")).map(|us| us.name.as_str()),
        Some("Us")
    );

    let us = Profile::new(key("household"), "Us", key("stories"));
    let core = Core::new(setup(vec![family(), us.clone()]));
    assert_eq!(core.household_profile(), &us);
}
