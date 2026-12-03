//! Exploring a source's tree (D49, ADR 0032): a placement `explore` opens a screen made of a node, its child nodes
//! first, each a key that opens it, then its entries, which behave as their types say (F-BEH-3); "back" returns.

use jukelet_core::config::{Config, validate};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::Tile;
use jukelet_domain::tree::{Node, NodeAt};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const FIRE: &str = "itm_00000000000000000000000001";
const TREE: &str = "itm_00000000000000000000000002";
const FINALE: &str = "itm_00000000000000000000000003";
const ALBUM: &str = "itm_00000000000000000000000004";

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn node(text: &str) -> NodeAt {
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

fn item(item: &str, title: &str, item_type: ItemType, forms: Vec<Form>) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        has_children: forms.is_empty(),
        forms,
        item_type: Some(item_type),
        artwork: false,
        policy: Default::default(),
    }
}

/// What the tree has below the folder of stories: one folder, then three files and an album.
fn below_stories() -> (Vec<Node>, Vec<Item>) {
    let nodes = vec![Node {
        key: "Stories/Strażak Sam".into(),
        name: "Strażak Sam".into(),
    }];
    let entries = vec![
        item(FIRE, "Wielki pożar", ItemType::File, stream("fire")),
        item(TREE, "Cat in a tree", ItemType::File, stream("tree")),
        item(FINALE, "Finał", ItemType::File, stream("finale")),
        item(ALBUM, "An album", ItemType::Album, Vec::new()),
    ];
    (nodes, entries)
}

/// A home screen with a way into the folder of stories, and one into the top of the tree; `extra` is merged into the
/// document.
fn config(extra: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "stories": { "order": 1, "explore": "files/Stories" },
                    "all": { "order": 2, "explore": "files", "label": "Everything" }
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
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 4).unwrap(),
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

fn labels(outputs: &[Output]) -> Vec<String> {
    shown(outputs).expect("the deck is shown its tiles").1
}

/// Opens the folder of stories, the first key, and answers with what is below it; returns what the answer led to.
fn open_stories(core: &mut Core) -> Vec<Output> {
    let asked = core.step(press(0));
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("files/Stories")
        }]
    );
    let (nodes, entries) = below_stories();
    core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
    })
}

#[test]
fn a_placement_opens_its_node_with_the_child_nodes_first_and_back_returns() {
    let mut core = start(&config(json!({})));
    let outputs = open_stories(&mut core);
    assert!(events(&outputs).contains(&&Event::ScreenShown {
        surface: DECK,
        screen: ScreenId::Tree(node("files/Stories")),
        page: 0,
    }));
    assert_eq!(
        labels(&outputs),
        [
            "↩",
            "Strażak Sam",
            "Wielki pożar",
            "Cat in a tree",
            "Finał",
            "An album"
        ]
    );
    assert_eq!(
        core.screen_name(DECK, &ScreenId::Tree(node("files/Stories"))),
        Some("Stories")
    );
    let back = core.step(press(0));
    assert_eq!(shown(&back).unwrap().0, ScreenId::Library(key("home")));
    // A key into a tree is named after its node's key, unless the placement names it.
    assert_eq!(labels(&back), ["Stories", "Everything"]);
}

#[test]
fn a_child_node_opens_in_turn_under_its_name() {
    let mut core = start(&config(json!({})));
    open_stories(&mut core);
    let asked = core.step(press(1));
    let sam = node("files/Stories/Strażak Sam");
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: sam.clone()
        }]
    );
    let entries = vec![item(FIRE, "Wielki pożar", ItemType::File, stream("fire"))];
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: sam.clone(),
        nodes: Vec::new(),
        entries,
    });
    assert_eq!(labels(&outputs), ["↩", "Wielki pożar"]);
    assert_eq!(
        core.screen_name(DECK, &ScreenId::Tree(sam)),
        Some("Strażak Sam")
    );
    // Back goes up one node, whose screen is still there.
    let back = core.step(press(0));
    assert_eq!(
        shown(&back).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
}

#[test]
fn the_top_of_a_tree_shows_its_roots() {
    let mut core = start(&config(json!({})));
    let asked = core.step(press(1));
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("files")
        }]
    );
    let roots = ["Music", "Stories"].map(|name| Node {
        key: name.into(),
        name: name.into(),
    });
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("files"),
        nodes: roots.to_vec(),
        entries: Vec::new(),
    });
    assert_eq!(labels(&outputs), ["↩", "Music", "Stories"]);
    assert_eq!(
        effects(&core.step(press(2))),
        [&Effect::ListNode {
            surface: DECK,
            node: node("files/Stories")
        }]
    );
}

/// What a step asked the speaker to play.
fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    })
}

/// The item ends by itself; returns what came of it.
fn ends(core: &mut Core, play: PlayId) -> Vec<Output> {
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    report(core, play, Transport::Stopped)
}

#[test]
fn an_entry_plays_and_the_entries_after_it_follow() {
    let mut core = start(&config(json!({})));
    open_stories(&mut core);
    let (play, item) = asked(&core.step(press(3))).expect("the entry plays");
    assert_eq!(item, id(TREE));
    report(&mut core, play, Transport::Playing);
    // After the cat comes the finale; the album, a container, is not played in the queue.
    let (play, item) = asked(&ends(&mut core, play)).expect("the next entry plays");
    assert_eq!(item, id(FINALE));
    report(&mut core, play, Transport::Playing);
    assert_eq!(asked(&ends(&mut core, play)), None);
}

#[test]
fn an_entry_behaves_as_its_type_says() {
    let mut core = start(&config(json!({})));
    open_stories(&mut core);
    // An album is entered: its entries are asked for, as `core.on-enter` says for it, where a file plays.
    assert_eq!(
        effects(&core.step(press(5))),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(ALBUM)
        }]
    );
}

#[test]
fn entries_hidden_for_the_profile_are_not_shown() {
    let mut core = start(&config(json!({
        "items": { TREE: { "core.hidden": true } }
    })));
    let outputs = open_stories(&mut core);
    assert_eq!(
        labels(&outputs),
        ["↩", "Strażak Sam", "Wielki pożar", "Finał", "An album"]
    );
}

#[test]
fn behaviours_by_type_apply_to_the_entries() {
    let mut core = start(&config(json!({
        "behaviours": { "album": { "core.on-enter": "play" } }
    })));
    open_stories(&mut core);
    core.step(press(5));
    let inside = item(
        "itm_00000000000000000000000005",
        "Track",
        ItemType::Track,
        stream("track"),
    );
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(ALBUM),
        entries: vec![inside],
        released: Default::default(),
    });
    // The album plays its first entry rather than listing its entries.
    assert_eq!(
        asked(&outputs).map(|(_, item)| item),
        Some(id("itm_00000000000000000000000005"))
    );
}

#[test]
fn a_node_the_tree_does_not_list_marks_the_key() {
    let mut core = start(&config(json!({})));
    core.step(press(0));
    let outputs = core.step(Input::NodeNotListed {
        surface: DECK,
        node: node("files/Stories"),
    });
    assert!(events(&outputs).contains(&&Event::NodeNotListed {
        surface: DECK,
        node: node("files/Stories"),
    }));
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Library(key("home")));
    // An answer that comes late opens nothing.
    let (nodes, entries) = below_stories();
    let late = core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
    });
    assert!(shown(&late).is_none());
}

#[test]
fn an_answer_after_another_press_is_left() {
    let mut core = start(&config(json!({})));
    core.step(press(0));
    assert!(core.awaits_node(DECK, &node("files/Stories")));
    core.step(press(1));
    assert!(!core.awaits_node(DECK, &node("files/Stories")));
    let (nodes, entries) = below_stories();
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
    });
    assert!(shown(&outputs).is_none());
}

#[test]
fn a_placement_explores_a_source_the_household_has() {
    let problems = |explore: &str| {
        let document = json!({
            "schema": 1,
            "sources": { "files": { "plugin": "local-files" } },
            "outputs": { "speaker": { "plugin": "simulated-output" } },
            "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
            "profiles": { "family": { "name": "Family", "home": "home" } },
            "screens": { "home": { "name": "Home", "placements": { "tree": { "explore": explore } } } }
        });
        validate(&serde_json::from_value(document).unwrap())
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|problem| problem.path)
            .collect::<Vec<_>>()
    };
    assert!(problems("files/Stories").is_empty());
    assert!(problems("files").is_empty());
    for wrong in ["radio", "radio/jazz", "files/", "Files/Stories"] {
        assert_eq!(
            problems(wrong),
            ["screens.home.placements.tree.explore"],
            "'{wrong}'"
        );
    }
}
