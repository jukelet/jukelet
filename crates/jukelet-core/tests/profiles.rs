//! Core scenarios for the station's active profile (ADR 0013; F-PRF-2, F-PRF-5, F-PRF-7, F-PRF-9): it starts as the
//! default, it can be switched to a selectable profile, and it decides the home screen and the volume ceiling.

use jukelet_core::config::{Config, HistorySettings, Period, validate};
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

/// The household's profile that the core makes keeps no history and no statistics (ADR 0014), also where the household
/// keeps them; a profile that `household.profile` names keeps what its configuration says, as any other.
#[test]
fn the_household_s_own_profile_keeps_no_history() {
    for statistics in [false, true] {
        let keeping = json!({ "history": true, "statistics": statistics });
        let made = Core::new(setup_of(&validated(household(keeping.clone()))))
            .household_profile()
            .clone();
        assert_eq!(made.key, key("household"));
        assert_eq!((made.history, made.statistics), (false, false));

        let mut named = keeping;
        named["profile"] = json!("guest");
        let core = Core::new(setup_of(&validated(household(named))));
        let guest = core.household_profile();
        assert_eq!(guest.key, key("guest"));
        assert_eq!((guest.history, guest.statistics), (true, statistics));
    }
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

/// Whether the profile `key` of `config` keeps its history and its statistics, as the household's profiles and its
/// station have it.
fn keeps(config: &Config, key_of: &str) -> (bool, bool) {
    let profile = &config.profiles[&key(key_of)];
    if let Some(offered) =
        (config.stations[0].profiles.selectable().iter()).find(|offered| offered.key == profile.key)
    {
        assert_eq!(
            offered, profile,
            "the station offers the profile as the household has it"
        );
    }
    (profile.history, profile.statistics)
}

/// Nothing is recorded until the household switches history on (F-STAT-1, NF-PRIV-1), and the periods are 90 days of
/// detail and 3 years of totals.
#[test]
fn history_is_off_until_the_household_switches_it_on() {
    for written in [json!({}), json!({ "history": false, "statistics": true })] {
        // A profile that switches its history on does not switch on the household's.
        let mut document = household(written);
        document["profiles"]["mia"]["history"] = json!(true);
        document["profiles"]["mia"]["statistics"] = json!(true);
        let config = validated(document);
        assert_eq!(config.history, HistorySettings::default());
        assert!(!config.history.history && !config.history.statistics);
        for profile in ["mia", "dad", "guest"] {
            assert_eq!(keeps(&config, profile), (false, false), "{profile}");
        }
    }
    let default = HistorySettings::default();
    assert_eq!(
        (default.detail, default.totals),
        (Some(Period::Days(90)), Period::Years(3))
    );
}

/// Once the household keeps history every profile keeps its own, unless it switches it off (F-STAT-6); statistics are
/// kept for those that keep history, where the household and the profile both switch them on.
#[test]
fn profiles_keep_what_the_household_keeps_unless_they_say_otherwise() {
    let mut document = household(json!({ "history": true, "statistics": true }));
    document["profiles"]["dad"]["history"] = json!(false);
    document["profiles"]["dad"]["statistics"] = json!(true);
    document["profiles"]["guest"]["statistics"] = json!(false);
    let config = validated(document);
    assert!(config.history.history && config.history.statistics);
    assert_eq!(keeps(&config, "mia"), (true, true));
    assert_eq!(
        keeps(&config, "dad"),
        (false, false),
        "no statistics without history"
    );
    assert_eq!(keeps(&config, "guest"), (true, false));

    // Without the household's switch of statistics, history alone.
    let mut document = household(json!({ "history": true }));
    document["profiles"]["mia"]["statistics"] = json!(true);
    let config = validated(document);
    assert!(!config.history.statistics);
    assert_eq!(keeps(&config, "mia"), (true, false));
    assert_eq!(keeps(&config, "dad"), (true, false));
}

/// A private profile keeps no history and no statistics unless it switches its history on (F-STAT-6, threat model
/// 4.8); then it keeps what the household keeps, as any other.
#[test]
fn a_private_profile_keeps_no_history_unless_it_says_so() {
    for (history, kept) in [
        (None, (false, false)),
        (Some(false), (false, false)),
        (Some(true), (true, true)),
    ] {
        let mut document = household(json!({ "history": true, "statistics": true }));
        document["profiles"]["guest"]["visibility"] = json!("private");
        if let Some(history) = history {
            document["profiles"]["guest"]["history"] = json!(history);
        }
        let config = validated(document);
        assert_eq!(
            config.profiles[&key("guest")].history,
            kept.0,
            "{history:?}"
        );
        assert_eq!(
            config.profiles[&key("guest")].statistics,
            kept.1,
            "{history:?}"
        );
        assert_eq!(keeps(&config, "mia"), (true, true));
    }
}

/// The household's periods, in days or in years (F-STAT-5).
#[test]
fn the_household_sets_how_long_history_is_kept() {
    let config = validated(household(json!({
        "retention": { "detail": "30d", "totals": "10y" }
    })));
    assert_eq!(config.history.detail, Some(Period::Days(30)));
    assert_eq!(config.history.totals, Period::Years(10));
    assert!(!config.history.history, "periods do not switch history on");

    let config = validated(household(json!({
        "retention": { "detail": "1y", "totals": "36525d" }
    })));
    assert_eq!(config.history.detail, Some(Period::Years(1)));
    assert_eq!(config.history.totals, Period::Days(36_525));

    let config = validated(household(json!({ "retention": { "totals": "100y" } })));
    assert_eq!(config.history.detail, Some(Period::Days(90)));
    assert_eq!(config.history.totals, Period::Years(100));

    // Totals only: no detail kept beyond what the totals are made of (ADR 0017), and then totals of any length.
    let config = validated(household(json!({
        "retention": { "detail": "none", "totals": "1d" }
    })));
    assert_eq!(config.history.detail, None);
    assert_eq!(config.history.totals, Period::Days(1));

    // Totals as long as detail, also in the other unit.
    for (detail, totals) in [("30d", "30d"), ("2y", "2y"), ("365d", "1y"), ("1y", "366d")] {
        validated(household(json!({
            "retention": { "detail": detail, "totals": totals }
        })));
    }
}

/// Totals are kept at least as long as the detail they are made of (ADR 0017).
#[test]
fn totals_shorter_than_detail_are_refused() {
    for (retention, at, detail, totals) in [
        (
            json!({ "detail": "3y", "totals": "30d" }),
            "totals",
            "3y",
            "30d",
        ),
        (
            json!({ "detail": "31d", "totals": "30d" }),
            "totals",
            "31d",
            "30d",
        ),
        (
            json!({ "detail": "2y", "totals": "1y" }),
            "totals",
            "2y",
            "1y",
        ),
        (
            json!({ "detail": "367d", "totals": "1y" }),
            "totals",
            "367d",
            "1y",
        ),
        (
            json!({ "detail": "1y", "totals": "365d" }),
            "totals",
            "1y",
            "365d",
        ),
        // Against the totals the household has without them.
        (json!({ "detail": "4y" }), "detail", "4y", "3y"),
        (json!({ "totals": "30d" }), "totals", "90d", "30d"),
    ] {
        let found = problems(household(json!({ "retention": retention })));
        assert_eq!(
            found,
            [(
                format!("household.retention.{at}"),
                format!(
                    "totals are kept at least as long as detail; detail is kept for {detail}, totals for {totals}"
                )
            )],
            "{retention}"
        );
    }
}

#[test]
fn a_period_that_is_not_one_is_refused() {
    for written in [
        "0d",
        "0y",
        "90",
        "d",
        "3m",
        "4h",
        "+5d",
        "-5d",
        " 9d",
        "1.5y",
        "101y",
        "36526d",
        "99999999999d",
        "5D",
    ] {
        let found = problems(household(json!({ "retention": { "detail": written } })));
        assert_eq!(
            found,
            [(
                "household.retention.detail".to_string(),
                format!(
                    "a period is a whole number above 0 and 'd' for days or 'y' for years, up to 100 years, as in \
                     '90d' or '3y', or 'none'; found '{written}'"
                )
            )],
            "{written}"
        );
    }
    // Totals are always kept for a while.
    for written in ["3w", "none"] {
        let found = problems(household(json!({ "retention": { "totals": written } })));
        assert_eq!(
            found,
            [(
                "household.retention.totals".to_string(),
                format!(
                    "a period is a whole number above 0 and 'd' for days or 'y' for years, up to 100 years, as in \
                     '90d' or '3y'; found '{written}'"
                )
            )],
            "{written}"
        );
    }
}

/// The first date a period of retention keeps, on a day the household calls today: a period of days has that many
/// dates, today among them; one of years begins on the same date that many years before, the 1st of March for the 29th
/// of February.
#[test]
fn a_period_of_retention_keeps_from_its_first_date_to_today() {
    use jukelet_core::time::Date;
    let date = |text: &str| text.parse::<Date>().unwrap();
    let today = date("2026-12-12");
    assert_eq!(Period::Days(1).first_kept(today), today);
    assert_eq!(Period::Days(90).first_kept(today), date("2026-09-14"));
    assert_eq!(Period::Years(3).first_kept(today), date("2023-12-12"));
    assert_eq!(
        Period::Years(1).first_kept(date("2028-02-29")),
        date("2027-03-01")
    );
    assert_eq!(
        Period::Years(100).first_kept(date("0050-06-01")),
        Date::from_days(i32::MIN)
    );
}
