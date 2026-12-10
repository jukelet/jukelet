//! The behaviour cascade (ADR 0010, F-BEH-1): values set at the places of a configuration, found from the highest
//! rung down, with the place they come from, and validation that says where a value may be set.

use jukelet_core::behaviour::{
    BehaviourKey, Context, Definition, Definitions, Kind, Place, Places, Value,
};
use jukelet_core::config::{Config, Document, Problem, validate, validate_with};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;
use serde_json::{Value as Json, json};

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn slug(text: &str) -> Slug {
    text.parse().unwrap()
}

fn behaviour(text: &str) -> BehaviourKey {
    text.parse().unwrap()
}

const STORY: &str = "itm_0000000000000000000000000a";
const SONG: &str = "itm_0000000000000000000000000b";

fn story() -> ItemId {
    STORY.parse().unwrap()
}

/// Behaviours made up for the tests: one for everywhere, one that only items and placements set, one for albums
/// and folders only.
fn definitions() -> Definitions {
    Definitions::default()
        .with(Definition {
            key: behaviour("test.mood"),
            kind: Kind::OneOf(["calm", "lively", "loud"].map(String::from).to_vec()),
            default: Value::Text("calm".into()),
            applies_to: vec![],
            places: Places::EVERYWHERE,
        })
        .with(Definition {
            key: behaviour("test.caption"),
            kind: Kind::Text,
            default: Value::Text(String::new()),
            applies_to: vec![],
            places: Places {
                household: false,
                item_type: false,
                screen: false,
                placement: true,
                item: true,
            },
        })
        .with(Definition {
            key: behaviour("test.open.play"),
            kind: Kind::Boolean,
            default: Value::Boolean(false),
            applies_to: vec![ItemType::Album, ItemType::Folder],
            places: Places::EVERYWHERE,
        })
}

/// A household of two profiles and two screens, with `extra` merged into its top level.
fn document(extra: Json) -> Document {
    let mut document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": { "output": "speaker/one", "default-profile": "mia" }
        },
        "profiles": {
            "mia": { "name": "Mia", "home": "stories" },
            "leo": { "name": "Leo", "home": "stories" }
        },
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "story": { "item": STORY },
                    "song": { "item": SONG }
                }
            },
            "music": {
                "name": "Music",
                "placements": { "story": { "item": STORY } }
            }
        }
    });
    merge(&mut document, extra);
    serde_json::from_value(document).unwrap()
}

/// Merges maps by key, as layers do.
fn merge(into: &mut Json, from: Json) {
    match (into, from) {
        (Json::Object(into), Json::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Json::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

fn config(extra: Json) -> Config {
    validate_with(&document(extra), &definitions()).expect("the document is valid")
}

fn problems(extra: Json) -> Vec<(String, String)> {
    let problems =
        validate_with(&document(extra), &definitions()).expect_err("the document is not valid");
    (problems.into_iter())
        .map(|Problem { path, message }| (path, message))
        .collect()
}

/// A value of `test.mood` at every place of the ladder, each naming its rung.
fn everywhere() -> Json {
    json!({
        "behaviours": {
            "test.mood": "calm",
            "album": { "test.mood": "calm" }
        },
        "profiles": {
            "mia": {
                "behaviours": {
                    "test.mood": "lively",
                    "album": { "test.mood": "lively" }
                }
            }
        },
        "screens": {
            "stories": {
                "behaviours": {
                    "test.mood": "calm",
                    "profiles": { "mia": { "test.mood": "lively" } }
                },
                "placements": {
                    "story": {
                        "behaviours": {
                            "test.mood": "loud",
                            "profiles": { "mia": { "test.mood": "loud" } }
                        }
                    }
                }
            }
        },
        "items": {
            STORY: {
                "test.mood": "loud",
                "profiles": { "mia": { "test.mood": "lively" } }
            }
        }
    })
}

fn mia_on_stories<'a>(mia: &'a ConfigKey, stories: &'a ConfigKey, story: &'a Slug) -> Context<'a> {
    Context {
        profile: Some(mia),
        item_type: Some(ItemType::Album),
        screen: Some(stories),
        placement: Some(story),
        item: Some(self::story()),
        mode: None,
    }
}

#[test]
fn every_rung_is_found_from_the_highest_down_with_its_place() {
    let config = config(everywhere());
    let (mia, stories, story) = (key("mia"), key("stories"), slug("story"));
    let context = mia_on_stories(&mia, &stories, &story);
    let mood = behaviour("test.mood");

    let found = config.behaviours.explain(&mood, &context).unwrap();
    let places: Vec<(u8, Option<String>)> = (found.iter())
        .map(|resolved| (resolved.place.rung(), resolved.place.path(&mood)))
        .collect();
    let path = |text: &str| Some(format!("{text}.test.mood"));
    assert_eq!(
        places,
        [
            (
                9,
                path("screens.stories.placements.story.behaviours.profiles.mia")
            ),
            (9, path(&format!("items.{STORY}.profiles.mia"))),
            (8, path("screens.stories.placements.story.behaviours")),
            (8, path(&format!("items.{STORY}"))),
            (7, path("screens.stories.behaviours.profiles.mia")),
            (6, path("screens.stories.behaviours")),
            (5, path("profiles.mia.behaviours.album")),
            (4, path("profiles.mia.behaviours")),
            (3, path("behaviours.album")),
            (2, path("behaviours")),
            (1, None),
        ]
    );
    let resolved = config.behaviours.resolve(&mood, &context).unwrap();
    assert_eq!(resolved, found[0]);
    assert_eq!(resolved.value, &Value::Text("loud".into()));
    assert_eq!(
        resolved.place,
        Place::Placement {
            screen: stories.clone(),
            placement: story.clone(),
            profile: Some(mia.clone()),
        }
    );
    assert_eq!(
        config.behaviours.value(mood.as_str(), &context),
        Some(resolved.value)
    );
}

#[test]
fn nothing_set_gives_the_built_in_default() {
    let config = config(json!({}));
    let mood = behaviour("test.mood");
    let resolved = config
        .behaviours
        .resolve(&mood, &Context::default())
        .unwrap();
    assert_eq!(resolved.value, &Value::Text("calm".into()));
    assert_eq!(resolved.place, Place::BuiltIn);
    assert_eq!(resolved.place.rung(), 1);
    assert_eq!(resolved.place.path(&mood), None);
}

#[test]
fn a_behaviour_that_is_not_defined_has_no_value() {
    let config = config(json!({}));
    let unknown = behaviour("test.unknown");
    assert_eq!(
        config.behaviours.resolve(&unknown, &Context::default()),
        None
    );
    assert_eq!(
        config
            .behaviours
            .value(unknown.as_str(), &Context::default()),
        None
    );
    assert_eq!(
        config.behaviours.explain(&unknown, &Context::default()),
        None
    );
}

#[test]
fn a_placement_wins_over_its_item_and_a_profile_over_everyone() {
    let config = config(json!({
        "screens": { "stories": { "placements": { "story": {
            "behaviours": { "test.mood": "lively" }
        } } } },
        "items": { STORY: { "test.mood": "loud", "profiles": { "mia": { "test.mood": "calm" } } } }
    }));
    let (mia, leo, stories, story) = (key("mia"), key("leo"), key("stories"), slug("story"));
    let mood = behaviour("test.mood");
    let on = |profile: &ConfigKey| {
        let context = Context {
            profile: Some(profile),
            ..mia_on_stories(&mia, &stories, &story)
        };
        let resolved = config.behaviours.resolve(&mood, &context).unwrap();
        (resolved.value.clone(), resolved.place.rung())
    };
    // Rung 9, the item for Mia, is above rung 8, the placement for everyone.
    assert_eq!(on(&mia), (Value::Text("calm".into()), 9));
    // For Leo the placement wins over the item on rung 8.
    assert_eq!(on(&leo), (Value::Text("lively".into()), 8));
}

#[test]
fn rungs_the_context_does_not_reach_are_passed_over() {
    let config = config(everywhere());
    let (mia, leo, stories, music, story) = (
        key("mia"),
        key("leo"),
        key("stories"),
        key("music"),
        slug("story"),
    );
    let mood = behaviour("test.mood");
    let rungs = |context: Context| -> Vec<u8> {
        (config.behaviours.explain(&mood, &context).unwrap().iter())
            .map(|resolved| resolved.place.rung())
            .collect()
    };
    // Without a profile, no value for one applies.
    let everyone = Context {
        profile: None,
        ..mia_on_stories(&mia, &stories, &story)
    };
    assert_eq!(rungs(everyone), [8, 8, 6, 3, 2, 1]);
    // Another profile does not see Mia's values.
    let for_leo = Context {
        profile: Some(&leo),
        ..mia_on_stories(&mia, &stories, &story)
    };
    assert_eq!(rungs(for_leo), [8, 8, 6, 3, 2, 1]);
    // On another screen, the item is still the item, and the placement of the same key there is another one.
    let on_music = Context {
        screen: Some(&music),
        ..mia_on_stories(&mia, &stories, &story)
    };
    assert_eq!(rungs(on_music), [9, 8, 5, 4, 3, 2, 1]);
    // An item without a type, outside any screen.
    let bare = Context {
        profile: Some(&mia),
        item: Some(self::story()),
        ..Context::default()
    };
    assert_eq!(rungs(bare), [9, 8, 4, 2, 1]);
}

#[test]
fn values_of_other_behaviours_and_types_do_not_answer() {
    let config = config(json!({
        "behaviours": { "folder": { "test.open.play": true } },
        "items": { STORY: { "test.caption": "Once upon a time" } }
    }));
    let play = behaviour("test.open.play");
    let album = Context {
        item_type: Some(ItemType::Album),
        item: Some(story()),
        ..Context::default()
    };
    let resolved = config.behaviours.resolve(&play, &album).unwrap();
    assert_eq!(
        (resolved.value, resolved.place),
        (&Value::Boolean(false), Place::BuiltIn)
    );
    let folder = Context {
        item_type: Some(ItemType::Folder),
        ..album
    };
    let resolved = config.behaviours.resolve(&play, &folder).unwrap();
    assert_eq!(resolved.value, &Value::Boolean(true));
    assert_eq!(
        resolved.place,
        Place::ItemType {
            item_type: ItemType::Folder,
            profile: None
        }
    );
}

#[test]
fn a_behaviour_has_its_default_for_an_item_of_a_type_it_does_not_apply_to() {
    let config = config(json!({
        "behaviours": { "test.open.play": true },
        "items": { STORY: { "test.open.play": true } }
    }));
    let play = behaviour("test.open.play");
    let of = |item_type: Option<ItemType>| {
        let context = Context {
            item_type,
            item: Some(story()),
            ..Context::default()
        };
        let found = config.behaviours.explain(&play, &context).unwrap();
        let rungs: Vec<u8> = found.iter().map(|found| found.place.rung()).collect();
        let value = config.behaviours.value(play.as_str(), &context).cloned();
        (value, rungs)
    };
    assert_eq!(
        of(Some(ItemType::Album)),
        (Some(Value::Boolean(true)), vec![8, 2, 1])
    );
    assert_eq!(of(None), (Some(Value::Boolean(true)), vec![8, 2, 1]));
    assert_eq!(
        of(Some(ItemType::Track)),
        (Some(Value::Boolean(false)), vec![1])
    );
}

#[test]
fn validation_says_what_is_wrong_and_where() {
    let found = problems(json!({
        "behaviours": {
            "test.moods": "calm",
            "Test.Mood": "calm",
            "mood": "calm",
            "track": { "test.open.play": true },
            "album": "play",
            "profiles": {}
        },
        "profiles": { "mia": { "behaviours": { "test.caption": "Mia", "profiles": {} } } },
        "screens": { "stories": {
            "behaviours": {
                "test.mood": "quiet",
                "album": { "test.mood": "calm" },
                "profiles": {
                    "tom": { "test.mood": "calm" },
                    "leo": "calm",
                    "mia": { "album": { "test.mood": "calm" } }
                }
            },
            "placements": { "story": { "behaviours": {
                "test.caption": 1,
                "profiles": { "leo": { "test.open.play": "yes" } }
            } } }
        } },
        "items": { STORY: { "profiles": [] } }
    }));
    let expected = [
        (
            "behaviours.Test.Mood",
            "a behaviour is written as '<namespace>.<name>' in lower-case words, as 'core.next'; found 'Test.Mood'",
        ),
        (
            "behaviours.album",
            "the behaviours of an item type are a map, as in 'album: { core.next: none }'; found \"play\"",
        ),
        (
            "behaviours.mood",
            "there is no behaviour or item type 'mood'; a behaviour is written as '<namespace>.<name>', and the \
             item types are artist, album, track, playlist, podcast, episode, station, file, folder, collection \
             and series",
        ),
        (
            "behaviours.profiles",
            "there is no behaviour or item type 'profiles'; the values of a profile are written in its own \
             `behaviours`",
        ),
        (
            "behaviours.test.moods",
            "there is no behaviour 'test.moods'; there are test.caption, test.mood and test.open.play",
        ),
        (
            "behaviours.track.test.open.play",
            "the behaviour 'test.open.play' applies to album and folder, not to track",
        ),
        (
            "profiles.mia.behaviours.test.caption",
            "the behaviour 'test.caption' is not set on the household; it is set on placements and items",
        ),
        (
            "profiles.mia.behaviours.profiles",
            "there is no behaviour or item type 'profiles'; a profile's `behaviours` are its own, and another \
             profile's are written in that profile",
        ),
        (
            "screens.stories.behaviours.profiles.mia.album",
            "values by item type are written in the household's or a profile's `behaviours`; 'album' is not a \
             behaviour",
        ),
        (
            "screens.stories.behaviours.album",
            "values by item type are written in the household's or a profile's `behaviours`; 'album' is not a \
             behaviour",
        ),
        (
            "screens.stories.behaviours.profiles.leo",
            "the values of a profile are a map of behaviours; found \"calm\"",
        ),
        (
            "screens.stories.behaviours.profiles.tom",
            "there is no profile 'tom'",
        ),
        (
            "screens.stories.behaviours.test.mood",
            "'test.mood' is one of calm, lively, loud; found \"quiet\"",
        ),
        (
            "screens.stories.placements.story.behaviours.profiles.leo.test.open.play",
            "'test.open.play' is true or false; found \"yes\"",
        ),
        (
            "screens.stories.placements.story.behaviours.test.caption",
            "'test.caption' is a text; found 1",
        ),
        (
            &format!("items.{STORY}.profiles"),
            "`profiles` is a map from a profile to its values; found []",
        ),
    ];
    let mut found = found;
    found.sort();
    let mut expected: Vec<(String, String)> = (expected.iter())
        .map(|(path, message)| (path.to_string(), message.to_string()))
        .collect();
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
fn the_behaviours_of_this_program_are_the_overrides_of_items() {
    let problems = validate(&document(json!({
        "behaviours": { "core.repeat": "none", "core.label": "All" },
        "screens": { "stories": { "behaviours": { "core.hidden": true } } },
        "items": { STORY: {
            "core.label": 1,
            "core.icon": { "emoji": "📖", "colour": "red" },
            "profiles": { "mia": {
                "core.icon": { "file": "../outside.png" },
                "core.hidden": "yes"
            } }
        } }
    })))
    .expect_err("the document is not valid");
    let mut found: Vec<(String, String)> = (problems.into_iter())
        .map(|Problem { path, message }| (path, message))
        .collect();
    found.sort();
    let item = |rest: &str| format!("items.{STORY}.{rest}");
    let mut expected = vec![
        (
            "behaviours.core.label".to_string(),
            "the behaviour 'core.label' is not set on the household; it is set on items".to_string(),
        ),
        (
            "behaviours.core.repeat".into(),
            "there is no behaviour 'core.repeat'; there are core.favourite.to-account, core.gesture.long-press, core.hidden, core.icon, core.label, core.letters.groups, core.next, core.on-enter, core.resume, core.series.mode and core.sort".into(),
        ),
        (
            "screens.stories.behaviours.core.hidden".into(),
            "the behaviour 'core.hidden' is not set on screens; it is set on items".into(),
        ),
        (
            item("core.icon"),
            "the icon 'core.icon' has an emoji, a file, or both; 'colour' is neither".into(),
        ),
        (item("core.label"), "'core.label' is a text; found 1".into()),
        (
            item("profiles.mia.core.hidden"),
            "'core.hidden' is true or false; found \"yes\"".into(),
        ),
        (
            item("profiles.mia.core.icon"),
            "a picture file is named by its path relative to the folder of the configuration, with `/` between \
             folders, and stays inside it: no `..` and no empty folder names"
                .into(),
        ),
    ];
    expected.sort();
    assert_eq!(found, expected);
    // Valid values, and empty maps, which are no values.
    let valid = json!({
        "behaviours": {},
        "items": {
            STORY: {
                "core.label": "Sezon 1",
                "core.icon": { "file": "./tiles/one.png", "emoji": "1️⃣" },
                "profiles": { "mia": { "core.hidden": true, "core.icon": { "file": "a.png", "emoji": null } } }
            },
            SONG: {}
        },
        "screens": { "stories": { "behaviours": { "profiles": { "mia": {} } } } }
    });
    let config = validate(&document(valid)).expect("the document is valid");
    let context = Context {
        item: Some(story()),
        ..Context::default()
    };
    assert_eq!(
        config.behaviours.value("core.icon", &context),
        Some(&Value::Icon(Some(jukelet_domain::tile::Icon::Picture {
            image: jukelet_domain::tile::ImageRef::File("tiles/one.png".into()),
            instead: Some("1️⃣".into()),
            as_given: false,
        })))
    );
    assert_eq!(
        config.behaviours.value("core.label", &context),
        Some(&Value::Text("Sezon 1".into()))
    );
    assert_eq!(
        config.behaviours.value("core.hidden", &context),
        Some(&Value::Boolean(false))
    );
}

#[test]
fn an_item_type_is_written_as_the_domain_model_names_it() {
    for item_type in ItemType::ALL {
        assert_eq!(item_type.as_str().parse(), Ok(item_type));
        assert_eq!(item_type.to_string(), item_type.as_str());
    }
    assert_eq!("Album".parse::<ItemType>(), Err(()));
}

#[test]
fn a_behaviour_key_has_a_namespace_and_a_name() {
    for valid in [
        "core.next",
        "core.gesture.long-press",
        "weather.units",
        "a1.b-2",
    ] {
        assert_eq!(valid.parse::<BehaviourKey>().unwrap().as_str(), valid);
    }
    for invalid in [
        "next",
        "core.",
        ".next",
        "core..next",
        "Core.next",
        "core.next!",
        "",
    ] {
        assert!(invalid.parse::<BehaviourKey>().is_err(), "{invalid}");
    }
}

#[test]
#[should_panic(expected = "the default of 'test.bad' is not one of its values")]
fn a_default_must_be_a_value_of_its_kind() {
    let _ = Definitions::default().with(Definition {
        key: behaviour("test.bad"),
        kind: Kind::OneOf(vec!["a".into()]),
        default: Value::Text("b".into()),
        applies_to: vec![],
        places: Places::EVERYWHERE,
    });
}

#[test]
#[should_panic(expected = "'test.nowhere' has no place where a value may be set")]
fn a_definition_has_a_place_for_its_values() {
    let _ = Definitions::default().with(Definition {
        key: behaviour("test.nowhere"),
        kind: Kind::Boolean,
        default: Value::Boolean(false),
        applies_to: vec![],
        places: Places {
            household: false,
            item_type: false,
            screen: false,
            placement: false,
            item: false,
        },
    });
}

/// A mode's values are above every other place, wherever the mode is active (rung 10, D157): by item type first, then
/// for every item; they are written as the household's are.
#[test]
fn a_modes_values_are_above_every_other_rung_while_it_is_active() {
    let mut written = everywhere();
    merge(
        &mut written,
        json!({ "modes": { "evening": { "name": "Evening", "behaviours": {
            "test.mood": "calm",
            "album": { "test.mood": "loud" }
        } } } }),
    );
    let config = config(written);
    let (mia, stories, story, evening) =
        (key("mia"), key("stories"), slug("story"), key("evening"));
    let mood = behaviour("test.mood");
    let under = Context {
        mode: Some(&evening),
        ..mia_on_stories(&mia, &stories, &story)
    };
    let found = config.behaviours.explain(&mood, &under).unwrap();
    let places: Vec<(u8, Option<String>)> = (found.iter())
        .take(2)
        .map(|resolved| (resolved.place.rung(), resolved.place.path(&mood)))
        .collect();
    assert_eq!(
        places,
        [
            (10, Some("modes.evening.behaviours.album.test.mood".into())),
            (10, Some("modes.evening.behaviours.test.mood".into())),
        ]
    );
    assert_eq!(found[0].value, &Value::Text("loud".into()));
    assert_eq!(
        found[0].place,
        Place::Mode {
            mode: evening.clone(),
            item_type: Some(ItemType::Album)
        }
    );
    // Without the mode, its values are nowhere.
    let without = config
        .behaviours
        .explain(&mood, &mia_on_stories(&mia, &stories, &story))
        .unwrap();
    assert!(without.iter().all(|resolved| resolved.place.rung() < 10));

    // A behaviour that the household cannot set, a mode cannot either.
    let mut wrong = everywhere();
    merge(
        &mut wrong,
        json!({ "modes": { "evening": { "name": "Evening", "behaviours": { "test.caption": "Quiet" } } } }),
    );
    let found = problems(wrong);
    assert!(
        found
            .iter()
            .any(|(path, _)| path == "modes.evening.behaviours.test.caption"),
        "{found:?}"
    );
}
