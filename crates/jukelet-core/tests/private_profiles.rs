//! Private profiles (ADR 0013; F-PRF-3, F-PRF-8, F-PRF-12, F-SES-6, C-04; scenarios S-08, S-14 and S-17): no station
//! offers one, only a client of the API makes one active, a device switches away from one only if it allows it, no
//! device names one, and a station always goes back from one to its default, while what it plays stays its own.

use jukelet_core::config::{Config, validate};
use jukelet_core::message::{LISTENING_PRIVATE, Message};
use jukelet_core::profile::{PRIVATE_RETURN_AFTER, Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Switch,
    SwitchRefusal, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Gestures, Placement, Screen, ScreenId, Step, Target};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, OwnerMark, Tile, Widget};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000a";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn song() -> ItemId {
    SONG.parse().unwrap()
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

/// The family's home has keys of Mia and of Dad, the switcher, the song, the now-playing widget and the active-profile
/// widget; Dad's has the song, keys of the family and of Mia, the switcher, the active-profile widget and the key of
/// "who is listening?".
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let stories = [
        placement("to-mia", 0, Target::Profile(key("mia"))),
        placement("to-dad", 1, Target::Profile(key("dad"))),
        placement("switcher", 2, Target::Action(Action::Switcher)),
        placement("song", 3, Target::Item(song())),
        placement("now", 4, Target::Widget(Widget::NowPlaying)),
        placement("who", 5, Target::Widget(Widget::ActiveProfile)),
    ];
    let music = [
        placement("song", 0, Target::Item(song())),
        placement("to-family", 1, Target::Profile(key("family"))),
        placement("to-mia", 2, Target::Profile(key("mia"))),
        placement("switcher", 3, Target::Action(Action::Switcher)),
        placement("who", 4, Target::Widget(Widget::ActiveProfile)),
        placement("say", 5, Target::Action(Action::SayProfile)),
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
    ])
}

fn family() -> Profile {
    Profile::new(key("family"), "Family", key("stories"))
}

fn mia() -> Profile {
    Profile::new(key("mia"), "Mia", key("stories"))
}

/// Dad's private profile, which keeps the devices from switching away from it.
fn dad() -> Profile {
    Profile::new(key("dad"), "Dad", key("music")).kept_private()
}

/// A station that offers the family and Mia, of a household that also has `dad`.
fn setup(dad: Profile) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            key("home"),
            Profiles::new(vec![family(), mia()], &key("family")).unwrap(),
            key("speaker"),
        )],
        profiles: BTreeMap::from([
            (key("family"), family()),
            (key("mia"), mia()),
            (key("dad"), dad),
        ]),
        screens: screens(),
        items: vec![Item {
            id: song(),
            title: "So What".into(),
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: "http://files.example/so-what.mp3".into(),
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

fn start(dad: Profile) -> Core {
    attached(Core::new(setup(dad)))
}

/// `core` with the deck and the speaker of its station attached.
fn attached(mut core: Core) -> Core {
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: key("home"),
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

fn switch(profile: &str) -> Input {
    Input::SwitchProfile {
        station: key("home"),
        profile: key(profile),
    }
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn active(core: &Core) -> ConfigKey {
    core.active_profile(&key("home")).unwrap().key.clone()
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// The screen and the tiles last sent to the deck in these outputs.
fn sent(outputs: &[Output]) -> Option<(ScreenId, Vec<Tile>)> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => {
            Some((screen.clone(), tiles.clone()))
        }
        _ => None,
    })
}

fn unavailable(tile: &Tile) -> bool {
    (tile.badges.iter()).any(|badge| badge.kind == BadgeKind::Unavailable)
}

/// The API makes a private profile active although no station offers it, and the station shows the profile's screens
/// (S-08).
#[test]
fn only_the_api_makes_a_private_profile_active() {
    let mut core = start(dad());
    assert!(
        (core.profiles(&key("home")).unwrap().selectable().iter())
            .all(|profile| profile.key != key("dad"))
    );

    let outputs = core.step(switch("dad"));
    assert!(
        events(&outputs).contains(&&Event::ProfileSwitched {
            station: key("home"),
            profile: key("dad"),
            from: key("family"),
            why: Switch::Asked,
        }),
        "{outputs:?}"
    );
    assert_eq!(active(&core), key("dad"));
    assert_eq!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(ScreenId::Library(key("music")))
    );
    // Asking again changes nothing.
    assert_eq!(core.step(switch("dad")), []);
}

/// A key of a private profile is refused as one of a profile the station does not offer, where the configuration has
/// not refused it already.
#[test]
fn a_device_does_not_make_a_private_profile_active() {
    let mut core = start(dad());
    let outputs = core.step(press(1));
    assert!(
        events(&outputs).iter().any(|event| matches!(
            event,
            Event::ProfileSwitchRefused {
                why: SwitchRefusal::Unselectable,
                ..
            }
        )),
        "{outputs:?}"
    );
    assert_eq!(active(&core), key("family"));
}

/// While a private profile that does not let the devices switch away from it is active, its keys of profiles and its
/// switcher are marked unavailable, and a press on one is refused; one that lets them switches as a public profile does
/// (F-PRF-3, S-08).
#[test]
fn a_private_profile_keeps_the_devices_from_switching_away_unless_it_lets_them() {
    let mut core = start(dad());
    let outputs = core.step(switch("dad"));
    let (_, tiles) = sent(&outputs).expect("the deck went to Dad's home");
    assert!(!unavailable(&tiles[0]), "the song plays");
    assert!(tiles[1..4].iter().all(unavailable), "{tiles:?}");

    for key_of in [1, 3] {
        let outputs = core.step(press(key_of));
        assert_eq!(
            events(&outputs),
            [&Event::SwitchHeld {
                station: key("home"),
                surface: DECK,
            }],
            "{outputs:?}"
        );
        let (_, tiles) = sent(&outputs).expect("the key is marked");
        assert_eq!(tiles[key_of].live, Live::Refused);
        assert_eq!(active(&core), key("dad"));
    }

    let mut core = start(dad().switching_back());
    let outputs = core.step(switch("dad"));
    let (_, tiles) = sent(&outputs).unwrap();
    assert!(!tiles.iter().any(unavailable), "{tiles:?}");
    let outputs = core.step(press(1));
    assert!(
        events(&outputs).contains(&&Event::ProfileSwitched {
            station: key("home"),
            profile: key("family"),
            from: key("dad"),
            why: Switch::Asked,
        }),
        "{outputs:?}"
    );
    // The switcher opens again on the family's home, which only offers public profiles.
    core.step(switch("dad"));
    let outputs = core.step(press(3));
    assert_eq!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(ScreenId::Profiles)
    );
}

/// Dad's home with a scene in place of "who is listening?": the key stands for the song, and a press plays it and
/// switches to Mia.
fn with_scene(dad: Profile) -> Core {
    let mut setup = setup(dad);
    let music = &setup.screens[&key("music")];
    let mut placements = music.placements().to_vec();
    placements[5] = Placement {
        gestures: Gestures {
            press: Some(Target::Steps(vec![
                Step::Default,
                Step::Do(Target::Profile(key("mia"))),
            ])),
            ..Gestures::default()
        },
        ..placement("scene", 5, Target::Item(song()))
    };
    let music = Screen::new(key("music"), "Music", placements).unwrap();
    setup.screens.insert(key("music"), music);
    attached(Core::new(setup))
}

/// A list of steps that would switch the station away from a private profile that keeps the devices from it is refused
/// as a whole, as any list with a refused step is (ADR 0009): the song does not play either. Its key says so before it
/// is pressed (F-PRF-3).
#[test]
fn a_scene_that_would_switch_away_from_a_private_profile_is_refused_whole() {
    let mut core = with_scene(dad());
    let outputs = core.step(switch("dad"));
    let (_, tiles) = sent(&outputs).unwrap();
    assert!(unavailable(&tiles[5]), "{tiles:?}");
    assert!(!unavailable(&tiles[0]), "{tiles:?}");

    let outputs = core.step(press(5));
    assert_eq!(
        events(&outputs),
        [
            &Event::SwitchHeld {
                station: key("home"),
                surface: DECK,
            },
            &Event::StepsRefused {
                surface: DECK,
                step: 1,
            }
        ],
        "{outputs:?}"
    );
    assert!(
        !(outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. }))),
        "{outputs:?}"
    );
    assert_eq!(active(&core), key("dad"));

    // A private profile that lets the devices switch away lets the scene do both.
    let mut core = with_scene(dad().switching_back());
    let outputs = core.step(switch("dad"));
    let (_, tiles) = sent(&outputs).unwrap();
    assert!(!unavailable(&tiles[5]), "{tiles:?}");
    let outputs = core.step(press(5));
    assert!(
        (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. }))),
        "{outputs:?}"
    );
    assert_eq!(active(&core), key("mia"));
}

/// The active-profile widget and "who is listening?" name no private profile: the widget shows the neutral value
/// `private` with a silhouette, and the station says that a private profile listens (S-08, C-04).
#[test]
fn a_private_profile_is_named_on_no_device() {
    let mut core = start(dad());
    let outputs = core.step(switch("dad"));
    let (_, tiles) = sent(&outputs).unwrap();
    assert_eq!(
        (tiles[4].label.as_str(), tiles[4].icon.clone()),
        ("private", Some(Icon::Emoji("👤".into())))
    );
    let outputs = core.step(press(5));
    let said: Vec<&Message> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Speak { message, .. }) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(said, [&Message::new(LISTENING_PRIVATE)]);

    // A public profile is named as before.
    let outputs = core.step(switch("family"));
    let (_, tiles) = sent(&outputs).unwrap();
    assert_eq!(tiles[5].label, "Family");
}

fn owner(outputs: &[Output]) -> Vec<Badge> {
    let (_, tiles) = sent(outputs).expect("the deck was drawn again");
    tiles[4].badges.clone()
}

fn badge(name: &str, mark: OwnerMark) -> Vec<Badge> {
    vec![Badge {
        kind: BadgeKind::Owner {
            name: name.into(),
            mark,
        },
        corner: Corner::TopRight,
    }]
}

/// A session of a private profile shows "another profile" on a station where that profile is not active, with the title
/// of what plays, which can be heard anyway (F-SES-6, S-14).
#[test]
fn the_owner_of_a_private_session_is_another_profile() {
    let mut core = start(dad());
    core.step(switch("dad"));
    core.step(press(0));
    let outputs = core.step(switch("family"));
    assert_eq!(
        owner(&outputs),
        badge("another profile", OwnerMark::Emoji("👤".into()))
    );
    let (_, tiles) = sent(&outputs).unwrap();
    assert_eq!(tiles[4].label, "So What");
}

fn report(play: PlayId, state: Transport) -> Input {
    Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    }
}

/// A station left alone goes back from a private profile after half an hour, also one that would stay while its own
/// session plays; what it plays keeps playing and stays its own (S-17).
#[test]
fn a_forgotten_private_profile_returns_and_its_session_stays_its_own() {
    let mut core = start(dad().staying_while_playing());
    core.step(switch("dad"));
    let outputs = core.step(press(0));
    let play = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the song was asked to play");
    core.step(report(play, Transport::Playing));

    let half_an_hour = PRIVATE_RETURN_AFTER * 1000;
    core.step(Input::TimePassed {
        millis: half_an_hour - 1,
    });
    assert_eq!(active(&core), key("dad"));
    let outputs = core.step(Input::TimePassed { millis: 1 });
    assert!(
        events(&outputs).contains(&&Event::ProfileSwitched {
            station: key("home"),
            profile: key("family"),
            from: key("dad"),
            why: Switch::Returned,
        }),
        "{outputs:?}"
    );
    assert!(
        !(outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Stop { .. }))),
        "{outputs:?}"
    );
    let session = core.session(&key("speaker")).expect("the song plays on");
    assert_eq!((session.owner, session.item), (key("dad"), song()));
    // The deck shows the family's home: its own profile, and the song with the badge of another profile, never Dad's
    // name, as for a session of the private profile that the API switched away from.
    let (screen, tiles) = sent(&outputs).expect("the deck shows the family's home");
    assert_eq!(screen, ScreenId::Library(key("stories")));
    assert_eq!(tiles[5].label, "Family");
    assert_eq!(tiles[4].label, "So What");
    assert_eq!(
        owner(&outputs),
        badge("another profile", OwnerMark::Emoji("👤".into()))
    );
    assert!(
        !format!("{tiles:?}").contains("Dad"),
        "no tile names the private profile: {tiles:?}"
    );

    // A private profile with a time of its own returns after it.
    let mut core = start(dad().returning_after(600));
    core.step(switch("dad"));
    core.step(Input::TimePassed { millis: 599_999 });
    assert_eq!(active(&core), key("dad"));
    core.step(Input::TimePassed { millis: 1 });
    assert_eq!(active(&core), key("family"));
}

/// A change of the configuration keeps a private profile active as the change has it while it is a private profile of
/// the household's, and goes back to the default when it is gone or no longer private, as no station offers it.
#[test]
fn a_change_keeps_a_private_profile_active_while_the_household_has_it() {
    let changed = |core: &mut Core, dad: Option<Profile>| {
        let mut setup = setup(dad.clone().unwrap_or_else(self::dad));
        if dad.is_none() {
            setup.profiles.remove(&key("dad"));
        }
        core.step(Input::SetupChanged {
            setup: Box::new(setup),
        })
    };
    let mut core = start(dad());
    core.step(switch("dad"));

    let renamed = Profile::new(key("dad"), "Papa", key("music")).kept_private();
    let outputs = changed(&mut core, Some(renamed));
    assert!(
        !events(&outputs)
            .iter()
            .any(|event| matches!(event, Event::ProfileSwitched { .. })),
        "{outputs:?}"
    );
    assert_eq!(core.active_profile(&key("home")).unwrap().name, "Papa");

    let public = Profile::new(key("dad"), "Dad", key("music"));
    let outputs = changed(&mut core, Some(public));
    assert!(
        events(&outputs).contains(&&Event::ProfileSwitched {
            station: key("home"),
            profile: key("family"),
            from: key("dad"),
            why: Switch::Unselectable,
        }),
        "{outputs:?}"
    );

    core.step(switch("dad"));
    changed(&mut core, None);
    assert_eq!(active(&core), key("family"));
}

/// A household with the family and Mia on its station, and Dad as `dad` writes him.
fn household(dad: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "family",
            "selectable-profiles": ["family", "mia"]
        } },
        "profiles": {
            "family": { "name": "Family", "home": "home" },
            "mia": { "name": "Mia", "home": "home" },
            "dad": dad
        },
        "screens": { "home": { "name": "Home", "placements": {
            "who": { "order": 1, "widget": "active-profile" }
        } } }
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

/// `visibility: private` makes a profile private, which returns after half an hour unless it says another time, and
/// `allow-switch-back-on-device` lets the devices switch away from it.
#[test]
fn a_private_profile_is_read_with_its_return_and_its_switch_back() {
    let config = validated(household(json!({
        "name": "Dad", "home": "home", "visibility": "private"
    })));
    let dad = &config.profiles[&key("dad")];
    assert!(dad.private && !dad.switch_back);
    assert_eq!(dad.returns_after(), Some(PRIVATE_RETURN_AFTER));
    assert!(!config.profiles[&key("mia")].private);

    let config = validated(household(json!({
        "name": "Dad", "home": "home", "visibility": "private",
        "return": { "after-inactivity": "10m" },
        "allow-switch-back-on-device": true
    })));
    let dad = &config.profiles[&key("dad")];
    assert!(dad.switch_back);
    assert_eq!(dad.returns_after(), Some(600));
}

/// A private profile always returns, and only a private profile keeps the devices from switching away from it.
#[test]
fn a_private_profile_cannot_stay_and_a_public_one_takes_no_switch_back() {
    assert_eq!(
        problems(household(json!({
            "name": "Dad", "home": "home", "visibility": "private",
            "return": { "after-inactivity": "1h", "stay-while-own-session-plays": true }
        }))),
        [(
            "profiles.dad.return.stay-while-own-session-plays".to_owned(),
            "a private profile always goes back to the station's default, also while its own session plays"
                .to_owned()
        )]
    );
    let problems = problems(household(json!({
        "name": "Dad", "home": "home", "allow-switch-back-on-device": true
    })));
    assert_eq!(
        (problems.iter().map(|(at, _)| at.as_str())).collect::<Vec<_>>(),
        ["profiles.dad.allow-switch-back-on-device"]
    );
}

/// No profile is keyed `private`, the word that answers and devices say in place of a private profile they do not name,
/// or `private-2` and the like, which they say for a second one where an answer lists several under their keys: it
/// would read as that profile. A pack's profile of that name has another key, and `private-eye` is a key as others.
#[test]
fn no_profile_is_keyed_as_a_private_one_is_said() {
    for keyed in ["private", "private-2", "private-17"] {
        let mut document = household(json!({ "name": "Dad", "home": "home" }));
        document["profiles"][keyed] = json!({ "name": "Private", "home": "home" });
        assert_eq!(
            problems(document),
            [(
                format!("profiles.{keyed}"),
                format!(
                    "the key '{keyed}' is what answers and devices say in place of a private profile they do not \
                     name, as are 'private' and 'private-' with a number, so no profile is keyed so"
                )
            )]
        );
    }
    let mut document = household(json!({ "name": "Dad", "home": "home" }));
    document["profiles"]["private-eye"] = json!({ "name": "Eye", "home": "home" });
    assert!(
        validated(document)
            .profiles
            .contains_key(&key("private-eye"))
    );
    let mut document = household(json!({ "name": "Dad", "home": "home" }));
    document["profiles"]["toys/private"] = json!({ "name": "Private", "home": "home" });
    assert!(
        validated(document)
            .profiles
            .contains_key(&key("toys/private"))
    );
}

/// A private profile takes no PIN, which a device would ask for when it switches to the profile: none does.
#[test]
fn a_private_profile_takes_no_pin() {
    assert_eq!(
        problems(household(json!({
            "name": "Dad", "home": "home", "visibility": "private",
            "switch": { "pin": "required" }
        }))),
        [(
            "profiles.dad.switch.pin".to_owned(),
            "a private profile asks for no PIN: no device switches to it, and only a client of the API with the \
             grant makes it active"
                .to_owned()
        )]
    );
    let public = validated(household(json!({
        "name": "Dad", "home": "home", "switch": { "pin": "required" }
    })));
    assert!(public.profiles[&key("dad")].pin);
}

/// A private profile is refused where it would be offered on a station or made active by a device, a scene or a rule
/// (F-PRF-3).
#[test]
fn a_private_profile_is_refused_where_a_station_a_device_or_a_rule_would_make_it_active() {
    let private = json!({ "name": "Dad", "home": "home", "visibility": "private" });
    let only_api =
        "the profile 'dad' is private: only a client of the API with the grant makes it active";
    let at = |document: Json, expected: &[(&str, &str)]| {
        let found = problems(document);
        let expected: Vec<(String, String)> = (expected.iter())
            .map(|(at, message)| ((*at).to_owned(), (*message).to_owned()))
            .collect();
        assert_eq!(found, expected);
    };

    let mut offered = household(private.clone());
    offered["stations"]["hall"]["selectable-profiles"] = json!(["family", "dad"]);
    at(
        offered,
        &[(
            "stations.hall.selectable-profiles.1",
            "the profile 'dad' is private, and no station offers it",
        )],
    );

    // A private default is said once, where the default is written.
    let mut default = household(private.clone());
    default["stations"]["hall"] = json!({ "output": "speaker/one", "default-profile": "dad" });
    at(
        default,
        &[(
            "stations.hall.default-profile",
            "the profile 'dad' is private, and no station offers it",
        )],
    );

    let mut keyed = household(private.clone());
    keyed["screens"]["home"]["placements"]["to-dad"] =
        json!({ "order": 2, "action": "profile.switch", "with": { "profile": "dad" } });
    at(
        keyed,
        &[("screens.home.placements.to-dad.with.profile", only_api)],
    );

    let mut gesture = household(private.clone());
    gesture["screens"]["home"]["placements"]["who"]["gestures"] = json!({
        "double-press": { "action": "profile.switch", "with": { "profile": "dad" } }
    });
    let found = problems(gesture);
    assert!(
        (found.iter()).any(|(at, message)| at.ends_with("with.profile") && message == only_api),
        "{found:?}"
    );

    let mut scene = household(private.clone());
    scene["scenes"] = json!({ "evening": { "steps": [
        { "do": "profile.switch", "with": { "profile": "dad" } }
    ] } });
    let found = problems(scene);
    assert!(
        (found.iter())
            .any(|(at, message)| at.starts_with("scenes.evening.") && message == only_api),
        "{found:?}"
    );

    let mut rule = household(private);
    rule["rules"] = json!({ "evening": {
        "scope": "household",
        "when": { "time": "20:00" },
        "then": [ { "do": "profile.switch", "with": { "profile": "dad" } } ]
    } });
    at(rule, &[("rules.evening.then.0.with.profile", only_api)]);
}
