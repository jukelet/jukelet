//! Favourites (F-ACT-14; D66, D67, D68): the key of favourites marks what the station's output plays as a favourite
//! of the station's active profile, or takes the mark away; the mark is kept, comes back after a restart, and shows on
//! the item's tiles, on the now-playing widget and on the key itself.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId, Transport};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile, Widget};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const STORY: &str = "itm_0000000000000000000000000a";
const RADIO: &str = "itm_0000000000000000000000000b";
/// An item the deck has a key for but no source has.
const GONE: &str = "itm_0000000000000000000000000c";

/// The keys of the home screen.
const STORY_KEY: usize = 0;
const GONE_KEY: usize = 2;
const HEART: usize = 3;
const NOW_PLAYING: usize = 4;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn placement(key: &str, order: i32, target: Target) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: String::new(),
        icon: None,
        target: Some(target),
        gestures: Default::default(),
    }
}

fn item(item: &str, title: &str, live: bool) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

fn start() -> Core {
    let home = [
        placement("story", 0, Target::Item(id(STORY))),
        placement("radio", 1, Target::Item(id(RADIO))),
        placement("gone", 2, Target::Item(id(GONE))),
        placement("heart", 3, Target::Action(Action::Favourite)),
        placement("now", 4, Target::Widget(Widget::NowPlaying)),
    ];
    let mia = Profile::new(key("mia"), "Mia", key("home"));
    let leo = Profile::new(key("leo"), "Leo", key("home"));
    let mut core = Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: key("room"),
            profiles: Profiles::new(vec![mia, leo], &key("mia")).unwrap(),
            output: key("speaker"),
            light: None,
        }],
        screens: BTreeMap::from([(key("home"), Screen::new(key("home"), "Home", home).unwrap())]),
        items: vec![item(STORY, "story", false), item(RADIO, "radio", true)],
        transformers: Vec::new(),
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 2).unwrap(),
        name: "deck".into(),
        station: key("room"),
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

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// The tiles a step sent the deck last, if it sent any.
fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn heart(tiles: &[Tile]) -> Option<Icon> {
    tiles[HEART].icon.clone()
}

fn emoji(text: &str) -> Option<Icon> {
    Some(Icon::Emoji(text.into()))
}

/// The writes a step asked the store to keep.
fn kept(outputs: &[Output]) -> Vec<Write> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn favourite(corner: Corner) -> Badge {
    Badge {
        kind: BadgeKind::Favourite,
        corner,
    }
}

#[test]
fn the_key_of_favourites_refuses_a_press_while_nothing_plays() {
    let mut core = start();
    let outputs = press(&mut core, HEART);
    assert!(outputs.contains(&Output::Event(Event::FavouriteRefused {
        surface: DECK,
        output: key("speaker"),
    })));
    assert!(kept(&outputs).is_empty());
    let shown = tiles(&outputs).expect("the key is marked");
    assert_eq!(shown[HEART].live, Live::Refused);
    assert_eq!(heart(&shown), emoji("🤍"));
}

#[test]
fn a_press_marks_what_plays_for_the_active_profile_and_a_second_takes_the_mark_away() {
    let mut core = start();
    let played = press(&mut core, STORY_KEY);
    assert_eq!(heart(&tiles(&played).unwrap()), emoji("🤍"));

    let outputs = press(&mut core, HEART);
    assert!(outputs.contains(&Output::Event(Event::FavouriteChanged {
        profile: key("mia"),
        item: id(STORY),
        favourite: true,
    })));
    let kept_ = kept(&outputs);
    assert!(
        matches!(&kept_[..], [Write::Put { collection, key, .. }]
            if collection == "favourites" && *key == format!("mia/{STORY}")),
        "{kept_:?}"
    );
    let shown = tiles(&outputs).unwrap();
    assert_eq!(heart(&shown), emoji("❤️"));
    assert_eq!(shown[STORY_KEY].badges, [favourite(Corner::TopRight)]);
    assert!(
        shown[NOW_PLAYING]
            .badges
            .contains(&favourite(Corner::TopLeft))
    );
    assert_eq!(core.favourites(&key("mia")), [id(STORY)]);

    let outputs = press(&mut core, HEART);
    assert!(outputs.contains(&Output::Event(Event::FavouriteChanged {
        profile: key("mia"),
        item: id(STORY),
        favourite: false,
    })));
    assert_eq!(
        kept(&outputs),
        [Write::Delete {
            collection: "favourites".into(),
            key: format!("mia/{STORY}"),
        }]
    );
    let shown = tiles(&outputs).unwrap();
    assert_eq!(heart(&shown), emoji("🤍"));
    assert!(shown[STORY_KEY].badges.is_empty());
    assert!(
        !shown[NOW_PLAYING]
            .badges
            .contains(&favourite(Corner::TopLeft))
    );
    assert!(core.favourites(&key("mia")).is_empty());
}

#[test]
fn a_favourite_is_the_active_profiles_also_while_anothers_session_plays() {
    let mut core = start();
    press(&mut core, STORY_KEY);
    core.step(Input::SwitchProfile {
        station: key("room"),
        profile: key("leo"),
    });
    // Mia's story goes on; Leo, at the deck now, likes it.
    assert_eq!(core.session(&key("speaker")).unwrap().owner, key("mia"));
    let outputs = press(&mut core, HEART);
    assert!(outputs.contains(&Output::Event(Event::FavouriteChanged {
        profile: key("leo"),
        item: id(STORY),
        favourite: true,
    })));
    assert!(core.favourites(&key("mia")).is_empty());

    // Back at Mia, the story is not hers.
    let outputs = core.step(Input::SwitchProfile {
        station: key("room"),
        profile: key("mia"),
    });
    let shown = tiles(&outputs).unwrap();
    assert_eq!(heart(&shown), emoji("🤍"));
    assert!(shown[STORY_KEY].badges.is_empty());
}

#[test]
fn a_start_that_did_not_play_shows_no_heart_on_the_widget_as_the_key_refuses_it() {
    let mut core = start();
    core.step(Input::SetFavourite {
        profile: key("mia"),
        item: id(STORY),
        favourite: true,
    });
    let outputs = press(&mut core, STORY_KEY);
    let play = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the story was asked to play");
    // The speaker refuses it before it is ever audible.
    let outputs = core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state: Transport::Stopped,
    });
    let shown = tiles(&outputs).expect("the start is marked as failed");
    assert_eq!(shown[NOW_PLAYING].live, Live::Failed);
    assert!(
        !shown[NOW_PLAYING]
            .badges
            .contains(&favourite(Corner::TopLeft))
    );
    assert_eq!(heart(&shown), emoji("🤍"));
    // The story's own key still says it is a favourite.
    assert_eq!(shown[STORY_KEY].badges, [favourite(Corner::TopRight)]);
}

#[test]
fn favourites_set_from_outside_come_last_first_and_asking_twice_changes_nothing() {
    let mut core = start();
    let set = |core: &mut Core, item: &str, favourite: bool| {
        core.step(Input::SetFavourite {
            profile: key("mia"),
            item: id(item),
            favourite,
        })
    };
    assert!(!set(&mut core, RADIO, true).is_empty());
    assert!(!set(&mut core, STORY, true).is_empty());
    // Marked again, the radio keeps its place, and nothing is said or kept.
    assert!(set(&mut core, RADIO, true).is_empty());
    assert_eq!(core.favourites(&key("mia")), [id(STORY), id(RADIO)]);
    assert!(set(&mut core, GONE, false).is_empty());

    // An item no source has is unavailable rather than a favourite: that says why a press does nothing.
    set(&mut core, GONE, true);
    let outputs = press(&mut core, 1);
    let shown = tiles(&outputs).unwrap();
    assert_eq!(
        shown[GONE_KEY].badges,
        [Badge {
            kind: BadgeKind::Unavailable,
            corner: Corner::TopRight
        }]
    );
}

#[test]
fn favourites_come_back_after_a_restart_and_a_record_that_cannot_be_read_is_said() {
    let mut core = start();
    let outputs = core.step(Input::Restored {
        collection: "favourites".into(),
        records: vec![
            Record {
                key: format!("mia/{STORY}"),
                value: br#"{"marked":7}"#.to_vec(),
            },
            Record {
                key: "mia/not-an-item".into(),
                value: br#"{"marked":8}"#.to_vec(),
            },
        ],
    });
    assert!(outputs.contains(&Output::Event(Event::StateNotRead {
        collection: "favourites".into(),
        key: "mia/not-an-item".into(),
    })));
    let shown = tiles(&outputs).expect("the deck shows the favourite");
    assert_eq!(shown[STORY_KEY].badges, [favourite(Corner::TopRight)]);
    assert!(jukelet_core::RESTORED.contains(&"favourites"));
}
