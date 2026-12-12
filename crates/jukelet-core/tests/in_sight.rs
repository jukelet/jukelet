//! The items in sight (`Core::items_in_sight`): those on the pages of library screens the surfaces show, each once,
//! the only items of the setup a host asks its sources to describe by itself (rows C1 and D230 of `plan-0.4.md`).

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
/// item 4. The attic: items 10 to 19, more than a page of a deck of 2 × 2 keys shows.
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
    let attic = (10..20).map(|number| {
        placement(
            &format!("i{number}"),
            number as i32,
            Target::Item(id(number)),
        )
    });
    BTreeMap::from([
        (
            key("attic"),
            Screen::new(key("attic"), "Attic", attic).unwrap(),
        ),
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
    StationSetup::new(
        key(name),
        Profiles::new(vec![family, mia], &key(default)).unwrap(),
        key(&format!("{name}-speaker")),
    )
}

fn setup() -> Setup {
    Setup {
        screens: screens(),
        items: (1..=4).chain(10..20).map(item).collect(),
        ..Default::default()
    }
}

fn core(stations: Vec<StationSetup>) -> Core {
    Core::new(Setup {
        stations,
        ..setup()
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
fn without_a_surface_nothing_is_in_sight() {
    let core = core(vec![
        station("kitchen", "family"),
        station("study", "family"),
        station("attic", "mia"),
    ]);
    assert_eq!(core.items_in_sight(), []);
}

#[test]
fn only_the_screens_the_surfaces_show_are_in_sight_each_item_once() {
    let mut core = core(vec![station("kitchen", "family"), station("study", "mia")]);
    attach(&mut core, KITCHEN_DECK, "kitchen");
    attach(&mut core, STUDY_DECK, "study");
    assert_eq!(core.items_in_sight(), [id(1), id(2), id(4)]);
    // The kitchen's deck opens the shelf: the family's home is no longer in sight, item 2 is given once.
    assert_eq!(
        press(&mut core, KITCHEN_DECK, 0),
        Some(ScreenId::Library(key("shelf")))
    );
    assert_eq!(core.items_in_sight(), [id(3), id(2), id(4)]);
}

#[test]
fn a_screen_that_is_not_of_the_library_adds_nothing() {
    let mut core = core(vec![station("kitchen", "family")]);
    attach(&mut core, KITCHEN_DECK, "kitchen");
    // The profile switcher shows the station's profiles, not a screen of the library.
    assert_eq!(press(&mut core, KITCHEN_DECK, 3), Some(ScreenId::Profiles));
    assert_eq!(core.items_in_sight(), []);
}

/// Of a screen longer than a page, only the page a surface shows is in sight; turning the page brings the next.
#[test]
fn only_the_page_shown_is_in_sight() {
    let family = Profile::new(key("family"), "Family", key("attic"));
    let mut attic = Core::new(Setup {
        stations: vec![StationSetup {
            profiles: Profiles::new(vec![family], &key("family")).unwrap(),
            ..station("attic", "family")
        }],
        ..setup()
    });
    attach(&mut attic, KITCHEN_DECK, "attic");
    let first = attic.items_in_sight();
    assert!(!first.is_empty() && first.len() < 10, "{first:?}");
    assert_eq!(first[0], id(10));
    // The last key of a page of the automatic layout turns to the next page.
    let turned = attic.step(Input::KeyPressed {
        surface: KITCHEN_DECK,
        key: 3,
    });
    assert!(!turned.is_empty());
    let second = attic.items_in_sight();
    assert!(!second.is_empty(), "{turned:?}");
    assert!(
        second.iter().all(|item| !first.contains(item)),
        "{first:?} then {second:?}"
    );
}

/// The kitchen's core without a description of item 1, which its home places on key 1.
fn without_item_one() -> Core {
    let mut core = Core::new(Setup {
        stations: vec![station("kitchen", "family")],
        items: (2..=4).chain(10..20).map(item).collect(),
        ..setup()
    });
    attach(&mut core, KITCHEN_DECK, "kitchen");
    core
}

fn refusal(outputs: &[Output]) -> Option<&jukelet_core::Refusal> {
    outputs.iter().find_map(|output| match output {
        Output::Event(jukelet_core::Event::PlayRefused { reason, .. }) => Some(reason),
        _ => None,
    })
}

/// A press on an item the node does not know asks the host to describe it, and goes on once it is: here to the output,
/// which is not attached; an item still not known then is refused as one the node does not know.
#[test]
fn a_press_on_an_item_not_described_waits_for_its_description() {
    let mut core = without_item_one();
    let pressed = core.step(Input::KeyPressed {
        surface: KITCHEN_DECK,
        key: 1,
    });
    assert!(
        pressed.contains(&Output::Effect(Effect::DescribeItem {
            surface: KITCHEN_DECK,
            item: id(1),
        })),
        "{pressed:?}"
    );
    assert_eq!(refusal(&pressed), None);
    assert!(core.awaits_description(KITCHEN_DECK, id(1)));
    core.step(Input::ItemsDescribed {
        items: vec![item(1)],
        gone: Vec::new(),
    });
    let went_on = core.step(Input::ItemDescribed {
        surface: KITCHEN_DECK,
        item: id(1),
        refused: None,
    });
    assert!(
        matches!(
            refusal(&went_on),
            Some(jukelet_core::Refusal::OutputUnavailable { .. })
        ),
        "{went_on:?}"
    );
    assert!(!core.awaits_description(KITCHEN_DECK, id(1)));

    let mut core = without_item_one();
    core.step(Input::KeyPressed {
        surface: KITCHEN_DECK,
        key: 1,
    });
    let refused = core.step(Input::ItemDescribed {
        surface: KITCHEN_DECK,
        item: id(1),
        refused: None,
    });
    assert_eq!(refusal(&refused), Some(&jukelet_core::Refusal::UnknownItem));

    // One whose source could not be asked is refused for that reason, as a press on an item the node knows would be.
    let mut core = without_item_one();
    core.step(Input::KeyPressed {
        surface: KITCHEN_DECK,
        key: 1,
    });
    let offline = core.step(Input::ItemDescribed {
        surface: KITCHEN_DECK,
        item: id(1),
        refused: Some(jukelet_core::Refusal::Offline),
    });
    assert_eq!(refusal(&offline), Some(&jukelet_core::Refusal::Offline));
}

/// A description handed for some items changes only those: the others stay known, and one gone is forgotten.
#[test]
fn items_described_change_only_themselves() {
    let mut core = without_item_one();
    assert_eq!(core.title(id(2)), Some("Item 2"));
    let mut renamed = item(2);
    renamed.title = "Renamed".into();
    core.step(Input::ItemsDescribed {
        items: vec![renamed, item(1)],
        gone: vec![id(3)],
    });
    assert_eq!(core.title(id(1)), Some("Item 1"));
    assert_eq!(core.title(id(2)), Some("Renamed"));
    assert_eq!(core.title(id(3)), None);
    assert_eq!(core.title(id(4)), Some("Item 4"));
}

/// The badge of key 1 of the kitchen's deck among the tiles of `outputs`, if they were sent.
fn badge_of_item_one(outputs: &[Output]) -> Option<Vec<jukelet_domain::tile::BadgeKind>> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: KITCHEN_DECK,
            tiles,
            ..
        }) => Some(
            tiles[1]
                .badges
                .iter()
                .map(|badge| badge.kind.clone())
                .collect(),
        ),
        _ => None,
    })
}

/// An item whose source has not answered yet is not marked unavailable: a press on it asks its source. It is marked
/// once its source says it does not have it, and no longer once a source describes it.
#[test]
fn an_item_not_described_yet_is_not_marked_unavailable() {
    use jukelet_domain::tile::BadgeKind;
    let mut core = Core::new(Setup {
        stations: vec![station("kitchen", "family")],
        items: (2..=4).chain(10..20).map(item).collect(),
        ..setup()
    });
    let attached = core.step(Input::SurfaceAttached {
        surface: KITCHEN_DECK,
        grid: Grid::new(2, 2).unwrap(),
        name: "kitchen".into(),
        station: key("kitchen"),
    });
    assert_eq!(
        badge_of_item_one(&attached),
        Some(Vec::new()),
        "{attached:?}"
    );

    let gone = core.step(Input::ItemsDescribed {
        items: Vec::new(),
        gone: vec![id(1)],
    });
    assert_eq!(
        badge_of_item_one(&gone),
        Some(vec![BadgeKind::Unavailable]),
        "{gone:?}"
    );
    // A new configuration that still does not describe it keeps what the source said.
    let replaced = core.step(Input::SetupChanged {
        setup: Box::new(Setup {
            stations: vec![station("kitchen", "family")],
            items: (2..=4).chain(10..20).map(item).collect(),
            ..setup()
        }),
    });
    assert_eq!(
        badge_of_item_one(&replaced),
        None,
        "the tiles are as they were"
    );

    let back = core.step(Input::ItemsDescribed {
        items: vec![item(1)],
        gone: Vec::new(),
    });
    assert_eq!(badge_of_item_one(&back), Some(Vec::new()), "{back:?}");
}
