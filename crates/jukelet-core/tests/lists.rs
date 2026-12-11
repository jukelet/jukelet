//! Entering a container (F-BEH-2, ADR 0010): `core.on-enter` lists its entries on a screen of their own or plays it,
//! `core.sort` orders the list, `core.hidden`, `core.label` and `core.icon` apply to the entries, and "back" returns.

use jukelet_core::config::{Config, validate};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const ALBUM: &str = "itm_0000000000000000000000000a";
const FOLDER: &str = "itm_0000000000000000000000000b";
const TRACK: &str = "itm_0000000000000000000000000c";
const ZEBRA: &str = "itm_00000000000000000000000001";
const APPLE: &str = "itm_00000000000000000000000002";
const MANGO: &str = "itm_00000000000000000000000003";
const INNER: &str = "itm_00000000000000000000000004";

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn stream(name: &str) -> Vec<Form> {
    vec![Form::HttpStream {
        scheme: Scheme::Http,
        url: format!("http://files.example/{name}.mp3"),
        encoding: Encoding::default(),
        live: false,
    }]
}

fn item(
    item: &str,
    title: &str,
    item_type: Option<ItemType>,
    children: bool,
    forms: Vec<Form>,
) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms,
        item_type,
        has_children: children,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// The entries of the folder, in the source's order: Zebra, Apple, Mango and a folder inside it.
fn entries() -> Vec<Item> {
    vec![
        item(ZEBRA, "Zebra", Some(ItemType::File), false, stream("zebra")),
        item(APPLE, "apple", Some(ItemType::File), false, stream("apple")),
        item(MANGO, "Mango", Some(ItemType::File), false, stream("mango")),
        item(INNER, "Inner", Some(ItemType::Folder), true, Vec::new()),
    ]
}

/// A home screen with an album that can be played as a whole, a folder that cannot, and a track; `extra` is merged
/// into the document.
fn config(extra: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "album": { "order": 1, "item": ALBUM },
                    "folder": { "order": 2, "item": FOLDER },
                    "track": { "order": 3, "item": TRACK }
                }
            }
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

fn setup(config: &Config) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            item(ALBUM, "Album", Some(ItemType::Album), true, stream("album")),
            item(FOLDER, "Folder", Some(ItemType::Folder), true, Vec::new()),
            item(
                TRACK,
                "Track",
                Some(ItemType::Track),
                false,
                stream("track"),
            ),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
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
            Output::Effect(Effect::ShowTiles { .. }) => None,
            Output::Effect(effect) => Some(effect),
            Output::Event(_) => None,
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

/// The screen and the labels last shown on the deck, without the empty keys.
fn shown(outputs: &[Output]) -> Option<(ScreenId, Vec<String>)> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => Some((
            screen.clone(),
            (tiles.iter())
                .filter(|tile| **tile != Tile::default())
                .map(|tile| match (&tile.icon, tile.label.as_str()) {
                    (Some(jukelet_domain::tile::Icon::Emoji(icon)), "") => icon.clone(),
                    (_, label) => label.into(),
                })
                .collect(),
        )),
        _ => None,
    })
}

/// Enters the folder, the second key, and answers with its entries; returns what the answer led to.
fn enter_folder(core: &mut Core) -> Vec<Output> {
    let asked = core.step(press(1));
    assert_eq!(
        effects(&asked),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER)
        }]
    );
    core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    })
}

fn labels(outputs: &[Output]) -> Vec<String> {
    shown(outputs).expect("the deck is shown its tiles").1
}

#[test]
fn a_container_lists_its_entries_and_back_returns() {
    let mut core = start(&config(json!({})));
    let outputs = enter_folder(&mut core);
    assert!(events(&outputs).contains(&&Event::ScreenShown {
        surface: DECK,
        screen: ScreenId::Children(id(FOLDER)),
        page: 0,
    }));
    // Without a template of the household, the list has "back" first; the entries come in the source's order.
    assert_eq!(labels(&outputs), ["↩", "Zebra", "apple", "Mango", "Inner"]);
    assert_eq!(
        core.screen_name(DECK, &ScreenId::Children(id(FOLDER))),
        Some("Folder")
    );
    let back = core.step(press(0));
    assert_eq!(shown(&back).unwrap().0, ScreenId::Library(key("home")));
}

#[test]
fn an_entry_plays_and_an_entry_that_is_a_container_is_entered_in_turn() {
    let mut core = start(&config(json!({})));
    enter_folder(&mut core);
    let played = core.step(press(2));
    assert!(events(&played).contains(&&Event::PlayRequested {
        surface: Some(DECK),
        output: key("speaker"),
        item: id(APPLE),
    }));
    let inner = core.step(press(4));
    assert_eq!(
        effects(&inner),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(INNER)
        }]
    );
}

#[test]
fn on_enter_play_plays_a_container_its_source_can_play_as_a_whole() {
    let mut core = start(&config(json!({
        "behaviours": { "album": { "core.on-enter": "play" }, "folder": { "core.on-enter": "play" } }
    })));
    let album = core.step(press(0));
    assert!(events(&album).contains(&&Event::PlayRequested {
        surface: Some(DECK),
        output: key("speaker"),
        item: id(ALBUM),
    }));
    // A folder has no form to play as a whole: its entries are listed, and the first plays (D74).
    let folder = core.step(press(1));
    assert_eq!(
        effects(&folder),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER)
        }]
    );
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    });
    assert!(events(&listed).contains(&&Event::PlayRequested {
        surface: Some(DECK),
        output: key("speaker"),
        item: id(ZEBRA),
    }));
    assert!(
        (shown(&listed)).is_none_or(|(screen, _)| screen == ScreenId::Library(key("home"))),
        "the surface stays where it was"
    );
    // By default an album is listed too.
    let mut core = start(&config(json!({})));
    let album = core.step(press(0));
    assert_eq!(
        effects(&album),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(ALBUM)
        }]
    );
}

/// Enters the folder with `core.on-enter: play` and what `extra` sets for folders, and answers with `entries`.
fn play_folder(extra: Json, entries: Vec<Item>) -> Vec<Output> {
    let mut folder = json!({ "core.on-enter": "play" });
    merge(&mut folder, extra);
    let mut core = start(&config(json!({ "behaviours": { "folder": folder } })));
    core.step(press(1));
    core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries,
        released: Default::default(),
    })
}

fn played(outputs: &[Output]) -> Option<ItemId> {
    events(outputs).into_iter().find_map(|event| match event {
        Event::PlayRequested { item, .. } => Some(*item),
        _ => None,
    })
}

#[test]
fn entries_played_from_a_container_start_as_its_list_and_core_next_say() {
    // The first in the list's order, which `core.sort` sets.
    let by_title = play_folder(json!({ "core.sort": "title" }), entries());
    assert_eq!(played(&by_title), Some(id(APPLE)));
    // With `shuffle`, one drawn at the press, never a container.
    let shuffled = play_folder(json!({ "core.next": "shuffle" }), entries());
    let first = played(&shuffled).expect("an entry plays");
    assert!([id(ZEBRA), id(APPLE), id(MANGO)].contains(&first));
}

#[test]
fn a_container_whose_entries_do_not_play_is_listed_instead() {
    let unplayable: Vec<Item> = (entries().into_iter())
        .map(|mut entry| {
            if !entry.has_children {
                entry.forms = vec![Form::ServiceUri {
                    service: "spotify".parse().unwrap(),
                    uri: format!("spotify:track:{}", entry.title),
                }];
            }
            entry
        })
        .collect();
    let outputs = play_folder(json!({}), unplayable);
    assert_eq!(played(&outputs), None);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Children(id(FOLDER)));
}

#[test]
fn a_container_entered_to_play_while_the_output_is_away_is_listed() {
    let mut core = Core::new(setup(&config(
        json!({ "behaviours": { "folder": { "core.on-enter": "play" } } }),
    )));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(press(1));
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    });
    assert_eq!(played(&outputs), None);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Children(id(FOLDER)));
}

#[test]
fn a_list_is_sorted_as_core_sort_says_where_the_container_was_entered() {
    let by_title = json!({ "screens": { "home": { "placements": { "folder": {
        "behaviours": { "core.sort": "title" }
    } } } } });
    let mut core = start(&config(by_title));
    let outputs = enter_folder(&mut core);
    // By the names as shown, ignoring case.
    assert_eq!(labels(&outputs), ["↩", "apple", "Inner", "Mango", "Zebra"]);
}

#[test]
fn entries_are_shown_and_hidden_as_their_overrides_say() {
    let mut core = start(&config(json!({
        "items": {
            ZEBRA: { "core.hidden": true },
            MANGO: { "core.label": "A mango", "core.icon": { "emoji": "🥭" } }
        },
        "behaviours": { "folder": { "core.sort": "title" } }
    })));
    let outputs = enter_folder(&mut core);
    // The label counts for the order too.
    assert_eq!(labels(&outputs), ["↩", "A mango", "apple", "Inner"]);
}

#[test]
fn a_list_has_the_household_template_and_is_made_again_when_the_configuration_changes() {
    let template = json!({
        "templates": { "child": { "slots": { "back": { "anchor": "bottom-left", "action": "nav.back" } } } },
        "household": { "layout-template": "child" }
    });
    let mut core = start(&config(template.clone()));
    let outputs = enter_folder(&mut core);
    // The template's "back" is the last key of the first column; the list adds no "back" of its own.
    assert_eq!(labels(&outputs), ["Zebra", "apple", "Mango", "↩", "Inner"]);
    let mut changed = template;
    merge(
        &mut changed,
        json!({ "behaviours": { "folder": { "core.sort": "title" } } }),
    );
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(&config(changed))),
    });
    let (screen, labels) = shown(&outputs).expect("the list changed");
    assert_eq!(screen, ScreenId::Children(id(FOLDER)));
    assert_eq!(labels, ["apple", "Inner", "Mango", "↩", "Zebra"]);
}

#[test]
fn a_source_that_does_not_list_marks_the_key() {
    let mut core = start(&config(json!({})));
    core.step(press(1));
    let outputs = core.step(Input::EntriesNotListed {
        surface: DECK,
        item: id(FOLDER),
    });
    assert!(events(&outputs).contains(&&Event::EntriesNotListed {
        surface: DECK,
        item: id(FOLDER),
    }));
    let tiles = outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    });
    assert_eq!(tiles.expect("the key is marked")[1].live, Live::Refused);
}

#[test]
fn an_answer_for_a_surface_that_went_elsewhere_opens_nothing() {
    let mut core = start(&config(json!({})));
    core.step(press(1));
    // Something else was pressed meanwhile, and the answer comes after it.
    core.step(press(2));
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    });
    assert_eq!(shown(&outputs), None);
    assert!(events(&outputs).is_empty(), "{outputs:?}");
}

#[test]
fn a_container_the_output_cannot_play_as_a_whole_is_listed() {
    let mut config = setup(&config(
        json!({ "behaviours": { "album": { "core.on-enter": "play" } } }),
    ));
    config.items[0].forms = vec![Form::ServiceUri {
        service: "spotify".parse().unwrap(),
        uri: "spotify:album:1".into(),
    }];
    let mut core = Core::new(config);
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
    let album = core.step(press(0));
    assert_eq!(
        effects(&album),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(ALBUM)
        }]
    );
}

#[test]
fn a_list_entered_again_on_another_surface_is_shown_anew_on_both() {
    const PANEL: SurfaceId = SurfaceId(2);
    let mut core = start(&config(json!({})));
    core.step(Input::SurfaceAttached {
        surface: PANEL,
        grid: Grid::new(2, 3).unwrap(),
        name: "panel".into(),
        station: "home".parse().unwrap(),
    });
    enter_folder(&mut core);
    core.step(Input::KeyPressed {
        surface: PANEL,
        key: 1,
    });
    // The source lists fewer entries now.
    let outputs = core.step(Input::EntriesListed {
        surface: PANEL,
        item: id(FOLDER),
        entries: entries()[..2].to_vec(),
        released: Default::default(),
    });
    let deck = outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { surface, tiles, .. }) if *surface == DECK => Some(
            tiles
                .iter()
                .filter(|tile| **tile != Tile::default())
                .count(),
        ),
        _ => None,
    });
    assert_eq!(
        deck,
        Some(3),
        "the deck shows back and the two entries: {outputs:?}"
    );
}

#[test]
fn a_list_whose_container_left_the_configuration_is_left_as_a_screen_that_is_gone() {
    let config = config(json!({}));
    let mut core = start(&config);
    enter_folder(&mut core);
    let mut changed = setup(&config);
    changed.items.retain(|item| item.id != id(FOLDER));
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(changed),
    });
    assert!(events(&outputs).contains(&&Event::ScreenShown {
        surface: DECK,
        screen: ScreenId::Library(key("home")),
        page: 0,
    }));
}

#[test]
fn entries_of_a_container_that_left_the_configuration_meanwhile_mark_the_key() {
    let config = config(json!({}));
    let mut core = start(&config);
    core.step(press(1));
    let mut changed = setup(&config);
    changed.items.retain(|item| item.id != id(FOLDER));
    core.step(Input::SetupChanged {
        setup: Box::new(changed),
    });
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    });
    assert!(events(&outputs).contains(&&Event::EntriesNotListed {
        surface: DECK,
        item: id(FOLDER),
    }));
}
