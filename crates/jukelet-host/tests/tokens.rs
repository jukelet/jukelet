//! Tokens that a program carries (ADR 0023, F-USR-2): made, listed and revoked by their users, kept as hashes, never
//! with more than their users and their scopes give, and written to the audit trail whenever they make or call
//! something.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::token::Scope;
use jukelet_host::caller::{Access, Caller, Grants, Role};
use jukelet_host::node::Node;
use jukelet_host::permissions;
use jukelet_host::server::{AccessClock, Listen, Local, Server, Tick};
use jukelet_host::users::{TokenTime, Users};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::PathBuf;

fn profiles(keys: &[&str]) -> BTreeSet<jukelet_domain::id::ConfigKey> {
    keys.iter().map(|key| key.parse().unwrap()).collect()
}

/// A folder of its own for the identity data of one test.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("jukelet-tokens-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

/// A user of `role`, acting as `acting`, with its own private profiles `own` and the profiles `permitted`, calling
/// with a token of `scopes`, limited to `limited` where given.
fn with_token(
    role: Role,
    acting: Option<&str>,
    own: &[&str],
    permitted: &[&str],
    scopes: &[Scope],
    limited: Option<&[&str]>,
) -> Result<Caller, jukelet_host::caller::NotPermittedToAct> {
    let user = Caller::user(
        "ada",
        role,
        acting.map(|key| key.parse().unwrap()),
        profiles(own),
        profiles(permitted),
    )
    .unwrap();
    let limited = limited.map(profiles);
    user.with_token(
        "assistant",
        &Grants::of_token(scopes, limited.as_ref(), &profiles(own)),
    )
}

#[test]
fn a_token_gives_no_more_than_its_user_and_its_scopes() {
    // A member's token of every scope does not administer the node, which the member does not.
    let every = [Scope::Read, Scope::Control, Scope::Administration];
    let member = with_token(Role::Member, None, &[], &["family"], &every, None).unwrap();
    assert!(!member.grants().administer);
    assert!(member.grants().control_playback && member.grants().edit_screens);
    // An administrator's token of `read` views history and controls nothing.
    let reader = with_token(Role::Administrator, None, &[], &[], &[Scope::Read], None).unwrap();
    assert_eq!(reader.grants().see_profiles, Access::Every);
    assert!(!reader.grants().control_playback && !reader.grants().administer);
    // A token of `control` activates its user's own private profiles, never another user's that its user may.
    let control = with_token(
        Role::Administrator,
        None,
        &["ada-own"],
        &["bob-own"],
        &[Scope::Control],
        None,
    )
    .unwrap();
    assert_eq!(
        control.grants().activate_private,
        Access::Only(profiles(&["ada-own"]))
    );
    // A token that names profiles views those alone, and manages none.
    let limited = with_token(
        Role::Administrator,
        None,
        &[],
        &[],
        &every,
        Some(&["family"]),
    )
    .unwrap();
    assert_eq!(
        limited.grants().see_profiles,
        Access::Only(profiles(&["family"]))
    );
    assert_eq!(
        limited.grants().manage_profiles,
        jukelet_host::caller::ProfileScope::None
    );
    assert_eq!(limited.token(), Some("assistant"));
}

#[test]
fn a_token_that_could_not_act_as_its_user_s_profile_is_refused_and_not_moved() {
    // The user acts as the household's profile, which it may view: a token of `control` alone may not act as it.
    // `Caller::within` would have it act as the household's default; a token is refused instead.
    let refused = with_token(
        Role::Member,
        Some("family"),
        &[],
        &["family"],
        &[Scope::Control],
        None,
    );
    assert_eq!(refused.unwrap_err().0, "family".parse().unwrap());
    let user = Caller::user(
        "bob",
        Role::Member,
        Some("family".parse().unwrap()),
        BTreeSet::new(),
        profiles(&["family"]),
    )
    .unwrap();
    let limit = Grants::of_token(&[Scope::Control], None, &BTreeSet::new());
    assert_eq!(user.clone().within(&limit).acting_profile(), None);
    // With `read`, or naming the profile with it, the token acts as the user does.
    let reads = with_token(
        Role::Member,
        Some("family"),
        &[],
        &["family"],
        &[Scope::Read],
        Some(&["family"]),
    );
    assert_eq!(
        reads.unwrap().acting_profile(),
        Some(&"family".parse().unwrap())
    );
    // A token of `control` acts as its user's own private profile.
    let own = with_token(
        Role::Member,
        Some("bob-own"),
        &["bob-own"],
        &[],
        &[Scope::Control],
        None,
    );
    assert!(own.is_ok());
}

#[test]
fn a_token_presses_and_switches_only_as_the_profiles_it_may_act_as() {
    use jukelet_api::station::SwitchProfile;
    use jukelet_api::surface::{Gesture, Press};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
    selectable-profiles: [mia, leo]
profiles:
  mia: { name: Mia, home: stories }
  leo: { name: Leo, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 } }
"#;
    let plugins = Simulators::default();
    let config = jukelet_host::config::parse(document, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    // A member who may view both profiles makes a token of `read` and `control` for Mia's alone.
    let token = with_token(
        Role::Member,
        None,
        &[],
        &["mia", "leo"],
        &[Scope::Read, Scope::Control],
        Some(&["mia"]),
    )
    .unwrap();
    let press = Press {
        surface: "deck".parse().unwrap(),
        key: 0,
        gesture: Gesture::Press,
    };
    let switch = |profile: &str| SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: profile.parse().unwrap(),
    };
    let reason = |answer: Result<(), jukelet_api::error::Error>| answer.unwrap_err().reason;
    // Mia is active: the token presses, as Mia.
    assert_eq!(node.press(&token, &press), Ok(()));
    // It does not make Leo active, though the station offers Leo.
    let refused = node.switch_profile(&token, &switch("leo"));
    assert_eq!(reason(refused).as_deref(), Some("token-cannot-act"));
    let station = jukelet_api::station::Profile {
        station: "demo".parse().unwrap(),
    };
    let active = node
        .station_profile(&Caller::local(), &station)
        .unwrap()
        .active;
    assert_eq!(active.key, "mia".parse().unwrap());
    // Once someone else makes Leo active, its presses would go into Leo's history: they are refused.
    node.switch_profile(&Caller::local(), &switch("leo"))
        .unwrap();
    let refused = node.press(&token, &press);
    assert_eq!(reason(refused).as_deref(), Some("token-cannot-act"));
    // The user, signed in, presses as Leo, and the token makes Mia active again.
    let user = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        profiles(&["mia", "leo"]),
    )
    .unwrap();
    assert_eq!(node.press(&user, &press), Ok(()));
    assert_eq!(node.switch_profile(&token, &switch("mia")), Ok(()));
    assert_eq!(node.press(&token, &press), Ok(()));
}

/// A key a person may press does more than play: it may switch the profile, by itself, by a step of its list or of a
/// scene, or by a digit of a PIN, and a press on it may set off a rule that starts a mode. A token presses none that
/// would start or stop a mode, or make active a profile it may not act as, and nothing of such a press runs.
#[test]
fn a_token_presses_no_key_that_starts_a_mode_or_makes_a_profile_it_may_not_act_as_active() {
    use jukelet_api::station::{Mode, Profile};
    use jukelet_api::surface::{Gesture, Press, Screen};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 4, size: 72 } }
    output: browser/tab
    default-profile: mia
    selectable-profiles: [mia, leo, kai]
profiles:
  mia: { name: Mia, home: stories }
  leo: { name: Leo, home: stories }
  kai: { name: Kai, home: stories, switch: { pin: required } }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: Sam }
      to-leo: { order: 20, action: profile.switch, with: { profile: leo }, label: To Leo }
      bedtime: { order: 30, label: Bedtime, gestures: { press: { action: scene.run, with: { scene: bedtime } } } }
      quiet:
        order: 40
        label: Quiet
        action: profile.switch
        with: { profile: leo }
        gestures:
          long-press:
            - { do: volume.set, with: { percent: 20 } }
            - { do: tile.default }
      calm: { order: 50, item: { source: catalogue, path: sam/1 }, label: Calm }
      who: { order: 60, action: profile.switcher, label: Who }
scenes:
  bedtime:
    steps:
      - { do: volume.set, with: { percent: 20 } }
      - { do: profile.switch, with: { profile: leo } }
modes:
  evening:
    name: Evening
rules:
  calm-down:
    scope: household
    when: { press: stories/calm }
    then: [{ do: mode.start, with: { mode: evening } }]
"#;
    let plugins = Simulators::default();
    let config = jukelet_host::config::parse(document, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let token = |limited: &[&str]| {
        with_token(
            Role::Member,
            None,
            &[],
            &["mia", "leo", "kai"],
            &[Scope::Read, Scope::Control],
            Some(limited),
        )
        .unwrap()
    };
    let mia = token(&["mia"]);
    let local = Caller::local();
    let at = |node: &Node, text: &str| -> u32 {
        let shown = node
            .screen(
                &local,
                &Screen {
                    surface: "deck".parse().unwrap(),
                },
            )
            .unwrap();
        let at = shown.keys.iter().position(|key| key.label == text);
        at.unwrap_or_else(|| panic!("no key {text:?} in {:?}", shown.keys)) as u32
    };
    let press_at = |node: &mut Node, caller: &Caller, key: u32, gesture: Gesture| {
        let press = Press {
            surface: "deck".parse().unwrap(),
            key,
            gesture,
        };
        node.press(caller, &press).map_err(|refused| refused.reason)
    };
    // Presses the key that shows `text`.
    let press = |node: &mut Node, caller: &Caller, text: &str, gesture: Gesture| {
        let key = at(node, text);
        press_at(node, caller, key, gesture)
    };
    let active = |node: &Node| {
        let station = Profile {
            station: "demo".parse().unwrap(),
        };
        let active = node.station_profile(&local, &station).unwrap().active;
        active.key.to_string()
    };
    let mode = |node: &Node| {
        let station = Mode {
            station: "demo".parse().unwrap(),
        };
        let mode = node.station_mode(&local, &station).unwrap().active;
        mode.map(|mode| mode.key.to_string())
    };
    let cannot = Err(Some("token-cannot-act".to_string()));

    // Mia's token plays, and presses no key that would make Leo active: by itself, by a scene's step, or by
    // `tile.default` at the end of a list. Nothing of the scene or the list runs.
    assert_eq!(press(&mut node, &mia, "Sam", Gesture::Press), Ok(()));
    for (key, gesture) in [
        ("To Leo", Gesture::Press),
        ("Bedtime", Gesture::Press),
        ("Quiet", Gesture::LongPress),
    ] {
        let refused = press(&mut node, &mia, key, gesture);
        assert_eq!(refused, cannot, "{key}");
        assert_eq!(active(&node), "mia", "{key}");
    }
    // A press on Calm sets off a rule that starts a mode: a person confirms that first, and the mode does not start.
    let refused = press(&mut node, &mia, "Calm", Gesture::Press);
    assert_eq!(refused, Err(Some("confirmation-needed".to_string())));
    assert_eq!(mode(&node), None);

    // A token that may act as Leo switches to Leo, and a person starts the mode.
    let both = token(&["mia", "leo"]);
    assert_eq!(press(&mut node, &both, "Bedtime", Gesture::Press), Ok(()));
    assert_eq!(active(&node), "leo");
    assert_eq!(press(&mut node, &local, "Calm", Gesture::Press), Ok(()));
    assert_eq!(mode(&node).as_deref(), Some("evening"));
    let switch = jukelet_api::station::SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: "mia".parse().unwrap(),
    };
    node.switch_profile(&local, &switch).unwrap();

    // Mia's token opens the switcher, and makes no profile there active but Mia.
    assert_eq!(press(&mut node, &mia, "Who", Gesture::Press), Ok(()));
    assert_eq!(press(&mut node, &mia, "Leo", Gesture::Press), cannot);
    assert_eq!(press(&mut node, &mia, "Kai", Gesture::Press), cannot);
    assert_eq!(press(&mut node, &mia, "Mia", Gesture::Press), Ok(()));
    // Someone in the room asks for Kai's PIN there: the token enters no digit of it.
    assert_eq!(press(&mut node, &local, "Kai", Gesture::Press), Ok(()));
    let shown = node.screen(
        &local,
        &Screen {
            surface: "deck".parse().unwrap(),
        },
    );
    let keys = shown.unwrap().keys;
    let digit = (keys.iter())
        .position(|key| key.label.len() == 1 && key.label.as_bytes()[0].is_ascii_digit());
    let digit = digit.unwrap_or_else(|| panic!("no digit in {keys:?}")) as u32;
    assert_eq!(press_at(&mut node, &mia, digit, Gesture::Press), cannot);
    assert_eq!(active(&node), "mia");
}

/// A rule that a press on a key sets off, and whose `play` names a profile, plays into that profile's history, as a
/// press after a switch to it would: a token presses such a key only where it may act as that profile, and nothing of a
/// refused press runs. A `play` for the station's active profile or for the household's profile that the node makes is
/// not held.
#[test]
fn a_token_presses_no_key_whose_rule_plays_for_a_profile_it_may_not_act_as() {
    use jukelet_api::playback::NowPlaying;
    use jukelet_api::surface::{Gesture, Press, Screen};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output, settings: { volume: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
  gran: { name: Gran, home: stories }
screens:
  stories:
    name: Stories
    placements:
      for-gran: { order: 10, action: volume.step, with: { by: 10 }, label: For Gran }
      for-mia: { order: 20, action: volume.step, with: { by: 10 }, label: For Mia }
      for-all: { order: 30, action: volume.step, with: { by: 10 }, label: For all }
rules:
  story-for-gran:
    scope: household
    when: { press: stories/for-gran }
    then: [{ do: play, with: { item: { source: catalogue, path: sam/1 }, profile: gran } }]
  story-for-mia:
    scope: household
    when: { press: stories/for-mia }
    then: [{ do: play, with: { item: { source: catalogue, path: trojka }, profile: active } }]
  story-for-all:
    scope: household
    when: { press: stories/for-all }
    then: [{ do: play, with: { item: { source: catalogue, path: sam/1 }, profile: household } }]
"#;
    let mut home = household(document);
    let token = |limited: &[&str]| {
        with_token(
            Role::Member,
            None,
            &[],
            &["mia", "gran"],
            &[Scope::Read, Scope::Control],
            Some(limited),
        )
        .unwrap()
    };
    let mia = token(&["mia"]);
    let local = Caller::local();
    // Presses the key that shows `text`, and lets the output take what the press asks for.
    let press = |home: &mut Household, caller: &Caller, text: &str| {
        let deck = Screen {
            surface: "deck".parse().unwrap(),
        };
        let keys = home.node.screen(&local, &deck).unwrap().keys;
        let key = keys.iter().position(|key| key.label == text);
        let press = Press {
            surface: "deck".parse().unwrap(),
            key: key.unwrap_or_else(|| panic!("no key {text:?} in {keys:?}")) as u32,
            gesture: Gesture::Press,
        };
        let pressed = home.node.press(caller, &press);
        home.tick();
        home.tick();
        pressed.map_err(|refused| refused.reason)
    };
    // The volume of the output, and whose is what it plays.
    let playing = |home: &Household| {
        let output = NowPlaying {
            output: "browser/tab".parse().unwrap(),
        };
        let playing = home.node.now_playing(&local, &output).unwrap();
        let owner = (playing.now).and_then(|now| now.owner.map(|owner| owner.to_string()));
        (playing.volume, owner)
    };
    let before = playing(&home);
    assert_eq!(before.1, None);

    // Mia's token does not have a rule play for Gran: nothing of the press runs, not even its own step of the volume.
    let refused = press(&mut home, &mia, "For Gran");
    assert_eq!(refused, Err(Some("token-cannot-act".to_string())));
    assert_eq!(playing(&home), before);
    // It has a rule play for the station's active profile, Mia, and for the household's profile.
    assert_eq!(press(&mut home, &mia, "For Mia"), Ok(()));
    assert_eq!(playing(&home).1.as_deref(), Some("mia"));
    assert_eq!(press(&mut home, &mia, "For all"), Ok(()));
    assert_eq!(playing(&home).1.as_deref(), Some("household"));
    // A token that may act as Gran has the rule play for her.
    assert_eq!(
        press(&mut home, &token(&["mia", "gran"]), "For Gran"),
        Ok(())
    );
    assert_eq!(playing(&home).1.as_deref(), Some("gran"));
}

/// The household's profile is a profile of the household's own where `household.profile` names one, or where a profile
/// is keyed `household`, and it then keeps a history and where to go on as any profile does: a token presses a key
/// whose rule plays for the household's profile only where it may act as that profile, as it does a key whose rule
/// names it. The profile the node makes for a household without one keeps neither, and a play for it is not held.
#[test]
fn a_token_presses_no_key_whose_rule_plays_for_a_household_profile_it_may_not_act_as() {
    use jukelet_api::playback::NowPlaying;
    use jukelet_api::surface::{Gesture, Press, Screen};
    // The household with `household` and `profile` added: the section of the household, and one more profile.
    let document = |household: &str, profile: &str| {
        format!(
            r#"
schema: 1
sources:
  catalogue: {{ plugin: simulated-source }}
outputs:
  browser: {{ plugin: simulated-output }}
stations:
  demo:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ rows: 2, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: mia
{household}profiles:
  mia: {{ name: Mia, home: stories }}
{profile}screens:
  stories:
    name: Stories
    placements:
      for-all: {{ order: 10, action: volume.step, with: {{ by: 10 }}, label: For all }}
rules:
  story-for-all:
    scope: household
    when: {{ press: stories/for-all }}
    then: [{{ do: play, with: {{ item: {{ source: catalogue, path: sam/1 }}, profile: household }} }}]
"#
        )
    };
    let token = |limited: &[&str]| {
        with_token(
            Role::Member,
            None,
            &[],
            &["mia", "family", "household"],
            &[Scope::Read, Scope::Control],
            Some(limited),
        )
        .unwrap()
    };
    let local = Caller::local();
    // Presses "For all", lets the output take what the press asks for, and says whose is what it plays.
    let press = |home: &mut Household, caller: &Caller| {
        let deck = Screen {
            surface: "deck".parse().unwrap(),
        };
        let keys = home.node.screen(&local, &deck).unwrap().keys;
        let key = keys.iter().position(|key| key.label == "For all");
        let press = Press {
            surface: "deck".parse().unwrap(),
            key: key.unwrap_or_else(|| panic!("no key in {keys:?}")) as u32,
            gesture: Gesture::Press,
        };
        let pressed = home.node.press(caller, &press);
        home.tick();
        home.tick();
        let output = NowPlaying {
            output: "browser/tab".parse().unwrap(),
        };
        let now = home.node.now_playing(&local, &output).unwrap().now;
        let owner = now.and_then(|now| now.owner.map(|owner| owner.to_string()));
        (pressed.map_err(|refused| refused.reason), owner)
    };
    let cannot = Err(Some("token-cannot-act".to_string()));

    // Without a profile of its own, what the rule plays is the household's that the node makes: Mia's token has it.
    let mut home = household(&document("", ""));
    assert_eq!(
        press(&mut home, &token(&["mia"])),
        (Ok(()), Some("household".into()))
    );

    // The household names Family as its profile, or has a profile keyed `household`: Mia's token does not have the rule
    // play for it, and nothing of the press runs; a token that may act as it does.
    for (section, profile, own) in [
        (
            "household: { profile: family }\n",
            "  family: { name: Family, home: stories }\n",
            "family",
        ),
        (
            "",
            "  household: { name: Home, home: stories }\n",
            "household",
        ),
    ] {
        let mut home = household(&document(section, profile));
        assert_eq!(
            press(&mut home, &token(&["mia"])),
            (cannot.clone(), None),
            "{own}"
        );
        let both = token(&["mia", own]);
        assert_eq!(
            press(&mut home, &both),
            (Ok(()), Some(own.to_string())),
            "{own}"
        );
    }
}

/// Rules set off by what a token's press causes, not by the press itself, act for the household, as its standing rules
/// do whoever pressed: a token's press is held only to the rules the press sets off, so an item it plays that a rule
/// answers by starting a mode starts the mode.
#[test]
fn a_rule_set_off_by_what_a_token_s_press_causes_acts_for_the_household() {
    use jukelet_api::station::Mode;
    use jukelet_api::surface::{Gesture, Press};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      lullaby: { order: 10, item: { source: catalogue, path: sam/1 }, label: Lullaby }
modes:
  evening:
    name: Evening
rules:
  evening-with-the-lullaby:
    scope: household
    when: { playback: started, items: [ { source: catalogue, path: sam/1 } ] }
    then: [{ do: mode.start, with: { mode: evening } }]
"#;
    let mut home = household(document);
    let token = with_token(
        Role::Member,
        None,
        &[],
        &["mia"],
        &[Scope::Read, Scope::Control],
        Some(&["mia"]),
    )
    .unwrap();
    let press = Press {
        surface: "deck".parse().unwrap(),
        key: 0,
        gesture: Gesture::Press,
    };
    assert_eq!(home.node.press(&token, &press), Ok(()));
    // The output takes the request, then reports that it plays: the rule answers that.
    home.tick();
    home.tick();
    let station = Mode {
        station: "demo".parse().unwrap(),
    };
    let mode = home
        .node
        .station_mode(&Caller::local(), &station)
        .unwrap()
        .active;
    assert_eq!(
        mode.map(|mode| mode.key.to_string()).as_deref(),
        Some("evening")
    );
}

/// A token runs a scene of the household as its press would run it on a key of the station: for the station's active
/// profile only where it may act as it, and to no profile it may not act as, no mode and no request that a person put
/// on no key, as one that a rule sends at night. Nothing of a refused scene runs. A person runs each. The token's
/// volume and stop of the output are not held to the station's active profile, as they play into no history.
#[test]
fn a_token_runs_no_scene_that_its_press_could_not() {
    use jukelet_api::playback::NowPlaying;
    use jukelet_api::rules::RunScene;
    use jukelet_api::station::{Mode, Profile, SwitchProfile};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output, settings: { volume: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
    selectable-profiles: [mia, leo]
profiles:
  mia: { name: Mia, home: stories }
  leo: { name: Leo, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: Sam }
      bell: { order: 20, label: Bell, gestures: { press: { action: http.request, with: { request: doorbell } } } }
http-requests:
  doorbell: { method: POST, url: "http://127.0.0.1:9/ring" }
  heating: { method: POST, url: "http://127.0.0.1:9/down" }
scenes:
  story:
    steps:
      - { do: volume.set, with: { percent: 20 } }
      - { do: play, with: { item: { source: catalogue, path: sam/1 } } }
  to-leo:
    steps:
      - { do: volume.set, with: { percent: 40 } }
      - { do: profile.switch, with: { profile: leo } }
  ring:
    steps:
      - { do: http.request, with: { request: doorbell } }
  warm:
    steps:
      - { do: volume.set, with: { percent: 40 } }
      - { do: http.request, with: { request: heating } }
  calm:
    steps:
      - { do: mode.start, with: { mode: evening } }
modes:
  evening:
    name: Evening
rules:
  night:
    scope: household
    when: { time: "22:00" }
    then: [{ do: scene.run, with: { scene: warm } }]
"#;
    let plugins = Simulators::default();
    let config = jukelet_host::config::parse(document, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let token = |limited: &[&str]| {
        with_token(
            Role::Member,
            None,
            &[],
            &["mia", "leo"],
            &[Scope::Read, Scope::Control],
            Some(limited),
        )
        .unwrap()
    };
    let mia = token(&["mia"]);
    let local = Caller::local();
    let run = |node: &mut Node, caller: &Caller, scene: &str| {
        let run = RunScene {
            station: "demo".parse().unwrap(),
            scene: scene.parse().unwrap(),
        };
        node.run_scene(caller, &run)
            .map_err(|refused| (refused.reason.unwrap_or_default(), refused.message))
    };
    let active = |node: &Node| {
        let station = Profile {
            station: "demo".parse().unwrap(),
        };
        let active = node.station_profile(&local, &station).unwrap().active;
        active.key.to_string()
    };
    let mode = |node: &Node| {
        let station = Mode {
            station: "demo".parse().unwrap(),
        };
        let mode = node.station_mode(&local, &station).unwrap().active;
        mode.map(|mode| mode.key.to_string())
    };
    let volume = |node: &mut Node| {
        node.pump();
        let output = NowPlaying {
            output: "browser/tab".parse().unwrap(),
        };
        node.now_playing(&local, &output).unwrap().volume
    };

    // Mia's token runs a scene that plays as Mia, and one that sends a request a key sends.
    assert_eq!(run(&mut node, &mia, "story"), Ok(()));
    assert_eq!(volume(&mut node), Some(20));
    assert_eq!(run(&mut node, &mia, "ring"), Ok(()));
    // It does not make Leo active through a scene, and a person puts the heating on no key: the request is the rule's.
    // Neither scene sets the volume, its first step.
    let (reason, _) = run(&mut node, &mia, "to-leo").unwrap_err();
    assert_eq!(reason, "token-cannot-act");
    assert_eq!(active(&node), "mia");
    let (reason, message) = run(&mut node, &mia, "warm").unwrap_err();
    assert_eq!(reason, "confirmation-needed");
    assert!(message.contains("'heating'"), "{message}");
    assert_eq!(volume(&mut node), Some(20));
    // Nor does it start a mode through a scene, which a key does not do either: such a scene is refused to everyone.
    let (reason, _) = run(&mut node, &mia, "calm").unwrap_err();
    assert_eq!(reason, "not-for-a-key");
    assert_eq!(mode(&node), None);

    // A token that may act as Leo too makes Leo active through the scene.
    assert_eq!(run(&mut node, &token(&["mia", "leo"]), "to-leo"), Ok(()));
    assert_eq!(active(&node), "leo");
    // While Leo is active, Mia's token runs no scene there, as its press would play into Leo's history.
    let (reason, _) = run(&mut node, &mia, "story").unwrap_err();
    assert_eq!(reason, "token-cannot-act");
    // It sets the volume and stops the output there, which plays nothing into Leo's history.
    let set = jukelet_api::playback::SetVolume {
        output: "browser/tab".parse().unwrap(),
        percent: 30,
    };
    assert!(node.set_output_volume(&mia, &set).is_ok());
    assert_eq!(volume(&mut node), Some(30));
    let stop = jukelet_api::playback::Stop {
        output: "browser/tab".parse().unwrap(),
    };
    assert_eq!(node.stop(&mia, &stop), Ok(()));
    // The keys of playback act for Leo there, as its press would: each is refused to Mia's token before anything is
    // done, and asked for a token that may act as Leo.
    let output = || -> jukelet_domain::id::ConfigKey { "browser/tab".parse().unwrap() };
    let calls = |node: &mut Node, caller: &Caller| {
        let reason = |answer: Result<(), jukelet_api::error::Error>| {
            answer
                .err()
                .and_then(|refused| refused.reason)
                .unwrap_or_default()
        };
        // Any item: the token is refused before the item is looked at.
        let play = jukelet_api::playback::Play {
            output: output(),
            item: "itm_00000000000000000000000001".parse().unwrap(),
        };
        [
            reason(node.play_item(caller, &play)),
            reason(node.pause_playback(caller, &jukelet_api::playback::Pause { output: output() })),
            reason(
                node.resume_playback(caller, &jukelet_api::playback::Resume { output: output() }),
            ),
            reason(
                node.next_entry(caller, &jukelet_api::playback::Next { output: output() })
                    .map(|_| ()),
            ),
            reason(
                node.previous_entry(
                    caller,
                    &jukelet_api::playback::Previous { output: output() },
                )
                .map(|_| ()),
            ),
        ]
    };
    assert_eq!(calls(&mut node, &mia), ["token-cannot-act"; 5]);
    let either = token(&["mia", "leo"]);
    for reason in calls(&mut node, &either) {
        assert_ne!(reason, "token-cannot-act");
    }
    // The token's user, signed in, runs the rule's scene.
    let user = Caller::user(
        "ada",
        Role::Member,
        None,
        BTreeSet::new(),
        profiles(&["mia", "leo"]),
    )
    .unwrap();
    assert_eq!(run(&mut node, &user, "warm"), Ok(()));
    // Leo's session plays on after the station switched back to Mia: the keys of playback that act on it act for Leo,
    // so Mia's token is refused them, and a token that may act as Leo is not.
    assert_eq!(run(&mut node, &either, "story"), Ok(()));
    let speaker = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        speaker.borrow_mut().tick();
        node.pump();
    }
    let switch = SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: "mia".parse().unwrap(),
    };
    assert_eq!(node.switch_profile(&mia, &switch), Ok(()));
    assert_eq!(active(&node), "mia");
    let [_, pause, resume, next, previous] = calls(&mut node, &mia);
    assert_eq!(
        [pause, resume, next, previous],
        ["token-cannot-act"; 4].map(String::from)
    );
    let pause = jukelet_api::playback::Pause { output: output() };
    assert_eq!(node.pause_playback(&either, &pause), Ok(()));
    // The output lets go of Leo's paused session: nothing plays, and a going on plays it again for Leo, which Mia's
    // token is refused too.
    speaker.borrow_mut().tick();
    node.pump();
    speaker.borrow_mut().finish("tab").unwrap();
    node.pump();
    let now = NowPlaying { output: output() };
    let playing = node.now_playing(&local, &now).unwrap();
    assert_eq!(playing.now, None);
    let resume = jukelet_api::playback::Resume { output: output() };
    let refused = node.resume_playback(&mia, &resume).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("token-cannot-act"));
    assert_eq!(node.now_playing(&local, &now).unwrap().now, None);
    assert_eq!(node.resume_playback(&either, &resume), Ok(()));
}

/// The checks of a token's scene look at the scene's own steps, as those of its press look at what the press does:
/// what the steps set off acts for the household, as it does whoever ran the scene. A scene whose step sends a request
/// that no key sends is refused, while one that only starts a timer runs, and the rule that the timer sets off when it
/// runs out sends that request and starts a mode.
#[test]
fn a_rule_set_off_by_what_a_token_s_scene_causes_acts_for_the_household() {
    use jukelet_api::rules::RunScene;
    use jukelet_api::station::Mode;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: Sam }
http-requests:
  heating: { method: POST, url: "http://127.0.0.1:9/down" }
scenes:
  warm:
    steps:
      - { do: http.request, with: { request: heating } }
  prepare:
    steps:
      - { do: timer.start, with: { timer: heat, after: 1s } }
modes:
  evening:
    name: Evening
rules:
  night:
    scope: household
    when: { time: "22:00" }
    then: [{ do: scene.run, with: { scene: prepare } }]
  heat:
    scope: household
    when: { timer: heat }
    then:
      - { do: http.request, with: { request: heating } }
      - { do: mode.start, with: { mode: evening } }
"#;
    let mut home = household(document);
    // A day of December 2026, made up, on a synchronised clock that the test moves on.
    let ms = Arc::new(AtomicU64::new(1_797_000_000_000));
    let clock = Set(ms.clone(), Arc::new(AtomicBool::new(true)));
    home.node.use_clock(Box::new(clock));
    home.node.advance(std::time::Duration::from_secs(120));
    home.node.take_events();
    let token = with_token(
        Role::Member,
        None,
        &[],
        &["mia"],
        &[Scope::Read, Scope::Control],
        Some(&["mia"]),
    )
    .unwrap();
    let run = |scene: &str| RunScene {
        station: "demo".parse().unwrap(),
        scene: scene.parse().unwrap(),
    };
    let mode = |home: &Household| {
        let station = Mode {
            station: "demo".parse().unwrap(),
        };
        let mode = home.node.station_mode(&Caller::local(), &station);
        mode.unwrap().active.map(|mode| mode.key.to_string())
    };

    let refused = home.node.run_scene(&token, &run("warm")).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("confirmation-needed"));
    assert_eq!(home.node.run_scene(&token, &run("prepare")), Ok(()));
    assert_eq!(mode(&home), None);
    // The timer runs out: its rule sends the request and starts the mode, for the household. The request goes to a
    // port of this machine where nothing answers, and what came of it says it was sent.
    ms.fetch_add(5_000, Ordering::Relaxed);
    home.node.advance(std::time::Duration::from_secs(120));
    let mut events = home.tick();
    home.node
        .wait_for_requests(std::time::Duration::from_secs(10));
    events.extend(home.node.take_events());
    let sent = (events.iter()).any(|event| {
        matches!(event, jukelet_core::Event::HttpRequestDone { rule: Some(rule), request, .. }
            if rule.to_string() == "heat" && request.to_string() == "heating")
    });
    assert!(sent, "{events:?}");
    assert_eq!(mode(&home).as_deref(), Some("evening"));
}

/// A person writes the household's HTTP requests, and puts on a key those a press may send. A token's change of the
/// screens has no key send a request that no key sent, by itself, by a step of its list or by a scene: a person
/// confirms that first, and nothing of the change is made. A request a key sends already, a token puts on another.
#[test]
fn a_token_s_change_has_no_key_send_a_request_that_no_key_sent() {
    use jukelet_api::config::{Change, Edit};
    use jukelet_host::config::Layers;
    use jukelet_host::config::editor::Editor;
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: Sam }
      bell: { order: 20, label: Bell, gestures: { press: { action: http.request, with: { request: doorbell } } } }
http-requests:
  doorbell: { method: POST, url: "http://192.0.2.10/ring" }
  heating: { method: POST, url: "http://192.0.2.11/down" }
scenes:
  warm:
    steps:
      - { do: http.request, with: { request: heating } }
rules:
  night:
    scope: household
    when: { time: "22:00" }
    then: [{ do: scene.run, with: { scene: warm } }]
"#;
    let folder = folder("key-requests");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), document).unwrap();
    let editor = Editor::new(&folder);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let token = with_token(
        Role::Administrator,
        None,
        &[],
        &[],
        &[Scope::Administration],
        None,
    )
    .unwrap();
    let key = |name: &str, gestures: Value| Change {
        edits: vec![Edit::Set {
            path: ["screens", "stories", "placements", name]
                .map(String::from)
                .to_vec(),
            value: json!({ "order": 30, "label": name, "gestures": gestures }),
        }],
        session: None,
        description: None,
    };
    let ring = |request: &str| json!({ "press": { "action": "http.request", "with": { "request": request } } });
    let listed = |request: &str| {
        json!({ "long-press": [
            { "do": "volume.set", "with": { "percent": 20 } },
            { "do": "http.request", "with": { "request": request } },
        ] })
    };
    let warm = json!({ "press": { "action": "scene.run", "with": { "scene": "warm" } } });
    for (name, gestures) in [
        ("heat", ring("heating")),
        ("night", listed("heating")),
        ("warm", warm.clone()),
    ] {
        let refused = node
            .change_configuration(&token, &key(name, gestures))
            .unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("confirmation-needed"),
            "{name}: {}",
            refused.message
        );
        assert!(refused.message.contains("'heating'"), "{}", refused.message);
        let written = std::fs::read_to_string(folder.join("home.yaml")).unwrap();
        assert_eq!(written, document, "{name}");
    }
    // The doorbell is on a key: the token puts it on another, and binds scenes and plays as before.
    assert_eq!(
        node.change_configuration(&token, &key("ring", ring("doorbell"))),
        Ok(())
    );
    // A person puts the heating on a key, and the token then binds the scene that sends it.
    assert_eq!(
        node.change_configuration(&Caller::local(), &key("heat", ring("heating"))),
        Ok(())
    );
    assert_eq!(
        node.change_configuration(&token, &key("warm", warm)),
        Ok(())
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// A token's steps of the household's documents are its own, as the audit trail names it with its user: `config.undo`
/// with the token takes back the token's last step and none of its user's, and its user signed in takes back none of
/// the token's. A token's undo is held as its change is: one after which a key would send a request that no key sends
/// needs a person's confirmation, and nothing of it is made.
#[test]
fn a_token_takes_back_only_its_own_steps_of_the_configuration() {
    use jukelet_api::audit::Who;
    use jukelet_api::config::{Change, Edit, History, Undo};
    use jukelet_host::config::Layers;
    use jukelet_host::config::editor::Editor;
    let document = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: stories }
http-requests:
  doorbell: { method: POST, url: "http://192.0.2.10/ring" }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: Sam }
      bell: { order: 20, label: Bell, gestures: { press: { action: http.request, with: { request: doorbell } } } }
"#;
    let folder = folder("undo");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), document).unwrap();
    let editor = Editor::new(&folder);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    let ada = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let token = with_token(
        Role::Administrator,
        None,
        &[],
        &[],
        &[Scope::Administration],
        None,
    )
    .unwrap();
    let set = |path: &[&str], value: Value| Change {
        edits: vec![Edit::Set {
            path: path.iter().map(|key| (*key).into()).collect(),
            value,
        }],
        session: None,
        description: None,
    };
    let name = ["profiles", "mia", "name"];
    let label = ["screens", "stories", "placements", "sam", "label"];
    let written = || std::fs::read_to_string(folder.join("home.yaml")).unwrap();
    let nothing_left = |answer: Result<String, jukelet_api::error::Error>| {
        assert_eq!(
            answer.unwrap_err().reason.as_deref(),
            Some("nothing-to-undo")
        );
    };
    let undo = Undo { session: None };

    // Ada renames a profile signed in, then her token relabels a key.
    node.change_configuration(&ada, &set(&name, json!("Mimi")))
        .unwrap();
    node.change_configuration(&token, &set(&label, json!("Sam the cat")))
        .unwrap();
    let steps = (node.config_history(&Caller::local(), &History { after: None }))
        .unwrap()
        .steps;
    let by: Vec<_> = (steps.iter().rev().take(2).rev())
        .map(|step| step.who.clone())
        .collect();
    assert_eq!(
        by,
        [
            Some(Who::User {
                name: "ada".into(),
                token: None,
            }),
            Some(Who::User {
                name: "ada".into(),
                token: Some("assistant".into()),
            }),
        ]
    );
    // The token takes back its own step, and not hers.
    node.config_undo(&token, &undo).unwrap();
    assert!(!written().contains("Sam the cat") && written().contains("Mimi"));
    nothing_left(node.config_undo(&token, &undo));
    // Signed in, she takes back her own step, and not the token's.
    node.change_configuration(&token, &set(&label, json!("Sam the cat")))
        .unwrap();
    node.config_undo(&ada, &undo).unwrap();
    assert!(written().contains("Sam the cat") && !written().contains("Mimi"));
    nothing_left(node.config_undo(&ada, &undo));

    // The token takes the doorbell off its only key, and may not put it back by an undo: no key sends it now.
    let bell = Change {
        edits: vec![Edit::Drop {
            path: ["screens", "stories", "placements", "bell"]
                .map(String::from)
                .to_vec(),
        }],
        session: None,
        description: None,
    };
    node.change_configuration(&token, &bell).unwrap();
    let before = written();
    assert!(!before.contains("doorbell }"), "{before}");
    let refused = node.config_undo(&token, &undo).unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some("confirmation-needed"),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("'doorbell'"),
        "{}",
        refused.message
    );
    assert_eq!(written(), before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_call_made_with_a_token_is_refused_what_a_person_confirms_first_or_makes_alone() {
    let every = [Scope::Read, Scope::Control, Scope::Administration];
    let token = with_token(Role::Administrator, None, &[], &[], &every, None).unwrap();
    let signed_in = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let by_token: std::collections::BTreeMap<_, _> =
        jukelet_api::document::by_token().into_iter().collect();
    for (name, _, permission) in jukelet_api::document::permissions() {
        let with_token = permissions::permit(&token, name, permission, Some(false));
        let refused = match by_token[name] {
            jukelet_api::ByToken::Allowed => None,
            jukelet_api::ByToken::Confirmed => Some("confirmation-needed"),
            jukelet_api::ByToken::Never => Some("person-needed"),
        };
        match refused {
            Some(reason) => {
                let error = with_token.unwrap_err();
                assert_eq!(
                    (error.kind, error.reason.as_deref()),
                    (ErrorKind::Permission, Some(reason)),
                    "{name}"
                );
            }
            None => assert!(with_token.is_ok(), "{name}: {with_token:?}"),
        }
        // Signed in, the administrator calls each of them.
        assert!(
            permissions::permit(&signed_in, name, permission, Some(false)).is_ok(),
            "{name}"
        );
    }
    // A token edits what the surfaces show and what their keys do. An edit of what binds a listener, rules, limits,
    // modes, scenes and profiles, is one a person confirms first, and so is an edit of the node's settings.
    let edit = |path: &[&str]| {
        let path: Vec<String> = path.iter().map(|part| (*part).to_owned()).collect();
        vec![jukelet_api::config::Edit::Drop { path }]
    };
    for first in [
        "screens",
        "templates",
        "series",
        "collections",
        "trees",
        "items",
        "behaviours",
        "cards",
    ] {
        let edited = permissions::may_edit(&token, &edit(&[first, "one"]), |_| false);
        assert!(edited.is_ok(), "{first}: {edited:?}");
    }
    for first in [
        "rules",
        "rule-templates",
        "modes",
        "scenes",
        "profiles",
        "plugins",
        "stations",
        "household",
    ] {
        let edited = permissions::may_edit(&token, &edit(&[first, "one"]), |_| false);
        assert_eq!(
            edited.unwrap_err().reason.as_deref(),
            Some("confirmation-needed"),
            "{first}"
        );
        let signed_in = permissions::may_edit(&signed_in, &edit(&[first, "one"]), |_| false);
        assert!(signed_in.is_ok(), "{first}: {signed_in:?}");
    }
    // The whole configuration at once, too.
    let whole = permissions::may_edit(&token, &edit(&[]), |_| false);
    assert_eq!(
        whole.unwrap_err().reason.as_deref(),
        Some("confirmation-needed")
    );
}

#[test]
fn a_token_is_shown_once_kept_as_a_hash_listed_and_revoked() {
    let folder = folder("kept");
    let users = Users::in_folder(&folder);
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    let mut home = household(HOUSEHOLD);
    home.node.use_users(users.clone());
    let ada = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let bob = Caller::user(
        "bob",
        Role::Member,
        None,
        BTreeSet::new(),
        profiles(&["family"]),
    )
    .unwrap();
    let make = |name: &str, scopes: Value| {
        serde_json::from_value::<jukelet_api::token::MakeToken>(
            json!({ "name": name, "scopes": scopes }),
        )
        .unwrap()
    };

    let made = home
        .node
        .make_token(&bob, &make("assistant", json!(["read", "control"])))
        .unwrap();
    assert!(made.secret.starts_with("jukelet-"), "{}", made.secret);
    assert_eq!(
        (made.token.user.as_str(), made.token.name.as_str()),
        ("bob", "assistant")
    );
    assert_eq!(made.token.used, None);
    assert!(!format!("{made:?}").contains(&made.secret));
    // The identity data keep the hash of the secret, never the secret.
    let identity = std::fs::read_to_string(folder.join("identity.json")).unwrap();
    assert!(!identity.contains(&made.secret));
    assert!(identity.contains(&jukelet_host::users::session_hash(&made.secret)));
    // A name the user has a token of is refused; another user may have it.
    let again = home
        .node
        .make_token(&bob, &make("assistant", json!(["read"])))
        .unwrap_err();
    assert_eq!(again.reason.as_deref(), Some("token-exists"));
    home.node
        .make_token(&ada, &make("assistant", json!(["administration"])))
        .unwrap();
    // No scope, a time out of bounds and a bad name are refused.
    let none = home
        .node
        .make_token(&bob, &make("empty", json!([])))
        .unwrap_err();
    assert_eq!(none.reason.as_deref(), Some("invalid-token"));
    let long =
        serde_json::from_value(json!({ "name": "long", "scopes": ["read"], "days": 366 })).unwrap();
    assert_eq!(
        home.node
            .make_token(&bob, &long)
            .unwrap_err()
            .reason
            .as_deref(),
        Some("invalid-token")
    );
    let name = home
        .node
        .make_token(&bob, &make("Kitchen", json!(["read"])))
        .unwrap_err();
    assert_eq!(name.reason.as_deref(), Some("invalid-name"));
    // A profile the user may not act as is answered as a key that is no profile.
    let hidden = serde_json::from_value(
        json!({ "name": "hidden", "scopes": ["read"], "profiles": ["ada-own"] }),
    );
    let hidden = home.node.make_token(&bob, &hidden.unwrap()).unwrap_err();
    assert_eq!(hidden.reason.as_deref(), Some("no-such-profile"));
    // The local machine has no user to make one for.
    let local = home
        .node
        .make_token(&Caller::local(), &make("local", json!(["read"])))
        .unwrap_err();
    assert_eq!(local.reason.as_deref(), Some("no-user"));

    // A member lists its own tokens; an administrator every user's.
    let names = |caller: &Caller, node: &mut Node| -> Vec<(String, String)> {
        let list = node.list_tokens(caller).unwrap();
        list.tokens
            .into_iter()
            .map(|token| (token.user, token.name))
            .collect()
    };
    let pair = |user: &str, name: &str| (user.to_owned(), name.to_owned());
    assert_eq!(names(&bob, &mut home.node), [pair("bob", "assistant")]);
    assert_eq!(
        names(&ada, &mut home.node),
        [pair("ada", "assistant"), pair("bob", "assistant")]
    );
    // The token is found by its secret, and its use is written once a day.
    let found = users.token(&made.secret, 1_000_000).unwrap().unwrap();
    assert_eq!(
        (found.user.name.as_str(), found.name.as_str()),
        ("bob", "assistant")
    );
    assert!(
        users
            .token("jukelet-not-a-secret", 1_000_000)
            .unwrap()
            .is_none()
    );
    assert!(
        home.node.list_tokens(&bob).unwrap().tokens[0]
            .used
            .is_some()
    );

    // A member revokes its own token, not another user's; an administrator revokes any.
    let revoke = |user: Option<&str>, name: &str| {
        serde_json::from_value::<jukelet_api::token::RevokeToken>(
            json!({ "user": user, "name": name }),
        )
        .unwrap()
    };
    let other = home
        .node
        .revoke_token(&bob, &revoke(Some("ada"), "assistant"))
        .unwrap_err();
    assert_eq!(other.reason.as_deref(), Some("administration-needed"));
    home.node
        .revoke_token(&bob, &revoke(None, "assistant"))
        .unwrap();
    assert!(users.token(&made.secret, 1_000_000).unwrap().is_none());
    let gone = home
        .node
        .revoke_token(&bob, &revoke(None, "assistant"))
        .unwrap_err();
    assert_eq!(gone.reason.as_deref(), Some("no-such-token"));
    home.node
        .revoke_token(&Caller::local(), &revoke(Some("ada"), "assistant"))
        .unwrap();
    assert_eq!(names(&ada, &mut home.node), []);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_token_ends_when_it_expires_and_when_its_user_is_taken_away() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    let wanted = |expires| jukelet_host::users::Wanted {
        name: "assistant",
        scopes: &[Scope::Read],
        profiles: None,
        expires,
        within: None,
    };
    let (_, secret) = users
        .make_token_traced(
            "bob",
            &wanted(2_000),
            TokenTime::trusted(1_000),
            &mut || Ok(()),
        )
        .unwrap();
    assert!(users.token(&secret, 1_999).unwrap().is_some());
    assert!(users.token(&secret, 2_000).unwrap().is_none());
    assert_eq!(users.tokens(None, 2_000).unwrap(), []);
    // A user taken away takes its tokens with it, also from a user made later under its name.
    let (_, secret) = users
        .make_token_traced(
            "bob",
            &wanted(u64::MAX),
            TokenTime::trusted(2_000),
            &mut || Ok(()),
        )
        .unwrap();
    assert!(users.token(&secret, 2_500).unwrap().is_some());
    users.remove("bob").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    assert!(users.token(&secret, 2_500).unwrap().is_none());
    assert_eq!(users.tokens(None, 2_500).unwrap(), []);
}

#[test]
fn a_token_that_ended_by_an_uncertain_time_is_refused_and_kept_until_a_trusted_one() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let wanted = |name, expires| jukelet_host::users::Wanted {
        name,
        scopes: &[Scope::Read],
        profiles: None,
        expires,
        within: None,
    };
    let make = |name, expires, at| {
        users.make_token_traced("ada", &wanted(name, expires), at, &mut || Ok(()))
    };
    let (_, secret) = make("assistant", 2_000, TokenTime::trusted(1_000)).unwrap();
    // A time far ahead that the node does not trust: the token is refused, and making another keeps it.
    let ahead = TokenTime::uncertain(1_000_000);
    assert!(users.token(&secret, ahead.now).unwrap().is_none());
    make("other", 2_000_000, ahead).unwrap();
    assert_eq!(
        make("assistant", 2_000_000, ahead).unwrap_err(),
        jukelet_host::users::Refused::TokenExists
    );
    // The time comes back: the token was never ended, and works.
    assert!(users.token(&secret, 1_500).unwrap().is_some());
    // A trusted time after its end takes it away, and its name is free again.
    make("third", 1_000_000, TokenTime::trusted(5_000)).unwrap();
    assert!(users.token(&secret, 1_500).unwrap().is_none());
    make("assistant", 1_000_000, TokenTime::trusted(5_000)).unwrap();
}

/// A clock a test sets, and says synchronised or not.
#[derive(Clone)]
struct Set(
    std::sync::Arc<std::sync::atomic::AtomicU64>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
);

impl jukelet_host::clock::Clock for Set {
    fn read(&self) -> jukelet_host::clock::WallClock {
        use std::sync::atomic::Ordering;
        jukelet_host::clock::WallClock {
            unix_ms: self.0.load(Ordering::Relaxed),
            synchronised: self.1.load(Ordering::Relaxed),
        }
    }
}

/// A node that never had a trusted time would judge a token's end by a time that may be years off, and a token made
/// then could last far longer than its days once the time is put right: it makes none until it has had one.
#[test]
fn a_node_that_never_had_a_trusted_time_makes_no_token() {
    use std::sync::atomic::Ordering;
    // A day of December 2026, made up; the clock is three years ahead of it and not synchronised.
    const START_MS: u64 = 1_797_000_000_000;
    let clock = Set(Default::default(), Default::default());
    let set = |at: u64, synchronised: bool| {
        clock.0.store(at, Ordering::Relaxed);
        clock.1.store(synchronised, Ordering::Relaxed);
    };
    set(START_MS + 3 * 365 * 24 * 60 * 60 * 1000, false);
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    node.use_users(users.clone());
    node.use_clock(Box::new(clock.clone()));
    node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    let ada = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let make = |node: &mut Node, name: &str| {
        let make = serde_json::from_value(json!({ "name": name, "scopes": ["read"] })).unwrap();
        node.make_token(&ada, &make).map(|_| ())
    };
    let refused = make(&mut node, "assistant").unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unavailable);
    assert_eq!(
        refused.reason.as_deref(),
        Some("time-never-trusted"),
        "{}",
        refused.message
    );
    assert_eq!(users.tokens(None, 0).unwrap(), []);
    // Once the clock is synchronised, it makes tokens, also while the time is uncertain again.
    set(START_MS, true);
    node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    assert_eq!(make(&mut node, "assistant"), Ok(()));
    set(START_MS + 3 * 365 * 24 * 60 * 60 * 1000, false);
    node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    assert!(!node.token_time().trusted);
    assert_eq!(make(&mut node, "other"), Ok(()));
}

#[test]
fn a_node_judges_tokens_by_its_time_and_takes_none_away_while_it_is_uncertain() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    // A day of December 2026, made up.
    const START_MS: u64 = 1_797_000_000_000;
    let clock = Set(
        Arc::new(AtomicU64::new(START_MS)),
        Arc::new(AtomicBool::new(true)),
    );
    let set = |at: u64, synchronised: bool| {
        clock.0.store(at, Ordering::Relaxed);
        clock.1.store(synchronised, Ordering::Relaxed);
    };
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let state = folder("node-time");
    std::fs::create_dir_all(&state).unwrap();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let start = || {
        let store = jukelet_host::storage::SqliteStore::open(state.join("state.db")).unwrap();
        let mut node =
            Node::start_keeping(&state, Box::new(store), &config, &plugins, None).unwrap();
        node.use_users(users.clone());
        node.use_clock(Box::new(clock.clone()));
        node.advance(jukelet_host::node::READ_CLOCK_EVERY);
        node
    };
    let mut node = start();
    assert_eq!(node.token_time(), TokenTime::trusted(START_MS / 1000));
    let ada = Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let make = |node: &mut Node, name: &str, days: u32| {
        let make =
            serde_json::from_value(json!({ "name": name, "scopes": ["read"], "days": days }))
                .unwrap();
        node.make_token(&ada, &make)
    };
    let listed = |node: &mut Node| -> Vec<String> {
        let list = node.list_tokens(&ada).unwrap();
        list.tokens.into_iter().map(|token| token.name).collect()
    };
    let short = make(&mut node, "short", 1).unwrap().secret;
    make(&mut node, "long", 30).unwrap();

    // The clock loses its synchronisation and jumps two years ahead: the node's time goes on by the time it runs, and
    // judges the tokens by the last trusted time.
    set(START_MS + 730 * DAY_MS, false);
    node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    let uncertain = node.token_time();
    assert!(!uncertain.trusted);
    assert!(uncertain.now < START_MS / 1000 + 60 * 60, "{uncertain:?}");
    assert_eq!(listed(&mut node), ["long", "short"]);
    // Two days later by the time it ran, the short token has ended: refused, and kept while the time is uncertain.
    node.advance(std::time::Duration::from_secs(2 * 24 * 60 * 60));
    let uncertain = node.token_time();
    assert!(users.token(&short, uncertain.now).unwrap().is_none());
    assert_eq!(listed(&mut node), ["long"]);
    make(&mut node, "other", 30).unwrap();
    let kept = make(&mut node, "short", 30).unwrap_err();
    assert_eq!(
        kept.reason.as_deref(),
        Some("token-exists"),
        "{}",
        kept.message
    );

    // The clock is synchronised again, back at the true time: the ended token is taken away when a token is made.
    set(START_MS + 2 * DAY_MS + 60 * 1000, true);
    node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    assert!(node.token_time().trusted);
    make(&mut node, "short", 30).unwrap();
    assert_eq!(listed(&mut node), ["long", "other", "short"]);

    // The node starts again with its clock three years ahead and not synchronised: it reports that time, and judges
    // the tokens by the trusted time it kept, moved on by the time it runs. None has ended, and none is taken away.
    node.shut_down();
    drop(node);
    set(START_MS + 3 * 365 * DAY_MS, false);
    let mut node = start();
    let reported = node.time().unwrap().unix_ms;
    assert!(reported >= START_MS + 3 * 365 * DAY_MS, "{reported}");
    let uncertain = node.token_time();
    assert!(!uncertain.trusted);
    assert!(
        uncertain.now < (START_MS + 3 * DAY_MS) / 1000,
        "{uncertain:?}"
    );
    make(&mut node, "fourth", 30).unwrap();
    assert_eq!(listed(&mut node), ["fourth", "long", "other", "short"]);
    let _ = std::fs::remove_dir_all(&state);
}

/// A server of the household on this machine that has every caller sign in or carry a token, as one of the local
/// network must; the node keeps `users`.
fn serve(users: Users) -> Server {
    serve_held(users, AccessClock::system())
}

/// The household's node on `users`, by the clock `clock`.
fn serve_held(users: Users, clock: AccessClock) -> Server {
    let listen = Listen {
        local: Local::SignsIn,
        clock,
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// The headers of a command of the session that `name` signs in to.
fn signed_in(at: SocketAddr, name: &str) -> Vec<String> {
    let body = json!({ "name": name, "password": "made-up password" }).to_string();
    let reply = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json"],
        &body,
    );
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let cookie = (reply.head.lines())
        .find_map(|line| line.strip_prefix("set-cookie: jukelet-session="))
        .and_then(|line| line.split(';').next())
        .unwrap()
        .to_owned();
    let anti_forgery = reply.json()["anti-forgery"].as_str().unwrap().to_owned();
    vec![
        format!("Cookie: jukelet-session={cookie}"),
        format!("jukelet-anti-forgery: {anti_forgery}"),
        format!("Origin: http://{at}"),
        "Content-Type: application/json".into(),
    ]
}

fn command(at: SocketAddr, headers: &[String], name: &str, body: Value) -> Reply {
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    request(
        at,
        "POST",
        &format!("/api/v1/commands/{name}"),
        &headers,
        &body.to_string(),
    )
}

fn query(at: SocketAddr, headers: &[String], name: &str) -> Reply {
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    request(at, "GET", &format!("/api/v1/queries/{name}"), &headers, "")
}

fn bearer(secret: &str) -> Vec<String> {
    vec![
        format!("Authorization: Bearer {secret}"),
        "Content-Type: application/json".into(),
    ]
}

fn status_and_reason(reply: &Reply) -> (u16, Value) {
    let reason = match reply.body.is_empty() {
        true => Value::Null,
        false => reply.json()["reason"].clone(),
    };
    (reply.status, reason)
}

#[test]
fn a_program_calls_with_its_token_as_its_user_and_each_command_is_traced() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let server = serve(users);
    let at = server.address();
    let ada = signed_in(at, "ada");
    let made = command(
        at,
        &ada,
        "token.make",
        json!({ "name": "assistant", "scopes": ["read", "control", "administration"], "days": 7 }),
    );
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    let secret = made.json()["secret"].as_str().unwrap().to_owned();
    let token = bearer(&secret);

    // The token calls as ada, from a machine that would otherwise sign in.
    assert_eq!(query(at, &token, "user.list").status, 200);
    let status = query(at, &token, "session.status").json();
    assert_eq!(status["user"], json!("ada"));
    let stopped = command(
        at,
        &token,
        "playback.stop",
        json!({ "output": "browser/tab" }),
    );
    assert_eq!(
        stopped.status,
        200,
        "{}",
        String::from_utf8_lossy(&stopped.body)
    );
    // What only a person makes is refused, what a person confirms first waits for that person, and a token that is
    // none is refused.
    let create = json!({ "name": "dan", "role": "guest", "password": "made-up password" });
    assert_eq!(
        status_and_reason(&command(at, &token, "user.create", create)),
        (403, json!("person-needed"))
    );
    let more = command(
        at,
        &token,
        "token.make",
        json!({ "name": "more", "scopes": ["read"] }),
    );
    assert_eq!(
        (more.status, more.json()["kind"].clone()),
        (202, json!("confirmation-pending"))
    );
    let unknown =
        bearer("jukelet-0000000000000000000000000000000000000000000000000000000000000000");
    assert_eq!(
        status_and_reason(&query(at, &unknown, "node.overview")),
        (401, json!("token-not-valid"))
    );

    // The trail has the token's making, without its secret, and every command it called, refused or not, by the token,
    // with the number of its calls.
    let trail = query(at, &token, "audit.log").json();
    let entries = trail["entries"].as_array().unwrap();
    assert!(!trail.to_string().contains(&secret));
    let made_entry = (entries.iter())
        .find(|entry| entry["what"]["kind"] == json!("token-made"))
        .unwrap();
    assert_eq!(made_entry["who"], json!({ "kind": "user", "name": "ada" }));
    assert_eq!(
        made_entry["what"]["scopes"],
        json!(["read", "control", "administration"])
    );
    let used: BTreeSet<(String, u64)> = (entries.iter())
        .filter(|entry| entry["what"]["kind"] == json!("token-used"))
        .map(|entry| {
            let operation = entry["what"]["operation"].as_str().unwrap().to_owned();
            (operation, entry["what"]["calls"].as_u64().unwrap())
        })
        .collect();
    let once = |operation: &str| (operation.to_owned(), 1);
    assert_eq!(
        used,
        BTreeSet::from([
            once("playback.stop"),
            once("user.create"),
            once("token.make")
        ])
    );
    let by_token = (entries.iter())
        .find(|entry| entry["what"]["kind"] == json!("token-used"))
        .unwrap();
    assert_eq!(
        by_token["who"],
        json!({ "kind": "user", "name": "ada", "token": "assistant" })
    );

    // Revoked, it is refused at once.
    let revoked = command(at, &ada, "token.revoke", json!({ "name": "assistant" }));
    assert_eq!(
        revoked.status,
        200,
        "{}",
        String::from_utf8_lossy(&revoked.body)
    );
    assert_eq!(
        status_and_reason(&query(at, &token, "session.status")),
        (401, json!("token-not-valid"))
    );
}

/// `session.status` says which operations a token may call, so that a program offers only those: what its scopes and
/// its user's role give, without what a person confirms first.
#[test]
fn a_token_is_told_the_operations_it_may_call() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Guest, "made-up password")
        .unwrap();
    let server = serve(users);
    let at = server.address();
    let operations = |person: &str, scopes: Value| {
        let session = signed_in(at, person);
        let body = json!({ "name": "assistant", "scopes": scopes });
        let made = command(at, &session, "token.make", body);
        assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
        let token = bearer(made.json()["secret"].as_str().unwrap());
        let status = query(at, &token, "session.status").json();
        assert_eq!(status["user"], json!(person));
        let revoked = command(at, &session, "token.revoke", json!({ "name": "assistant" }));
        assert_eq!(revoked.status, 200);
        let operations: BTreeSet<String> = (status["operations"].as_array().unwrap().iter())
            .map(|operation| operation.as_str().unwrap().to_owned())
            .collect();
        operations
    };
    let read = operations("ada", json!(["read"]));
    for operation in [
        "node.overview",
        "surface.screen",
        "history.list",
        "rules.log",
    ] {
        assert!(read.contains(operation), "{operation}: {read:?}");
    }
    for operation in [
        "surface.press",
        "playback.stop",
        "config.change",
        "token.make",
        "user.list",
    ] {
        assert!(!read.contains(operation), "{operation}: {read:?}");
    }
    let control = operations("ada", json!(["control"]));
    // What a person confirms first is among them: its call waits for that person.
    for operation in [
        "surface.press",
        "playback.stop",
        "scene.run",
        "station.start-mode",
        "confirmation.list",
    ] {
        assert!(control.contains(operation), "{operation}: {control:?}");
    }
    // Without `read`, and without private profiles of its user's own, the token may view and act as no profile, so
    // what names one is refused it for every profile, and is not among what it may call.
    for operation in [
        "rules.log",
        "history.list",
        "rules.explain",
        "favourite.set",
        "profile.favourites",
    ] {
        assert!(!control.contains(operation), "{operation}: {control:?}");
    }
    // A user's own private profiles are those `control` acts as: such a token may set their favourites.
    let own = with_token(Role::Member, None, &["dad"], &[], &[Scope::Control], None).unwrap();
    let callable = permissions::callable(&own, Some(false));
    assert!(callable.contains(&"favourite.set") && !callable.contains(&"history.list"));
    let both = operations("ada", json!(["read", "control"]));
    for operation in ["favourite.set", "profile.favourites", "history.list"] {
        assert!(both.contains(operation), "{operation}: {both:?}");
    }
    let administration = operations("ada", json!(["administration"]));
    assert!(administration.contains("config.change") && administration.contains("user.list"));
    // A command that a person confirms first is among them, as its call waits for that person; what a token never
    // makes, and a query that a person confirms first, are not.
    for confirmed in ["token.make", "counters.reset", "user.remove"] {
        assert!(administration.contains(confirmed), "{confirmed}");
    }
    for never in [
        "user.create",
        "user.set-password",
        "config.history",
        "confirmation.approve",
    ] {
        assert!(!administration.contains(never), "{never}");
    }
    // A guest's token gives no more than the guest may.
    let guest = operations("bob", json!(["read", "control", "administration"]));
    assert!(guest.contains("node.overview") && !guest.contains("surface.press"));

    // A signed-in user is told its own too.
    let session = query(at, &signed_in(at, "ada"), "session.status").json();
    assert!(
        session["operations"]
            .as_array()
            .unwrap()
            .contains(&json!("user.create"))
    );
}

#[test]
fn a_token_whose_user_now_acts_as_a_profile_it_may_not_act_as_is_refused() {
    let folder = folder("acting");
    let users = Users::in_folder(&folder);
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    // bob acts as his own profile; the identity data are changed as a person changes them by hand.
    let identity = folder.join("identity.json");
    let change = |change: &dyn Fn(&mut Value)| {
        let mut data: Value = serde_json::from_slice(&std::fs::read(&identity).unwrap()).unwrap();
        change(&mut data["users"]["bob"]);
        std::fs::write(&identity, data.to_string()).unwrap();
    };
    change(&|bob| {
        bob["acting_profile"] = json!("dad");
        bob["own_profiles"] = json!(["dad"]);
        bob["permitted_profiles"] = json!(["family"]);
    });
    let server = serve(users);
    let at = server.address();
    let bob = signed_in(at, "bob");
    // A token that could not act as his profile is not made.
    let reader = command(
        at,
        &bob,
        "token.make",
        json!({ "name": "reader", "scopes": ["read"], "profiles": ["family"] }),
    );
    assert_eq!(
        status_and_reason(&reader),
        (400, json!("acting-profile-left-out"))
    );
    let made = command(
        at,
        &bob,
        "token.make",
        json!({ "name": "remote", "scopes": ["control"] }),
    );
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    let token = bearer(made.json()["secret"].as_str().unwrap());
    assert_eq!(query(at, &token, "session.status").status, 200);
    // Then he acts as the household's profile, which the token may not act as: it is refused, not moved there.
    change(&|bob| bob["acting_profile"] = json!("family"));
    assert_eq!(
        status_and_reason(&query(at, &token, "session.status")),
        (403, json!("token-cannot-act"))
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn identity_data_with_a_token_this_program_did_not_keep_are_refused() {
    let folder = folder("edited");
    let users = Users::in_folder(&folder);
    users.create_first("ada", "made-up password").unwrap();
    let identity = folder.join("identity.json");
    let mut data: Value = serde_json::from_slice(&std::fs::read(&identity).unwrap()).unwrap();
    let hash = "0".repeat(64);
    let token =
        json!({ "user": "ada", "name": "assistant", "scopes": ["read"], "made": 0, "expires": 1 });
    let with = |field: &str, value: Value| {
        let mut token = token.clone();
        token[field] = value;
        token
    };
    for (key, token) in [
        (hash.clone(), with("scopes", json!([]))),
        ("not-a-hash".into(), token.clone()),
        (hash.clone(), with("name", json!("Assistant"))),
        (hash.clone(), with("user", json!("Ada"))),
    ] {
        data["tokens"] = json!({ key: token });
        std::fs::write(&identity, data.to_string()).unwrap();
        let refused = users.tokens(None, 0).unwrap_err().to_string();
        assert!(
            refused.contains("a token is not one this program kept"),
            "{refused}"
        );
    }
    data["tokens"] = json!({ hash: token });
    std::fs::write(&identity, data.to_string()).unwrap();
    assert_eq!(users.tokens(None, 0).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_sender_of_wrong_tokens_waits_and_keeps_no_user_from_signing_in() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let server = serve(users);
    let at = server.address();
    // ada signs in on her browser first, which the node then knows.
    let body = json!({ "name": "ada", "password": "made-up password" }).to_string();
    let first = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json"],
        &body,
    );
    assert_eq!(first.status, 200);
    let device = (first.head.lines())
        .find_map(|line| line.strip_prefix("set-cookie: jukelet-device="))
        .and_then(|line| line.split(';').next())
        .unwrap()
        .to_owned();
    let ada = signed_in(at, "ada");
    let made = command(
        at,
        &ada,
        "token.make",
        json!({ "name": "assistant", "scopes": ["read"] }),
    );
    let token = bearer(made.json()["secret"].as_str().unwrap());

    let wrong = bearer("jukelet-1111111111111111111111111111111111111111111111111111111111111111");
    // Five failures cost nothing; the sixth makes the next try wait.
    for _ in 0..6 {
        assert_eq!(
            status_and_reason(&query(at, &wrong, "session.status")),
            (401, json!("token-not-valid"))
        );
    }
    // The sender waits now, with every token, before any is looked at.
    let waits = query(at, &wrong, "session.status");
    assert_eq!(status_and_reason(&waits), (429, json!("too-many-attempts")));
    assert!(waits.head.contains("retry-after: "), "{}", waits.head);
    assert_eq!(query(at, &token, "session.status").status, 429);
    // The wrong tokens named no user: ada signs in on her browser, which is counted by itself.
    let cookie = format!("Cookie: jukelet-device={device}");
    let again = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json", &cookie],
        &body,
    );
    assert_eq!(
        again.status,
        200,
        "{}",
        String::from_utf8_lossy(&again.body)
    );
}

type Socket = tungstenite::WebSocket<std::net::TcpStream>;

/// The stream of the API, opened with the token `secret`.
fn stream_with(at: SocketAddr, secret: &str) -> Socket {
    use tungstenite::client::IntoClientRequest;
    let stream = std::net::TcpStream::connect(at).unwrap();
    let mut request = format!("ws://{at}/api/v1/stream")
        .into_client_request()
        .unwrap();
    let bearer = format!("Bearer {secret}").parse().unwrap();
    request.headers_mut().insert("Authorization", bearer);
    let (socket, _) = tungstenite::client(request, stream).expect("the stream opens");
    socket
}

/// Whether the stream is closed within a few seconds; a stream that sends nothing in that time is open.
fn closed(socket: &mut Socket) -> bool {
    let waiting = std::time::Duration::from_secs(3);
    socket.get_mut().set_read_timeout(Some(waiting)).unwrap();
    loop {
        match socket.read() {
            Ok(tungstenite::Message::Close(_)) => return true,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return false;
            }
            Err(_) => return true,
        }
    }
}

#[test]
fn a_stream_opened_with_a_token_ends_once_the_token_or_its_user_no_longer_allows_it() {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Administrator, "made-up password")
        .unwrap();
    users
        .create("cat", Role::Member, "made-up password")
        .unwrap();
    let clock = AccessClock::held(None);
    let server = serve_held(users.clone(), clock.clone());
    let at = server.address();
    let make = |name: &str, user: &str, days: u32| {
        let session = signed_in(at, user);
        let body =
            json!({ "name": name, "scopes": ["read", "control", "administration"], "days": days });
        let made = command(at, &session, "token.make", body);
        assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
        made.json()["secret"].as_str().unwrap().to_owned()
    };
    let moved = |clock: &AccessClock| clock.advance(std::time::Duration::from_secs(1));

    // A token that nothing happened to keeps its stream, however often the stream looks.
    let kept = make("kept", "ada", 30);
    let mut stream = stream_with(at, &kept);
    moved(&clock);
    assert!(
        !closed(&mut stream),
        "a token that goes on keeps its stream"
    );

    // Revoked.
    let revoked = make("revoked", "ada", 30);
    let mut stream = stream_with(at, &revoked);
    let ada = signed_in(at, "ada");
    let revoke = command(at, &ada, "token.revoke", json!({ "name": "revoked" }));
    assert_eq!(revoke.status, 200);
    moved(&clock);
    assert!(closed(&mut stream), "a revoked token's stream ends");

    // Ended.
    let ending = make("ending", "ada", 1);
    let mut stream = stream_with(at, &ending);
    clock.advance(std::time::Duration::from_secs(2 * 24 * 60 * 60));
    assert!(closed(&mut stream), "an ended token's stream ends");

    // Its user is given a lower role.
    let lowered = make("lowered", "bob", 30);
    let mut stream = stream_with(at, &lowered);
    users.set_role("bob", Role::Member).unwrap();
    moved(&clock);
    assert!(
        closed(&mut stream),
        "a stream ends when its token's user can do less"
    );

    // Its user is taken away.
    let removed = make("removed", "cat", 30);
    let mut stream = stream_with(at, &removed);
    users.remove("cat").unwrap();
    moved(&clock);
    assert!(closed(&mut stream), "a stream ends with its token's user");

    // The token that goes on still has its stream, and a new one.
    let mut stream = stream_with(at, &kept);
    moved(&clock);
    assert!(!closed(&mut stream));
}
