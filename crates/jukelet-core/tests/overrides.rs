//! Item overrides (F-SRC-6, ADR 0010): `core.label`, `core.icon` and `core.hidden` set on an item, for everyone or
//! for one profile, change how the active profile sees its tiles, and whether it sees them at all.

use jukelet_core::config::{Config, validate};
use jukelet_core::{Core, Effect, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, Policy};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Icon, ImageRef, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const BOOK: &str = "itm_0000000000000000000000000a";
const SONG: &str = "itm_0000000000000000000000000b";
const INTRO: &str = "itm_0000000000000000000000000c";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn item(id: &str, title: &str) -> Item {
    Item {
        id: id.parse::<ItemId>().unwrap(),
        title: title.into(),
        forms: Vec::new(),
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A household whose screen "stories" has a book, a song and an intro, the song with a label of its own; the family
/// is the default profile, and Mia can be chosen too. `items` are the overrides.
fn config(items: Json) -> Config {
    validated(document(items))
}

fn validated(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn document(items: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": {
                "output": "speaker/one",
                "default-profile": "family",
                "selectable-profiles": ["family", "mia"]
            }
        },
        "profiles": {
            "family": { "name": "Family", "home": "stories" },
            "mia": { "name": "Mia", "home": "stories" }
        },
        "screens": {
            "stories": {
                "name": "Stories",
                "placements": {
                    "book": { "order": 1, "item": BOOK },
                    "song": { "order": 2, "item": SONG, "label": "Our song", "icon": { "emoji": "🎵" } },
                    "intro": { "order": 3, "item": INTRO }
                }
            }
        },
        "items": items
    })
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
            Item {
                forms: vec![Form::HttpStream {
                    scheme: Scheme::Http,
                    url: "http://files.example/bookworm.mp3".into(),
                    encoding: Encoding::default(),
                    live: false,
                }],
                ..item(BOOK, "Bookworm")
            },
            item(SONG, "Lullaby"),
            item(INTRO, "Intro"),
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

/// The tiles last shown on the deck, as (label, icon), without the empty keys.
fn shown(outputs: &[Output]) -> Option<Vec<(String, Option<Icon>)>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(
            (tiles.iter())
                .filter(|tile| **tile != Tile::default())
                .map(|tile| (tile.label.clone(), tile.icon.clone()))
                .collect(),
        ),
        _ => None,
    })
}

fn emoji(text: &str) -> Option<Icon> {
    Some(Icon::Emoji(text.into()))
}

fn tile(label: &str, icon: Option<Icon>) -> (String, Option<Icon>) {
    (label.into(), icon)
}

fn start(config: &Config) -> (Core, Vec<(String, Option<Icon>)>) {
    started(setup(config))
}

fn started(setup: Setup) -> (Core, Vec<(String, Option<Icon>)>) {
    let mut core = Core::new(setup);
    let outputs = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let tiles = shown(&outputs).expect("the deck is shown its tiles");
    (core, tiles)
}

fn switch(core: &mut Core, profile: &str) -> Vec<(String, Option<Icon>)> {
    let outputs = core.step(Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key(profile),
    });
    shown(&outputs).expect("the deck is shown its tiles again")
}

#[test]
fn an_item_is_named_and_shown_as_its_overrides_say_where_its_placement_says_nothing() {
    let (_, tiles) = start(&config(json!({
        BOOK: { "core.label": "Mól książkowy", "core.icon": { "emoji": "📖" } },
        SONG: { "core.label": "Never seen", "core.icon": { "file": "tiles/song.png", "emoji": "🎶" } },
        INTRO: { "core.icon": { "file": "tiles/intro.png" } }
    })));
    assert_eq!(
        tiles,
        [
            tile("Mól książkowy", emoji("📖")),
            // The placement's own label and icon win over the item's.
            tile("Our song", emoji("🎵")),
            // Without a label of its own or the item's, the source's title.
            tile(
                "Intro",
                Some(Icon::Picture {
                    image: ImageRef::File("tiles/intro.png".into()),
                    instead: None,
                    as_given: false,
                })
            ),
        ]
    );
}

/// The picture a source has of an item is its icon only where neither the placement nor `core.icon` gives one
/// (NF-OFF-3; found missing by the review of A3's artwork).
#[test]
fn an_items_artwork_is_its_icon_only_where_nothing_else_gives_one() {
    let config = config(json!({ BOOK: { "core.icon": { "emoji": "📖" } } }));
    let mut setup = setup(&config);
    for item in &mut setup.items {
        item.artwork = true;
    }
    let (_, tiles) = started(setup);
    let artwork = |id: &str| {
        Some(Icon::Picture {
            image: ImageRef::Artwork(id.parse().unwrap()),
            instead: None,
            as_given: false,
        })
    };
    assert_eq!(
        tiles,
        [
            tile("Bookworm", emoji("📖")),
            tile("Our song", emoji("🎵")),
            tile("Intro", artwork(INTRO)),
        ]
    );
}

/// An item whose source asks that what plays be named where it is shown (the policy `metadata-required`) has a tile
/// whose label is required, so that the label keeps a line beside a picture shown as given (D206); the tiles of
/// other items do not, whatever else their policy says.
#[test]
fn the_tile_of_an_item_its_source_asks_to_be_named_says_that_its_label_is_required() {
    let config = config(json!({}));
    let mut setup = setup(&config);
    for item in &mut setup.items {
        item.artwork = true;
    }
    setup.items[0].policy = Policy {
        artwork_as_given: true,
        no_alarm: true,
        ..Policy::default()
    };
    setup.items[2].policy = Policy {
        artwork_as_given: true,
        metadata_required: true,
        ..Policy::default()
    };
    let mut core = Core::new(setup);
    let outputs = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let tiles = outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    });
    let required: Vec<(String, bool)> = (tiles.expect("the deck is shown its tiles").iter())
        .filter(|tile| **tile != Tile::default())
        .map(|tile| (tile.label.clone(), tile.label_required))
        .collect();
    assert_eq!(
        required,
        [
            ("Bookworm".into(), false),
            ("Our song".into(), false),
            ("Intro".into(), true),
        ]
    );
}

#[test]
fn an_override_for_one_profile_is_seen_while_that_profile_is_active() {
    let config = config(json!({
        BOOK: {
            "core.label": "Bookworm for all",
            "profiles": { "mia": { "core.label": "Mia's book", "core.icon": { "emoji": "🦄" } } }
        }
    }));
    let (mut core, tiles) = start(&config);
    assert_eq!(tiles[0], tile("Bookworm for all", None));
    let tiles = switch(&mut core, "mia");
    assert_eq!(tiles[0], tile("Mia's book", emoji("🦄")));
    let tiles = switch(&mut core, "family");
    assert_eq!(tiles[0], tile("Bookworm for all", None));
}

#[test]
fn a_hidden_item_leaves_its_screen_for_the_profiles_it_is_hidden_for() {
    let config = config(json!({
        INTRO: { "core.hidden": true },
        BOOK: { "profiles": { "mia": { "core.hidden": true } } }
    }));
    let (mut core, tiles) = start(&config);
    let labels = |tiles: &[(String, Option<Icon>)]| -> Vec<String> {
        tiles.iter().map(|(label, _)| label.clone()).collect()
    };
    assert_eq!(labels(&tiles), ["Bookworm", "Our song"]);
    // For Mia the book goes too, and the song closes up to the first key.
    let tiles = switch(&mut core, "mia");
    assert_eq!(labels(&tiles), ["Our song"]);
    let tiles = switch(&mut core, "family");
    assert_eq!(labels(&tiles), ["Bookworm", "Our song"]);
}

#[test]
fn a_press_on_a_key_presses_what_the_active_profile_sees_there() {
    let config = config(json!({ BOOK: { "profiles": { "mia": { "core.hidden": true } } } }));
    let (mut core, _) = start(&config);
    switch(&mut core, "mia");
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Default::default(),
    });
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    let asked: Vec<ItemId> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(jukelet_core::Event::PlayRefused { item, .. }) => Some(*item),
            Output::Event(jukelet_core::Event::PlayRequested { item, .. }) => Some(*item),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [SONG.parse().unwrap()]);
}

#[test]
fn a_change_of_the_overrides_changes_the_tiles() {
    let (mut core, tiles) = start(&config(json!({})));
    assert_eq!(tiles.len(), 3);
    let changed = config(json!({ INTRO: { "core.hidden": true }, BOOK: { "core.label": "Book" } }));
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(&changed)),
    });
    let labels: Vec<String> = (shown(&outputs).expect("the tiles changed").into_iter())
        .map(|(label, _)| label)
        .collect();
    assert_eq!(labels, ["Book", "Our song"]);
}

#[test]
fn the_now_playing_widget_names_what_plays_as_the_active_profile_sees_it() {
    let mut document = document(json!({
        BOOK: { "core.label": "Book", "profiles": { "mia": { "core.icon": { "emoji": "🦄" } } } }
    }));
    document["screens"]["stories"]["placements"]["now"] =
        json!({ "order": 9, "widget": "now-playing" });
    let config = validated(document);
    let (mut core, _) = start(&config);
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    let tiles = shown(&outputs).expect("the press changes the tiles");
    assert_eq!(tiles.last(), Some(&tile("Book", None)));
    let tiles = switch(&mut core, "mia");
    assert_eq!(tiles.last(), Some(&tile("Book", emoji("🦄"))));
}
