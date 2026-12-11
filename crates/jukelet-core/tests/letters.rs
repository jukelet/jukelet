//! Searching a node of a tree by letters (F-EXP-4, C-17, D119 to D122): a node longer than a page has a key that
//! searches it; its letters are those of the profile's language that find something, as many as the surface has room
//! for; a letter opens what has a word that starts with it, which further letters narrow.

use jukelet_core::config::{Config, validate};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{ScreenId, Search};
use jukelet_domain::tile::{Icon, Tile};
use jukelet_domain::tree::NodeAt;
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);

/// The names of the entries of the node of jazz that have letters, as its tree lists them, before stations named by
/// numbers only, which no letter finds.
const NAMES: [&str; 9] = [
    "Thelonious Monk",
    "Miles Davis",
    "Łona",
    "Lis",
    "Żaba",
    "Zebra",
    "Bill Evans",
    "Duke Ellington",
    "Ella",
];

fn node(text: &str) -> NodeAt {
    text.parse().unwrap()
}

fn jazz() -> NodeAt {
    node("radio/tag/jazz")
}

fn entries() -> Vec<Item> {
    let numbers = (101..=130).map(|number| number.to_string());
    let names = NAMES.iter().map(|name| String::from(*name)).chain(numbers);
    (names.enumerate())
        .map(|(index, name)| Item {
            id: format!("itm_{:026}", index + 1).parse::<ItemId>().unwrap(),
            title: name,
            has_children: false,
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: format!("http://radio.example/{index}"),
                encoding: Encoding::default(),
                live: true,
            }],
            item_type: Some(ItemType::Station),
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        })
        .collect()
}

/// A home screen with a way into the node of jazz, a profile in Polish; `extra` is merged into the document.
fn config(extra: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "household": { "language": "pl" },
        "sources": { "radio": { "plugin": "radio" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": { "jazz": { "order": 1, "explore": "radio/tag/jazz", "label": "Jazz" } }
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

/// A core of `config` with a deck of `columns` by `rows` keys attached.
fn start(config: &Config, columns: u8, rows: u8) -> Core {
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
        trees: config.trees.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(columns, rows).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: "speaker".parse::<ConfigKey>().unwrap(),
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

/// The screen and the labels last shown on the deck, without the empty keys and the paging keys.
fn shown(outputs: &[Output]) -> (ScreenId, Vec<String>) {
    (outputs.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => Some((
                screen.clone(),
                (tiles.iter())
                    .filter(|tile| **tile != Tile::default())
                    .map(|tile| match (&tile.icon, tile.label.as_str()) {
                        (Some(Icon::Emoji(icon)), "") => icon.clone(),
                        (_, label) => label.into(),
                    })
                    .filter(|label| label != "⬅" && label != "➡")
                    .collect(),
            )),
            _ => None,
        })
        .expect("the deck is shown its tiles")
}

/// Opens the node of jazz, the first key, with its entries; then presses the key that searches it and answers with
/// what the tree has, whole or not. Returns what the answer led to.
fn search_jazz(core: &mut Core, whole: bool) -> Vec<Output> {
    core.step(press(0));
    let opened = core.step(Input::NodeListed {
        surface: DECK,
        node: jazz(),
        nodes: Vec::new(),
        entries: entries(),
        released: Default::default(),
    });
    let (screen, labels) = shown(&opened);
    assert_eq!(screen, ScreenId::Tree(jazz()));
    assert_eq!(
        labels[..2],
        ["↩", "🔍"],
        "the key that searches comes after back"
    );
    let asked = core.step(press(1));
    assert_eq!(
        effects(&asked),
        [&Effect::SearchNode {
            surface: DECK,
            node: jazz(),
            from: vec![jazz()],
            prefixes: Vec::new(),
        }]
    );
    core.step(Input::NodeSearched {
        surface: DECK,
        node: jazz(),
        prefixes: Vec::new(),
        nodes: Vec::new(),
        entries: entries(),
        released: Default::default(),
        whole,
    })
}

#[test]
fn the_letters_are_the_base_letters_that_find_something_where_every_letter_takes_more_than_a_page()
{
    // Eight keys: "back" and seven others. The first letters are B D E L Ł M T Z Ż: nine do not fit, seven do.
    let mut core = start(&config(json!({})), 4, 2);
    let letters = search_jazz(&mut core, true);
    let search = Search::of(jazz());
    assert_eq!(
        shown(&letters),
        (
            ScreenId::Letters(search.clone(), None),
            ["↩", "B", "D", "E", "L", "M", "T", "Z"]
                .map(String::from)
                .to_vec()
        )
    );
    // C-17: "M" finds the start of any word.
    let found = core.step(press(5));
    let m = search.then("M".into());
    assert_eq!(
        shown(&found),
        (
            ScreenId::Found(m.clone()),
            ["↩", "🔤", "Thelonious Monk", "Miles Davis"]
                .map(String::from)
                .to_vec()
        )
    );
    assert_eq!(
        core.screen_name(DECK, &ScreenId::Found(m.clone())),
        Some("Jazz · M")
    );
    // A further letter narrows what was found; only the letters that come next are there.
    let next = core.step(press(1));
    assert_eq!(shown(&next).1, ["↩", "I", "O"]);
    let monk = core.step(press(2));
    assert_eq!(
        shown(&monk),
        (
            ScreenId::Found(m.then("O".into())),
            ["↩", "🔤", "Thelonious Monk"].map(String::from).to_vec()
        )
    );
    // "Back" goes the way it came.
    assert_eq!(
        shown(&core.step(press(0))).0,
        ScreenId::Letters(m.clone(), None)
    );
    assert_eq!(shown(&core.step(press(0))).0, ScreenId::Found(m));
}

#[test]
fn every_letter_is_there_where_it_fits_and_a_base_letter_finds_its_variants_and_a_variant_only_itself()
 {
    let mut core = start(&config(json!({})), 8, 4);
    let letters = search_jazz(&mut core, true);
    assert_eq!(
        shown(&letters).1,
        ["↩", "B", "D", "E", "L", "Ł", "M", "T", "Z", "Ż"]
    );
    assert_eq!(shown(&core.step(press(4))).1, ["↩", "🔤", "Łona", "Lis"]);
    core.step(press(0));
    assert_eq!(shown(&core.step(press(5))).1, ["↩", "🔤", "Łona"]);
}

#[test]
fn a_group_opens_its_letters_unless_the_household_says_that_groups_narrow_at_once() {
    // Six keys: "back" and five others, for seven base letters: five groups, the first two of two letters.
    let mut core = start(&config(json!({})), 3, 2);
    let letters = search_jazz(&mut core, true);
    assert_eq!(shown(&letters).1, ["↩", "BD", "EL", "M", "T", "Z"]);
    let group = core.step(press(2));
    assert_eq!(
        shown(&group),
        (
            ScreenId::Letters(Search::of(jazz()), Some("EL".into())),
            ["↩", "E", "L", "Ł"].map(String::from).to_vec()
        )
    );
    assert_eq!(
        shown(&core.step(press(1))).1,
        ["↩", "🔤", "Bill Evans", "Duke Ellington", "Ella"]
    );

    let narrowing = config(json!({ "behaviours": { "core.letters.groups": "narrow" } }));
    let mut core = start(&narrowing, 3, 2);
    search_jazz(&mut core, true);
    let found = core.step(press(2));
    assert_eq!(
        shown(&found),
        (
            ScreenId::Found(Search::of(jazz()).then("EL".into())),
            ["↩", "🔤", "Łona", "Lis"].map(String::from).to_vec()
        )
    );
    // The key "➡" pages on to the rest of what the group found.
    assert_eq!(
        shown(&core.step(press(5))).1,
        ["Bill Evans", "Duke Ellington", "Ella"]
    );
}

#[test]
fn a_listing_that_is_not_whole_shows_every_letter_and_asks_the_tree_for_the_first() {
    let mut core = start(&config(json!({})), 8, 4);
    let letters = search_jazz(&mut core, false);
    // The 35 Polish letters do not fit with "back"; the 26 base letters do.
    assert_eq!(shown(&letters).1.len(), 27, "back and every base letter");
    // "L" is the twelfth: the tree is asked for it and for its variant.
    let asked = core.step(press(12));
    assert_eq!(
        effects(&asked),
        [&Effect::SearchNode {
            surface: DECK,
            node: jazz(),
            from: vec![jazz()],
            prefixes: vec!["L".into(), "Ł".into()],
        }]
    );
    let lis: Vec<Item> = (entries().into_iter())
        .filter(|entry| entry.title == "Lis")
        .collect();
    let found = core.step(Input::NodeSearched {
        surface: DECK,
        node: jazz(),
        prefixes: vec!["L".into(), "Ł".into()],
        nodes: Vec::new(),
        entries: lis,
        released: Default::default(),
        whole: true,
    });
    // What was listed and the letter finds is there in the tree's order, also "Łona", which the tree did not answer;
    // what the tree found beyond what was listed would follow.
    assert_eq!(shown(&found).1, ["↩", "🔤", "Łona", "Lis"]);
    // Further letters narrow them both, and what they find is whole.
    assert_eq!(shown(&core.step(press(1))).1, ["↩", "I", "O"]);
    // A search begun again forgets what its letters found: "L" asks the tree again.
    core.step(press(0));
    core.step(press(0));
    core.step(press(0));
    assert!(matches!(
        effects(&core.step(press(1)))[..],
        [Effect::SearchNode { .. }]
    ));
    core.step(Input::NodeSearched {
        surface: DECK,
        node: jazz(),
        prefixes: Vec::new(),
        nodes: Vec::new(),
        entries: entries(),
        released: Default::default(),
        whole: false,
    });
    assert!(matches!(
        effects(&core.step(press(12)))[..],
        [Effect::SearchNode { .. }]
    ));
}

#[test]
fn a_search_whose_trees_do_not_answer_and_a_letter_that_finds_nothing_are_refused() {
    let mut core = start(&config(json!({})), 8, 4);
    core.step(press(0));
    core.step(Input::NodeListed {
        surface: DECK,
        node: jazz(),
        nodes: Vec::new(),
        entries: entries(),
        released: Default::default(),
    });
    core.step(press(1));
    // An answer to another search of the node is not this one's.
    let other = core.step(Input::NodeNotSearched {
        surface: DECK,
        node: jazz(),
        prefixes: vec!["L".into()],
    });
    assert_eq!(events(&other), Vec::<&Event>::new());
    let refused = core.step(Input::NodeNotSearched {
        surface: DECK,
        node: jazz(),
        prefixes: Vec::new(),
    });
    assert_eq!(
        events(&refused),
        [&Event::NodeNotSearched {
            surface: DECK,
            node: jazz()
        }]
    );
    assert_eq!(shown(&refused).0, ScreenId::Tree(jazz()));

    // A listing that is not whole shows letters that may find nothing: "A" finds nothing among what it has.
    let mut core = start(&config(json!({})), 8, 4);
    search_jazz(&mut core, false);
    let prefixes = vec![String::from("A"), String::from("Ą")];
    let answer = |whole| Input::NodeSearched {
        surface: DECK,
        node: jazz(),
        prefixes: prefixes.clone(),
        nodes: Vec::new(),
        entries: Vec::new(),
        released: Default::default(),
        whole,
    };
    let refused = Event::NodeNotSearched {
        surface: DECK,
        node: jazz(),
    };
    // A tree that answered only part, as one out of time, is asked again at the next press of the letter.
    core.step(press(1));
    assert!(events(&core.step(answer(false))).contains(&&refused));
    let again = core.step(press(1));
    assert!(matches!(effects(&again)[..], [Effect::SearchNode { .. }]));
    // One whose answer is whole is not.
    assert!(events(&core.step(answer(true))).contains(&&refused));
    assert!(events(&core.step(press(1))).contains(&&refused));
}

#[test]
fn a_profile_searches_with_its_own_language_and_a_short_node_has_no_key_that_searches() {
    // A profile in English has no "Ł" or "Ż": "Z" finds "Żaba", which decomposes into it, and no key finds "Łona", which
    // does not decompose.
    let english = config(json!({ "profiles": { "family": { "language": "en" } } }));
    let mut core = start(&english, 8, 4);
    let letters = search_jazz(&mut core, true);
    assert_eq!(shown(&letters).1, ["↩", "B", "D", "E", "L", "M", "T", "Z"]);

    let mut core = start(&config(json!({})), 8, 4);
    core.step(press(0));
    let short = core.step(Input::NodeListed {
        surface: DECK,
        node: jazz(),
        nodes: Vec::new(),
        entries: entries().into_iter().take(3).collect(),
        released: Default::default(),
    });
    assert_eq!(
        shown(&short).1,
        ["↩", "Thelonious Monk", "Miles Davis", "Łona"],
        "no key searches a node that takes a page"
    );
}

#[test]
fn a_long_press_on_what_a_search_found_opens_the_items_menu_for_a_profile_that_may_pin() {
    let pinning = json!({ "profiles": { "family": { "exploration": { "pin-items": true } } } });
    let mut core = start(&config(pinning), 4, 2);
    search_jazz(&mut core, true);
    let found = core.step(press(5));
    assert_eq!(
        shown(&found).1,
        ["↩", "🔤", "Thelonious Monk", "Miles Davis"]
    );
    let mut outputs = core.step(Input::KeyDown {
        surface: DECK,
        key: 2,
    });
    outputs.extend(core.step(Input::TimePassed { millis: 700 }));
    outputs.extend(core.step(Input::KeyUp {
        surface: DECK,
        key: 2,
    }));
    let (screen, labels) = shown(&outputs);
    assert!(matches!(screen, ScreenId::Menu(_)), "{screen:?}");
    assert_eq!(labels, ["↩", "❔", "📌"]);
    assert_eq!(core.screen_name(DECK, &screen), Some("Thelonious Monk"));
    // The key that narrows the search further has no menu: a long press on it is the press it was.
    core.step(press(0));
    let mut outputs = core.step(Input::KeyDown {
        surface: DECK,
        key: 1,
    });
    outputs.extend(core.step(Input::TimePassed { millis: 700 }));
    outputs.extend(core.step(Input::KeyUp {
        surface: DECK,
        key: 1,
    }));
    assert!(
        matches!(shown(&outputs).0, ScreenId::Letters(..)),
        "{outputs:?}"
    );
}
