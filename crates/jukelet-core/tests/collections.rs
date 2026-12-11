//! Collections (F-COL-1, row G2): a static list of items and smart ones made at the press, the latest or random entries
//! of a container and a profile's favourites. A collection is a container: `core.on-enter` lists it or plays it.

use std::collections::BTreeMap;

use jukelet_core::collection::{self, Rule, Whose};
use jukelet_core::config::{Config, validate};
use jukelet_core::storage::Record;
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId, Transport};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const PODCAST: &str = "itm_0000000000000000000000000a";
const ONE: &str = "itm_00000000000000000000000001";
const TWO: &str = "itm_00000000000000000000000002";
const THREE: &str = "itm_00000000000000000000000003";
/// An item no source describes.
const GONE: &str = "itm_00000000000000000000000009";

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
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
        item_type: Some(ItemType::Episode),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A home screen whose only placement is the collection `on`, with the collections and whatever else `extra` sets.
fn config(on: &str, extra: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "leo": { "name": "Leo", "home": "home" }
        },
        "screens": {
            "home": { "name": "Home", "placements": { "it": { "order": 1, "collection": on } } }
        },
        "collections": {
            "lullabies": { "name": "Lullabies", "static": [THREE, GONE, ONE] },
            "latest": { "name": "Latest", "smart": { "latest-children-of": PODCAST, "limit": 2 } },
            "random": { "name": "Random", "smart": { "random-of": PODCAST, "limit": 2 } },
            "mine": { "name": "Mine", "smart": { "favourites-of": "profile" } },
            "leos": { "name": "Leo's", "smart": { "favourites-of": "leo" } }
        }
    });
    merge(&mut document, extra);
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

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

fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![track(ONE, "One"), track(TWO, "Two"), track(THREE, "Three")],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: Default::default(),
        series: Vec::new(),
        collections: config.collections.clone(),
        trees: config.trees.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn effects(outputs: &[Output]) -> Vec<&Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles { .. }) | Output::Event(_) => None,
            Output::Effect(effect) => Some(effect),
        })
        .collect()
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            Output::Effect(_) => None,
        })
        .collect()
}

fn played(outputs: &[Output]) -> Option<ItemId> {
    events(outputs).into_iter().find_map(|event| match event {
        Event::PlayRequested { item, .. } => Some(*item),
        _ => None,
    })
}

/// The screen and the tiles last shown on the deck.
fn tiles(outputs: &[Output]) -> Option<(ScreenId, Vec<Tile>)> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => {
            Some((screen.clone(), tiles.clone()))
        }
        _ => None,
    })
}

/// The screen and the labels last shown on the deck, without the empty keys and "back".
fn shown(outputs: &[Output]) -> Option<(ScreenId, Vec<String>)> {
    tiles(outputs).map(|(screen, tiles)| {
        let labels = (tiles.into_iter())
            .filter(|tile| *tile != Tile::default() && !tile.label.is_empty())
            .map(|tile| tile.label)
            .collect();
        (screen, labels)
    })
}

fn podcast() -> Vec<Item> {
    let mut folder = track(TWO, "Season");
    folder.id = id("itm_00000000000000000000000004");
    folder.has_children = true;
    vec![
        track(ONE, "One"),
        track(TWO, "Two"),
        folder,
        track(THREE, "Three"),
    ]
}

#[test]
fn a_static_collection_is_a_key_named_after_it_that_lists_the_items_it_knows() {
    let config = config("lullabies", json!({}));
    let mut core = start(&config);
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let (_, labels) = shown(&home).expect("home is shown");
    assert_eq!(labels, ["Lullabies"]);
    // Entered, it lists its items in the order written; one no source describes is passed over.
    let entered = core.step(press(0));
    let lullabies = collection::id(&key("lullabies"));
    assert!(effects(&entered).is_empty(), "{entered:?}");
    assert_eq!(
        shown(&entered),
        Some((
            ScreenId::Children(lullabies),
            vec!["Three".into(), "One".into()]
        ))
    );
    // An entry plays with the one after it queued, as in any list.
    let entry = core.step(press(1));
    assert_eq!(played(&entry), Some(id(THREE)));
}

#[test]
fn a_collection_set_to_play_plays_its_first_item_and_is_set_like_an_item() {
    let set =
        json!({ "collections": { "lullabies": { "behaviours": { "core.on-enter": "play" } } } });
    let mut core = start(&config("lullabies", set));
    assert_eq!(played(&core.step(press(0))), Some(id(THREE)));
    // The household sets every collection by its type.
    let by_type = json!({ "behaviours": { "collection": { "core.on-enter": "play", "core.sort": "title" } } });
    let mut core = start(&config("lullabies", by_type));
    assert_eq!(played(&core.step(press(0))), Some(id(ONE)));
}

#[test]
fn a_collection_of_favourites_lists_those_of_the_active_profile_or_of_the_one_named() {
    let mut core = start(&config("mine", json!({})));
    for (profile, item) in [("mia", ONE), ("leo", TWO), ("mia", THREE)] {
        core.step(Input::SetFavourite {
            profile: key(profile),
            item: id(item),
            favourite: true,
        });
    }
    let mine = core.step(press(0));
    assert_eq!(shown(&mine).unwrap().1, ["Three", "One"]);
    let mut core = start(&config("leos", json!({})));
    core.step(Input::SetFavourite {
        profile: key("leo"),
        item: id(TWO),
        favourite: true,
    });
    assert_eq!(shown(&core.step(press(0))).unwrap().1, ["Two"]);
}

#[test]
fn a_favourite_plays_as_it_was_kept_when_no_source_describes_it_now() {
    let set = json!({ "collections": { "mine": { "behaviours": { "core.on-enter": "play" } } } });
    let mut core = start(&config("mine", set));
    let kept = json!({
        "marked": 3,
        "item": {
            "title": "Kept",
            "forms": [{ "form": "http-stream", "scheme": "http", "url": "http://files.example/kept.mp3",
                        "encoding": {}, "live": false }],
            "item-type": "episode"
        }
    });
    let unread = core.step(Input::Restored {
        collection: "favourites".into(),
        records: vec![Record {
            key: format!("mia/{GONE}"),
            value: serde_json::to_vec(&kept).unwrap(),
        }],
    });
    assert!(events(&unread).is_empty(), "{unread:?}");
    assert_eq!(core.title(id(GONE)), Some("Kept"));
    assert_eq!(played(&core.step(press(0))), Some(id(GONE)));
}

#[test]
fn a_collection_with_nothing_in_it_marks_its_key() {
    let mut core = start(&config("mine", json!({})));
    let pressed = core.step(press(0));
    assert!(events(&pressed).contains(&&Event::CollectionEmpty {
        surface: DECK,
        collection: key("mine"),
    }));
    assert_eq!(tiles(&pressed).unwrap().1[0].live, Live::Refused);
}

#[test]
fn the_latest_entries_of_a_container_are_listed_at_the_press_the_latest_first() {
    let mut core = start(&config("latest", json!({})));
    let asked = core.step(press(0));
    assert_eq!(
        effects(&asked),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(PODCAST)
        }]
    );
    let released = BTreeMap::from([(id(ONE), 100), (id(TWO), 300), (id(THREE), 200)]);
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(PODCAST),
        entries: podcast(),
        released,
    });
    let latest = collection::id(&key("latest"));
    assert_eq!(
        shown(&listed),
        Some((
            ScreenId::Children(latest),
            vec!["Two".into(), "Three".into()]
        ))
    );
}

#[test]
fn random_entries_are_drawn_at_each_press_from_those_that_are_no_containers() {
    let mut core = start(&config("random", json!({})));
    core.step(press(0));
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(PODCAST),
        entries: podcast(),
        released: BTreeMap::new(),
    });
    let (_, labels) = shown(&listed).unwrap();
    assert_eq!(labels.len(), 2);
    assert!(
        labels
            .iter()
            .all(|label| ["One", "Two", "Three"].contains(&label.as_str()))
    );
    assert_ne!(labels[0], labels[1]);
}

/// "Random story" of F-ACT-10 (row D4 of the plan for 0.3) is a key of a random collection of one set to play: a press
/// plays one entry drawn from the container, and nothing follows it when it comes to its end.
#[test]
fn a_random_story_is_a_random_collection_of_one_that_plays() {
    let story = json!({ "collections": { "story": {
        "name": "Random story",
        "smart": { "random-of": PODCAST, "limit": 1 },
        "behaviours": { "core.on-enter": "play" }
    } } });
    let mut core = start(&config("story", story));
    core.step(press(0));
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(PODCAST),
        entries: podcast(),
        released: BTreeMap::new(),
    });
    let (play, item) = (listed.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
            _ => None,
        })
        .expect("a story plays");
    assert!([id(ONE), id(TWO), id(THREE)].contains(&item), "{item}");
    for (elapsed_ms, state) in [
        (None, Transport::Playing),
        (Some(59_000), Transport::Stopped),
    ] {
        if let Some(elapsed_ms) = elapsed_ms {
            core.step(Input::PositionChanged {
                output: key("speaker"),
                play,
                elapsed_ms,
                duration_ms: Some(60_000),
            });
        }
        let outputs = core.step(Input::TransportChanged {
            output: key("speaker"),
            play,
            state,
        });
        assert_eq!(played(&outputs), None, "nothing follows the story");
    }
}

#[test]
fn a_collection_is_read_with_its_rule_and_each_mistake_is_said_where_it_is() {
    let config = config("lullabies", json!({}));
    let rules: Vec<(String, Rule)> = (config.collections.iter())
        .map(|setup| (setup.key.to_string(), setup.rule.clone()))
        .collect();
    assert!(rules.contains(&(
        "latest".into(),
        Rule::Latest {
            of: id(PODCAST),
            limit: 2
        }
    )));
    assert!(rules.contains(&("mine".into(), Rule::Favourites(Whose::Active))));
    assert!(rules.contains(&("leos".into(), Rule::Favourites(Whose::Profile(key("leo"))))));

    let wrong = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "profile": { "name": "Profile", "home": "home" }
        },
        "screens": { "home": { "name": "Home", "placements": {
            "nowhere": { "order": 1, "collection": "missing" },
            "both": { "order": 2, "collection": "empty", "item": ONE }
        } } },
        "collections": {
            "empty": { "name": "Empty", "static": [] },
            "either": { "name": "Either", "static": [ONE], "smart": { "favourites-of": "mia" } },
            "two-rules": { "name": "Two", "smart": { "random-of": PODCAST, "favourites-of": "mia" } },
            "too-many": { "name": "Many", "smart": { "random-of": PODCAST, "limit": 1000 } },
            "whose": { "name": "Whose", "smart": { "favourites-of": "nobody" } },
            "limited": { "name": "Limited", "smart": { "favourites-of": "mia", "limit": 3 } },
            "taken": { "name": "Taken", "smart": { "favourites-of": "profile" } }
        }
    });
    let problems = validate(&serde_json::from_value(wrong).unwrap()).unwrap_err();
    let said: Vec<String> = (problems.into_iter())
        .map(|problem| format!("{}: {}", problem.path, problem.message))
        .collect();
    for expected in [
        "screens.home.placements.nowhere.collection: there is no collection 'missing'",
        "screens.home.placements.both: a placement has an item, a collection, a screen, a series, the entries of a \
         series, a node to explore, an action or a widget, not several",
        "collections.empty.static: a static collection lists at least one item",
        "collections.either: a collection is either static or smart",
        "collections.two-rules.smart: a smart collection has one of latest-children-of, random-of and favourites-of",
        "collections.too-many.smart.limit: a limit is from 1 to 100",
        "collections.whose.smart.favourites-of: there is no profile 'nobody'; `profile` is the active one",
        "collections.limited.smart.limit: a collection of favourites lists them all, and takes no limit",
        "collections.taken.smart.favourites-of: `profile` is the active profile, so the profile 'profile' cannot be \
         named here; give it another key",
    ] {
        assert!(
            said.contains(&expected.to_string()),
            "{expected}\n{said:#?}"
        );
    }
}

#[test]
fn a_collection_whose_source_does_not_list_is_named_and_marked() {
    let mut core = start(&config("latest", json!({})));
    core.step(press(0));
    let outputs = core.step(Input::EntriesNotListed {
        surface: DECK,
        item: id(PODCAST),
    });
    assert!(events(&outputs).contains(&&Event::EntriesNotListed {
        surface: DECK,
        item: collection::id(&key("latest")),
    }));
    assert_eq!(tiles(&outputs).unwrap().1[0].live, Live::Refused);
}

/// A station has one list of a collection: drawn again on another surface, it is shown anew on both, and an entry
/// pressed on the first plays.
#[test]
fn a_collection_drawn_again_on_another_surface_is_shown_anew_on_both() {
    const PANEL: SurfaceId = SurfaceId(2);
    let mut core = start(&config("random", json!({})));
    core.step(Input::SurfaceAttached {
        surface: PANEL,
        grid: Grid::new(2, 3).unwrap(),
        name: "panel".into(),
        station: "home".parse().unwrap(),
    });
    for surface in [DECK, PANEL] {
        core.step(Input::KeyPressed { surface, key: 0 });
        let entries = match surface {
            DECK => podcast(),
            _ => vec![track(THREE, "Three")],
        };
        let outputs = core.step(Input::EntriesListed {
            surface,
            item: id(PODCAST),
            entries,
            released: BTreeMap::new(),
        });
        if surface == PANEL {
            let deck = outputs.iter().find_map(|output| match output {
                Output::Effect(Effect::ShowTiles { surface, tiles, .. }) if *surface == DECK => {
                    Some(
                        (tiles.iter())
                            .filter(|tile| !tile.label.is_empty())
                            .map(|tile| tile.label.clone())
                            .collect::<Vec<_>>(),
                    )
                }
                _ => None,
            });
            assert_eq!(deck, Some(vec!["Three".to_string()]), "{outputs:?}");
        }
    }
    assert_eq!(played(&core.step(press(1))), Some(id(THREE)));
}
