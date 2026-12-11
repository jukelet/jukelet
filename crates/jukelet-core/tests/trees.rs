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
        ancestors: Vec::new(),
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
    start_knowing(config, Vec::new())
}

fn setup_of(config: &Config, items: Vec<Item>) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            "home".parse().unwrap(),
            config.stations[0].profiles.clone(),
            config.stations[0].output.clone(),
        )],
        screens: config.screens.clone(),
        items,
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        trees: config.trees.clone(),
        modes: config.modes.clone(),
        ..Default::default()
    }
}

/// As [`start`], with the items of the configuration described as `items`.
fn start_knowing(config: &Config, items: Vec<Item>) -> Core {
    let mut core = Core::new(setup_of(config, items));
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
            node: node("files/Stories"),
            from: vec![node("files/Stories")]
        }]
    );
    let (nodes, entries) = below_stories();
    core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
        released: Default::default(),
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
            node: sam.clone(),
            from: vec![sam.clone()]
        }]
    );
    let entries = vec![item(FIRE, "Wielki pożar", ItemType::File, stream("fire"))];
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: sam.clone(),
        nodes: Vec::new(),
        entries,
        released: Default::default(),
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
            node: node("files"),
            from: vec![node("files")]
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
        released: Default::default(),
    });
    assert_eq!(labels(&outputs), ["↩", "Music", "Stories"]);
    assert_eq!(
        effects(&core.step(press(2))),
        [&Effect::ListNode {
            surface: DECK,
            node: node("files/Stories"),
            from: vec![node("files/Stories")]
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

/// A mode's values hold for the entries of a tree too, while it is active on the station (rung 10, D157): under one
/// whose `core.next` is `none`, nothing follows the entry pressed.
#[test]
fn a_modes_values_hold_for_the_entries_of_a_tree_while_it_is_active() {
    let mut core = start(&config(json!({
        "modes": { "single": { "name": "One at a time", "behaviours": { "core.next": "none" } } }
    })));
    core.step(Input::StartMode {
        station: key("home"),
        mode: key("single"),
        end: jukelet_core::rules::ModeEnd::Never,
    });
    open_stories(&mut core);
    let (play, item) = asked(&core.step(press(3))).expect("the entry plays");
    assert_eq!(item, id(TREE));
    report(&mut core, play, Transport::Playing);
    assert_eq!(asked(&ends(&mut core, play)), None);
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
        released: Default::default(),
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
        released: Default::default(),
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

// --- Trees of the configuration (F-EXP-3, D115, D116) ------------------------------------------------------------

/// A tree of the household's: "Stories" with "Strażak Sam", which lists a fire of its own and a folder's files, and
/// "News", which joins two folders the newest first; a key on the home screen opens it.
fn kids() -> Json {
    json!({
        "screens": { "home": { "placements": { "kids": { "order": 3, "explore": "kids", "label": "Kids" } } } },
        "trees": {
            "kids": {
                "roots": [
                    {
                        "key": "stories",
                        "name": "Bajki",
                        "children": [{
                            "key": "sam",
                            "name": "Strażak Sam",
                            "items": [FIRE],
                            "from": ["files/Stories/Strażak Sam"]
                        }]
                    },
                    { "key": "news", "name": "Wiadomości", "from": ["files/Old", "files/New"], "order": "newest" }
                ]
            }
        }
    })
}

fn kids_core() -> Core {
    let fire = item(FIRE, "Wielki pożar", ItemType::File, stream("fire"));
    start_knowing(&config(kids()), vec![fire])
}

#[test]
fn a_tree_of_the_configuration_opens_without_asking_anybody_until_a_node_lists_from_a_source() {
    let mut core = kids_core();
    let roots = core.step(press(2));
    assert!(effects(&roots).is_empty(), "{:?}", effects(&roots));
    assert_eq!(labels(&roots), ["↩", "Bajki", "Wiadomości"]);
    assert_eq!(shown(&roots).unwrap().0.to_string(), "@tree/kids");

    let stories = core.step(press(1));
    assert!(effects(&stories).is_empty());
    assert_eq!(labels(&stories), ["↩", "Strażak Sam"]);

    let asked = core.step(press(1));
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("kids/sam"),
            from: vec![node("files/Stories/Strażak Sam")]
        }]
    );
    // The source's child nodes are not the configured node's; its own item comes first, and only once.
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("kids/sam"),
        nodes: below_stories().0,
        entries: vec![
            item(TREE, "Cat in a tree", ItemType::File, stream("tree")),
            item(FIRE, "Wielki pożar", ItemType::File, stream("fire")),
        ],
        released: Default::default(),
    });
    assert_eq!(shown(&outputs).unwrap().0.to_string(), "@tree/kids/sam");
    assert_eq!(labels(&outputs), ["↩", "Wielki pożar", "Cat in a tree"]);
}

#[test]
fn a_node_that_joins_sources_shows_the_newest_first_when_it_says_so() {
    let mut core = kids_core();
    core.step(press(2));
    let asked = core.step(press(2));
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("kids/news"),
            from: vec![node("files/Old"), node("files/New")]
        }]
    );
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("kids/news"),
        nodes: Vec::new(),
        entries: vec![
            item(FIRE, "Wielki pożar", ItemType::File, stream("fire")),
            item(TREE, "Older", ItemType::File, stream("tree")),
            item(FINALE, "Newer", ItemType::File, stream("finale")),
        ],
        released: [(id(TREE), 100), (id(FINALE), 300)].into(),
    });
    assert_eq!(labels(&outputs), ["↩", "Newer", "Older", "Wielki pożar"]);
}

#[test]
fn a_node_whose_sources_do_not_answer_still_shows_its_own_items() {
    let mut core = kids_core();
    core.step(press(2));
    core.step(press(1));
    core.step(press(1));
    let outputs = core.step(Input::NodeNotListed {
        surface: DECK,
        node: node("kids/sam"),
    });
    assert_eq!(labels(&outputs), ["↩", "Wielki pożar"]);

    // One with nothing of its own is refused, as a node of a source's tree is.
    core.step(press(0));
    core.step(press(0));
    core.step(press(2));
    let outputs = core.step(Input::NodeNotListed {
        surface: DECK,
        node: node("kids/news"),
    });
    assert_eq!(
        events(&outputs),
        [&Event::NodeNotListed {
            surface: DECK,
            node: node("kids/news")
        }]
    );
}

#[test]
fn a_tree_of_the_configuration_is_checked_where_it_is_written() {
    let problems = |trees: Json, explore: &str| {
        let document = json!({
            "schema": 1,
            "sources": { "files": { "plugin": "local-files" } },
            "outputs": { "speaker": { "plugin": "simulated-output" } },
            "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
            "profiles": { "family": { "name": "Family", "home": "home" } },
            "screens": { "home": { "name": "Home", "placements": { "tree": { "explore": explore } } } },
            "trees": trees
        });
        let mut said: Vec<String> = validate(&serde_json::from_value(document).unwrap())
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|problem| format!("{}: {}", problem.path, problem.message))
            .collect();
        said.sort();
        said
    };
    let fine = json!({ "kids": { "roots": [{ "key": "a", "name": "A", "from": ["files/x"] }] } });
    assert_eq!(problems(fine.clone(), "kids"), Vec::<String>::new());
    assert_eq!(problems(fine.clone(), "kids/a"), Vec::<String>::new());
    assert_eq!(
        problems(fine, "kids/b"),
        ["screens.home.placements.tree.explore: the tree 'kids' has no node 'b'"]
    );
    // A pack's tree, by its namespace and its key.
    let of_a_pack = json!({ "classic-tales/tales": { "roots": [{ "key": "a", "name": "A", "from": ["files/x"] }] } });
    assert_eq!(
        problems(of_a_pack.clone(), "classic-tales/tales"),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(of_a_pack.clone(), "classic-tales/tales/a"),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(of_a_pack.clone(), "classic-tales/tales/b"),
        ["screens.home.placements.tree.explore: the tree 'classic-tales/tales' has no node 'b'"]
    );
    assert_eq!(
        problems(of_a_pack, "classic-tales/other"),
        ["screens.home.placements.tree.explore: there is no source or tree 'classic-tales'"]
    );
    let wrong = json!({
        "files": { "roots": [{ "key": "a", "name": "A", "from": ["files/x"] }] },
        "kids": {
            "roots": [
                { "key": "a", "name": " ", "children": [{ "key": "a", "name": "Again", "items": [FIRE] }] },
                { "key": "Big", "name": "B", "from": ["kids/a", "files", "nowhere/x"], "order": "random" },
                { "key": "empty", "name": "Empty" }
            ]
        },
        "none": { "roots": [] }
    });
    assert_eq!(
        problems(wrong, "files"),
        [
            "trees.files: 'files' is a source too: a placement explores a tree or a source by its key, so they \
             cannot share one",
            "trees.kids.roots.0.children.0.key: the tree has the node 'a' already",
            "trees.kids.roots.0.name: a node has a name",
            "trees.kids.roots.1.from.0: there is no source 'kids'",
            "trees.kids.roots.1.from.1: 'files' names no node: `<source>/<node key>`",
            "trees.kids.roots.1.from.2: there is no source 'nowhere'",
            "trees.kids.roots.1.key: 'Big' is not a key: lower-case letters, digits and hyphens",
            "trees.kids.roots.1.order: 'random' is not an order: `listed` or `newest`",
            "trees.kids.roots.2: a node has children, items or nodes to list `from`",
            "trees.none.roots: a tree has at least one root",
        ]
    );
    assert_eq!(
        problems(json!({}), "kids"),
        ["screens.home.placements.tree.explore: there is no source or tree 'kids'"]
    );
}

/// A tree with a node of child nodes and a source's folder, and a node of an item the node knows nothing of.
fn more() -> Json {
    json!({
        "screens": { "home": { "placements": { "more": { "order": 3, "explore": "more", "label": "More" } } } },
        "trees": {
            "more": {
                "roots": [
                    {
                        "key": "mix",
                        "name": "Mix",
                        "children": [{ "key": "x", "name": "X", "items": [FIRE] }],
                        "from": ["files/A"]
                    },
                    { "key": "unknown", "name": "Nieznane", "items": [ALBUM] }
                ]
            }
        }
    })
}

#[test]
fn a_node_of_child_nodes_shows_them_when_its_sources_do_not_answer() {
    let fire = item(FIRE, "Wielki pożar", ItemType::File, stream("fire"));
    let mut core = start_knowing(&config(more()), vec![fire]);
    core.step(press(2));
    core.step(press(1));
    let outputs = core.step(Input::NodeNotListed {
        surface: DECK,
        node: node("more/mix"),
    });
    assert_eq!(labels(&outputs), ["↩", "X"]);
}

#[test]
fn a_node_whose_items_the_node_does_not_know_is_refused_rather_than_shown_empty() {
    let mut core = start(&config(more()));
    core.step(press(2));
    let outputs = core.step(press(2));
    assert_eq!(
        events(&outputs),
        [&Event::NodeNotListed {
            surface: DECK,
            node: node("more/unknown")
        }]
    );
    assert!(shown(&outputs).is_none_or(|(screen, _)| screen.to_string() == "@tree/more"));
}

#[test]
fn an_answer_for_a_node_the_configuration_no_longer_has_is_refused() {
    let fire = item(FIRE, "Wielki pożar", ItemType::File, stream("fire"));
    let mut core = start_knowing(&config(more()), vec![fire.clone()]);
    core.step(press(2));
    core.step(press(1));
    // The node "mix" goes while its source is asked; the tree keeps "unknown".
    let changed = config(json!({
        "screens": { "home": { "placements": { "more": { "order": 3, "explore": "more", "label": "More" } } } },
        "trees": { "more": { "roots": [{ "key": "unknown", "name": "Nieznane", "items": [ALBUM] }] } }
    }));
    core.step(Input::SetupChanged {
        setup: Box::new(setup_of(&changed, vec![fire])),
    });
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("more/mix"),
        nodes: Vec::new(),
        entries: vec![item(TREE, "Cat in a tree", ItemType::File, stream("tree"))],
        released: Default::default(),
    });
    assert_eq!(
        events(&outputs),
        [&Event::NodeNotListed {
            surface: DECK,
            node: node("more/mix")
        }]
    );
    assert_eq!(
        shown(&outputs).unwrap().0.to_string(),
        "@tree/more",
        "the deck stays where it was"
    );
}

#[test]
fn a_node_whose_entries_are_all_hidden_is_refused_too() {
    let mut extra = more();
    merge(
        &mut extra,
        json!({ "items": { FIRE: { "core.hidden": true } } }),
    );
    let fire = item(FIRE, "Wielki pożar", ItemType::File, stream("fire"));
    let mut core = start_knowing(&config(extra), vec![fire]);
    core.step(press(2));
    core.step(press(1));
    let mix = core.step(Input::NodeNotListed {
        surface: DECK,
        node: node("more/mix"),
    });
    assert_eq!(
        labels(&mix),
        ["↩", "X"],
        "a child node is something to show"
    );
    // "X" lists only the fire, which the profile does not see.
    let outputs = core.step(press(1));
    assert_eq!(
        events(&outputs),
        [&Event::NodeNotListed {
            surface: DECK,
            node: node("more/x")
        }]
    );
}

#[test]
fn a_node_listed_again_is_shown_again_with_what_it_lists_now() {
    let mut core = start(&config(json!({})));
    open_stories(&mut core);
    let sam = node("files/Stories/Strażak Sam");
    core.step(press(1));
    let listed = |entries: Vec<Item>| Input::NodeListed {
        surface: DECK,
        node: sam.clone(),
        nodes: Vec::new(),
        entries,
        released: Default::default(),
    };
    let fire = item(FIRE, "Wielki pożar", ItemType::File, stream("fire"));
    core.step(listed(vec![fire.clone()]));
    // The source answers after the cache: nobody waits, and the screen is made again with its answer.
    let tree = item(TREE, "Cat in a tree", ItemType::File, stream("tree"));
    let outputs = core.step(listed(vec![fire.clone(), tree.clone()]));
    assert_eq!(labels(&outputs), ["↩", "Wielki pożar", "Cat in a tree"]);
    // An answer that would show nothing leaves what is shown.
    let outputs = core.step(listed(Vec::new()));
    assert!(shown(&outputs).is_none(), "{outputs:?}");
    // Back on the node above, a node never opened is not made.
    core.step(press(0));
    let outputs = core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Other"),
        nodes: Vec::new(),
        entries: vec![tree],
        released: Default::default(),
    });
    assert!(outputs.is_empty(), "{outputs:?}");
    let outputs = core.step(listed(vec![fire]));
    assert!(
        shown(&outputs).is_none(),
        "the surface shows another screen"
    );
}
