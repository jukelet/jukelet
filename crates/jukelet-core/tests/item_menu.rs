//! The menu of an item in exploration (F-EXP-6, D170): a long press on an item's tile on a node of a tree, on what a
//! search found or on the entries of a container opens it for a profile that may pin, with "what's this?" and "pin";
//! "pin" asks the host to place the item on a screen of the library, which is chosen first where there are several.

use jukelet_core::config::{Config, validate};
use jukelet_core::message::{Message, PINNED, TILE_NAME, Value};
use jukelet_core::{
    Core, Effect, Event, Input, NotPinned, Output, PINNED_KIND, Setup, StationSetup, SurfaceId,
    TILE_NAME_KIND,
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
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items,
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: config.trees.clone(),
        modes: config.modes.clone(),
        output_accounts: Default::default(),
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

/// The key of the first entry of the folder of stories, after "back" and the folder's one child node.
const FIRE_KEY: usize = 2;
const ALBUM_KEY: usize = 5;
/// The keys of a menu, after "back".
const NAME_KEY: usize = 1;
const PIN_KEY: usize = 2;

fn long_press(core: &mut Core, key: usize) -> Vec<Output> {
    let mut outputs = core.step(Input::KeyDown { surface: DECK, key });
    outputs.extend(core.step(Input::TimePassed { millis: 700 }));
    outputs.extend(core.step(Input::KeyUp { surface: DECK, key }));
    outputs
}

/// A profile that may pin, in a household with a voice.
fn pinning() -> Json {
    json!({
        "profiles": { "family": { "exploration": { "pin-items": true } } },
        "household": { "voice": "fake" },
        "speech": { "voices": { "fake": { "command": ["fake", "{output}"] } } }
    })
}

/// What was said, by its message and its kind.
fn said(outputs: &[Output]) -> Vec<(Message, String)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Speak { message, kind, .. }) => {
                Some((message.clone(), kind.clone()))
            }
            _ => None,
        })
        .collect()
}

fn plays(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
}

/// The pin the core asked its host for: the item, the screen, the placement and its order.
fn pin_asked(outputs: &[Output]) -> Option<(ItemId, ConfigKey, String, i32)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Pin {
            surface: DECK,
            item,
            screen,
            placement,
            order,
            ..
        }) => Some((*item, screen.clone(), placement.to_string(), *order)),
        _ => None,
    })
}

fn pinned(key: usize, item: &str, screen: &str, placed: bool) -> Input {
    Input::Pinned {
        surface: DECK,
        key,
        item: id(item),
        screen: self::key(screen),
        placed,
    }
}

#[test]
fn a_long_press_on_an_items_tile_opens_its_menu_for_a_profile_that_may_pin() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    let outputs = long_press(&mut core, FIRE_KEY);
    assert!(!plays(&outputs), "{outputs:?}");
    assert_eq!(
        shown(&outputs),
        Some((
            ScreenId::Menu(id(FIRE)),
            ["↩", "❔", "📌"].map(String::from).to_vec()
        ))
    );
    assert_eq!(
        core.screen_name(DECK, &ScreenId::Menu(id(FIRE))),
        Some("Wielki pożar")
    );

    // "What's this?" says the item's name, and the menu stays.
    let outputs = core.step(press(NAME_KEY));
    assert_eq!(
        said(&outputs),
        [(
            Message::new(TILE_NAME).with("name", Value::Text("Wielki pożar".into())),
            TILE_NAME_KIND.into()
        )]
    );
    assert_eq!(shown(&outputs), None);

    // "Back" leaves the menu for the list it was opened on, and a press there still plays.
    let back = core.step(press(0));
    assert_eq!(
        shown(&back).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
    assert!(plays(&core.step(press(FIRE_KEY))));
}

#[test]
fn a_container_has_a_menu_too_and_so_have_its_entries() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    let outputs = long_press(&mut core, ALBUM_KEY);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Menu(id(ALBUM)));
    core.step(press(0));

    // The entries of the album, on a list of their own.
    core.step(press(ALBUM_KEY));
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(ALBUM),
        entries: vec![item(FINALE, "Finał", ItemType::File, stream("finale"))],
        released: Default::default(),
    });
    assert_eq!(shown(&listed).unwrap().0, ScreenId::Children(id(ALBUM)));
    let outputs = long_press(&mut core, 1);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Menu(id(FINALE)));
}

#[test]
fn without_the_permission_a_long_press_does_what_the_behaviour_says() {
    // The default: a long press is a press.
    let mut core = start(&config(json!({})));
    open_stories(&mut core);
    let outputs = long_press(&mut core, FIRE_KEY);
    assert!(plays(&outputs), "{outputs:?}");
    assert_eq!(
        shown(&outputs).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );

    // Under `speak-name` the name is said, and nothing opens.
    let speaking = json!({
        "profiles": { "family": {
            "exploration": { "pin-items": false },
            "behaviours": { "core.gesture.long-press": "speak-name" }
        } }
    });
    let mut core = start(&config(speaking));
    open_stories(&mut core);
    let outputs = long_press(&mut core, FIRE_KEY);
    assert!(!plays(&outputs));
    assert_eq!(said(&outputs).len(), 1, "{outputs:?}");
    assert_eq!(shown(&outputs).map(|(screen, _)| screen), None);
}

#[test]
fn only_the_tiles_of_items_in_exploration_have_a_menu() {
    let mut core = start(&config(pinning()));
    // A key of the library, here one into a tree: a long press is the press it was.
    let outputs = long_press(&mut core, 0);
    assert!(
        matches!(effects(&outputs)[..], [Effect::ListNode { .. }]),
        "{outputs:?}"
    );
    let (nodes, entries) = below_stories();
    core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
        released: Default::default(),
    });
    // A node of the tree is no item: a long press opens it, as a press does.
    let outputs = long_press(&mut core, 1);
    assert!(
        matches!(effects(&outputs)[..], [Effect::ListNode { .. }]),
        "{outputs:?}"
    );
    // "Back" has no menu either.
    let outputs = long_press(&mut core, 0);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Library(key("home")));
}

#[test]
fn pin_places_the_item_at_the_end_of_the_profiles_one_screen_and_returns_to_the_list() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    let outputs = core.step(press(PIN_KEY));
    // The placements of the home screen have the orders 1 and 2: the new one goes ten after the last.
    assert_eq!(
        pin_asked(&outputs),
        Some((
            id(FIRE),
            key("home"),
            "pinned-00000000000000000000000001".into(),
            12
        ))
    );
    assert_eq!(
        shown(&outputs),
        None,
        "the menu stays until the host answers"
    );

    let outputs = core.step(pinned(PIN_KEY, FIRE, "home", true));
    assert!(events(&outputs).contains(&&Event::ItemPinned {
        surface: DECK,
        item: id(FIRE),
        screen: key("home"),
    }));
    assert_eq!(
        shown(&outputs).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
    assert_eq!(
        said(&outputs),
        [(
            Message::new(PINNED).with("screen", Value::Text("Home".into())),
            PINNED_KIND.into()
        )]
    );
    // The menu is gone: "back" leaves the list for home.
    assert_eq!(
        shown(&core.step(press(0))).unwrap().0,
        ScreenId::Library(key("home"))
    );
}

#[test]
fn a_pin_that_the_host_did_not_make_marks_the_key_and_keeps_the_menu() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    core.step(press(PIN_KEY));
    let outputs = core.step(pinned(PIN_KEY, FIRE, "home", false));
    assert_eq!(
        events(&outputs),
        [&Event::ItemNotPinned {
            surface: DECK,
            item: id(FIRE),
            screen: Some(key("home")),
            why: NotPinned::NotKept,
        }]
    );
    assert_eq!(said(&outputs), []);
    let (screen, _) = shown(&outputs).expect("the key is drawn as refused");
    assert_eq!(screen, ScreenId::Menu(id(FIRE)));
    let refused = outputs.iter().any(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => {
            tiles[PIN_KEY].live == jukelet_domain::tile::Live::Refused
        }
        _ => false,
    });
    assert!(refused, "{outputs:?}");
}

/// A profile with two screens attached beside its home, of which the library has one more that is not attached.
fn several_screens() -> Json {
    json!({
        "profiles": { "family": {
            "exploration": { "pin-items": true },
            "voice": "fake",
            "screens": ["home", "stories", "music"]
        } },
        "speech": { "voices": { "fake": { "command": ["fake", "{output}"] } } },
        "screens": {
            "home": { "placements": {
                "to-stories": { "order": 3, "screen": "stories" },
                "to-music": { "order": 4, "screen": "music" }
            } },
            "stories": { "name": "Stories", "placements": {} },
            "music": { "name": "Music", "placements": {} },
            "parents": { "name": "Parents", "placements": {} }
        }
    })
}

#[test]
fn with_several_screens_pin_asks_which_and_places_the_item_there() {
    let mut core = start(&config(several_screens()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    let outputs = core.step(press(PIN_KEY));
    assert_eq!(pin_asked(&outputs), None);
    // The profile's home first, then the screens attached to it by their keys; the screen that is not attached is
    // not offered.
    assert_eq!(
        shown(&outputs),
        Some((
            ScreenId::PinTo(id(FIRE)),
            ["↩", "Home", "Music", "Stories"].map(String::from).to_vec()
        ))
    );
    let outputs = core.step(press(3));
    // An empty screen's first placement has the order 10.
    assert_eq!(
        pin_asked(&outputs),
        Some((
            id(FIRE),
            key("stories"),
            "pinned-00000000000000000000000001".into(),
            10
        ))
    );
    // Placed, both the choice and the menu are left for the list.
    let outputs = core.step(pinned(3, FIRE, "stories", true));
    assert_eq!(
        shown(&outputs).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
    assert_eq!(
        said(&outputs),
        [(
            Message::new(PINNED).with("screen", Value::Text("Stories".into())),
            PINNED_KIND.into()
        )]
    );
}

#[test]
fn back_on_the_choice_of_a_screen_leaves_the_menu_too() {
    let mut core = start(&config(several_screens()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    core.step(press(PIN_KEY));
    assert_eq!(
        shown(&core.step(press(0))).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
}

#[test]
fn an_item_that_the_screen_has_is_not_placed_twice() {
    // The home screen places a file of the source; the tree lists the same file under the identifier the
    // configuration derived for it.
    let config = config(json!({
        "profiles": { "family": { "exploration": { "pin-items": true } } },
        "screens": { "home": { "placements": {
            "fire": { "order": 5, "item": { "source": "files", "path": "Stories/fire.mp3" } }
        } } }
    }));
    let placed = config.items[0].id;
    let mut core = start_knowing(
        &config,
        vec![Item {
            id: placed,
            ..item(FIRE, "Wielki pożar", ItemType::File, stream("fire"))
        }],
    );
    core.step(press(0));
    let (nodes, mut entries) = below_stories();
    entries[0].id = placed;
    core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
        released: Default::default(),
    });
    let outputs = long_press(&mut core, FIRE_KEY);
    assert_eq!(shown(&outputs).unwrap().0, ScreenId::Menu(placed));
    let outputs = core.step(press(PIN_KEY));
    assert_eq!(pin_asked(&outputs), None);
    assert_eq!(
        events(&outputs),
        [&Event::ItemNotPinned {
            surface: DECK,
            item: placed,
            screen: Some(key("home")),
            why: NotPinned::AlreadyThere,
        }]
    );
    let refused = outputs.iter().any(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => {
            tiles[PIN_KEY].live == jukelet_domain::tile::Live::Refused
        }
        _ => false,
    });
    assert!(refused, "{outputs:?}");
}

#[test]
fn a_profile_without_a_voice_is_told_nothing_of_a_pin_that_was_made() {
    let silent = json!({ "profiles": { "family": { "exploration": { "pin-items": true } } } });
    let mut core = start(&config(silent));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    core.step(press(PIN_KEY));
    let outputs = core.step(pinned(PIN_KEY, FIRE, "home", true));
    assert_eq!(said(&outputs), []);
    assert_eq!(
        shown(&outputs).unwrap().0,
        ScreenId::Tree(node("files/Stories"))
    );
}

/// The events that say an item was not pinned, by why.
fn not_pinned(outputs: &[Output]) -> Vec<NotPinned> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::ItemNotPinned { why, .. }) => Some(*why),
            _ => None,
        })
        .collect()
}

fn pin_key_refused(outputs: &[Output], key: usize) -> bool {
    outputs.iter().any(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => {
            tiles[key].live == jukelet_domain::tile::Live::Refused
        }
        _ => false,
    })
}

/// A home screen with a placement the profile hides, at an order after the others.
fn hiding(placement: Json) -> Config {
    config(json!({
        "profiles": { "family": {
            "exploration": { "pin-items": true },
            "screens": [{ "screen": "home", "hidden-placements": ["kept-away"] }]
        } },
        "screens": { "home": { "placements": { "kept-away": placement } } }
    }))
}

#[test]
fn a_placement_the_profile_does_not_see_still_counts_as_the_screens() {
    // The screen has the item, in a placement hidden for the profile: it is not placed a second time.
    let config =
        hiding(json!({ "order": 50, "item": { "source": "files", "path": "Stories/fire.mp3" } }));
    let placed = config.items[0].id;
    let mut core = start_knowing(
        &config,
        vec![Item {
            id: placed,
            ..item(FIRE, "Wielki pożar", ItemType::File, stream("fire"))
        }],
    );
    core.step(press(0));
    let (nodes, mut entries) = below_stories();
    entries[0].id = placed;
    core.step(Input::NodeListed {
        surface: DECK,
        node: node("files/Stories"),
        nodes,
        entries,
        released: Default::default(),
    });
    long_press(&mut core, FIRE_KEY);
    let outputs = core.step(press(PIN_KEY));
    assert_eq!(pin_asked(&outputs), None);
    assert_eq!(not_pinned(&outputs), [NotPinned::AlreadyThere]);
    assert!(pin_key_refused(&outputs, PIN_KEY), "{outputs:?}");

    // Another item goes after the screen's last placement, which is the hidden one.
    let outputs = {
        core.step(press(0));
        long_press(&mut core, FIRE_KEY + 1);
        core.step(press(PIN_KEY))
    };
    assert_eq!(pin_asked(&outputs).map(|(_, _, _, order)| order), Some(60));
}

#[test]
fn an_answer_for_a_menu_that_was_left_marks_no_key() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    core.step(press(PIN_KEY));
    core.step(press(0));
    let outputs = core.step(pinned(PIN_KEY, FIRE, "home", false));
    assert_eq!(not_pinned(&outputs), [NotPinned::NotKept]);
    assert_eq!(shown(&outputs), None, "the list is not drawn again");
}

#[test]
fn a_profile_that_may_no_longer_pin_is_refused_at_the_press() {
    let before = config(pinning());
    let mut core = start(&before);
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    // The permission is taken away while the menu is open.
    let after =
        config(json!({ "profiles": { "family": { "exploration": { "pin-items": false } } } }));
    core.step(Input::SetupChanged {
        setup: Box::new(setup_of(&after, Vec::new())),
    });
    let outputs = core.step(press(PIN_KEY));
    assert_eq!(pin_asked(&outputs), None);
    assert_eq!(not_pinned(&outputs), [NotPinned::NotAllowed]);
    assert!(pin_key_refused(&outputs, PIN_KEY), "{outputs:?}");
}

#[test]
fn a_screen_that_the_profile_lost_while_it_was_offered_is_refused() {
    let mut core = start(&config(several_screens()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    core.step(press(PIN_KEY));
    // "Stories", the fourth key, is detached from the profile while the choice shows it.
    let mut document = several_screens();
    document["profiles"]["family"]["screens"] = json!(["home", "music"]);
    let placements = &mut document["screens"]["home"]["placements"];
    placements.as_object_mut().unwrap().remove("to-stories");
    core.step(Input::SetupChanged {
        setup: Box::new(setup_of(&config(document), Vec::new())),
    });
    let outputs = core.step(press(3));
    assert_eq!(pin_asked(&outputs), None);
    assert_eq!(not_pinned(&outputs), [NotPinned::NoScreen]);
}

#[test]
fn a_second_press_on_pin_is_left_until_the_host_has_answered_the_first() {
    let mut core = start(&config(pinning()));
    open_stories(&mut core);
    long_press(&mut core, FIRE_KEY);
    assert!(pin_asked(&core.step(press(PIN_KEY))).is_some());
    let again = core.step(press(PIN_KEY));
    assert_eq!(pin_asked(&again), None);
    assert_eq!(not_pinned(&again), []);
    // After the answer a press pins again.
    core.step(pinned(PIN_KEY, FIRE, "home", false));
    assert!(pin_asked(&core.step(press(PIN_KEY))).is_some());
}
