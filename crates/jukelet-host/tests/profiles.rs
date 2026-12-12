//! The station's active profile through the API (ADR 0013; F-PRF-2, F-PRF-5, F-PRF-7, F-PRF-9): a client reads it,
//! switches it, and follows it on the stream; the surfaces go to the new profile's home.

mod common;

use common::*;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::station::{Named, Profile, Profiles, SwitchProfile};
use jukelet_api::stream::Event;
use jukelet_api::surface::{Gesture, Press, Screen};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Caller, Role};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use std::collections::BTreeSet;
use std::time::Duration;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The household of the other tests, with Mia, whose home shows the active profile, selectable on its station with a key
/// on the stories, and left for the family after two minutes alone.
fn document() -> String {
    let profiles = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  \
           mia: { name: Mia, home: mia, icon: { emoji: \"🦄\" }, return: { after-inactivity: 2m } }\n  \
           leo: { name: Leo, home: stories }\n",
        1,
    );
    let station = profiles.replacen(
        "    default-profile: family\n",
        "    default-profile: family\n    selectable-profiles: [family, mia]\n",
        1,
    );
    let key = station.replacen(
        "      gone: {",
        "      to-mia: { order: 50, action: profile.switch, with: { profile: mia } }\n      gone: {",
        1,
    );
    format!(
        "{key}  mia:\n    name: Mia\n    placements:\n      who: {{ order: 10, widget: active-profile }}\n"
    )
}

fn named(key_text: &str, name: &str) -> Named {
    Named {
        key: key(key_text),
        name: name.into(),
    }
}

fn profiles(active: Named) -> Profiles {
    Profiles {
        station: key("demo"),
        active,
        default: key("family"),
        selectable: vec![named("family", "Rodzina"), named("mia", "Mia")],
    }
}

fn switch(profile: &str) -> SwitchProfile {
    SwitchProfile {
        station: key("demo"),
        profile: key(profile),
    }
}

fn query() -> Profile {
    Profile {
        station: key("demo"),
    }
}

fn shown_screen(home: &Household) -> ConfigKey {
    home.node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap()
        .screen
        .library()
        .expect("a library screen")
        .clone()
}

#[test]
fn a_station_starts_with_its_default_profile() {
    let home = household(&document());

    assert_eq!(
        home.node
            .station_profile(&Caller::local(), &query())
            .unwrap(),
        profiles(named("family", "Rodzina"))
    );
    assert_eq!(
        home.node.overview(&Caller::local()).unwrap().stations,
        [key("demo")]
    );
}

#[test]
fn a_switch_takes_the_surfaces_to_the_new_home_and_is_followed_on_the_stream() {
    let mut home = household(&document());
    home.node.take_changes();

    home.node
        .switch_profile(&Caller::local(), &switch("mia"))
        .unwrap();

    assert_eq!(
        home.node
            .station_profile(&Caller::local(), &query())
            .unwrap(),
        profiles(named("mia", "Mia"))
    );
    assert_eq!(shown_screen(&home), key("mia"));
    let screen = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    assert_eq!(screen.keys[0].text, "profile, Mia");
    let changes = home.node.take_changes();
    assert!(
        changes.contains(&Event::ProfileChanged {
            profiles: profiles(named("mia", "Mia")),
        }),
        "{changes:?}"
    );
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, Event::SurfaceChanged { .. })),
        "{changes:?}"
    );
    assert!(
        (home.node.take_log().iter()).any(|line| line.contains("as the profile 'mia'")),
        "a switch is logged"
    );

    // The active profile again: nothing changes and nothing is said.
    home.node
        .switch_profile(&Caller::local(), &switch("mia"))
        .unwrap();
    assert_eq!(home.node.take_changes(), []);
}

#[test]
fn a_profile_that_cannot_be_chosen_and_a_station_that_is_not_there_are_refused() {
    let mut home = household(&document());

    let error = home
        .node
        .switch_profile(&Caller::local(), &switch("leo"))
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("not-selectable"))
    );
    let error = home
        .node
        .switch_profile(&Caller::local(), &switch("nobody"))
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("not-selectable"));
    assert_eq!(shown_screen(&home), key("stories"));

    let elsewhere = SwitchProfile {
        station: key("kitchen"),
        profile: key("mia"),
    };
    let error = home
        .node
        .switch_profile(&Caller::local(), &elsewhere)
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-station"))
    );
    let error = home
        .node
        .station_profile(
            &Caller::local(),
            &Profile {
                station: key("kitchen"),
            },
        )
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("no-such-station"));
}

/// A private profile, which the station does not offer, is made active only by a caller permitted to activate it
/// (F-PRF-3): a member its own, and whoever uses the API on this machine any. A caller that may not see it is answered
/// as for a key that is no profile (threat model 4.8).
#[test]
fn only_a_caller_permitted_to_activate_a_private_profile_makes_it_active() {
    let private = document().replacen(
        "  leo: { name: Leo, home: stories }\n",
        "  leo: { name: Leo, home: stories }\n  dad: { name: Dad, home: mia, visibility: private }\n",
        1,
    );
    let mut home = household(&private);
    let member = |own: &[&str]| {
        Caller::user(
            "someone",
            Role::Member,
            None,
            own.iter().map(|profile| key(profile)).collect(),
            BTreeSet::new(),
        )
        .unwrap()
    };

    let refused = |home: &mut Household, caller: &Caller, profile: &str| {
        let error = (home.node.switch_profile(caller, &switch(profile))).unwrap_err();
        let message = error.message.replace(&format!("'{profile}'"), "'…'");
        (error.kind, error.reason, message)
    };
    for caller in [member(&[]), member(&["leo"])] {
        let hidden = refused(&mut home, &caller, "dad");
        assert_eq!(hidden, refused(&mut home, &caller, "no-such-one"));
        assert_eq!(
            (hidden.0, hidden.1.as_deref()),
            (ErrorKind::Validation, Some("not-selectable"))
        );
        assert_eq!(shown_screen(&home), key("stories"));
    }
    // A member that may view its history knows of it, and is told why.
    let viewer = Caller::user(
        "someone",
        Role::Member,
        None,
        BTreeSet::new(),
        BTreeSet::from([key("dad")]),
    )
    .unwrap();
    let (kind, reason, _) = refused(&mut home, &viewer, "dad");
    assert_eq!(
        (kind, reason.as_deref()),
        (ErrorKind::Permission, Some("not-permitted"))
    );
    assert_eq!(shown_screen(&home), key("stories"));

    home.node
        .switch_profile(&member(&["dad"]), &switch("dad"))
        .unwrap();
    assert_eq!(shown_screen(&home), key("mia"));
    let profiles = home
        .node
        .station_profile(&Caller::local(), &query())
        .unwrap();
    assert_eq!(
        (profiles.active, profiles.selectable.len()),
        (named("dad", "Dad"), 2)
    );

    home.node
        .switch_profile(&Caller::local(), &switch("family"))
        .unwrap();
    home.node
        .switch_profile(&Caller::local(), &switch("dad"))
        .unwrap();
    assert_eq!(shown_screen(&home), key("mia"));
}

/// No call tells a caller that a key is a private profile it may not see (threat model 4.8): each answers it exactly as
/// a key that is no profile, while the profile's owner gets past it.
#[test]
fn no_call_tells_a_caller_that_a_key_is_a_private_profile_it_may_not_see() {
    let private = document().replacen(
        "  leo: { name: Leo, home: stories }\n",
        "  leo: { name: Leo, home: stories }\n  dad: { name: Dad, home: mia, visibility: private }\n",
        1,
    );
    let mut home = household(&private);
    let member = |own: &[&str]| {
        let own = own.iter().map(|profile| key(profile)).collect();
        Caller::user("someone", Role::Member, None, own, BTreeSet::new()).unwrap()
    };
    let item = "itm_01hq3v8k2m9x7c4t6b5n0d1f2g";
    let answers = |home: &mut Household, caller: &Caller, profile: &str| {
        fn input<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
            serde_json::from_value(value).unwrap()
        }
        let node = &mut home.node;
        let said = |answer: Result<(), Error>| match answer {
            Ok(()) => None,
            Err(error) => Some((
                error.kind,
                error.reason.unwrap_or_default(),
                error.message.replace(&format!("'{profile}'"), "'…'"),
            )),
        };
        let with = |more: serde_json::Value| {
            let mut value = serde_json::json!({ "profile": profile });
            value
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            value
        };
        let finished = serde_json::json!({ "item": item });
        let series = serde_json::json!({ "series": "sam" });
        [
            said(node.finish_progress(caller, &input(with(finished)))),
            said(node.step_back_series(caller, &input(with(series.clone())))),
            said(node.restart_series(caller, &input(with(series)))),
            said(node.reset_counter(
                caller,
                &input(with(serde_json::json!({ "counter": "plays" }))),
            )),
            said(
                node.explain(
                    caller,
                    &input(with(serde_json::json!({ "behaviour": "core.next" }))),
                )
                .map(drop),
            ),
            said(
                node.favourites(caller, &input(with(serde_json::json!({}))))
                    .map(drop),
            ),
            said(node.set_favourite(
                caller,
                &input(with(serde_json::json!({ "item": item, "favourite": true }))),
            )),
            said(
                node.explain_rules(caller, &input(with(serde_json::json!({}))))
                    .map(drop),
            ),
            said(node.switch_profile(caller, &switch(profile))),
        ]
    };

    for caller in [member(&[]), member(&["leo"])] {
        let hidden = answers(&mut home, &caller, "dad");
        assert_eq!(hidden, answers(&mut home, &caller, "no-such-one"));
        assert!(hidden.iter().all(Option::is_some), "{hidden:#?}");
    }
    // Its owner knows of it: the behaviour explained for it, and the station switched to it.
    let owned = answers(&mut home, &member(&["dad"]), "dad");
    assert_eq!(
        (owned[4].as_ref(), owned[8].as_ref()),
        (None, None),
        "{owned:#?}"
    );
}

#[test]
fn a_change_that_takes_the_active_profile_away_goes_back_to_the_default() {
    let plugins = Simulators::default();
    let config = parse(&document(), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.switch_profile(&Caller::local(), &switch("mia"))
        .unwrap();
    node.take_changes();

    let without = document().replacen("[family, mia]", "[family]", 1);
    node.apply(&parse(&without, "home.yaml").unwrap(), &plugins)
        .unwrap();

    let only_family = Profiles {
        selectable: vec![named("family", "Rodzina")],
        ..profiles(named("family", "Rodzina"))
    };
    assert_eq!(
        node.station_profile(&Caller::local(), &query()).unwrap(),
        only_family
    );
    assert!(node.take_changes().contains(&Event::ProfileChanged {
        profiles: only_family
    }));
}

#[test]
fn a_key_of_a_profile_switches_and_the_station_returns_when_left_alone() {
    let mut home = household(&document());
    let keys = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap()
        .keys;
    let to_mia = keys
        .iter()
        .position(|key| key.text == "Mia")
        .expect("a key shows Mia");

    home.node
        .press(
            &Caller::local(),
            &Press {
                surface: key("deck"),
                key: to_mia as u32,
                gesture: Gesture::Press,
            },
        )
        .unwrap();
    assert_eq!(shown_screen(&home), key("mia"));
    home.node.take_log();

    // A minute and a half alone is not enough; two minutes are.
    home.node.advance(Duration::from_secs(90));
    assert_eq!(shown_screen(&home), key("mia"));
    home.node.advance(Duration::from_secs(30));

    assert_eq!(shown_screen(&home), key("stories"));
    assert_eq!(
        home.node
            .station_profile(&Caller::local(), &query())
            .unwrap()
            .active,
        named("family", "Rodzina")
    );
    assert!(
        (home.node.take_log().iter())
            .any(|line| line.contains("because nobody touched the station")),
        "a return is logged"
    );
}

/// `switch: { pin: required }` marks a profile that a device switches to only with its PIN (F-PRF-4, D26); the PIN is
/// not written in the configuration.
#[test]
fn a_profile_that_asks_for_a_pin_is_read_and_nothing_else_is_taken() {
    let with = |switch: &str| {
        document().replacen(
            "return: { after-inactivity: 2m } }",
            &format!("return: {{ after-inactivity: 2m }}, switch: {switch} }}"),
            1,
        )
    };
    let config = parse(&with("{ pin: required }"), "home.yaml").unwrap();
    let profiles = &config.stations[0].profiles;
    assert!(profiles.get(&key("mia")).unwrap().pin);
    assert!(!profiles.get(&key("family")).unwrap().pin);

    for wrong in [
        "{ pin: \"1234\" }",
        "{ pin: optional }",
        "{ card-replaces-pin: true }",
    ] {
        let refused = parse(&with(wrong), "home.yaml").unwrap_err();
        let said: Vec<String> = refused.iter().map(ToString::to_string).collect();
        assert!(
            said.iter().any(|line| line.contains("profiles.mia")),
            "{wrong}: {said:?}"
        );
    }
}

/// Presses the key of the deck that shows `text`, turning the pages of the screen to find it: the deck of these
/// tests has six keys, which the digits of a PIN do not fit on.
fn press_shown(home: &mut Household, text: &str) {
    let press = |home: &mut Household, at: usize| {
        home.node
            .press(
                &Caller::local(),
                &Press {
                    surface: key("deck"),
                    key: at as u32,
                    gesture: Gesture::Press,
                },
            )
            .unwrap();
    };
    for _ in 0..8 {
        let keys = home
            .node
            .screen(
                &Caller::local(),
                &Screen {
                    surface: key("deck"),
                },
            )
            .unwrap()
            .keys;
        let find = |wanted: &str| keys.iter().position(|key| key.text == wanted);
        if let Some(at) = find(text) {
            return press(home, at);
        }
        match find("➡").or_else(|| find("⬅")) {
            Some(turn) => press(home, turn),
            None => break,
        }
    }
    panic!("no page shows a key {text:?}");
}

fn shown_id(home: &Household) -> String {
    (home.node.screen(
        &Caller::local(),
        &Screen {
            surface: key("deck"),
        },
    ))
    .unwrap()
    .screen
    .to_string()
}

/// A device switches to a profile with a PIN only once the PIN kept in the node's identity data is entered on the
/// screen of its digits (F-PRF-4, F-PRF-10, S-09).
#[test]
fn a_device_switches_to_a_profile_with_a_pin_only_with_the_right_one() {
    let document = document().replacen(
        "return: { after-inactivity: 2m } }",
        "return: { after-inactivity: 2m }, switch: { pin: required } }",
        1,
    );
    let mut home = household(&document);
    let folder = std::env::temp_dir().join(format!("jukelet-pin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut identity = jukelet_host::identity::Identity::open(&folder).unwrap();
    identity.set_pin("mia", "2468").unwrap();
    home.node.use_identity(identity);
    home.node.take_log();

    press_shown(&mut home, "Mia");
    assert_eq!(shown_id(&home), "@pin/mia");
    for digit in ["1", "1", "1", "1"] {
        press_shown(&mut home, digit);
    }
    // The hash is checked on a thread of its own.
    home.node.wait_for_pins(Duration::from_secs(10));
    assert_eq!(shown_id(&home), "@pin/mia");
    assert_eq!(
        home.node
            .station_profile(&Caller::local(), &query())
            .unwrap()
            .active,
        named("family", "Rodzina")
    );
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("a wrong PIN for the profile 'mia'")),
        "{log:?}"
    );

    for digit in ["2", "4", "6", "8"] {
        press_shown(&mut home, digit);
    }
    home.node.wait_for_pins(Duration::from_secs(10));
    assert_eq!(shown_id(&home), "mia");
    assert_eq!(
        home.node
            .station_profile(&Caller::local(), &query())
            .unwrap()
            .active,
        named("mia", "Mia")
    );
    let _ = std::fs::remove_dir_all(&folder);

    // A node whose identity data has no PIN for her says so.
    let mut home = household(&document);
    let empty = std::env::temp_dir().join(format!("jukelet-no-pin-{}", std::process::id()));
    home.node
        .use_identity(jukelet_host::identity::Identity::open(&empty).unwrap());
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("the profile 'mia' asks for a PIN and has none")),
        "{log:?}"
    );
    // Digits for her leave the screen with the reason, and count for nothing (found by the review of A3).
    press_shown(&mut home, "Mia");
    for digit in ["1", "2", "3", "4"] {
        press_shown(&mut home, digit);
    }
    assert_eq!(shown_id(&home), "stories");
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("a PIN for the profile 'mia' was entered, and none is set")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("wrong PIN")),
        "{log:?}"
    );

    // A node without identity data says that it keeps no PIN.
    let mut home = household(&document);
    press_shown(&mut home, "Mia");
    for digit in ["1", "2", "3", "4"] {
        press_shown(&mut home, digit);
    }
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("runs without a state folder")),
        "{log:?}"
    );
}

/// The station's lockout after wrong PINs, and the key that opens the switcher, as written (row A3).
#[test]
fn the_lockout_and_the_switcher_key_are_read() {
    use jukelet_core::profile::Lockout;
    use jukelet_domain::screen::{Action, Target};
    let with = |lockout: &str| {
        document()
            .replacen(
                "    selectable-profiles: [family, mia]\n",
                &format!("    selectable-profiles: [family, mia]\n    pin-lockout: {lockout}\n"),
                1,
            )
            .replacen(
                "      gone: {",
                "      who: { order: 60, action: profile.switcher }\n      gone: {",
                1,
            )
    };
    let config = parse(&with("{ failures: 2, for: 1m }"), "home.yaml").unwrap();
    assert_eq!(
        config.stations[0].profiles.lockout(),
        Lockout {
            failures: 2,
            seconds: 60
        }
    );
    let stories = &config.screens[&key("stories")];
    assert!(
        (stories.placements().iter())
            .any(|placement| placement.target == Some(Target::Action(Action::Switcher)))
    );
    // Without it, three wrong PINs lock for five minutes.
    let config = parse(&document(), "home.yaml").unwrap();
    assert_eq!(config.stations[0].profiles.lockout(), Lockout::default());

    for (wrong, at) in [
        ("{ failures: 0, for: 1m }", "pin-lockout.failures"),
        ("{ failures: 21, for: 1m }", "pin-lockout.failures"),
        ("{ failures: 3, for: soon }", "pin-lockout.for"),
    ] {
        let said: Vec<String> = parse(&with(wrong), "home.yaml")
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(
            said.iter().any(|line| line.contains(at)),
            "{wrong}: {said:?}"
        );
    }
}

/// Wrong PINs, the lock they set and a press refused while it holds are journaled with the time, and
/// `station.blocked` gives them, oldest first and after a position (S-09, D31).
#[test]
fn the_blocked_interactions_are_journaled_and_given() {
    use jukelet_api::station::{Blocked, Blocking};
    let document = document()
        .replacen(
            "return: { after-inactivity: 2m } }",
            "return: { after-inactivity: 2m }, switch: { pin: required } }",
            1,
        )
        .replacen(
            "    selectable-profiles: [family, mia]\n",
            "    selectable-profiles: [family, mia]\n    pin-lockout: { failures: 2, for: 1m }\n",
            1,
        );
    let mut home = household(&document);
    let folder = std::env::temp_dir().join(format!("jukelet-blocked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut identity = jukelet_host::identity::Identity::open(&folder).unwrap();
    identity.set_pin("mia", "2468").unwrap();
    home.node.use_identity(identity);
    let blocked = |home: &mut Household, after: Option<u64>| {
        (home.node)
            .station_blocked(
                &Caller::local(),
                &Blocked {
                    station: key("demo"),
                    after,
                },
            )
            .unwrap()
            .blocked
    };
    assert!(blocked(&mut home, None).is_empty());

    press_shown(&mut home, "Mia");
    for pin in ["1111", "3333"] {
        for digit in pin.split("").filter(|digit| !digit.is_empty()) {
            press_shown(&mut home, digit);
        }
        home.node.wait_for_pins(Duration::from_secs(10));
    }
    // Locked: a press on her key is refused, and journaled once however often it is pressed.
    assert_eq!(shown_id(&home), "stories");
    press_shown(&mut home, "Mia");
    press_shown(&mut home, "Mia, cannot be played");

    let all = blocked(&mut home, None);
    let what: Vec<&Blocking> = all.iter().map(|interaction| &interaction.what).collect();
    let deck = Some("deck".to_owned());
    assert_eq!(
        what,
        [
            &Blocking::WrongPin {
                profile: key("mia"),
                surface: deck.clone(),
                failures: 1
            },
            &Blocking::WrongPin {
                profile: key("mia"),
                surface: deck.clone(),
                failures: 2
            },
            &Blocking::Locked { seconds: 60 },
            &Blocking::Refused {
                profile: key("mia"),
                surface: deck
            },
        ]
    );
    let positions: Vec<u64> = all.iter().map(|interaction| interaction.position).collect();
    assert_eq!(positions, [1, 2, 3, 4]);
    assert!(
        all.iter()
            .all(|interaction| interaction.at.len() == 20 && interaction.at.ends_with('Z')),
        "{all:?}"
    );
    assert_eq!(blocked(&mut home, Some(3)).len(), 1);
    assert!(blocked(&mut home, Some(4)).is_empty());
    let refused = home.node.station_blocked(
        &Caller::local(),
        &Blocked {
            station: key("elsewhere"),
            after: None,
        },
    );
    assert_eq!(refused.unwrap_err().kind, ErrorKind::Validation);

    // A lock kept from before a restart holds again, and is not journaled a second time.
    use jukelet_core::storage::{MemoryStore, Store, Write};
    let mut store = MemoryStore::default();
    store
        .apply(vec![Write::Put {
            collection: "pin".into(),
            key: "lockout/demo".into(),
            value: b"0:60000".to_vec(),
        }])
        .unwrap();
    let config = parse(&document, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None).unwrap();
    assert!(
        (node.take_log().iter()).any(|line| line.contains("lock the switching")),
        "the lock holds again"
    );
    let after = node.station_blocked(
        &Caller::local(),
        &Blocked {
            station: key("demo"),
            after: None,
        },
    );
    assert!(after.unwrap().blocked.is_empty());

    // A station renamed and named back takes its lock up again, which was journaled when it was set (found by the
    // review of A5).
    assert!(document.contains("stations:\n  demo:"));
    let away = document.replacen("stations:\n  demo:", "stations:\n  away:", 1);
    assert_eq!(
        node.apply(&parse(&away, "home.yaml").unwrap(), &plugins),
        Ok(true)
    );
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert!(
        (node.take_log().iter())
            .any(|line| line.contains("lock the switching of the station 'demo'")),
        "the lock holds again"
    );
    let after = node.station_blocked(
        &Caller::local(),
        &Blocked {
            station: key("demo"),
            after: None,
        },
    );
    assert!(
        after.unwrap().blocked.is_empty(),
        "and is not journaled again"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// As [`press_shown`], with the key going down and up on the deck, as a hand moves it.
fn move_shown(home: &mut Household, text: &str) {
    const COLUMNS: usize = 3;
    for _ in 0..8 {
        let keys = (home.node.screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        ))
        .unwrap()
        .keys;
        let find = |wanted: &str| keys.iter().position(|key| key.text == wanted);
        let at = match find(text) {
            Some(at) => at,
            None => find("➡")
                .or_else(|| find("⬅"))
                .expect("a key to turn the page"),
        };
        home.press((at / COLUMNS) as u8, (at % COLUMNS) as u8);
        if find(text).is_some() {
            return;
        }
    }
    panic!("no page shows a key {text:?}");
}

/// A PIN entered on the device is in no line of the log, at either level (NF-OBS-2): the digits are the labels of
/// the keys of its screen and the place of a key on the pad tells its digit, so the log says only that a key of a
/// PIN's screen was pressed, and what came of the PIN.
#[test]
fn a_pin_entered_on_the_device_is_in_no_line_of_the_log() {
    let document = document().replacen(
        "return: { after-inactivity: 2m } }",
        "return: { after-inactivity: 2m }, switch: { pin: required } }",
        1,
    );
    for detailed in [false, true] {
        let mut home = household(&document);
        let folder =
            std::env::temp_dir().join(format!("jukelet-pin-log-{}-{detailed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut identity = jukelet_host::identity::Identity::open(&folder).unwrap();
        identity.set_pin("mia", "2468").unwrap();
        home.node.use_identity(identity);
        home.node.log_in_detail(detailed);
        move_shown(&mut home, "Mia");
        assert_eq!(shown_id(&home), "@pin/mia");
        home.node.take_lines();
        for digit in ["2", "4", "6", "8"] {
            move_shown(&mut home, digit);
        }
        home.node.wait_for_pins(Duration::from_secs(10));
        assert_eq!(shown_id(&home), "mia");
        let lines = home.node.take_lines();
        let _ = std::fs::remove_dir_all(&folder);
        let pressed = (lines.iter()).filter(|line| {
            line.starts_with(
                "press on a key of a PIN's screen of the surface 'deck': a digit of a PIN",
            )
        });
        assert!(pressed.count() >= 4, "{lines:#?}");
        if detailed {
            let moved = (lines.iter())
                .filter(|line| *line == "a key of a PIN's screen of the surface 'deck' went down");
            assert!(moved.count() >= 4, "{lines:#?}");
        }
        for line in &lines {
            for digit in ['2', '4', '6', '8'] {
                assert!(!line.contains(&format!("'{digit}'")), "{line}");
            }
            assert!(
                !line.contains("key ") || line.contains("a key of a PIN's screen"),
                "{line}"
            );
        }
    }
}
