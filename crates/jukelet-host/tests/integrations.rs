//! What an integration is shown of a private profile's session (F-PRF-3, NF-PRIV-1): nothing while it plays, also
//! once its station has left the profile, which does not stop it.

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

/// The household of the other tests, with a private profile.
fn document() -> String {
    HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  secret: { name: Secret, home: stories, visibility: private }\n",
        1,
    )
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
