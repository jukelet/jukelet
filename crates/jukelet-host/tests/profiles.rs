//! The station's active profile through the API (ADR 0013; F-PRF-2, F-PRF-5, F-PRF-7, F-PRF-9): a client reads it,
//! switches it, and follows it on the stream; the surfaces go to the new profile's home.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::station::{Named, Profile, Profiles, SwitchProfile};
use jukelet_api::stream::Event;
use jukelet_api::surface::{Gesture, Press, Screen};
use jukelet_domain::id::ConfigKey;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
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
        .screen(&Screen {
            surface: key("deck"),
        })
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
        home.node.station_profile(&query()).unwrap(),
        profiles(named("family", "Rodzina"))
    );
    assert_eq!(home.node.overview().stations, [key("demo")]);
}

#[test]
fn a_switch_takes_the_surfaces_to_the_new_home_and_is_followed_on_the_stream() {
    let mut home = household(&document());
    home.node.take_changes();

    home.node.switch_profile(&switch("mia")).unwrap();

    assert_eq!(
        home.node.station_profile(&query()).unwrap(),
        profiles(named("mia", "Mia"))
    );
    assert_eq!(shown_screen(&home), key("mia"));
    let screen = home
        .node
        .screen(&Screen {
            surface: key("deck"),
        })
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
    home.node.switch_profile(&switch("mia")).unwrap();
    assert_eq!(home.node.take_changes(), []);
}

#[test]
fn a_profile_that_cannot_be_chosen_and_a_station_that_is_not_there_are_refused() {
    let mut home = household(&document());

    let error = home.node.switch_profile(&switch("leo")).unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("not-selectable"))
    );
    let error = home.node.switch_profile(&switch("nobody")).unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("not-selectable"));
    assert_eq!(shown_screen(&home), key("stories"));

    let elsewhere = SwitchProfile {
        station: key("kitchen"),
        profile: key("mia"),
    };
    let error = home.node.switch_profile(&elsewhere).unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-station"))
    );
    let error = home
        .node
        .station_profile(&Profile {
            station: key("kitchen"),
        })
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("no-such-station"));
}

#[test]
fn a_change_that_takes_the_active_profile_away_goes_back_to_the_default() {
    let plugins = Simulators::default();
    let config = parse(&document(), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.switch_profile(&switch("mia")).unwrap();
    node.take_changes();

    let without = document().replacen("[family, mia]", "[family]", 1);
    node.apply(&parse(&without, "home.yaml").unwrap(), &plugins)
        .unwrap();

    let only_family = Profiles {
        selectable: vec![named("family", "Rodzina")],
        ..profiles(named("family", "Rodzina"))
    };
    assert_eq!(node.station_profile(&query()).unwrap(), only_family);
    assert!(node.take_changes().contains(&Event::ProfileChanged {
        profiles: only_family
    }));
}

#[test]
fn a_key_of_a_profile_switches_and_the_station_returns_when_left_alone() {
    let mut home = household(&document());
    let keys = home
        .node
        .screen(&Screen {
            surface: key("deck"),
        })
        .unwrap()
        .keys;
    let to_mia = keys
        .iter()
        .position(|key| key.text == "Mia")
        .expect("a key shows Mia");

    home.node
        .press(&Press {
            surface: key("deck"),
            key: to_mia as u32,
            gesture: Gesture::Press,
        })
        .unwrap();
    assert_eq!(shown_screen(&home), key("mia"));
    home.node.take_log();

    // A minute and a half alone is not enough; two minutes are.
    home.node.advance(Duration::from_secs(90));
    assert_eq!(shown_screen(&home), key("mia"));
    home.node.advance(Duration::from_secs(30));

    assert_eq!(shown_screen(&home), key("stories"));
    assert_eq!(
        home.node.station_profile(&query()).unwrap().active,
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
    let profiles = &config.station.profiles;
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
