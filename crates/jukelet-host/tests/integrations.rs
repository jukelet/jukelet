//! What an integration is shown of a private profile and its session (F-PRF-3, NF-PRIV-1, C-04): `private` and how it
//! plays, in what it is handed and in what it asks, also once its station has left the profile, which does not stop
//! the session.

mod common;

use common::*;
use jukelet_api::Kind;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::playback::NowPlaying;
use jukelet_api::station::{Profile, SwitchProfile};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use serde_json::Value;
use std::time::Duration;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The household of the other tests, with a private profile, a mode, and a volume on the output.
fn document() -> String {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  secret: { name: Secret, home: stories, visibility: private }\n",
            1,
        )
        .replacen(
            "  browser: { plugin: simulated-output }\n",
            "  browser: { plugin: simulated-output, settings: { volume: true } }\n",
            1,
        );
    format!("{household}modes:\n  calm: {{ name: Calm }}\n")
}

/// A household whose station is in the private profile, whose session plays Fireman Sam on the output.
fn playing_in_private() -> Household {
    let mut home = household(&document());
    home.node.pump();
    let secret = SwitchProfile {
        station: key("demo"),
        profile: key("secret"),
    };
    home.node.switch_profile(&Caller::local(), &secret).unwrap();
    home.press(0, 0);
    home.tick();
    home.tick();
    assert_eq!(owner(&home).as_deref(), Some("secret"));
    home
}

/// The profile that owns what the output plays, as a client of the API on the node's machine is told.
fn owner(home: &Household) -> Option<String> {
    let query = NowPlaying {
        output: key("browser/tab"),
    };
    let playing = home.node.now_playing(&Caller::local(), &query).unwrap();
    (playing.now).and_then(|now| now.owner.map(|owner| owner.to_string()))
}

/// The station's active profile, as a client of the API on the node's machine is told.
fn active(home: &Household) -> String {
    let query = Profile {
        station: key("demo"),
    };
    let profiles = home.node.station_profile(&Caller::local(), &query).unwrap();
    profiles.active.key.to_string()
}

fn ask(home: &mut Household, kind: Kind, name: &str, input: &str) -> Result<Value, Error> {
    home.node
        .operate_for_integration(&key("bridge"), kind, name, input)
}

fn now_playing(home: &mut Household) -> Result<Value, Error> {
    ask(
        home,
        Kind::Query,
        "playback.now-playing",
        r#"{"output":"browser/tab"}"#,
    )
}

fn not_shown() -> Result<Value, Error> {
    Err(Error {
        kind: ErrorKind::Permission,
        message: "not shown to an integration now".into(),
        reason: Some("not-shown".into()),
    })
}

/// A private profile's session that plays on after a person switched the station back is not shown to an
/// integration, which the station's own profile is.
#[test]
fn a_private_session_is_not_shown_after_the_station_is_switched_back() {
    let mut home = playing_in_private();
    let family = SwitchProfile {
        station: key("demo"),
        profile: key("family"),
    };
    home.node.switch_profile(&Caller::local(), &family).unwrap();
    assert_eq!(active(&home), "family");
    assert_eq!(owner(&home).as_deref(), Some("secret"), "it plays on");

    assert_eq!(now_playing(&mut home), not_shown());
    let profiles = ask(
        &mut home,
        Kind::Query,
        "station.profile",
        r#"{"station":"demo"}"#,
    );
    assert_eq!(profiles.unwrap()["active"]["key"], "family");
}

/// A private profile's session that plays on after the station went back to its default by itself is not shown to
/// an integration either.
#[test]
fn a_private_session_is_not_shown_after_the_station_returns() {
    let mut home = playing_in_private();
    home.node.advance(Duration::from_secs(31 * 60));
    assert_eq!(active(&home), "family", "a private profile always returns");
    assert_eq!(owner(&home).as_deref(), Some("secret"), "it plays on");

    assert_eq!(now_playing(&mut home), not_shown());
}

/// An integration does not take a station out of a private profile: what plays would be left without its station's
/// profile, and the station's devices may not leave it either.
#[test]
fn an_integration_does_not_switch_a_station_out_of_a_private_profile() {
    let mut home = playing_in_private();
    let switched = ask(
        &mut home,
        Kind::Command,
        "station.switch-profile",
        r#"{"station":"demo","profile":"family"}"#,
    );
    assert_eq!(switched, not_shown());
    assert_eq!(active(&home), "secret");
    assert_eq!(now_playing(&mut home), not_shown());
}

/// The household of the other tests with the integration `bridge`.
fn bridged() -> String {
    format!(
        "{}integrations:\n  bridge: {{ plugin: simulated-integration }}\n",
        document()
    )
}

/// The events the integration was handed since this was last asked, as JSON.
fn handed(home: &Household) -> Vec<Value> {
    let integration = home.plugins.integration.borrow();
    let integration = integration.as_ref().expect("the node made the integration");
    let handed = integration.borrow_mut().take_changes();
    (handed.iter())
        .map(|event| serde_json::from_str(event).unwrap())
        .collect()
}

/// The last event of this kind among `events`.
fn last<'a>(events: &'a [Value], kind: &str) -> Option<&'a Value> {
    events.iter().rev().find(|event| event["event"] == kind)
}

/// The kinds of event the API's stream has, as its AsyncAPI document lists them.
fn kinds() -> Vec<String> {
    let document = jukelet_api::document::asyncapi();
    let kinds = document["components"]["schemas"]["Event"]["oneOf"]
        .as_array()
        .unwrap();
    (kinds.iter())
        .map(|kind| {
            kind["properties"]["event"]["const"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// What a private session or its profile would be known by, which an event handed to an integration must not have:
/// the profile's key and name, the item, its title and the address it is played from.
fn names_the_private_session(event: &Value, item: &str) -> Option<String> {
    let text = event.to_string();
    (["secret", "Secret", "Wielki pożar", "sam-1.mp3", item].into_iter())
        .find(|name| text.contains(name))
        .map(String::from)
}

/// A press of the integration's on the deck's key `key`.
fn press(home: &mut Household, key: u32) -> Result<Value, Error> {
    let input = format!(r#"{{"surface":"deck","key":{key}}}"#);
    ask(home, Kind::Command, "surface.press", &input)
}

/// An integration is handed `private` in place of a private profile, its session's item, title and owner, and the
/// screen of its station's surface, from the event that says that the profile became active to the one that says
/// that its session ended, which comes after the station returned; how the session plays it is handed, and so are the
/// output's volume, heard in the room, and the station's mode, which is the station's. Every kind of event the stream
/// has is among them.
#[test]
fn an_integration_is_shown_that_someone_listens_and_not_who() {
    let mut home = household(&bridged());
    home.node.pump();
    let public = handed(&home);
    let screen = last(&public, "surface-changed").expect("the state of the surface");
    assert_eq!(screen["screen"]["name"], "Stories");
    let public_screen = screen.clone();
    assert_eq!(
        last(&public, "profile-changed").unwrap()["profiles"]["active"]["key"],
        "family"
    );

    let secret = SwitchProfile {
        station: key("demo"),
        profile: key("secret"),
    };
    home.node.switch_profile(&Caller::local(), &secret).unwrap();
    home.node.pump();
    let mut private = handed(&home);
    let switched = last(&private, "profile-changed").expect("the switch is handed");
    assert_eq!(
        switched["profiles"]["active"],
        serde_json::json!({ "key": "private", "name": "private" })
    );
    let screen = last(&private, "surface-changed").expect("the surface is handed");
    assert_eq!(screen["screen"]["screen"], "private");
    assert_eq!(screen["screen"]["name"], "private");
    let keys = screen["screen"]["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 6, "a key for each of the deck's");
    assert!(
        keys.iter()
            .all(|key| key["tile"] == "" && key["label"] == "" && key["live"] == "idle"),
        "{keys:?}"
    );

    home.press(0, 0);
    home.tick();
    home.tick();
    assert_eq!(owner(&home).as_deref(), Some("secret"));
    let item = {
        let query = NowPlaying {
            output: key("browser/tab"),
        };
        let playing = home.node.now_playing(&Caller::local(), &query).unwrap();
        playing.now.unwrap().item.to_string()
    };
    let playing = handed(&home);
    let states: Vec<&Value> = (playing.iter())
        .filter(|event| event["event"] == "playback-changed")
        .map(|event| &event["playing"]["now"]["state"])
        .collect();
    assert_eq!(
        states.last().copied(),
        Some(&Value::from("playing")),
        "{playing:?}"
    );
    let now = &last(&playing, "playback-changed").unwrap()["playing"]["now"];
    assert_eq!(
        *now,
        serde_json::json!({
            "item": "itm_00000000000000000000000000",
            "title": "private",
            "state": "playing",
            "owner": "private",
        })
    );
    private.extend(playing);

    // The volume and the mode, as they are.
    let volume = jukelet_api::playback::SetVolume {
        output: key("browser/tab"),
        percent: 20,
    };
    home.node
        .set_output_volume(&Caller::local(), &volume)
        .unwrap();
    let calm = jukelet_api::station::StartMode {
        station: key("demo"),
        mode: key("calm"),
        until: None,
        lasting: None,
    };
    home.node.start_mode(&Caller::local(), &calm).unwrap();
    home.tick();
    let changed = handed(&home);
    let playing = last(&changed, "playback-changed").expect("the volume is handed");
    assert_eq!(playing["playing"]["volume"], 20, "{changed:?}");
    assert_eq!(playing["playing"]["now"]["owner"], "private");
    let mode = last(&changed, "mode-changed").expect("the mode is handed");
    assert_eq!(mode["modes"]["active"]["key"], "calm");
    private.extend(changed);

    // The station returns to its default by itself; the session plays on, and is still not shown.
    home.node.advance(Duration::from_secs(31 * 60));
    home.node.pump();
    assert_eq!(active(&home), "family");
    let returned = handed(&home);
    let profiles = last(&returned, "profile-changed").expect("the return is handed");
    assert_eq!(profiles["profiles"]["active"]["key"], "family");
    assert!(
        last(&returned, "surface-changed")
            .is_none_or(|screen| screen["screen"]["name"] == "private"),
        "the surface shows what plays, which is not shown: {returned:?}"
    );
    assert!(
        last(&returned, "playback-changed").is_none(),
        "{returned:?}"
    );
    private.extend(returned);

    for event in &private {
        assert_eq!(names_the_private_session(event, &item), None, "{event}");
    }
    let mut handed_kinds: Vec<String> = (private.iter())
        .map(|event| event["event"].as_str().unwrap().to_owned())
        .collect();
    handed_kinds.sort();
    handed_kinds.dedup();
    let mut all = kinds();
    all.sort();
    assert_eq!(
        handed_kinds, all,
        "every kind of event has its rule, and is handed here"
    );

    // Once the session is over, the station is shown again.
    let stop = jukelet_api::playback::Stop {
        output: key("browser/tab"),
    };
    home.node.stop(&Caller::local(), &stop).unwrap();
    home.tick();
    let after = handed(&home);
    let playback = last(&after, "playback-changed").expect("the end is handed");
    assert_eq!(playback["playing"]["now"], Value::Null);
    // The public screen places the story the private session played, and shows it as it did before the switch; no
    // other event names the session.
    assert!(
        last(&after, "surface-changed").is_some(),
        "the surface is shown again"
    );
    for event in &after {
        match event["event"] == "surface-changed" {
            true => assert_eq!(*event, public_screen, "the public screen"),
            false => assert_eq!(names_the_private_session(event, &item), None, "{event}"),
        }
    }
}

/// What changes in a private profile's session and is not shown hands an integration nothing: it learns no more from
/// how many events it is handed than from what they say.
#[test]
fn an_integration_is_handed_nothing_of_what_it_is_not_shown() {
    let mut home = household(&bridged());
    home.node.pump();
    let secret = SwitchProfile {
        station: key("demo"),
        profile: key("secret"),
    };
    home.node.switch_profile(&Caller::local(), &secret).unwrap();
    home.press(0, 0);
    home.tick();
    home.tick();
    handed(&home);

    // A press on the key of an item its source does not have changes the deck, which the integration is not shown.
    home.press(1, 0);
    home.tick();
    assert_eq!(handed(&home), Vec::<Value>::new());
}

/// An integration made while a private profile's session plays starts from `private` too.
#[test]
fn an_integration_made_in_private_starts_from_private() {
    let mut home = playing_in_private();
    let item = {
        let query = NowPlaying {
            output: key("browser/tab"),
        };
        let playing = home.node.now_playing(&Caller::local(), &query).unwrap();
        playing.now.unwrap().item.to_string()
    };
    let config = jukelet_host::config::parse(&bridged(), "home.yaml").unwrap();
    home.node.apply(&config, &home.plugins).unwrap();
    home.node.pump();
    let first = handed(&home);
    let mut first_kinds: Vec<&str> = (first.iter())
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    first_kinds.sort();
    assert_eq!(
        first_kinds,
        [
            "mode-changed",
            "playback-changed",
            "profile-changed",
            "surface-changed"
        ]
    );
    for event in &first {
        assert_eq!(names_the_private_session(event, &item), None, "{event}");
    }
    let now = &last(&first, "playback-changed").unwrap()["playing"]["now"];
    assert_eq!(now["state"], "playing");
    assert_eq!(now["owner"], "private");
}

/// An integration does not press the keys of a surface it is not shown: a press while the station listens as a
/// private profile would act for that profile, and one while its session plays on would press keys the integration
/// cannot see.
#[test]
fn an_integration_does_not_press_a_surface_it_is_not_shown() {
    let mut home = playing_in_private();
    assert_eq!(press(&mut home, 1), not_shown());
    home.node.advance(Duration::from_secs(31 * 60));
    assert_eq!(active(&home), "family");
    assert_eq!(press(&mut home, 1), not_shown());

    let stop = jukelet_api::playback::Stop {
        output: key("browser/tab"),
    };
    home.node.stop(&Caller::local(), &stop).unwrap();
    home.tick();
    assert_eq!(press(&mut home, 1), Ok(Value::Null));
}

/// An integration does not set the volume of an output or run a scene on a station where it would not press a key: not
/// while the station listens as a private profile, nor while that profile's session plays on after the station left it.
#[test]
fn an_integration_sets_no_volume_and_runs_no_scene_where_it_would_not_press() {
    let volume = r#"{"output":"browser/tab","percent":20}"#;
    let scene = r#"{"station":"demo","scene":"anything"}"#;
    let mut home = playing_in_private();
    assert_eq!(
        ask(&mut home, Kind::Command, "playback.set-volume", volume),
        not_shown()
    );
    assert_eq!(
        ask(&mut home, Kind::Command, "scene.run", scene),
        not_shown()
    );
    home.node.advance(Duration::from_secs(31 * 60));
    assert_eq!(active(&home), "family");
    assert_eq!(owner(&home).as_deref(), Some("secret"), "it plays on");
    assert_eq!(
        ask(&mut home, Kind::Command, "playback.set-volume", volume),
        not_shown()
    );
    assert_eq!(
        ask(&mut home, Kind::Command, "scene.run", scene),
        not_shown()
    );

    let stop = jukelet_api::playback::Stop {
        output: key("browser/tab"),
    };
    home.node.stop(&Caller::local(), &stop).unwrap();
    home.tick();
    assert_eq!(
        ask(&mut home, Kind::Command, "playback.set-volume", volume),
        Ok(serde_json::json!({ "percent": 20 }))
    );
    let unknown = ask(&mut home, Kind::Command, "scene.run", scene).unwrap_err();
    assert_eq!(
        unknown.reason.as_deref(),
        Some("no-such-scene"),
        "{unknown:?}"
    );
}

/// An integration is handed what it is shown of each thing as the node is at the end of a step, not each change: a
/// state that lasted less than a step reaches a client of the stream and not the integration. Here an item becomes
/// audible and ends before the node takes its next step.
#[test]
fn an_integration_is_handed_the_last_state_of_a_step() {
    let mut home = household(&bridged());
    let press = jukelet_api::surface::Press {
        surface: key("deck"),
        key: 0,
        gesture: Default::default(),
    };
    home.node.press(&Caller::local(), &press).unwrap();
    home.node.take_changes();
    handed(&home);

    home.output.borrow_mut().tick();
    home.output.borrow_mut().tick();
    home.output.borrow_mut().finish("tab").unwrap();
    home.node.pump();
    let played = |events: Vec<Value>| -> Vec<Value> {
        (events.iter())
            .filter(|event| event["event"] == "playback-changed")
            .map(|event| event["playing"]["now"]["state"].clone())
            .collect()
    };
    let streamed = (home.node.take_changes().iter())
        .map(|event| serde_json::to_value(event).unwrap())
        .collect();
    assert_eq!(played(streamed), [Value::from("playing"), Value::Null]);
    assert_eq!(played(handed(&home)), [Value::Null]);
}

/// A private profile's session that plays on after the configuration lost the profile is still not shown: nothing says
/// that the owner the household no longer has was not private.
#[test]
fn a_private_session_is_not_shown_after_the_configuration_lost_its_profile() {
    let mut home = household(&bridged());
    let secret = SwitchProfile {
        station: key("demo"),
        profile: key("secret"),
    };
    home.node.switch_profile(&Caller::local(), &secret).unwrap();
    home.press(0, 0);
    home.tick();
    home.tick();
    let item = {
        let query = NowPlaying {
            output: key("browser/tab"),
        };
        let playing = home.node.now_playing(&Caller::local(), &query).unwrap();
        playing.now.unwrap().item.to_string()
    };
    handed(&home);

    let without = bridged().replacen(
        "  secret: { name: Secret, home: stories, visibility: private }\n",
        "",
        1,
    );
    let config = jukelet_host::config::parse(&without, "home.yaml").unwrap();
    home.node.apply(&config, &home.plugins).unwrap();
    home.node.pump();
    assert_eq!(active(&home), "family");
    assert_eq!(owner(&home).as_deref(), Some("secret"), "it plays on");
    let handed = handed(&home);
    for event in &handed {
        assert_eq!(names_the_private_session(event, &item), None, "{event}");
    }
    assert_eq!(press(&mut home, 1), not_shown());
    assert_eq!(now_playing(&mut home), not_shown());
}
