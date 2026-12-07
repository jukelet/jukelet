//! The items in sight (`Core::items_in_sight`): those of the library screens the surfaces show, then those of each
//! station's home screen, each once, which a host asks its sources for before the others (row C1 of `plan-0.4.md`).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{Core, Effect, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::{Action, Placement, Screen, ScreenId, Target};
use std::collections::BTreeMap;

const KITCHEN_DECK: SurfaceId = SurfaceId(1);
const STUDY_DECK: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(number: u32) -> ItemId {
    format!("itm_{number:026x}").parse().unwrap()
}

fn item(number: u32) -> Item {
    Item {
        id: id(number),
        title: format!("Item {number}"),
        forms: Vec::new(),
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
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

/// The family's home: a way to the shelf, items 1 and 2, the profile switcher. The shelf: items 3 and 2. Mia's home:
/// item 4.
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let home = [
        placement("to-shelf", 0, Target::Screen(key("shelf"))),
        placement("one", 1, Target::Item(id(1))),
        placement("two", 2, Target::Item(id(2))),
        placement("switcher", 3, Target::Action(Action::Switcher)),
    ];
    let shelf = [
        placement("three", 0, Target::Item(id(3))),
        placement("two", 1, Target::Item(id(2))),
    ];
    let mia = [placement("four", 0, Target::Item(id(4)))];
    BTreeMap::from([
        (key("home"), Screen::new(key("home"), "Home", home).unwrap()),
        (
            key("shelf"),
            Screen::new(key("shelf"), "Shelf", shelf).unwrap(),
        ),
        (key("mia"), Screen::new(key("mia"), "Mia", mia).unwrap()),
    ])
}

fn station(name: &str, default: &str) -> StationSetup {
    let family = Profile::new(key("family"), "Family", key("home"));
    let mia = Profile::new(key("mia"), "Mia", key("mia"));
    StationSetup {
        key: key(name),
        profiles: Profiles::new(vec![family, mia], &key(default)).unwrap(),
        output: key(&format!("{name}-speaker")),
        light: None,
    }
}

fn core(stations: Vec<StationSetup>) -> Core {
    Core::new(Setup {
        rules: Default::default(),
        stations,
        screens: screens(),
        items: (1..=4).map(item).collect(),
        transformers: Vec::new(),
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
    })
}

fn attach(core: &mut Core, surface: SurfaceId, station: &str) {
    core.step(Input::SurfaceAttached {
        surface,
        grid: Grid::new(2, 2).unwrap(),
        name: format!("{surface:?}"),
        station: key(station),
    });
}

/// Presses a key and says which screen the surface shows then, if the press changed it.
fn press(core: &mut Core, surface: SurfaceId, key: usize) -> Option<ScreenId> {
    let outputs = core.step(Input::KeyPressed { surface, key });
    outputs.into_iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: to,
            screen,
            ..
        }) if to == surface => Some(screen),
        _ => None,
    })
}

#[test]
fn without_a_surface_the_home_screens_are_in_sight_each_item_once() {
    let core = core(vec![
        station("kitchen", "family"),
        station("study", "family"),
        station("attic", "mia"),
    ]);
    assert_eq!(core.items_in_sight(), [id(1), id(2), id(4)]);
}

#[test]
fn the_screens_shown_come_before_the_home_screens() {
    let mut core = core(vec![station("kitchen", "family"), station("study", "mia")]);
    attach(&mut core, KITCHEN_DECK, "kitchen");
    attach(&mut core, STUDY_DECK, "study");
    assert_eq!(core.items_in_sight(), [id(1), id(2), id(4)]);
    // The kitchen's deck opens the shelf: the screens the decks show come first, the shelf and Mia's home, item 2
    // once; then the family's home, which the kitchen's deck shows when it comes back.
    assert_eq!(
        press(&mut core, KITCHEN_DECK, 0),
        Some(ScreenId::Library(key("shelf")))
    );
    assert_eq!(core.items_in_sight(), [id(3), id(2), id(4), id(1)]);
}

#[test]
fn a_screen_that_is_not_of_the_library_adds_nothing() {
    let mut core = core(vec![station("kitchen", "family")]);
    attach(&mut core, KITCHEN_DECK, "kitchen");
    // The profile switcher shows the station's profiles, not a screen of the library.
    assert_eq!(press(&mut core, KITCHEN_DECK, 3), Some(ScreenId::Profiles));
    assert_eq!(core.items_in_sight(), [id(1), id(2)]);
}
