//! The behaviour cascade on a node (ADR 0010, F-BEH-1): `behaviour.explain` answers with the value of a behaviour
//! and every place of the configuration that sets one, and a value that the program does not know is refused at
//! its line.

mod common;

use common::*;
use jukelet_api::behaviour::{Explain, Explained, Found};
use jukelet_api::error::ErrorKind;
use jukelet_api::station::SwitchProfile;
use jukelet_api::surface::Screen;
use jukelet_core::behaviour::{BehaviourKey, Definition, Definitions, Kind, Places, Value};
use jukelet_core::config::{Document, validate_with};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::ItemType;
use jukelet_domain::tile::ImageRef;
use jukelet_host::caller::Caller;
use jukelet_host::config::{Diagnostic, parse};
use serde_json::json;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// A behaviour made up for the test: what entering an album or a folder does.
fn definitions() -> Definitions {
    Definitions::default().with(Definition {
        key: "test.on-enter".parse::<BehaviourKey>().unwrap(),
        kind: Kind::OneOf(vec!["list".into(), "play".into()]),
        default: Value::Text("list".into()),
        applies_to: vec![ItemType::Album, ItemType::Folder],
        places: Places::EVERYWHERE,
    })
}

/// The household of the tests, with values of `test.on-enter` for the whole household, for albums, for the
/// profile `kid`, and on the placement `album`.
fn household_with_values() -> Household {
    let mut document: serde_json::Value = serde_saphyr::from_str(HOUSEHOLD).unwrap();
    let values = json!({
        "behaviours": { "album": { "test.on-enter": "play" } },
        "profiles": { "kid": { "name": "Kid", "home": "stories", "behaviours": { "test.on-enter": "play" } } },
    });
    document["behaviours"] = values["behaviours"].clone();
    document["stations"]["demo"]["selectable-profiles"] = json!(["family", "kid"]);
    document["profiles"]["kid"] = values["profiles"]["kid"].clone();
    document["screens"]["stories"]["placements"]["album"]["behaviours"] =
        json!({ "profiles": { "family": { "test.on-enter": "list" } } });
    let document: Document = serde_json::from_value(document).unwrap();
    let config = validate_with(&document, &definitions()).expect("the document is valid");
    household_of(&config)
}

fn explain(behaviour: &str) -> Explain {
    Explain {
        behaviour: behaviour.into(),
        profile: None,
        station: None,
        screen: None,
        placement: None,
        item: None,
        item_type: None,
    }
}

fn found(rung: u8, value: &str, path: Option<&str>) -> Found {
    Found {
        rung,
        value: json!(value),
        path: path.map(String::from),
    }
}

#[test]
fn explain_gives_the_value_and_every_place_that_sets_one() {
    let home = household_with_values();
    // On the placement, for the station's profile: the placement's value for it, which is the item's too.
    let query = Explain {
        screen: Some(key("stories")),
        placement: Some("album".parse().unwrap()),
        item_type: Some("album".into()),
        ..explain("test.on-enter")
    };
    assert_eq!(
        home.node.explain(&Caller::local(), &query),
        Ok(Explained {
            behaviour: "test.on-enter".into(),
            profile: Some(key("family")),
            value: json!("list"),
            found: vec![
                found(
                    9,
                    "list",
                    Some(
                        "screens.stories.placements.album.behaviours.profiles.family.test.on-enter"
                    )
                ),
                found(3, "play", Some("behaviours.album.test.on-enter")),
                found(1, "list", None),
            ],
        })
    );
    // For another profile, the placement's value for the family does not apply, and the profile's own does.
    let query = Explain {
        profile: Some(key("kid")),
        ..query
    };
    let explained = home.node.explain(&Caller::local(), &query).unwrap();
    assert_eq!(explained.value, json!("play"));
    assert_eq!(
        explained.found,
        [
            found(4, "play", Some("profiles.kid.behaviours.test.on-enter")),
            found(3, "play", Some("behaviours.album.test.on-enter")),
            found(1, "list", None),
        ]
    );
    // Without a profile, the station's active one: the kid's, once the station switched to it.
    let mut home = home;
    let switch = SwitchProfile {
        station: key("demo"),
        profile: key("kid"),
    };
    home.node.switch_profile(&Caller::local(), &switch).unwrap();
    let query = Explain {
        profile: None,
        ..query
    };
    let explained = home.node.explain(&Caller::local(), &query).unwrap();
    assert_eq!(explained.profile, Some(key("kid")));
    assert_eq!(explained.value, json!("play"));
    // Without anything else, the active profile's value over the default.
    let explained = home
        .node
        .explain(&Caller::local(), &explain("test.on-enter"))
        .unwrap();
    assert_eq!(
        explained.found,
        [
            found(4, "play", Some("profiles.kid.behaviours.test.on-enter")),
            found(1, "list", None),
        ]
    );
    // An item of a type the behaviour does not apply to has its default, whatever the places say.
    let query = Explain {
        item_type: Some("track".into()),
        ..query
    };
    let explained = home.node.explain(&Caller::local(), &query).unwrap();
    assert_eq!(explained.found, [found(1, "list", None)]);
}

#[test]
fn explain_refuses_what_is_not_there() {
    let home = household_with_values();
    let refused = |query: Explain| {
        let error = home
            .node
            .explain(&Caller::local(), &query)
            .expect_err("the query is refused");
        assert_eq!(error.kind, ErrorKind::Validation);
        (error.reason.unwrap(), error.message)
    };
    let reason = |reason: &str, message: &str| (reason.to_string(), message.to_string());
    assert_eq!(
        refused(explain("core.repeat")),
        reason("no-such-behaviour", "there is no behaviour 'core.repeat'")
    );
    assert_eq!(
        refused(explain("next")),
        reason("no-such-behaviour", "there is no behaviour 'next'")
    );
    let query = |change: fn(&mut Explain)| {
        let mut query = explain("test.on-enter");
        change(&mut query);
        query
    };
    assert_eq!(
        refused(query(|query| query.profile = Some(key("nobody")))),
        reason("no-such-profile", "there is no profile 'nobody'")
    );
    assert_eq!(
        refused(query(|query| query.screen = Some(key("nowhere")))),
        reason("no-such-screen", "there is no screen 'nowhere'")
    );
    assert_eq!(
        refused(query(
            |query| query.placement = Some("album".parse().unwrap())
        )),
        reason(
            "no-screen",
            "the placement 'album' is on a screen; name the screen"
        )
    );
    assert_eq!(
        refused(query(|query| {
            query.screen = Some("stories".parse().unwrap());
            query.placement = Some("nothing".parse().unwrap());
        })),
        reason(
            "no-such-placement",
            "the screen 'stories' has no placement 'nothing'"
        )
    );
    assert_eq!(
        refused(query(|query| query.item_type = Some("record".into()))),
        reason("no-such-item-type", "there is no item type 'record'")
    );
}

#[test]
fn a_behaviour_this_program_does_not_have_is_refused_at_its_line() {
    let document = format!(
        "{HOUSEHOLD}behaviours:\n  album:\n    core.repeat: none\nitems:\n  itm_0000000000000000000000000a:\n    \
         core.label: 1\n"
    );
    let problems: Vec<String> = (parse(&document, "home.yaml").expect_err("not valid").iter())
        .map(Diagnostic::to_string)
        .collect();
    let lines = HOUSEHOLD.lines().count();
    assert_eq!(
        problems,
        [
            format!(
                "home.yaml:{}:18: behaviours.album.core.repeat: there is no behaviour 'core.repeat'; there are \
                 core.favourite.to-account, core.gesture.long-press, core.hidden, core.icon, core.label, core.letters.groups, core.next, core.on-enter, core.resume, core.series.mode and core.sort",
                lines + 3
            ),
            format!(
                "home.yaml:{}:17: items.itm_0000000000000000000000000a.core.label: 'core.label' is a text; \
                 found 1",
                lines + 6
            ),
        ]
    );
}

#[test]
fn a_node_shows_items_with_their_overrides_and_reads_their_pictures() {
    let id = |external: &str| ItemId::derive(&"simulated-source".parse().unwrap(), external);
    let document = format!(
        "{HOUSEHOLD}items:\n  {sam}:\n    core.label: Strażak\n    core.icon: {{ file: tiles/sam.png, emoji: \"🚒\" }}\n  \
         {radio}:\n    core.hidden: true\n",
        sam = id("sam/1"),
        radio = id("trojka"),
    );
    let config = parse(&document, "home.yaml").expect("the document is valid");
    assert!(
        jukelet_host::pictures::in_config(&config)
            .contains(&ImageRef::File("tiles/sam.png".into())),
        "the picture of an item's icon is read"
    );
    let home = household_of(&config);
    let shown = home
        .node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .expect("the deck shows a screen");
    let labels: Vec<&str> = (shown.keys.iter())
        .map(|key| key.label.as_str())
        .filter(|label| !label.is_empty())
        .collect();
    // The radio is hidden for everyone; the placement of Sam has no label of its own, so the item's is shown.
    assert_eq!(labels, ["Strażak", "Kind of Blue", "Missing"]);
}
