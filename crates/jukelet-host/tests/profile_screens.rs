//! The screens a profile sees (F-SCR-1, F-SCR-3, ADR 0011): those attached to it, without the placements it hides,
//! and with its own layout template, from the configuration document to the simulated deck.

mod common;

use common::*;
use jukelet_api::station::SwitchProfile;
use jukelet_api::surface::Screen;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;

const HOUSEHOLD: &str = r#"
schema: 1
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, mia, leo]
profiles:
  family: { name: Rodzina, home: stories }
  mia: { name: Mia, home: stories, screens: [stories] }
  leo:
    name: Leo
    home: stories
    screens: [stories, { screen: music, hidden-placements: [radio] }]
    layout-template: kids
templates:
  kids:
    slots:
      home: { anchor: bottom-right, action: nav.home }
screens:
  stories:
    name: Bajki
    placements:
      sam: { order: 10, label: Sam }
      to-music: { order: 20, screen: music, label: Muzyka }
  music:
    name: Muzyka
    placements:
      album: { order: 10, label: Album }
      radio: { order: 20, label: Radio }
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The deck's keys in words, row by row, as the API says them.
fn labels(home: &Household) -> Vec<String> {
    let shown = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    shown.keys.into_iter().map(|key| key.text).collect()
}

fn switch(home: &mut Household, profile: &str) {
    let switch = SwitchProfile {
        station: key("demo"),
        profile: key(profile),
    };
    home.node.switch_profile(&Caller::local(), &switch).unwrap();
    home.node.pump();
}

/// A profile sees the screens attached to it, without the placements it hides and those that open a screen it does
/// not have, and with the slots of its own template; one without a list sees them all, as the household has them.
#[test]
fn each_profile_sees_its_own_screens() {
    let mut home = household(HOUSEHOLD);
    assert_eq!(labels(&home), ["Sam", "Muzyka", "", "", "", ""]);
    home.press(0, 1);
    assert_eq!(labels(&home), ["Album", "Radio", "", "", "", ""]);

    // Mia has no music: its key is not on her stories.
    switch(&mut home, "mia");
    assert_eq!(labels(&home), ["Sam", "", "", "", "", ""]);

    // Leo has music without the radio, and the "home" of his template, which shows away from his home.
    switch(&mut home, "leo");
    home.press(0, 1);
    assert_eq!(labels(&home), ["Album", "", "", "", "", "🏠"]);
    home.press(1, 2);
    assert_eq!(labels(&home), ["Sam", "Muzyka", "", "", "", ""]);
}

/// What a profile attaches, hides and takes as its template is checked, each where it is written.
#[test]
fn what_a_profile_attaches_is_checked() {
    let cases = [
        (
            "screens: [stories]",
            "screens: [stories, jazz]",
            "profiles.mia.screens.1",
            "there is no screen 'jazz'",
        ),
        (
            "screens: [stories]",
            "screens: [stories, stories]",
            "profiles.mia.screens.1",
            "the screen 'stories' is attached already",
        ),
        (
            "{ screen: music, hidden-placements: [radio] }",
            "{ screen: music, hidden-placements: [jazz] }",
            "profiles.leo.screens.1.hidden-placements",
            "the screen 'music' has no placement 'jazz'",
        ),
        (
            "screens: [stories]",
            "screens: [music]",
            "profiles.mia.home",
            "the home screen 'stories' is not among the profile's screens; attach it",
        ),
        (
            "layout-template: kids",
            "layout-template: grown-ups",
            "profiles.leo.layout-template",
            "there is no template 'grown-ups'",
        ),
    ];
    for (old, new, path, message) in cases {
        assert!(HOUSEHOLD.contains(old), "{old}");
        let found = parse(&HOUSEHOLD.replacen(old, new, 1), "home.yaml").unwrap_err();
        assert!(
            (found.iter()).any(|problem| problem.path.as_deref() == Some(path)
                && problem.to_string().contains(message)),
            "{new}: {found:?}"
        );
    }
}

/// A fixed layout of a screen without a template of its own is checked against the template of each profile that
/// sees it, as it is against the household's: a placement may not be where the profile's slot is.
#[test]
fn a_fixed_layout_is_checked_against_a_profiles_template() {
    let fixed = HOUSEHOLD.replacen(
        "      radio: { order: 20, label: Radio }\n",
        "      radio: { order: 20, label: Radio }\n    layout:\n      mode: fixed\n      variants:\n        \
         3x2: { album: [1, 1], radio: [2, 3] }\n",
        1,
    );
    let found = parse(&fixed, "home.yaml").unwrap_err();
    assert!(
        (found.iter()).any(|problem| problem.path.as_deref()
            == Some("profiles.leo.layout-template")
            && problem.to_string().contains("on the screen 'music'")),
        "{found:?}"
    );
    // A screen with a template of its own, here none, does not take the profile's.
    let own = fixed.replacen(
        "    name: Muzyka\n",
        "    name: Muzyka\n    template: false\n",
        1,
    );
    let parsed = parse(&own, "home.yaml");
    assert!(parsed.is_ok(), "{:?}", parsed.err());
}

/// The screens the node makes, as the one to choose a profile, have the active profile's template too.
#[test]
fn the_screens_the_node_makes_have_the_active_profiles_template() {
    let document = HOUSEHOLD.replacen(
        "      to-music: { order: 20, screen: music, label: Muzyka }\n",
        "      to-music: { order: 20, screen: music, label: Muzyka }\n      \
         who: { order: 30, action: profile.switcher }\n",
        1,
    );
    let mut home = household(&document);
    home.press(0, 2);
    let family = labels(&home);
    switch(&mut home, "leo");
    home.press(0, 2);
    let leo = labels(&home);
    assert_ne!(family[5], "🏠", "{family:?}");
    assert_eq!(leo[5], "🏠", "{leo:?}");
}

/// A screen that a change of the configuration takes from the active profile while a deck shows it is left for the
/// profile's home, as a screen the library no longer has.
#[test]
fn a_screen_taken_from_the_profile_is_left() {
    let mut home = household(HOUSEHOLD);
    switch(&mut home, "leo");
    home.press(0, 1);
    assert_eq!(labels(&home)[0], "Album");

    let without = HOUSEHOLD.replacen(
        "    screens: [stories, { screen: music, hidden-placements: [radio] }]",
        "    screens: [stories]",
        1,
    );
    let config = parse(&without, "home.yaml").unwrap();
    assert_eq!(home.node.apply(&config, &home.plugins), Ok(true));
    home.node.pump();
    assert_eq!(labels(&home), ["Sam", "", "", "", "", ""]);
}

/// A change of the active profile's template reaches the screens the node makes that a deck shows: here the switcher,
/// which Leo's `false` leaves without any template (found by the review of A4).
#[test]
fn a_changed_profile_template_reaches_the_screens_the_node_makes() {
    let document = HOUSEHOLD.replacen(
        "      to-music: { order: 20, screen: music, label: Muzyka }\n",
        "      to-music: { order: 20, screen: music, label: Muzyka }\n      \
         who: { order: 30, action: profile.switcher }\n",
        1,
    );
    let mut home = household(&document);
    switch(&mut home, "leo");
    home.press(0, 2);
    assert_eq!(labels(&home)[5], "🏠");

    let none = document.replacen("layout-template: kids", "layout-template: false", 1);
    let config = parse(&none, "home.yaml").unwrap();
    assert_eq!(home.node.apply(&config, &home.plugins), Ok(true));
    home.node.pump();
    let shown = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .unwrap();
    assert_eq!(shown.screen.to_string(), "@profiles");
    assert_ne!(labels(&home)[5], "🏠", "{:?}", labels(&home));
}

/// A misspelt field of an attached screen is said by its name.
#[test]
fn a_misspelt_field_of_an_attached_screen_is_named() {
    let misspelt = HOUSEHOLD.replacen("hidden-placements: [radio]", "hidden-placement: [radio]", 1);
    let found = parse(&misspelt, "home.yaml").unwrap_err();
    assert!(
        (found.iter()).any(|problem| problem
            .to_string()
            .contains("unknown field `hidden-placement`")),
        "{found:?}"
    );
}

/// `screen.users` names the profiles that have a screen: those that attach it, and those without a list (D31).
#[test]
fn the_users_of_a_screen_are_the_profiles_that_have_it() {
    use jukelet_api::screen::Users;
    let home = household(HOUSEHOLD);
    let users = |screen: &str| {
        let users = home.node.screen_users(
            &Caller::local(),
            &Users {
                screen: key(screen),
            },
        );
        users.map(|used| {
            used.profiles
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(users("stories").unwrap(), ["family", "leo", "mia"]);
    assert_eq!(users("music").unwrap(), ["family", "leo"]);
    let refused = users("jazz").unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("no-such-screen"));
    assert_eq!(refused.message, "there is no screen 'jazz'");
}
