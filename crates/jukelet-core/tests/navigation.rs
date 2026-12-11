//! Core scenarios for navigation: scripted inputs, assertions on events and effects (test strategy, section 2).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::{Placement, Screen};
use jukelet_domain::tile::{Icon, Tile};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const REMOTE: SurfaceId = SurfaceId(2);

/// A home screen with `count` stories named "Story 1", "Story 2", …
fn home(count: usize) -> Screen {
    let placements = (1..=count).map(|number| Placement {
        key: format!("story-{number}").parse().unwrap(),
        order: number as i32,
        label: format!("Story {number}"),
        icon: Some(Icon::Emoji("📖".into())),
        target: None,
        gestures: Default::default(),
    });
    Screen::new("stories".parse().unwrap(), "Stories", placements).unwrap()
}

fn core(stories: usize) -> Core {
    Core::new(Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                "stories".parse().unwrap(),
            )),
            output: "living-room".parse().unwrap(),
            light: None,
        }],
        screens: BTreeMap::from([("stories".parse().unwrap(), home(stories))]),
        items: Vec::new(),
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
    })
}

fn mini() -> Grid {
    Grid::new(2, 3).unwrap()
}

fn attach(surface: SurfaceId, grid: Grid) -> Input {
    Input::SurfaceAttached {
        surface,
        grid,
        name: format!("{surface:?}"),
        station: "home".parse().unwrap(),
    }
}

fn press(surface: SurfaceId, key: usize) -> Input {
    Input::KeyPressed { surface, key }
}

/// What each key shows after these outputs: the label, or the icon if there is no label, or nothing.
fn shown(outputs: &[Output], surface: SurfaceId) -> Vec<String> {
    let tiles = outputs
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface: to, tiles, ..
            }) if *to == surface => Some(tiles),
            _ => None,
        })
        .expect("tiles are shown on the surface");
    tiles
        .iter()
        .map(|tile| match (&tile.icon, tile.label.as_str()) {
            (_, label) if !label.is_empty() => label.to_string(),
            (Some(Icon::Emoji(emoji)), _) => emoji.clone(),
            (Some(Icon::Picture { image, .. }), _) => format!("{image:?}"),
            (None, _) => String::new(),
        })
        .collect()
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

#[test]
fn an_attached_surface_shows_the_home_screen() {
    let mut core = core(4);
    let outputs = core.step(attach(DECK, mini()));

    assert_eq!(
        events(&outputs),
        [&Event::SurfaceAttached { surface: DECK }]
    );
    assert_eq!(
        shown(&outputs, DECK),
        ["Story 1", "Story 2", "Story 3", "Story 4", "", ""]
    );
    // The tile carries the placement's icon and label for the renderer.
    let Output::Effect(Effect::ShowTiles { tiles, .. }) = &outputs[1] else {
        panic!("the second output shows tiles")
    };
    assert_eq!(
        tiles[0],
        Tile {
            icon: Some(Icon::Emoji("📖".into())),
            label: "Story 1".into(),
            ..Tile::default()
        }
    );
}

#[test]
fn paging_keys_turn_the_page_and_back() {
    let mut core = core(7);
    let first = core.step(attach(DECK, mini()));
    // No previous page yet: the key is there and dark.
    assert_eq!(
        shown(&first, DECK),
        ["Story 1", "Story 2", "Story 3", "Story 4", "", "➡"]
    );

    let second = core.step(press(DECK, 5));
    assert!(
        matches!(
            second[1],
            Output::Effect(Effect::ShowTiles {
                page: 1,
                pages: 2,
                ..
            })
        ),
        "the tiles say which page they are"
    );
    assert_eq!(
        events(&second),
        [&Event::PageTurned {
            surface: DECK,
            page: 1
        }]
    );
    assert_eq!(
        shown(&second, DECK),
        ["Story 5", "Story 6", "Story 7", "", "⬅", ""]
    );

    let back = core.step(press(DECK, 4));
    assert_eq!(
        events(&back),
        [&Event::PageTurned {
            surface: DECK,
            page: 0
        }]
    );
    assert_eq!(shown(&back, DECK), shown(&first, DECK));
}

#[test]
fn presses_that_lead_nowhere_do_nothing() {
    let mut core = core(7);
    core.step(attach(DECK, mini()));

    assert_eq!(core.step(press(DECK, 4)), [], "previous on the first page");
    assert_eq!(
        core.step(press(DECK, 6)),
        [],
        "a key the grid does not have"
    );
    assert_eq!(
        core.step(press(REMOTE, 5)),
        [],
        "a surface that is not attached"
    );
    assert_eq!(core.step(press(DECK, 0)), [], "a placement without an item");

    core.step(press(DECK, 5));
    assert_eq!(core.step(press(DECK, 3)), [], "an empty key");
    assert_eq!(core.step(press(DECK, 5)), [], "next on the last page");
}

#[test]
fn each_surface_has_its_own_page_and_its_own_grid() {
    let mut core = core(7);
    core.step(attach(DECK, mini()));
    let remote = core.step(attach(REMOTE, Grid::new(3, 5).unwrap()));
    // Seven placements fit on fifteen keys without paging.
    assert_eq!(
        shown(&remote, REMOTE)[..8],
        [
            "Story 1", "Story 2", "Story 3", "Story 4", "Story 5", "Story 6", "Story 7", ""
        ]
    );

    let turned = core.step(press(DECK, 5));
    assert_eq!(shown(&turned, DECK)[0], "Story 5");
    assert!(turned.iter().all(|output| !matches!(
        output,
        Output::Effect(Effect::ShowTiles {
            surface: REMOTE,
            ..
        })
    )));
    // Key 5 is a placement on the remote, not a paging key.
    assert_eq!(core.step(press(REMOTE, 5)), []);
}

#[test]
fn a_detached_surface_takes_no_presses_and_comes_back_on_its_page() {
    let mut core = core(7);
    core.step(attach(DECK, mini()));
    core.step(press(DECK, 5));

    assert_eq!(
        core.step(Input::SurfaceDetached { surface: DECK }),
        [Output::Event(Event::SurfaceDetached { surface: DECK })]
    );
    assert_eq!(
        core.step(Input::SurfaceDetached { surface: DECK }),
        [],
        "it was already gone"
    );
    assert_eq!(core.step(press(DECK, 4)), []);

    // Plugged in again under its name, it shows the page it left on (S-26), also under another handle.
    let again = core.step(Input::SurfaceAttached {
        surface: SurfaceId(7),
        grid: mini(),
        name: format!("{DECK:?}"),
        station: "home".parse().unwrap(),
    });
    assert_eq!(shown(&again, SurfaceId(7))[0], "Story 5");
    // A surface of another name starts on the first page.
    let other = core.step(attach(REMOTE, mini()));
    assert_eq!(shown(&other, REMOTE)[0], "Story 1");
}

#[test]
fn the_same_inputs_give_the_same_outputs() {
    let script = || {
        vec![
            attach(DECK, mini()),
            attach(REMOTE, Grid::new(1, 4).unwrap()),
            press(DECK, 5),
            press(REMOTE, 3),
            press(DECK, 4),
            Input::SurfaceDetached { surface: REMOTE },
            press(DECK, 5),
        ]
    };
    let run = || {
        let mut core = core(9);
        script()
            .into_iter()
            .flat_map(|input| core.step(input))
            .collect::<Vec<Output>>()
    };
    let first = run();
    assert_eq!(first, run());
    // Two outputs per attachment and per page turn, one for the detachment.
    assert_eq!(first.len(), 13);
}
