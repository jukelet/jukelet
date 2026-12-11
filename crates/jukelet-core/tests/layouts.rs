//! Core scenarios for fixed layouts (ADR 0011, F-SCR-2): one screen on surfaces of different grids, a variant
//! for one of them and the automatic layout for the others (S-18), and layouts that change under a running node
//! (ADR 0005).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::{Grid, Position};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::screen::{Action, Layout, Placement, Screen, Target, Variant};
use jukelet_domain::tile::{Icon, Tile};
use std::collections::BTreeMap;

const XL: SurfaceId = SurfaceId(1);
const MINI: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn xl() -> Grid {
    Grid::new(4, 8).unwrap()
}

fn mini() -> Grid {
    Grid::new(2, 3).unwrap()
}

fn placement(key: &str, order: i32, label: &str, target: Option<Target>) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: label.into(),
        icon: None,
        target,
        gestures: Default::default(),
    }
}

/// A variant for `grid`, with positions written as in a document: `[row, column]`, counted from 1.
fn variant(grid: &str, positions: &[(&str, u8, u8)]) -> Variant {
    Variant {
        grid: grid.parse().unwrap(),
        positions: positions
            .iter()
            .map(|&(key, row, column)| {
                let position = Position {
                    row: row - 1,
                    column: column - 1,
                };
                (key.parse().unwrap(), position)
            })
            .collect(),
    }
}

/// The variant of S-18 for the XL: the newest story at the top left and "back" at the bottom left.
fn for_the_xl() -> Variant {
    variant("8x4", &[("story-34", 1, 1), ("back", 4, 1)])
}

/// The household of S-18: a start screen that opens "Stories", and "Stories" with "back" and `stories` stories,
/// laid out as `layout` says.
fn library(stories: usize, layout: Layout) -> BTreeMap<ConfigKey, Screen> {
    let start = [placement(
        "to-stories",
        0,
        "Stories",
        Some(Target::Screen(key("stories"))),
    )];
    let entries = [placement(
        "back",
        0,
        "Back",
        Some(Target::Action(Action::Back)),
    )]
    .into_iter()
    .chain(
        (1..=stories)
            .map(|n| placement(&format!("story-{n}"), n as i32, &format!("Story {n}"), None)),
    );
    [
        Screen::new(key("start"), "Start", start).unwrap(),
        Screen::new(key("stories"), "Stories", entries)
            .unwrap()
            .with_layout(layout),
    ]
    .into_iter()
    .map(|screen| (screen.key().clone(), screen))
    .collect()
}

fn setup(screens: BTreeMap<ConfigKey, Screen>) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                key("start"),
            )),
            output: key("living-room"),
            light: None,
        }],
        screens,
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
    }
}

fn changed(stories: usize, layout: Layout) -> Input {
    Input::SetupChanged {
        setup: Box::new(setup(library(stories, layout))),
    }
}

fn attach(surface: SurfaceId, grid: Grid) -> Input {
    Input::SurfaceAttached {
        surface,
        grid,
        name: format!("deck-{}", surface.0),
        station: "home".parse().unwrap(),
    }
}

fn press(surface: SurfaceId, key: usize) -> Input {
    Input::KeyPressed { surface, key }
}

fn events(outputs: &[Output]) -> Vec<Event> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

fn text(tile: &Tile) -> String {
    match (&tile.icon, tile.label.as_str()) {
        (_, label) if !label.is_empty() => label.to_string(),
        (Some(Icon::Emoji(emoji)), _) => emoji.clone(),
        (Some(Icon::Picture { image, .. }), _) => format!("{image:?}"),
        (None, _) => String::new(),
    }
}

/// What the surface was sent in these outputs: the page, the number of pages and what each key shows. Nothing
/// if it was sent no tiles.
fn sent(outputs: &[Output], on: SurfaceId) -> Option<(usize, usize, Vec<String>)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface,
            page,
            pages,
            tiles,
            ..
        }) if *surface == on => Some((*page, *pages, tiles.iter().map(text).collect())),
        _ => None,
    })
}

fn shown(outputs: &[Output], on: SurfaceId) -> (usize, usize, Vec<String>) {
    sent(outputs, on).expect("tiles are shown on the surface")
}

/// A core with the XL and the Mini attached, both on the stories.
fn on_the_stories(stories: usize, layout: Layout) -> Core {
    let mut core = Core::new(setup(library(stories, layout)));
    for (surface, grid) in [(XL, xl()), (MINI, mini())] {
        core.step(attach(surface, grid));
        let opened = core.step(press(surface, 0));
        assert_eq!(
            events(&opened),
            [Event::ScreenShown {
                surface,
                screen: ScreenId::from(key("stories")),
                page: 0
            }]
        );
    }
    core
}

/// Turns the pages of the surface from the first, which it shows, to the last, and returns every page's keys.
fn every_page(
    core: &mut Core,
    surface: SurfaceId,
    first: Vec<String>,
    pages: usize,
) -> Vec<Vec<String>> {
    let mut seen = vec![first];
    for page in 1..pages {
        let next = (seen.last().unwrap().iter())
            .position(|key| key == "➡")
            .expect("a page before the last has a key to the next");
        let turned = core.step(press(surface, next));
        assert_eq!(events(&turned), [Event::PageTurned { surface, page }]);
        let (number, count, keys) = shown(&turned, surface);
        assert_eq!((number, count), (page, pages));
        seen.push(keys);
    }
    seen
}

/// The labels of the stories on these pages, each as often as it is shown.
fn stories_on(pages: &[Vec<String>]) -> Vec<String> {
    let mut stories: Vec<String> = pages
        .iter()
        .flatten()
        .filter(|key| key.starts_with("Story "))
        .cloned()
        .collect();
    stories.sort_by_key(|story| story[6..].parse::<usize>().unwrap());
    stories
}

fn all_stories(stories: usize) -> Vec<String> {
    (1..=stories).map(|n| format!("Story {n}")).collect()
}

/// Shows the first page again by turning back, so that a test can walk the pages once more.
fn to_the_first_page(core: &mut Core, surface: SurfaceId, keys: &[String], from: usize) {
    let previous = keys.iter().position(|key| key == "⬅").unwrap();
    for _ in 0..from {
        core.step(press(surface, previous));
    }
}

/// S-18: the "Stories" screen with 34 entries on an XL and a Mini. A variant for 32 keys is used on the XL and
/// the Mini falls back to the automatic layout; neither loses an entry, and a story that a user adds is shown
/// on both without a restart.
#[test]
fn s_18_one_screen_two_devices() {
    let mut core = Core::new(setup(library(34, Layout::Fixed(vec![for_the_xl()]))));
    core.step(attach(XL, xl()));
    let xl_first = core.step(press(XL, 0));
    core.step(attach(MINI, mini()));
    let mini_first = core.step(press(MINI, 0));

    // The XL is laid out as its variant says: the newest story top left, "back" bottom left, and the others
    // flow around them. 35 entries on 32 keys are two pages; the paging keys are the last two free keys.
    let (page, pages, keys) = shown(&xl_first, XL);
    assert_eq!((page, pages), (0, 2));
    assert_eq!(keys[0], "Story 34");
    assert_eq!(keys[1..7], all_stories(6)[..]);
    assert_eq!(keys[24], "Back");
    // On the first page the key to the previous one leads nowhere and is dark.
    assert_eq!(keys[30..], ["", "➡"].map(String::from));
    let xl_pages = every_page(&mut core, XL, keys, pages);
    // On the last page the key to the next one leads nowhere and is dark.
    assert_eq!(xl_pages[1][30..], ["⬅", ""].map(String::from));
    assert_eq!(stories_on(&xl_pages), all_stories(34));

    // The Mini has no variant: the automatic layout, four entries and two paging keys a page.
    let (page, pages, keys) = shown(&mini_first, MINI);
    assert_eq!((page, pages), (0, 9));
    assert_eq!(keys, ["Back", "Story 1", "Story 2", "Story 3", "", "➡"]);
    let mini_pages = every_page(&mut core, MINI, keys, pages);
    assert_eq!(stories_on(&mini_pages), all_stories(34));

    // "Back" at its place on the XL's first page returns to the start.
    to_the_first_page(&mut core, XL, &xl_pages[1], 1);
    let back = core.step(press(XL, 24));
    assert_eq!(
        events(&back),
        [Event::ScreenShown {
            surface: XL,
            screen: ScreenId::from(key("start")),
            page: 0
        }]
    );
    core.step(press(XL, 0));

    // A user adds a story once; both devices show it, and neither loses one.
    let added = core.step(changed(35, Layout::Fixed(vec![for_the_xl()])));
    // The new story flows onto the XL's second page; the first, which it shows, is as it was and is not sent
    // again.
    assert_eq!(sent(&added, XL), None);
    let xl_pages = every_page(&mut core, XL, xl_pages[0].clone(), 2);
    assert_eq!(stories_on(&xl_pages), all_stories(35));
    let (page, pages, keys) = shown(&added, MINI);
    assert_eq!(
        (page, pages),
        (8, 9),
        "the Mini stays on the page it was on"
    );
    to_the_first_page(&mut core, MINI, &keys, 8);
    let first = vec!["Back", "Story 1", "Story 2", "Story 3", "", "➡"];
    let first: Vec<String> = first.into_iter().map(String::from).collect();
    assert_eq!(
        stories_on(&every_page(&mut core, MINI, first, pages)),
        all_stories(35)
    );
}

#[test]
fn a_variant_added_changed_and_removed_redraws_only_the_surfaces_of_its_grid() {
    let mut core = on_the_stories(4, Layout::Automatic);
    let automatic = ["Back", "Story 1", "Story 2", "Story 3", "Story 4", ""];

    let added = core.step(changed(
        4,
        Layout::Fixed(vec![variant("3x2", &[("back", 2, 1), ("story-4", 1, 1)])]),
    ));
    assert_eq!(events(&added), [], "the surfaces stay where they are");
    assert_eq!(
        sent(&added, XL),
        None,
        "the XL has no variant and is not drawn again"
    );
    assert_eq!(
        shown(&added, MINI),
        (
            0,
            1,
            ["Story 4", "Story 1", "Story 2", "Back", "Story 3", ""]
                .map(String::from)
                .to_vec()
        )
    );

    let moved = core.step(changed(
        4,
        Layout::Fixed(vec![variant("3x2", &[("back", 2, 3), ("story-4", 1, 1)])]),
    ));
    assert_eq!(sent(&moved, XL), None);
    assert_eq!(
        shown(&moved, MINI).2,
        ["Story 4", "Story 1", "Story 2", "Story 3", "", "Back"]
    );

    // A variant for another grid takes the Mini back to the automatic layout, and the XL to its variant.
    let other = core.step(changed(
        4,
        Layout::Fixed(vec![variant("8x4", &[("back", 4, 8)])]),
    ));
    assert_eq!(shown(&other, MINI).2, automatic);
    let (_, _, xl) = shown(&other, XL);
    assert_eq!(xl[..4], all_stories(4)[..]);
    assert_eq!(xl[31], "Back");

    let removed = core.step(changed(4, Layout::Automatic));
    assert_eq!(sent(&removed, MINI), None);
    assert_eq!(shown(&removed, XL).2[..5], automatic[..5]);

    // A change that gives the Mini a variant which puts everything where it was draws nothing.
    let same = core.step(changed(
        4,
        Layout::Fixed(vec![variant("3x2", &[("back", 1, 1), ("story-1", 1, 2)])]),
    ));
    assert_eq!(same, []);
}

#[test]
fn a_surface_on_a_later_page_stays_there_or_goes_to_the_last_page_there_is() {
    let mut core = on_the_stories(34, Layout::Automatic);
    for _ in 0..7 {
        core.step(press(MINI, 5));
    }
    let last = core.step(press(MINI, 5));
    assert_eq!(shown(&last, MINI).0, 8);

    // A variant that positions entries does not change how many pages there are; the Mini stays on its page,
    // which now holds the entries that flow onto it.
    // The newest story top left and "back" below it.
    let fixed = |newest: usize| {
        let newest = format!("story-{newest}");
        Layout::Fixed(vec![variant("3x2", &[(&newest, 1, 1), ("back", 2, 1)])])
    };
    let positioned = core.step(changed(34, fixed(34)));
    assert_eq!(events(&positioned), []);
    assert_eq!(
        shown(&positioned, MINI),
        (
            8,
            9,
            ["Story 31", "Story 32", "Story 33", "", "⬅", ""]
                .map(String::from)
                .to_vec()
        )
    );

    // Fewer stories: the Mini is turned to the last page there is now.
    let fewer = core.step(changed(10, fixed(10)));
    assert_eq!(
        events(&fewer),
        [Event::PageTurned {
            surface: MINI,
            page: 2
        }]
    );
    assert_eq!(
        shown(&fewer, MINI),
        (
            2,
            3,
            ["Story 7", "Story 8", "Story 9", "", "⬅", ""]
                .map(String::from)
                .to_vec()
        )
    );
    // So few that they fit: one page, without paging keys, as the variant says.
    let fits = core.step(changed(3, fixed(3)));
    assert_eq!(
        events(&fits),
        [Event::PageTurned {
            surface: MINI,
            page: 0
        }]
    );
    assert_eq!(
        shown(&fits, MINI),
        (
            0,
            1,
            ["Story 3", "Story 1", "Story 2", "Back", "", ""]
                .map(String::from)
                .to_vec()
        )
    );
}

#[test]
fn a_surface_that_left_comes_back_to_the_layout_of_its_grid_now() {
    let mut core = on_the_stories(34, Layout::Automatic);
    for _ in 0..8 {
        core.step(press(MINI, 5));
    }
    core.step(Input::SurfaceDetached { surface: MINI });
    let fixed = Layout::Fixed(vec![variant("3x2", &[("story-10", 1, 3)])]);
    let unplugged = core.step(changed(10, fixed));
    assert_eq!(
        events(&unplugged),
        [],
        "a surface that is not here is told nothing"
    );
    assert_eq!(sent(&unplugged, MINI), None);

    // It comes back to the stories, on the last page they have now, laid out as the variant says.
    let again = core.step(attach(MINI, mini()));
    assert_eq!(
        shown(&again, MINI),
        (
            2,
            3,
            ["Story 7", "Story 8", "Story 9", "", "⬅", ""]
                .map(String::from)
                .to_vec()
        )
    );
    // Its first page has the story the variant positions at the top right, and the paging keys bottom right.
    core.step(press(MINI, 4));
    let first = core.step(press(MINI, 4));
    assert_eq!(
        shown(&first, MINI).2,
        ["Back", "Story 1", "Story 10", "Story 2", "", "➡"]
    );

    // A surface that comes back with another grid is laid out for that grid.
    core.step(Input::SurfaceDetached { surface: MINI });
    let wider = core.step(attach(MINI, Grid::new(2, 4).unwrap()));
    assert_eq!(shown(&wider, MINI).2[..3], ["Back", "Story 1", "Story 2"]);
}

#[test]
fn back_and_home_keep_their_places_in_a_variant_and_are_dark_where_they_lead_nowhere() {
    let back = Some(Target::Action(Action::Back));
    let home = Some(Target::Action(Action::Home));
    let start = Screen::new(
        key("start"),
        "Start",
        [
            placement("back", 0, "", back.clone()),
            placement("home", 1, "", home.clone()),
            placement(
                "to-stories",
                2,
                "Stories",
                Some(Target::Screen(key("stories"))),
            ),
        ],
    )
    .unwrap()
    .with_layout(Layout::Fixed(vec![variant(
        "3x2",
        &[("back", 2, 1), ("home", 2, 3)],
    )]));
    let stories = Screen::new(
        key("stories"),
        "Stories",
        [
            placement("story", 0, "Story", None),
            placement("back", 1, "", back),
            placement("home", 2, "", home),
        ],
    )
    .unwrap()
    .with_layout(Layout::Fixed(vec![variant(
        "3x2",
        &[("back", 2, 1), ("home", 2, 3)],
    )]));
    let screens = [start, stories]
        .into_iter()
        .map(|screen| (screen.key().clone(), screen))
        .collect();
    let mut core = Core::new(setup(screens));

    let at_home = core.step(attach(MINI, mini()));
    assert_eq!(
        shown(&at_home, MINI).2,
        ["Stories", "", "", "", "", ""],
        "back and home lead nowhere: their keys are there and dark"
    );
    assert_eq!(core.step(press(MINI, 3)), []);
    assert_eq!(core.step(press(MINI, 5)), []);

    let opened = core.step(press(MINI, 0));
    assert_eq!(shown(&opened, MINI).2, ["Story", "", "", "↩", "", "🏠"]);
    let returned = core.step(press(MINI, 5));
    assert_eq!(
        events(&returned),
        [Event::ScreenShown {
            surface: MINI,
            screen: ScreenId::from(key("start")),
            page: 0
        }]
    );
}

#[test]
fn every_story_is_shown_once_on_every_grid_whatever_the_variant() {
    for (rows, columns) in [(1, 1), (1, 2), (2, 3), (3, 3), (3, 5), (4, 8)] {
        let grid = Grid::new(rows, columns).unwrap();
        let name = grid.to_string();
        // A variant that puts the newest stories in the keys of the first column, from the top.
        let positions: Vec<(String, u8, u8)> = (1..=rows)
            .map(|row| (format!("story-{}", 41 - usize::from(row)), row, 1))
            .collect();
        let positions: Vec<(&str, u8, u8)> = positions
            .iter()
            .map(|(key, row, column)| (key.as_str(), *row, *column))
            .collect();
        let mut core = Core::new(setup(library(
            40,
            Layout::Fixed(vec![variant(&name, &positions)]),
        )));
        core.step(attach(XL, grid));
        let opened = core.step(press(XL, 0));
        let (_, pages, keys) = shown(&opened, XL);
        if grid.keys() <= 2 {
            // Too small for paging keys; such a surface needs something else to turn its pages.
            assert!(pages > 1, "{name}");
            continue;
        }
        assert_eq!(
            stories_on(&every_page(&mut core, XL, keys, pages)),
            all_stories(40),
            "{name}"
        );
    }
}
