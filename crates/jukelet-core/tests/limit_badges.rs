//! The standing badge of a limit (F-RULE-5, D145, row B4 of 0.3): the key of an item that a `play: deny` with the badge
//! `limit` denies to the active profile shows 🌙 before it is pressed, and so do the keys of a folder, a collection and a
//! screen of the library whose items are all denied so, which a press does not enter (the PoC's closed category, S-23).
//! A press that such a rule refuses hears the words of its feedback (F-RULE-5, row D4).

use jukelet_core::config::{Config, validate};
use jukelet_core::message::{HOUSEHOLD_WORDS, Language, Value as MessageValue};
use jukelet_core::rules::FeedbackBadge;
use jukelet_core::storage::Write;
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, REFUSAL_KIND, Refusal, Setup, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const WOLF: &str = "itm_0000000000000000000000001a";
const BEAR: &str = "itm_0000000000000000000000001b";
const SONG: &str = "itm_0000000000000000000000000b";
const FOLDER: &str = "itm_0000000000000000000000002a";
const WOLF_KEY: usize = 0;
const BEAR_KEY: usize = 1;
const SONG_KEY: usize = 2;
const STORIES_KEY: usize = 3;
const TALES_KEY: usize = 4;
const FOLDER_KEY: usize = 5;
const MIXED_KEY: usize = 6;

/// 2026-12-03 in Warsaw (UTC+1), 12:00.
const NOON: u64 = 1_796_295_600_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// A story of the folder of stories.
fn story(item: &str, title: &str) -> Item {
    Item {
        ancestors: vec![id(FOLDER)],
        ..track(item, title)
    }
}

fn track(item: &str, title: &str) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(ItemType::Track),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// The stories of the folder are closed to Mia with the badge `badge`: at once, or after `after` of them a day.
fn closed(badge: &str, after: Option<u32>) -> Json {
    let mut rule = json!({
        "scope": { "profile": "mia" },
        "then": [ {
            "restrict": { "play": "deny", "items": [FOLDER] },
            "feedback": { "badge": badge }
        } ]
    });
    if let Some(after) = after {
        rule["counter"] =
            json!({ "name": "stories", "window": "day", "counts": { "items": [FOLDER] } });
        rule["if"] = json!({ "counter": "stories", "at-least": after });
    }
    json!({ "stories-closed": rule })
}

fn config(rules: Json) -> Config {
    validate(&serde_json::from_value(document(rules)).unwrap()).expect("the document is valid")
}

fn document(rules: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "mia",
            "selectable-profiles": ["mia", "dad"]
        } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "wolf": { "order": 1, "item": WOLF },
                    "bear": { "order": 2, "item": BEAR },
                    "song": { "order": 3, "item": SONG },
                    "stories": { "order": 4, "screen": "stories" },
                    "tales": { "order": 5, "collection": "tales" },
                    "folder": { "order": 6, "item": FOLDER },
                    "mixed": { "order": 7, "screen": "mixed" },
                    "dad": { "order": 8, "action": "profile.switch", "with": { "profile": "dad" } }
                }
            },
            "stories": {
                "name": "Stories",
                "placements": {
                    "back": { "order": 1, "action": "nav.back" },
                    "wolf": { "order": 2, "item": WOLF },
                    "bear": { "order": 3, "item": BEAR }
                }
            },
            "mixed": {
                "name": "Mixed",
                "placements": {
                    "wolf": { "order": 1, "item": WOLF },
                    "song": { "order": 2, "item": SONG }
                }
            }
        },
        "collections": { "tales": { "name": "Tales", "static": [WOLF, BEAR] } },
        "rules": rules
    })
}

fn output() -> ConfigKey {
    key("speaker/one")
}

/// A node at noon with its deck attached; what the deck was shown last.
fn start(config: &Config) -> (Core, Vec<Output>) {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            story(WOLF, "Wolf"),
            story(BEAR, "Bear"),
            track(SONG, "Song"),
            Item {
                forms: Vec::new(),
                item_type: Some(ItemType::Folder),
                has_children: true,
                ..track(FOLDER, "Stories")
            },
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: config.collections.clone(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    for collection in jukelet_core::RESTORED {
        core.step(Input::Restored {
            collection: (*collection).into(),
            records: Vec::new(),
        });
    }
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: 1_000,
            unix_ms: NOON,
            synchronised: true,
            offset_s: 3600,
        },
    });
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let shown = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 8).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    (core, shown)
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// The tiles last shown on the deck, and their screen.
fn tiles(outputs: &[Output]) -> Option<(ScreenId, Vec<Tile>)> {
    (outputs.iter().rev()).find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => {
            Some((screen.clone(), tiles.clone()))
        }
        _ => None,
    })
}

fn moon(tile: &Tile) -> bool {
    tile.badges.contains(&Badge {
        kind: BadgeKind::Limit,
        corner: Corner::TopRight,
    })
}

/// The keys of the home screen that show 🌙.
fn moons(outputs: &[Output]) -> Vec<usize> {
    let (screen, tiles) = tiles(outputs).expect("the deck is shown its tiles");
    assert_eq!(screen, ScreenId::Library(key("home")));
    (tiles.iter().enumerate())
        .filter(|(_, tile)| moon(tile))
        .map(|(index, _)| index)
        .collect()
}

fn limited(outputs: &[Output]) -> bool {
    outputs.iter().any(|output| {
        matches!(
            output,
            Output::Event(Event::PlayRefused {
                reason: Refusal::Restricted { rule, feedback },
                ..
            }) if *rule == key("stories-closed") && feedback.badge == FeedbackBadge::Limit
        )
    })
}

fn played(outputs: &[Output]) -> Option<PlayId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, .. }) => Some(*play),
        _ => None,
    })
}

#[test]
fn a_limit_shows_on_its_items_and_on_what_holds_only_them() {
    let (_, shown) = start(&config(closed("limit", None)));
    assert_eq!(
        moons(&shown),
        [WOLF_KEY, BEAR_KEY, STORIES_KEY, TALES_KEY, FOLDER_KEY]
    );
    assert!(!moons(&shown).contains(&SONG_KEY));
    assert!(
        !moons(&shown).contains(&MIXED_KEY),
        "a screen with an item that plays stays open"
    );
}

#[test]
fn a_lock_shows_only_when_a_press_meets_it() {
    let (mut core, shown) = start(&config(closed("lock", None)));
    assert_eq!(moons(&shown), Vec::<usize>::new());
    let (_, home) = tiles(&shown).unwrap();
    assert!(home.iter().all(|tile| tile.badges.is_empty()), "{home:?}");
    // The screen of stories still opens, and its stories are refused one by one (D97).
    let opened = press(&mut core, STORIES_KEY);
    assert_eq!(tiles(&opened).unwrap().0, ScreenId::Library(key("stories")));
}

#[test]
fn what_a_limit_closes_is_not_entered() {
    let (mut core, _) = start(&config(closed("limit", None)));

    let refused = press(&mut core, STORIES_KEY);
    assert!(
        refused.iter().any(|output| matches!(
            output,
            Output::Event(Event::ScreenRefused { screen, rule, feedback, .. })
                if *screen == key("stories")
                    && *rule == key("stories-closed")
                    && feedback.badge == FeedbackBadge::Limit
        )),
        "{refused:?}"
    );
    assert!(
        !refused
            .iter()
            .any(|output| matches!(output, Output::Event(Event::ScreenShown { .. })))
    );
    // The key is marked as refused and keeps its moon.
    let (screen, home) = tiles(&refused).unwrap();
    assert_eq!(screen, ScreenId::Library(key("home")));
    assert!(moon(&home[STORIES_KEY]));
    assert_eq!(
        rule_log(&refused),
        [jukelet_core::rule_log::What::Restricted {
            rule: key("stories-closed"),
            station: key("hall"),
            command: jukelet_core::rule_log::Command::Open {
                screen: "stories".into()
            },
        }]
    );

    for container in [FOLDER_KEY, TALES_KEY] {
        let refused = press(&mut core, container);
        assert!(limited(&refused), "{container}: {refused:?}");
        assert!(
            !refused
                .iter()
                .any(|output| matches!(output, Output::Effect(Effect::ListEntries { .. }))),
            "{container}: {refused:?}"
        );
    }
    assert!(played(&press(&mut core, SONG_KEY)).is_some());
}

#[test]
fn the_moon_follows_the_count_and_the_profile() {
    let (mut core, shown) = start(&config(closed("limit", Some(1))));
    assert_eq!(moons(&shown), Vec::<usize>::new());

    // The first story of the day plays and counts once it is heard; then the folder is closed, without a press.
    let play = played(&press(&mut core, WOLF_KEY)).expect("the first story plays");
    let heard = core.step(Input::TransportChanged {
        output: output(),
        play,
        state: Transport::Playing,
    });
    assert_eq!(
        moons(&heard),
        [WOLF_KEY, BEAR_KEY, STORIES_KEY, TALES_KEY, FOLDER_KEY]
    );
    assert!(limited(&press(&mut core, BEAR_KEY)));

    // Dad is not limited: the moons go when he is the active profile.
    let switched = press(&mut core, 7);
    assert_eq!(moons(&switched), Vec::<usize>::new());
}

fn rule_log(outputs: &[Output]) -> Vec<jukelet_core::rule_log::What> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == "rules" => {
                serde_json::from_slice::<jukelet_core::rule_log::Entry>(entry).ok()
            }
            _ => None,
        })
        .map(|entry| entry.what)
        .collect()
}

/// The words a step says, with their language and the surface whose press they answer.
fn said(outputs: &[Output]) -> Vec<(String, Language, Option<SurfaceId>)> {
    (outputs.iter())
        .filter_map(|step| match step {
            Output::Effect(Effect::Speak {
                output: spoken_on,
                message,
                language,
                kind,
                surface,
                ..
            }) if *spoken_on == output() && kind == REFUSAL_KIND => {
                assert_eq!(message.key, HOUSEHOLD_WORDS);
                let words = message.values.iter().find_map(|(name, value)| match value {
                    MessageValue::Text(text) if name == "words" => Some(text.clone()),
                    _ => None,
                });
                Some((words.expect("the words are its value"), *language, *surface))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_press_that_a_limit_refuses_hears_the_households_words_in_its_language() {
    let mut rules = closed("limit", None);
    rules["stories-closed"]["then"][0]["feedback"]["say"] =
        json!({ "pl-PL": " Na dziś bajki się skończyły. ", "en": "No more stories today." });
    let mut written = document(rules);
    written["profiles"]["mia"]["language"] = json!("pl");
    let config =
        validate(&serde_json::from_value(written).unwrap()).expect("the document is valid");
    let (mut core, shown) = start(&config);
    assert_eq!(said(&shown), []);

    // The screen of the library, the item, the folder and the collection: each refused press says it once.
    let words = (
        "Na dziś bajki się skończyły.".to_owned(),
        Language::Pl,
        Some(DECK),
    );
    for refused in [STORIES_KEY, WOLF_KEY, FOLDER_KEY, TALES_KEY] {
        let outputs = press(&mut core, refused);
        assert!(
            limited(&outputs)
                || (outputs.iter())
                    .any(|output| matches!(output, Output::Event(Event::ScreenRefused { .. }))),
            "{refused}: {outputs:?}"
        );
        assert_eq!(said(&outputs), std::slice::from_ref(&words), "{refused}");
    }
    // What plays says nothing.
    assert_eq!(said(&press(&mut core, SONG_KEY)), []);
}

#[test]
fn a_refusal_without_words_in_the_profiles_language_says_nothing() {
    let mut rules = closed("limit", None);
    rules["stories-closed"]["then"][0]["feedback"]["say"] =
        json!({ "pl": "Na dziś to już wszystko." });
    // Mia is spoken to in English, the language of a household that names none.
    let (mut core, _) = start(&config(rules));
    let refused = press(&mut core, WOLF_KEY);
    assert!(limited(&refused));
    assert_eq!(said(&refused), []);
}

#[test]
fn the_words_of_a_feedback_are_in_a_language_of_the_nodes_messages() {
    let mut rules = closed("limit", None);
    rules["stories-closed"]["then"][0]["feedback"]["say"] =
        json!({ "de": "Genug.", "en": " ", "pl": "Dość.", "pl-PL": "Dość!", "p!": "?" });
    let problems = validate(&serde_json::from_value(document(rules)).unwrap()).unwrap_err();
    let at = "rules.stories-closed.then.0.feedback.say";
    let problems: Vec<(String, String)> = (problems.into_iter())
        .map(|problem| (problem.path, problem.message))
        .collect();
    assert_eq!(
        problems,
        [
            (
                format!("{at}.de"),
                "words are said in a language of the node's messages, en, pl; found 'de'"
                    .to_owned()
            ),
            (
                format!("{at}.en"),
                "the words said are not empty".to_owned()
            ),
            (
                format!("{at}.p!"),
                "a language is a language tag, as 'pl' or 'en-GB'; found 'p!'".to_owned()
            ),
            (
                format!("{at}.pl-PL"),
                "the words in 'pl' are given twice".to_owned()
            ),
        ]
    );
}

/// Mia is spoken to in Polish, and the stories once closed say so in Polish.
fn saying(after: Option<u32>) -> Config {
    let mut rules = closed("limit", after);
    rules["stories-closed"]["then"][0]["feedback"]["say"] =
        json!({ "pl": "Na dziś bajki się skończyły." });
    let mut written = document(rules);
    written["profiles"]["mia"]["language"] = json!("pl");
    validate(&serde_json::from_value(written).unwrap()).expect("the document is valid")
}

#[test]
fn a_queue_that_a_limit_ends_by_itself_says_nothing() {
    let (mut core, _) = start(&saying(Some(1)));
    // The collection's list, whose first story plays with the other after it; then it counts once it is heard, and
    // the stories are closed.
    let (_, list) = tiles(&press(&mut core, TALES_KEY)).unwrap();
    assert_eq!(list[1].label, "Wolf");
    let play = played(&press(&mut core, 1)).expect("the collection plays");
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state: Transport::Playing,
    });
    core.step(Input::PositionChanged {
        output: output(),
        play,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    // It ends by itself: the next story of the queue is refused, and no one pressed anything.
    let ended = core.step(Input::TransportChanged {
        output: output(),
        play,
        state: Transport::Stopped,
    });
    assert!(limited(&ended), "{ended:?}");
    assert_eq!(said(&ended), []);
    // A press on the other story is refused and hears the words.
    assert_eq!(said(&press(&mut core, 2)).len(), 1);
}

#[test]
fn a_volume_ceiling_says_nothing() {
    let rules = json!({ "quiet": {
        "scope": { "profile": "mia" },
        "then": [ {
            "restrict": { "volume.max": 40 },
            "feedback": { "badge": "max", "say": { "pl": "Głośniej nie można." } }
        } ]
    } });
    let problems = validate(&serde_json::from_value(document(rules)).unwrap()).unwrap_err();
    assert!(
        problems
            .iter()
            .any(|problem| problem.path == "rules.quiet.then.0.feedback.say"
                && problem.message.starts_with("volume.max says nothing")),
        "{problems:?}"
    );
}
