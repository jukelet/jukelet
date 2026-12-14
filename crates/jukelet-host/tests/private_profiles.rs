//! Private profiles through the API (F-PRF-3, C-04, threat model 4.8): a caller that may see one corrects it as any
//! other profile, and a caller that may not is not told of it, also where a call names no profile and so is about the
//! station's active one.

mod common;

use common::*;
use jukelet_api::Kind;
use jukelet_api::behaviour::Explain;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourite, Favourites, SetFavourite};
use jukelet_api::playback::NowPlaying;
use jukelet_api::rules::Reset;
use jukelet_api::rules::{Log, Outcome, RefusedBecause, RuleDid};
use jukelet_api::search::Search;
use jukelet_api::series::Finish;
use jukelet_api::station::{Named, Profile, SwitchProfile};
use jukelet_api::tree::ListTree;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Caller, Role};
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::node::READ_CLOCK_EVERY;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The common household with Mia, whom the station offers, and Dad's private profile, which no station offers.
fn home() -> Household {
    household(&document(true))
}

/// The document of [`home`], with Dad's profile or without it.
fn document(with_dad: bool) -> String {
    let dad = match with_dad {
        true => "  dad: { name: Dad, home: stories, visibility: private }\n",
        false => "",
    };
    HOUSEHOLD
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            &format!("  family: {{ name: Rodzina, home: stories }}\n  mia: {{ name: Mia, home: stories }}\n{dad}"),
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        )
}

/// A member whose own private profiles are `own`, permitted no profile.
fn member(own: &[&str]) -> Caller {
    let own = own.iter().map(|profile| key(profile)).collect();
    Caller::user("someone", Role::Member, None, own, BTreeSet::new()).unwrap()
}

fn reason(error: Error) -> (ErrorKind, String) {
    (error.kind, error.reason.unwrap_or_default())
}

/// `progress.finish`, `counters.reset` and `favourite.set` correct a private profile, which no station offers, as any
/// other profile of the household's; a key that is no profile is still refused.
#[test]
fn a_private_profile_is_corrected_as_any_other() {
    let mut home = home();
    for caller in [Caller::local(), member(&["dad"])] {
        home.node
            .finish_progress(
                &caller,
                &Finish {
                    profile: key("dad"),
                    item: item("sam/1"),
                },
            )
            .unwrap();
        home.node
            .set_favourite(
                &caller,
                &SetFavourite {
                    profile: key("dad"),
                    item: item("sam/1"),
                    favourite: true,
                },
            )
            .unwrap();
        let favourites = home
            .node
            .favourites(
                &caller,
                &Favourites {
                    profile: key("dad"),
                },
            )
            .unwrap();
        assert_eq!(
            favourites.favourites,
            [Favourite {
                item: item("sam/1"),
                title: Some("Wielki pożar".into()),
            }]
        );
        // The profile is known: what is refused is the counter, which the household does not have.
        let refused = home
            .node
            .reset_counter(
                &caller,
                &Reset {
                    profile: key("dad"),
                    counter: "sam-today".into(),
                },
            )
            .unwrap_err();
        assert_eq!(
            reason(refused),
            (ErrorKind::Validation, "no-such-counter".into())
        );
    }
    let refused = home
        .node
        .finish_progress(
            &Caller::local(),
            &Finish {
                profile: key("nobody"),
                item: item("sam/1"),
            },
        )
        .unwrap_err();
    assert_eq!(
        reason(refused),
        (ErrorKind::Validation, "no-such-profile".into())
    );
}

fn explain(profile: Option<&str>) -> Explain {
    Explain {
        behaviour: "core.next".into(),
        profile: profile.map(key),
        station: None,
        screen: None,
        placement: None,
        item: None,
        item_type: None,
    }
}

fn tree(profile: Option<&str>) -> ListTree {
    ListTree {
        tree: key("catalogue"),
        node: None,
        station: None,
        profile: profile.map(key),
        cursor: None,
        limit: None,
        via: None,
    }
}

fn search(profile: Option<&str>) -> Search {
    Search {
        source: key("catalogue"),
        query: "sam".into(),
        types: None,
        station: None,
        profile: profile.map(key),
        cursor: None,
        limit: None,
    }
}

/// While a private profile is active, a caller that may not see it is told that the station's profile is private, and
/// not which: `station.profile` names it `private`, as does `playback.now-playing` for the owner of what it plays, and
/// `behaviour.explain`, `source.search` and `tree.list` that name no profile are refused without naming it. A caller that may see
/// it, as its owner, is answered about it as before.
#[test]
fn the_active_private_profile_is_named_only_to_a_caller_that_may_see_it() {
    let mut home = home();
    home.node
        .switch_profile(
            &member(&["dad"]),
            &SwitchProfile {
                station: key("demo"),
                profile: key("dad"),
            },
        )
        .unwrap();
    let station = Profile {
        station: key("demo"),
    };
    // The radio, on Dad's home.
    home.press(0, 1);
    let output = NowPlaying {
        output: key("browser/tab"),
    };
    let owner = |home: &Household, caller: &Caller| {
        let playing = home.node.now_playing(caller, &output).unwrap();
        let now = playing.now.expect("the radio plays");
        assert_eq!(now.title, "Trójka");
        now.owner
    };

    for caller in [member(&[]), member(&["mia"])] {
        let profiles = home.node.station_profile(&caller, &station).unwrap();
        assert_eq!(
            profiles.active,
            Named {
                key: key("private"),
                name: "private".into(),
            }
        );
        assert_eq!(profiles.selectable.len(), 2);
        assert_eq!(owner(&home, &caller), Some(key("private")));
        let refused = home.node.explain(&caller, &explain(None)).unwrap_err();
        assert!(!refused.message.contains("dad"), "{}", refused.message);
        assert_eq!(
            reason(refused),
            (ErrorKind::Permission, "private-profile".into())
        );
        let refused = home.node.search(&caller, &search(None)).unwrap_err();
        assert!(!refused.message.contains("dad"), "{}", refused.message);
        assert_eq!(
            reason(refused),
            (ErrorKind::Permission, "private-profile".into())
        );
        // Named, it is answered as a profile the station does not offer.
        let named = home.node.search(&caller, &search(Some("dad"))).unwrap_err();
        let unknown = home
            .node
            .search(&caller, &search(Some("nobody")))
            .unwrap_err();
        assert_eq!(
            (named.kind, named.reason.as_deref()),
            (unknown.kind, unknown.reason.as_deref())
        );
        let refused = home.node.list_tree(&caller, &tree(None)).unwrap_err();
        assert!(!refused.message.contains("dad"), "{}", refused.message);
        assert_eq!(
            reason(refused),
            (ErrorKind::Permission, "private-profile".into())
        );
        let named = home
            .node
            .list_tree(&caller, &tree(Some("dad")))
            .unwrap_err();
        assert_eq!(named.reason.as_deref(), unknown.reason.as_deref());
        assert_eq!(
            home.node
                .list_tree(&caller, &tree(Some("mia")))
                .unwrap()
                .profile,
            key("mia")
        );
        // A profile the station offers is answered as before.
        assert_eq!(
            home.node
                .explain(&caller, &explain(Some("mia")))
                .unwrap()
                .profile,
            Some(key("mia"))
        );
        assert_eq!(
            home.node
                .search(&caller, &search(Some("mia")))
                .unwrap()
                .profile,
            key("mia")
        );
    }

    for caller in [Caller::local(), member(&["dad"])] {
        let profiles = home.node.station_profile(&caller, &station).unwrap();
        assert_eq!(
            profiles.active,
            Named {
                key: key("dad"),
                name: "Dad".into(),
            }
        );
        assert_eq!(owner(&home, &caller), Some(key("dad")));
        let explained = home.node.explain(&caller, &explain(None)).unwrap();
        assert_eq!(explained.profile, Some(key("dad")));
        // The private profile searches as it acts on the station, which offers it not.
        let found = home.node.search(&caller, &search(None)).unwrap();
        assert_eq!(found.profile, key("dad"));
        let listed = home.node.list_tree(&caller, &tree(None)).unwrap();
        assert_eq!(listed.profile, key("dad"));
    }
}

/// A private profile's session plays on after the configuration lost the profile. Its owner is then a key that nothing
/// says was not private, and it is not named to a caller that may not see private profiles.
#[test]
fn the_owner_of_a_session_whose_profile_is_gone_is_not_named() {
    let mut home = home();
    let dad = SwitchProfile {
        station: key("demo"),
        profile: key("dad"),
    };
    home.node.switch_profile(&Caller::local(), &dad).unwrap();
    // The radio, on Dad's home.
    home.press(0, 1);
    let without = jukelet_host::config::parse(&document(false), "home.yaml").unwrap();
    home.node.apply(&without, &home.plugins).expect("reloaded");
    let station = Profile {
        station: key("demo"),
    };
    let active = home.node.station_profile(&Caller::local(), &station);
    assert_eq!(
        active.unwrap().active.key,
        key("family"),
        "the station left the profile"
    );
    let output = NowPlaying {
        output: key("browser/tab"),
    };
    let owner = |caller: &Caller| {
        let playing = home.node.now_playing(caller, &output).unwrap();
        let now = playing.now.expect("the radio plays on");
        assert_eq!(now.title, "Trójka");
        now.owner
    };
    for caller in [member(&[]), member(&["mia"])] {
        assert_eq!(owner(&caller), Some(key("private")));
    }
    // A caller that may see every profile, or whose own it was, is told the key, as before.
    assert_eq!(owner(&Caller::local()), Some(key("dad")));
    assert_eq!(owner(&member(&["dad"])), Some(key("dad")));
    // An integration is not shown it, as it is not shown a private profile's session.
    let asked = home.node.operate_for_integration(
        &key("bridge"),
        Kind::Query,
        "playback.now-playing",
        r#"{"output":"browser/tab"}"#,
    );
    assert_eq!(
        asked.map_err(reason),
        Err((ErrorKind::Permission, "not-shown".into()))
    );
}

/// The document of [`home`] with two rules that play when the station switches: Dad's own, which plays the radio for
/// Dad's private profile, and one of the household's, which plays a story for the household's profile.
fn with_rules() -> String {
    document(true)
        + r#"rules:
  dads-radio:
    scope: { profile: dad }
    when: { profile: switched, to: dad }
    then:
      - { do: play, with: { item: { source: catalogue, path: trojka } } }
  story-for-mia:
    scope: household
    when: { profile: switched, to: mia }
    then:
      - { do: play, with: { item: { source: catalogue, path: sam/1 } } }
"#
}

/// What a rule plays belongs to the profile it is written for, else to the household's profile (F-SES-9). Of a private
/// profile, the API and an integration say what they say of its station's session: `private` to a caller that may not
/// see it, and nothing to an integration (C-04). The household's profile is nobody's and is named.
#[test]
fn a_rule_s_play_for_a_private_profile_is_told_as_its_station_s_play_is() {
    let mut home = household(&with_rules());
    let switch = |home: &mut Household, profile: &str| {
        let switch = SwitchProfile {
            station: key("demo"),
            profile: key(profile),
        };
        home.node.switch_profile(&Caller::local(), &switch).unwrap();
    };
    let output = NowPlaying {
        output: key("browser/tab"),
    };
    let owner = |home: &Household, caller: &Caller| {
        let playing = home.node.now_playing(caller, &output).unwrap();
        playing.now.expect("a rule plays").owner
    };
    let integration = |home: &mut Household| {
        home.node.operate_for_integration(
            &key("bridge"),
            Kind::Query,
            "playback.now-playing",
            r#"{"output":"browser/tab"}"#,
        )
    };
    switch(&mut home, "dad");
    switch(&mut home, "family");
    assert_eq!(owner(&home, &member(&[])), Some(key("private")));
    assert_eq!(owner(&home, &member(&["dad"])), Some(key("dad")));
    assert_eq!(owner(&home, &Caller::local()), Some(key("dad")));
    assert_eq!(
        integration(&mut home).map_err(reason),
        Err((ErrorKind::Permission, "not-shown".into()))
    );
    switch(&mut home, "mia");
    assert_eq!(owner(&home, &member(&[])), Some(key("household")));
    let shown = integration(&mut home).expect("an integration is shown the household's session");
    assert_eq!(shown["now"]["owner"], "household", "{shown}");
}

/// A clock the test sets, synchronised.
#[derive(Clone)]
struct SetClock(Arc<Mutex<u64>>);

impl Clock for SetClock {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: *self.0.lock().unwrap(),
            synchronised: true,
        }
    }
}

/// 20:00 in Warsaw on a day of December, an hour ahead of UTC.
const EIGHT_PM: u64 = 1_796_324_400_000;

/// The household's own profile may be private. What a rule that names no profile plays where no press set it off, as
/// one at a time of day, belongs to it on every station, active there or not (ADR 0043), so the rule plays all the
/// same, and its session is told as a private profile's is: `private` to a caller that may not see it, nothing to an
/// integration (C-04).
#[test]
fn a_rule_plays_for_a_private_household_profile_where_it_is_not_active() {
    let written = document(true)
        + r#"household: { timezone: Europe/Warsaw, profile: dad }
rules:
  evening-radio:
    scope: household
    when: { time: "20:00" }
    then:
      - { do: play, with: { item: { source: catalogue, path: trojka } } }
"#;
    let mut home = household(&written);
    let clock = SetClock(Arc::new(Mutex::new(EIGHT_PM - 60_000)));
    home.node.use_clock(Box::new(clock.clone()));
    home.node.advance(READ_CLOCK_EVERY);
    *clock.0.lock().unwrap() = EIGHT_PM;
    home.node.advance(READ_CLOCK_EVERY);
    home.tick();
    let output = NowPlaying {
        output: key("browser/tab"),
    };
    let owner = |home: &Household, caller: &Caller| {
        let playing = home.node.now_playing(caller, &output).unwrap();
        let now = playing.now.expect("the rule plays the radio");
        assert_eq!(now.title, "Trójka");
        now.owner
    };
    assert_eq!(owner(&home, &member(&[])), Some(key("private")));
    assert_eq!(owner(&home, &Caller::local()), Some(key("dad")));
    let asked = home.node.operate_for_integration(
        &key("bridge"),
        Kind::Query,
        "playback.now-playing",
        r#"{"output":"browser/tab"}"#,
    );
    assert_eq!(
        asked.map_err(reason),
        Err((ErrorKind::Permission, "not-shown".into()))
    );
}

/// A rule written for a private profile that switches the station to another profile and then plays is refused at the
/// play: the node's log and the rule log say why, and neither names the profile.
#[test]
fn a_private_profile_s_rule_that_switched_away_does_not_play_for_it() {
    let written = document(true)
        + r#"rules:
  dad-leaves:
    scope: { profile: dad }
    when: { profile: switched, to: dad }
    then:
      - { do: profile.switch, with: { profile: mia } }
      - { do: play, with: { item: { source: catalogue, path: trojka } } }
"#;
    let mut home = household(&written);
    let dad = SwitchProfile {
        station: key("demo"),
        profile: key("dad"),
    };
    home.node.switch_profile(&Caller::local(), &dad).unwrap();
    home.tick();
    let output = NowPlaying {
        output: key("browser/tab"),
    };
    let playing = home.node.now_playing(&Caller::local(), &output).unwrap();
    assert_eq!(playing.now, None, "nothing plays");
    let log = home.node.take_log().join("\n");
    assert!(
        log.contains(
            "a rule's action did not play 'Trójka': it plays for a private profile that is no longer active on \
             the station"
        ),
        "{log}"
    );
    let logged = home
        .node
        .rules_log(&Caller::local(), &Log::default())
        .unwrap();
    let refused: Vec<&Outcome> = (logged.entries.iter())
        .filter_map(|entry| match &entry.what {
            RuleDid::Acted {
                action, outcome, ..
            } if action == "play" => Some(outcome),
            _ => None,
        })
        .collect();
    assert_eq!(
        refused,
        [&Outcome::Refused {
            reason: RefusedBecause::OwnerNotActive,
            rule: None,
        }],
        "{:?}",
        logged.entries
    );
    assert_eq!(
        serde_json::to_value(RefusedBecause::OwnerNotActive).unwrap(),
        serde_json::json!("owner-not-active")
    );
}

/// A morning automation after Dad's evening: Dad's radio was paused and the output let go of it, and the station is back
/// on the family. Nothing plays, so an integration is shown the station and runs a scene, plays an item and presses a
/// key there as before; only a going on, which would bring Dad's session back, is refused it, and what the output let
/// go of is not named to it.
#[test]
fn a_private_session_the_output_let_go_of_hides_only_its_going_on_from_an_integration() {
    let document = document(true)
        + r#"scenes:
  morning:
    steps:
      - { do: volume.set, with: { percent: 20 } }
"#;
    let mut home = household(&document);
    let switch = |home: &mut Household, profile: &str| {
        let switch = SwitchProfile {
            station: key("demo"),
            profile: key(profile),
        };
        home.node.switch_profile(&Caller::local(), &switch).unwrap();
    };
    switch(&mut home, "dad");
    home.press(0, 1);
    home.tick();
    home.tick();
    let output = || jukelet_api::playback::Pause {
        output: key("browser/tab"),
    };
    home.node
        .pause_playback(&Caller::local(), &output())
        .unwrap();
    home.tick();
    home.output.borrow_mut().finish("tab").unwrap();
    home.node.pump();
    switch(&mut home, "family");
    let query = NowPlaying {
        output: key("browser/tab"),
    };
    let playing = home.node.now_playing(&Caller::local(), &query).unwrap();
    assert_eq!(
        (playing.now, playing.left_owner),
        (None, Some(key("dad"))),
        "the output let go of Dad's radio"
    );
    let mut ask = |kind: Kind, name: &str, input: &str| {
        home.node
            .operate_for_integration(&key("bridge"), kind, name, input)
            .map_err(reason)
    };
    let on_output = r#"{"output":"browser/tab"}"#;
    let not_shown = Err((ErrorKind::Permission, "not-shown".into()));
    assert_eq!(ask(Kind::Command, "playback.resume", on_output), not_shown);
    let playing = ask(Kind::Query, "playback.now-playing", on_output).unwrap();
    assert_eq!(playing.get("left-owner"), None, "{playing}");
    assert!(ask(Kind::Query, "station.profile", r#"{"station":"demo"}"#).is_ok());
    assert_eq!(
        ask(
            Kind::Command,
            "scene.run",
            r#"{"station":"demo","scene":"morning"}"#
        ),
        Ok(serde_json::Value::Null)
    );
    assert_eq!(
        ask(
            Kind::Command,
            "surface.press",
            r#"{"surface":"deck","key":0}"#
        ),
        Ok(serde_json::Value::Null)
    );
    let play = format!(r#"{{"output":"browser/tab","item":"{}"}}"#, item("trojka"));
    assert_eq!(
        ask(Kind::Command, "playback.play", &play),
        Ok(serde_json::Value::Null)
    );
}
