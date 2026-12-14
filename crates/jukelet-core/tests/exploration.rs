//! Rules of exploration (F-EXP-7, D123, D124): `restrict: { explore: deny }` keeps nodes of trees from a profile. A
//! key of the library into a denied node keeps its place with a lock and is refused with the rule's name; denied nodes
//! are not shown on the screens of trees, nor found by a search, nor asked for by a tree of the configuration; under
//! `except`, the top of a source's tree shows the branches allowed; and a surface on a node that becomes denied leaves
//! it.

use jukelet_core::config::{Config, validate};
use jukelet_core::message::Value;
use jukelet_core::rules::{Feedback, FeedbackBadge};
use jukelet_core::time::Reading;
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Tile};
use jukelet_domain::tree::{Node, NodeAt};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_00000000000000000000000001";
/// 2027-12-04 12:00 in the household's time zone, an hour east of UTC; and 20:30 of that day.
const NOON: u64 = 1_796_295_600_000;
const EVENING: u64 = NOON + 8 * 3_600_000 + 30 * 60_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn node(text: &str) -> NodeAt {
    text.parse().unwrap()
}

fn child(key: &str, name: &str) -> Node {
    Node {
        key: key.into(),
        name: name.into(),
    }
}

fn song() -> Item {
    Item {
        id: SONG.parse::<ItemId>().unwrap(),
        title: "A song".into(),
        has_children: false,
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: "http://radio.example/song.mp3".into(),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(ItemType::Track),
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A home screen with keys into the top of the radio's tree, its branches of children and of rock, the branch of tags,
/// and a tree of the configuration; `rules` are the household's rules, and `extra` is merged into the document.
fn document(rules: Json, extra: Json) -> Json {
    let mut document = json!({
        "schema": 1,
        "sources": { "radio": { "plugin": "radio-browser" } },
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
                    "radio": { "order": 1, "explore": "radio", "label": "Radio" },
                    "children": { "order": 2, "explore": "radio/tag/children", "label": "Dla dzieci" },
                    "rock": { "order": 3, "explore": "radio/tag/rock", "label": "Rock" },
                    "tags": { "order": 4, "explore": "radio/tags", "label": "Tags" },
                    "music": { "order": 5, "explore": "kids/music", "label": "Music" }
                }
            }
        },
        "trees": {
            "kids": {
                "roots": [{ "key": "music", "name": "Music", "from": ["radio/tag/rock", "radio/tag/children"] }]
            }
        },
        "rules": rules
    });
    merge(&mut document, extra);
    document
}

fn config(rules: Json) -> Config {
    config_with(rules, json!({}))
}

fn config_with(rules: Json, extra: Json) -> Config {
    validate(&serde_json::from_value(document(rules, extra)).unwrap())
        .expect("the document is valid")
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

/// What validation says of the rules, path and message.
fn problems(rules: Json) -> Vec<String> {
    let document = serde_json::from_value(document(rules, json!({}))).unwrap();
    let mut said: Vec<String> = (validate(&document).err().unwrap_or_default().into_iter())
        .map(|problem| format!("{}: {}", problem.path, problem.message))
        .collect();
    said.sort();
    said
}

/// The node at noon, with Mia on the hall's deck of two rows of four keys, on its home screen.
fn start(config: &Config) -> Core {
    start_shown(config).0
}

/// As [`start`], with what attaching the deck showed.
fn start_shown(config: &Config) -> (Core, Vec<Output>) {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            config.stations[0].key.clone(),
            config.stations[0].profiles.clone(),
            key("speaker/one"),
        )],
        screens: config.screens.clone(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        trees: config.trees.clone(),
        rules: config.rules.clone(),
        ..Default::default()
    });
    clock(&mut core, NOON);
    core.step(Input::OutputAttached {
        output: key("speaker/one"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let attached = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    (core, attached)
}

fn clock(core: &mut Core, unix_ms: u64) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms - NOON + 1_000,
            unix_ms,
            synchronised: true,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// Answers the listing of `at` with these child nodes and a song.
fn listed(core: &mut Core, at: &str, nodes: Vec<Node>) -> Vec<Output> {
    core.step(Input::NodeListed {
        surface: DECK,
        node: node(at),
        nodes,
        entries: vec![song()],
        released: Default::default(),
    })
}

fn effects(outputs: &[Output]) -> Vec<&Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles { .. } | Effect::Store { .. }) => None,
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

/// The screen and the tiles last shown on the deck, without the empty keys.
fn tiles(outputs: &[Output]) -> (ScreenId, Vec<Tile>) {
    (outputs.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => Some((
                screen.clone(),
                (tiles.iter())
                    .filter(|tile| **tile != Tile::default())
                    .cloned()
                    .collect(),
            )),
            _ => None,
        })
        .expect("the deck is shown its tiles")
}

/// The screen and the labels last shown on the deck, an emoji for a key named by one.
fn shown(outputs: &[Output]) -> (ScreenId, Vec<String>) {
    let (screen, tiles) = tiles(outputs);
    let labels = (tiles.iter())
        .map(|tile| match (&tile.icon, tile.label.as_str()) {
            (Some(Icon::Emoji(icon)), "") => icon.clone(),
            (_, label) => label.into(),
        })
        .filter(|label| label != "⬅" && label != "➡")
        .collect();
    (screen, labels)
}

fn locked(tile: &Tile) -> bool {
    tile.badges.contains(&Badge {
        kind: BadgeKind::Lock,
        corner: Corner::TopRight,
    })
}

/// Mia may explore only the branch of children.
fn only_children() -> Json {
    json!({ "children-only": {
        "scope": { "profile": "mia" },
        "then": [{ "restrict": { "explore": "deny", "except": ["radio/tag/children"] } }]
    } })
}

#[test]
fn s20_a_profile_limited_to_the_branch_of_children_is_not_shown_the_other_branches() {
    let (mut core, attached) = start_shown(&config(only_children()));
    // The home screen keeps every key; those into denied branches have a lock before they are pressed.
    let (_, home) = tiles(&attached);
    let locks: Vec<(&str, bool)> = (home.iter())
        .map(|tile| (tile.label.as_str(), locked(tile)))
        .collect();
    assert_eq!(
        locks,
        [
            ("Radio", false),
            ("Dla dzieci", false),
            ("Rock", true),
            ("Tags", true),
            ("Music", true),
        ]
    );
    // The top of the radio's tree is the branch she may explore, at once, without asking the radio.
    let top = press(&mut core, 0);
    assert_eq!(effects(&top), Vec::<&Effect>::new());
    assert_eq!(
        shown(&top),
        (
            ScreenId::Tree(node("radio")),
            ["↩", "children"].map(String::from).to_vec()
        )
    );
    // Its key opens the branch, which lists what is below it, all of which she may explore.
    let asked = press(&mut core, 1);
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("radio/tag/children"),
            from: vec![node("radio/tag/children")],
        }]
    );
    let opened = listed(
        &mut core,
        "radio/tag/children",
        vec![child("station/7", "Bajki na dobranoc")],
    );
    assert_eq!(
        shown(&opened),
        (
            ScreenId::Tree(node("radio/tag/children")),
            ["↩", "Bajki na dobranoc", "A song"]
                .map(String::from)
                .to_vec()
        )
    );
    // Opaque keys below an allowed branch are inside it: the press asks the radio.
    let deeper = press(&mut core, 1);
    assert!(matches!(
        effects(&deeper)[..],
        [Effect::ListNode { node, .. }] if *node == node_at("radio/station/7")
    ));
}

fn node_at(text: &str) -> NodeAt {
    node(text)
}

#[test]
fn a_press_on_a_denied_node_is_refused_with_the_rule_and_asks_nothing() {
    let mut core = start(&config(only_children()));
    let refused = press(&mut core, 2);
    assert_eq!(effects(&refused), Vec::<&Effect>::new());
    assert_eq!(
        events(&refused),
        [&Event::ExploreRefused {
            surface: DECK,
            node: node("radio/tag/rock"),
            rule: key("children-only"),
            feedback: Feedback {
                badge: FeedbackBadge::Lock,
                say: Default::default(),
            },
        }]
    );
    assert_eq!(shown(&refused).0, ScreenId::Library(key("home")));
    // With words in the profile's language, the refused press hears them.
    let mut rules = only_children();
    rules["children-only"]["then"][0]["feedback"] =
        json!({ "badge": "lock", "say": { "en": "Only the children's branch." } });
    let refused = press(&mut start(&config(rules)), 2);
    assert!(matches!(
        effects(&refused)[..],
        [Effect::Speak { message, surface: Some(DECK), .. }]
            if message.values == [("words".to_owned(), Value::Text("Only the children's branch.".into()))]
    ));
    // Dad is not bound by the rule: the same key opens the branch, and no key has a lock.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    let opened = press(&mut core, 2);
    assert!(matches!(effects(&opened)[..], [Effect::ListNode { .. }]));
}

#[test]
fn denied_child_nodes_are_not_shown_on_the_screen_of_a_tree() {
    let rules = json!({ "no-rock": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } });
    let mut core = start(&config(rules));
    let asked = press(&mut core, 0);
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("radio"),
            from: vec![node("radio")],
        }]
    );
    let top = listed(
        &mut core,
        "radio",
        vec![
            child("tag/children", "Dla dzieci"),
            child("tag/rock", "Rock"),
            child("tag/rock/classic", "Classic rock"),
            child("tag/jazz", "Jazz"),
        ],
    );
    // What is below the denied node, by its key, is denied too.
    assert_eq!(
        shown(&top).1,
        ["↩", "Dla dzieci", "Jazz", "A song"].map(String::from)
    );
}

#[test]
fn a_node_reached_through_an_allowed_branch_is_allowed_whatever_its_key() {
    let rules = json!({ "tags-only": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "except": ["radio/tags"] } }]
    } });
    let mut core = start(&config(rules));
    press(&mut core, 3);
    let tags = listed(
        &mut core,
        "radio/tags",
        vec![child("tag/children", "Dla dzieci")],
    );
    assert_eq!(
        shown(&tags).1,
        ["↩", "Dla dzieci", "A song"].map(String::from)
    );
    let asked = press(&mut core, 1);
    assert!(matches!(
        effects(&asked)[..],
        [Effect::ListNode { node, .. }] if *node == node_at("radio/tag/children")
    ));
    // From the library, where it is not reached through the branch of tags, the same node is denied.
    let (screen, home) = tiles(&press(&mut core, 0));
    assert_eq!(screen, ScreenId::Library(key("home")));
    assert!(locked(&home[1]), "{home:?}");
}

#[test]
fn a_tree_of_the_configuration_does_not_ask_for_denied_nodes() {
    let rules = json!({ "no-rock": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } });
    let mut core = start(&config(rules));
    let asked = press(&mut core, 4);
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("kids/music"),
            from: vec![node("radio/tag/children")],
        }]
    );
}

#[test]
fn a_surface_on_a_node_that_becomes_denied_returns_to_the_library() {
    let rules = json!({ "no-rock-at-night": {
        "scope": { "profile": "mia" },
        "if": { "time-between": ["19:00", "07:00"] },
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } });
    let mut core = start(&config(rules));
    press(&mut core, 2);
    let rock = listed(
        &mut core,
        "radio/tag/rock",
        vec![child("tag/rock/classic", "Classic")],
    );
    assert_eq!(shown(&rock).0, ScreenId::Tree(node("radio/tag/rock")));
    // The child node opens too, and its screen is left with the branch's.
    press(&mut core, 1);
    let classic = listed(&mut core, "radio/tag/rock/classic", Vec::new());
    assert_eq!(
        shown(&classic).0,
        ScreenId::Tree(node("radio/tag/rock/classic"))
    );
    let evening = clock(&mut core, EVENING);
    assert!(events(&evening).contains(&&Event::ScreenShown {
        surface: DECK,
        screen: ScreenId::Library(key("home")),
        page: 0,
    }));
    let (screen, home) = tiles(&evening);
    assert_eq!(screen, ScreenId::Library(key("home")));
    assert!(locked(&home[2]), "{home:?}");
    // Back is home: the history keeps no screen of a denied node.
    let back = press(&mut core, 0);
    assert!(
        matches!(effects(&back)[..], [Effect::ListNode { .. }]),
        "the key of the radio opens it"
    );
}

#[test]
fn a_search_does_not_find_denied_nodes() {
    let rules = json!({ "no-rock": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } });
    let mut core = start(&config(rules));
    press(&mut core, 0);
    // More child nodes than a page holds, so that the screen has a key that searches it.
    let names = [
        "Ambient", "Blues", "Country", "Disco", "Electro", "Folk", "Gospel", "House", "Rock",
    ];
    let nodes: Vec<Node> = (names.iter())
        .map(|name| child(&format!("tag/{}", name.to_lowercase()), name))
        .collect();
    let top = listed(&mut core, "radio", nodes.clone());
    let (_, labels) = shown(&top);
    assert_eq!(labels[..2], ["↩", "🔍"]);
    assert!(!labels.contains(&"Rock".to_owned()));
    let asked = press(&mut core, 1);
    assert!(matches!(effects(&asked)[..], [Effect::SearchNode { .. }]));
    let letters = core.step(Input::NodeSearched {
        surface: DECK,
        node: node("radio"),
        prefixes: Vec::new(),
        nodes,
        entries: Vec::new(),
        released: Default::default(),
        whole: true,
    });
    // The letters are those that find something: no "R", as Rock is not found.
    assert_eq!(
        shown(&letters).1,
        ["↩", "AB", "C", "D", "E", "F", "G", "H"].map(String::from)
    );
}

#[test]
fn explore_takes_nodes_of_known_sources_and_trees_and_no_items() {
    let rule = |restrict: Json| json!({ "r": { "scope": "household", "then": [{ "restrict": restrict }] } });
    assert_eq!(
        problems(rule(
            json!({ "explore": "deny", "nodes": ["radio/tag/rock", "kids"], "except": ["kids/music"] })
        )),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(rule(
            json!({ "explore": "deny", "nodes": ["podcasts/x", "kids/nothing"] })
        )),
        [
            "rules.r.then.0.restrict.nodes.0: there is no source or tree 'podcasts'",
            "rules.r.then.0.restrict.nodes.1: the tree 'kids' has no node 'nothing'",
        ]
    );
    assert_eq!(
        problems(rule(json!({ "explore": "deny", "nodes": [] }))),
        [
            "rules.r.then.0.restrict.nodes: nodes names at least one node; without it explore denies every node"
        ]
    );
    assert_eq!(
        problems(rule(json!({ "explore": "deny", "items": [SONG] }))),
        [
            "rules.r.then.0.restrict: items and types select what play denies; explore takes nodes and except"
        ]
    );
    assert_eq!(
        problems(rule(json!({ "play": "deny", "except": ["radio"] }))),
        [
            "rules.r.then.0.restrict: nodes and except select what explore denies; play and volume.max take neither"
        ]
    );
    assert_eq!(
        problems(json!({ "r": { "scope": "household", "then": [{
            "restrict": { "explore": "deny" },
            "feedback": { "badge": "max" }
        }] } })),
        ["rules.r.then.0.feedback.badge: the badge of explore is limit or lock"]
    );
    assert_eq!(
        problems(rule(json!({ "play": "deny", "explore": "deny" }))),
        [
            "rules.r.then.0.restrict: a restriction sets exactly one key: play, volume.max, explore or unlock"
        ]
    );
}

#[test]
fn a_search_of_the_top_that_shows_the_allowed_branches_searches_those_branches_without_asking() {
    let names = [
        "ambient", "blues", "country", "disco", "electro", "folk", "gospel", "house",
    ];
    let except: Vec<String> = (names.iter())
        .map(|name| format!("radio/tag/{name}"))
        .collect();
    let rules = json!({ "some": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "except": except } }]
    } });
    let mut core = start(&config(rules));
    let top = press(&mut core, 0);
    assert_eq!(effects(&top), Vec::<&Effect>::new());
    let (screen, labels) = shown(&top);
    assert_eq!(screen, ScreenId::Tree(node("radio")));
    assert_eq!(labels[..3], ["↩", "🔍", "ambient"]);
    let letters = press(&mut core, 1);
    assert_eq!(effects(&letters), Vec::<&Effect>::new());
    assert_eq!(
        shown(&letters).1,
        ["↩", "AB", "C", "D", "E", "F", "G", "H"].map(String::from)
    );
}

/// Mia may not explore rock at night.
fn no_rock_at_night() -> Json {
    json!({ "no-rock-at-night": {
        "scope": { "profile": "mia" },
        "if": { "time-between": ["19:00", "07:00"] },
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } })
}

#[test]
fn a_node_that_becomes_denied_while_its_tree_answers_does_not_open() {
    let mut core = start(&config(no_rock_at_night()));
    let asked = press(&mut core, 2);
    assert!(matches!(effects(&asked)[..], [Effect::ListNode { .. }]));
    clock(&mut core, EVENING);
    let answered = listed(&mut core, "radio/tag/rock", Vec::new());
    assert!(
        events(&answered)
            .iter()
            .any(|event| matches!(event, Event::ExploreRefused { rule, .. } if *rule == key("no-rock-at-night"))),
        "{answered:?}"
    );
    assert_eq!(shown(&answered).0, ScreenId::Library(key("home")));
}

#[test]
fn the_top_that_showed_the_allowed_branches_is_left_when_they_change() {
    let rules = json!({ "children-at-noon": {
        "scope": { "profile": "mia" },
        "if": { "time-between": ["11:00", "13:00"] },
        "then": [{ "restrict": { "explore": "deny", "except": ["radio/tag/children"] } }]
    } });
    let mut core = start(&config(rules));
    let top = press(&mut core, 0);
    assert_eq!(shown(&top).1, ["↩", "children"].map(String::from));
    // Without the rule the top shows what the radio lists, which it was never asked for: the screen is left.
    let evening = clock(&mut core, EVENING);
    assert_eq!(shown(&evening).0, ScreenId::Library(key("home")));
    let asked = press(&mut core, 0);
    assert!(matches!(effects(&asked)[..], [Effect::ListNode { .. }]));
}

#[test]
fn a_screen_reached_through_an_allowed_branch_on_one_surface_stays_whatever_another_surface_took() {
    const PHONE: SurfaceId = SurfaceId(2);
    let rules = json!({ "tags-at-night": {
        "scope": { "profile": "mia" },
        "if": { "time-between": ["19:00", "07:00"] },
        "then": [{ "restrict": { "explore": "deny", "except": ["radio/tags"] } }]
    } });
    let mut core = start(&config(rules));
    // The deck reaches the branch of children through the tags.
    press(&mut core, 3);
    listed(
        &mut core,
        "radio/tags",
        vec![child("tag/children", "Dla dzieci")],
    );
    press(&mut core, 1);
    listed(&mut core, "radio/tag/children", Vec::new());
    // The phone opens it from the library, after the deck.
    core.step(Input::SurfaceAttached {
        surface: PHONE,
        grid: Grid::new(2, 4).unwrap(),
        name: "phone".into(),
        station: key("hall"),
    });
    core.step(Input::KeyPressed {
        surface: PHONE,
        key: 1,
    });
    core.step(Input::NodeListed {
        surface: PHONE,
        node: node("radio/tag/children"),
        nodes: Vec::new(),
        entries: vec![song()],
        released: Default::default(),
    });
    // At night the deck's way is allowed, so the screen, one for the station, stays.
    let evening = clock(&mut core, EVENING);
    assert!(
        !events(&evening)
            .iter()
            .any(|event| matches!(event, Event::ScreenShown { .. })),
        "{evening:?}"
    );
    // Once the deck has left it, only the phone's way is left, which is denied: the phone leaves it in the same step.
    let back = press(&mut core, 0);
    let shown_on = |surface| {
        events(&back).into_iter().find_map(|event| match event {
            Event::ScreenShown {
                surface: on,
                screen,
                ..
            } if *on == surface => Some(screen.clone()),
            _ => None,
        })
    };
    assert_eq!(shown_on(DECK), Some(ScreenId::Tree(node("radio/tags"))));
    assert_eq!(shown_on(PHONE), Some(ScreenId::Library(key("home"))));
}

/// What the step wrote to the rule log.
fn rule_log(outputs: &[Output]) -> Vec<jukelet_core::rule_log::What> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            jukelet_core::storage::Write::Append { journal, entry } if journal == "rules" => {
                serde_json::from_slice::<jukelet_core::rule_log::Entry>(&entry).ok()
            }
            _ => None,
        })
        .map(|entry| entry.what)
        .collect()
}

#[test]
fn a_refused_exploration_is_in_the_rule_log() {
    let mut core = start(&config(only_children()));
    let refused = press(&mut core, 2);
    assert_eq!(
        rule_log(&refused),
        [jukelet_core::rule_log::What::Restricted {
            rule: key("children-only"),
            station: key("hall"),
            command: jukelet_core::rule_log::Command::Explore {
                node: "radio/tag/rock".into()
            },
        }]
    );
}

#[test]
fn the_badge_of_a_denied_key_is_the_rules_feedback() {
    let rules = json!({ "rock-limit": {
        "scope": "household",
        "then": [{
            "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] },
            "feedback": { "badge": "limit" }
        }]
    } });
    let (_, attached) = start_shown(&config(rules));
    let (_, home) = tiles(&attached);
    assert_eq!(
        home[2].badges,
        [Badge {
            kind: BadgeKind::Limit,
            corner: Corner::TopRight,
        }]
    );
}

#[test]
fn a_surface_that_leaves_and_comes_back_keeps_its_way_to_an_allowed_node() {
    let mut core = start(&config(only_children()));
    press(&mut core, 0);
    press(&mut core, 1);
    listed(
        &mut core,
        "radio/tag/children",
        vec![child("station/7", "Bajki na dobranoc")],
    );
    press(&mut core, 1);
    let station = listed(&mut core, "radio/station/7", Vec::new());
    assert_eq!(shown(&station).0, ScreenId::Tree(node("radio/station/7")));
    core.step(Input::SurfaceDetached { surface: DECK });
    let back = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    assert_eq!(shown(&back).0, ScreenId::Tree(node("radio/station/7")));
    let later = clock(&mut core, NOON + 60_000);
    assert!(
        !events(&later)
            .iter()
            .any(|event| matches!(event, Event::ScreenShown { .. })),
        "{later:?}"
    );
}

/// The tree of the configuration with a branch of stories and Sam in it, and a key into Sam.
fn with_stories() -> Json {
    json!({
        "trees": { "kids": { "roots": [
            {
                "key": "stories",
                "name": "Bajki",
                "children": [{ "key": "sam", "name": "Strażak Sam", "from": ["radio/tag/children"] }]
            },
            { "key": "music", "name": "Music", "from": ["radio/tag/rock", "radio/tag/children"] }
        ] } },
        "screens": { "home": { "placements": { "sam": { "order": 6, "explore": "kids/sam" } } } }
    })
}

#[test]
fn a_node_of_a_tree_of_the_configuration_is_inside_its_parent_however_it_is_reached() {
    let deny = |restrict: Json| json!({ "r": { "scope": "household", "then": [{ "restrict": restrict }] } });
    let (_, attached) = start_shown(&config_with(
        deny(json!({ "explore": "deny", "nodes": ["kids/stories"] })),
        with_stories(),
    ));
    let (_, home) = tiles(&attached);
    assert_eq!(home[5].label, "sam");
    assert!(locked(&home[5]), "{home:?}");
    let (_, attached) = start_shown(&config_with(
        deny(json!({ "explore": "deny", "except": ["kids/stories"] })),
        with_stories(),
    ));
    let (_, home) = tiles(&attached);
    assert!(!locked(&home[5]), "{home:?}");
    assert!(locked(&home[4]), "{home:?}");
}

#[test]
fn a_node_of_a_tree_of_the_configuration_whose_from_the_rules_change_is_left() {
    let mut core = start(&config(no_rock_at_night()));
    let asked = press(&mut core, 4);
    assert_eq!(
        effects(&asked),
        [&Effect::ListNode {
            surface: DECK,
            node: node("kids/music"),
            from: vec![node("radio/tag/rock"), node("radio/tag/children")],
        }]
    );
    let music = listed(&mut core, "kids/music", Vec::new());
    assert_eq!(shown(&music).0, ScreenId::Tree(node("kids/music")));
    // What rock listed is not shown at night: the screen is left, and a press asks again without it.
    let evening = clock(&mut core, EVENING);
    assert_eq!(shown(&evening).0, ScreenId::Library(key("home")));
    let again = press(&mut core, 4);
    assert_eq!(
        effects(&again),
        [&Effect::ListNode {
            surface: DECK,
            node: node("kids/music"),
            from: vec![node("radio/tag/children")],
        }]
    );
}

#[test]
fn a_refused_press_cancels_the_one_that_waits_for_its_tree() {
    let mut core = start(&config(only_children()));
    let asked = press(&mut core, 1);
    assert!(matches!(effects(&asked)[..], [Effect::ListNode { .. }]));
    press(&mut core, 2);
    let answered = listed(&mut core, "radio/tag/children", Vec::new());
    assert!(
        !events(&answered)
            .iter()
            .any(|event| matches!(event, Event::ScreenShown { .. })),
        "{answered:?}"
    );
}

#[test]
fn a_search_of_the_top_of_a_tree_of_the_configuration_finds_allowed_branches_below_its_roots() {
    let names = [
        "ambient", "blues", "country", "disco", "electro", "folk", "gospel", "house",
    ];
    let children: Vec<Json> = (names.iter())
        .map(|name| json!({ "key": name, "name": name, "from": [format!("radio/tag/{name}")] }))
        .collect();
    let except: Vec<String> = (names.iter()).map(|name| format!("kids/{name}")).collect();
    let extra = json!({
        "trees": { "kids": { "roots": [
            { "key": "genres", "name": "Genres", "children": children },
            { "key": "music", "name": "Music", "from": ["radio/tag/rock"] }
        ] } },
        "screens": { "home": { "placements": { "top": { "order": 6, "explore": "kids" } } } }
    });
    let rules = json!({ "genres-only": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "except": except } }]
    } });
    let mut core = start(&config_with(rules, extra));
    let top = press(&mut core, 5);
    let (screen, labels) = shown(&top);
    assert_eq!(screen, ScreenId::Tree(node("kids")));
    assert_eq!(labels[..3], ["↩", "🔍", "ambient"]);
    let letters = press(&mut core, 1);
    assert_eq!(
        shown(&letters).1,
        ["↩", "AB", "C", "D", "E", "F", "G", "H"].map(String::from)
    );
}

#[test]
fn a_node_of_a_tree_of_the_configuration_whose_child_nodes_the_rules_all_hide_is_refused() {
    let extra = json!({
        "trees": { "kids": { "roots": [{
            "key": "music",
            "name": "Music",
            "children": [
                { "key": "rock", "name": "Rock", "from": ["radio/tag/rock"] },
                { "key": "metal", "name": "Metal", "from": ["radio/tag/metal"] }
            ]
        }] } }
    });
    let rules = json!({ "no-loud": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "nodes": ["kids/rock", "kids/metal"] } }]
    } });
    let mut core = start(&config_with(rules, extra));
    let pressed = press(&mut core, 4);
    assert_eq!(
        events(&pressed),
        [&Event::NodeNotListed {
            surface: DECK,
            node: node("kids/music"),
        }]
    );
    assert_eq!(shown(&pressed).0, ScreenId::Library(key("home")));
}

#[test]
fn a_node_of_a_tree_of_the_configuration_that_lists_only_denied_nodes_is_refused_by_their_rule() {
    let extra = json!({
        "trees": { "kids": { "roots": [{ "key": "music", "name": "Music", "from": ["radio/tag/rock"] }] } }
    });
    let rules = json!({ "no-rock": {
        "scope": "household",
        "then": [{ "restrict": { "explore": "deny", "nodes": ["radio/tag/rock"] } }]
    } });
    let mut core = start(&config_with(rules, extra));
    let pressed = press(&mut core, 4);
    assert_eq!(effects(&pressed), Vec::<&Effect>::new());
    assert!(
        events(&pressed).iter().any(
            |event| matches!(event, Event::ExploreRefused { rule, .. } if *rule == key("no-rock"))
        ),
        "{pressed:?}"
    );
}

/// Without a surface, as a client of the API explores: a node is opened as from the library unless a way to it is
/// known, and a node reached through an allowed branch is allowed whatever its key, as on a device. The top of a tree
/// limited to branches lists those branches, and denied child nodes are not listed. Another profile is not bound.
#[test]
fn a_node_explored_without_a_surface_is_bound_by_the_ways_to_it() {
    use jukelet_core::TreeOpening;
    let core = start(&config(only_children()));
    let (hall, mia, dad) = (key("hall"), key("mia"), key("dad"));
    let refused = |opening: Option<TreeOpening>| match opening {
        Some(TreeOpening::Refused(denial)) => Some(denial.rule.to_string()),
        _ => None,
    };
    let station = node_at("radio/station/123");
    // From the library, a station of the radio is in no allowed branch.
    assert_eq!(
        refused(core.tree_opening(&hall, &mia, &station, &[])),
        Some("children-only".to_owned())
    );
    // Reached through the branch of children, it is allowed; one of the ways is enough.
    let through_children = vec![node_at("radio/tag/children")];
    let through_rock = vec![node_at("radio/tag/rock")];
    assert_eq!(
        core.tree_opening(
            &hall,
            &mia,
            &station,
            &[through_rock.clone(), through_children]
        ),
        Some(TreeOpening::Open {
            from: vec![station.clone()]
        })
    );
    assert!(refused(core.tree_opening(&hall, &mia, &station, &[through_rock])).is_some());
    assert_eq!(refused(core.tree_opening(&hall, &dad, &station, &[])), None);
    // A tree of the configuration says which child nodes a node has; a source's tree only its tree can say.
    assert_eq!(core.tree_lists(&node_at("kids"), "music"), Some(true));
    assert_eq!(core.tree_lists(&node_at("kids"), "rock"), Some(false));
    assert_eq!(
        core.tree_lists(&node_at("kids/music"), "music"),
        Some(false)
    );
    assert_eq!(core.tree_lists(&node_at("radio/tag"), "children"), None);

    // The top shows the allowed branch without asking the tree.
    let top = node_at("radio");
    assert_eq!(
        core.tree_opening(&hall, &mia, &top, &[]),
        Some(TreeOpening::Open { from: Vec::new() })
    );
    let (nodes, entries) = core
        .tree_branch(
            &hall,
            &mia,
            &top,
            &[],
            Vec::new(),
            Vec::new(),
            &Default::default(),
        )
        .unwrap();
    assert_eq!(
        (
            nodes
                .iter()
                .map(|node| node.key.as_str())
                .collect::<Vec<_>>(),
            entries.len()
        ),
        (vec!["tag/children"], 0)
    );
    // Below the branch of children, its child nodes are listed; below the top as the tree lists it for Dad, all are.
    let children = node_at("radio/tag/children");
    let (nodes, entries) = core
        .tree_branch(
            &hall,
            &mia,
            &children,
            &[],
            vec![child("station/1", "One")],
            vec![song()],
            &Default::default(),
        )
        .unwrap();
    assert_eq!((nodes.len(), entries.len()), (1, 1));
    let (nodes, _) = core
        .tree_branch(
            &hall,
            &dad,
            &top,
            &[],
            vec![child("tag/children", "Children"), child("tag/rock", "Rock")],
            Vec::new(),
            &Default::default(),
        )
        .unwrap();
    assert_eq!(nodes.len(), 2);
}
