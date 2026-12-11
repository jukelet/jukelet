//! Core scenarios for layout templates (ADR 0011, F-SCR-3): fixed slots for "back", "home" and paging at the same
//! anchors on every page of every screen and on every grid (S-18), next to fixed layouts, and templates that change
//! under a running node (ADR 0005).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::{Direction, Grid, Position};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::screen::{
    Action, Layout, Placement, Screen, Slot, SlotContent, Target, Variant,
};
use jukelet_domain::tile::{Icon, Tile, Widget};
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

fn slot(key: &str, anchor: &str, content: SlotContent) -> Slot {
    Slot {
        key: key.parse().unwrap(),
        anchor: anchor.parse().unwrap(),
        content,
        label: String::new(),
        icon: None,
        gestures: Default::default(),
    }
}

/// The template of S-18: "back" at the top left, "home" at the top right, and the paging keys at the right end
/// of the bottom row.
fn template() -> Vec<Slot> {
    vec![
        slot("back", "top-left", SlotContent::Action(Action::Back)),
        slot(
            "earlier",
            "row -1, column -2",
            SlotContent::Paging(Direction::Previous),
        ),
        slot("home", "row 1, last", SlotContent::Action(Action::Home)),
        slot(
            "later",
            "bottom-right",
            SlotContent::Paging(Direction::Next),
        ),
    ]
}

/// A variant for the XL that puts the newest of 34 stories next to "back", written as in a document.
fn for_the_xl() -> Layout {
    Layout::Fixed(vec![Variant {
        grid: "8x4".parse().unwrap(),
        positions: [("story-34".parse().unwrap(), Position { row: 0, column: 1 })].into(),
    }])
}

/// A start screen that opens "Stories", and "Stories" with `stories` stories laid out as `layout` says. Each
/// screen has the slots given for it.
fn library(
    stories: usize,
    layout: Layout,
    on_stories: Vec<Slot>,
    on_start: Vec<Slot>,
) -> BTreeMap<ConfigKey, Screen> {
    let start = [placement(
        "to-stories",
        0,
        "Stories",
        Some(Target::Screen(key("stories"))),
    )];
    let entries = (1..=stories)
        .map(|n| placement(&format!("story-{n}"), n as i32, &format!("Story {n}"), None));
    [
        Screen::new(key("start"), "Start", start)
            .unwrap()
            .with_slots(on_start),
        Screen::new(key("stories"), "Stories", entries)
            .unwrap()
            .with_layout(layout)
            .with_slots(on_stories),
    ]
    .into_iter()
    .map(|screen| (screen.key().clone(), screen))
    .collect()
}

/// Both screens with the template of S-18.
fn templated(stories: usize, layout: Layout) -> BTreeMap<ConfigKey, Screen> {
    library(stories, layout, template(), template())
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

fn changed(screens: BTreeMap<ConfigKey, Screen>) -> Input {
    Input::SetupChanged {
        setup: Box::new(setup(screens)),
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

fn opened(surface: SurfaceId, screen: &str) -> Vec<Event> {
    vec![Event::ScreenShown {
        surface,
        screen: ScreenId::from(key(screen)),
        page: 0,
    }]
}

/// Turns the pages of the surface with the key `next` from the first, which it shows, to the last, and returns
/// every page's keys.
fn every_page(
    core: &mut Core,
    surface: SurfaceId,
    first: Vec<String>,
    pages: usize,
    next: usize,
) -> Vec<Vec<String>> {
    let mut seen = vec![first];
    for page in 1..pages {
        assert_eq!(seen.last().unwrap()[next], "➡");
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

fn strings(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| key.to_string()).collect()
}

/// S-18 with a layout template: the "Stories" screen with 34 entries is paged on the XL with fixed slots for
/// "back" and paging, and on the Mini with the same slots at the same anchors; both show every story exactly
/// once, the slots are at their anchors on every page of both screens, the XL uses its variant around them, and a
/// story that a user adds is shown on both without a restart.
#[test]
fn s_18_one_screen_two_devices_with_fixed_slots_for_back_and_paging() {
    let mut core = Core::new(setup(templated(34, for_the_xl())));
    let start = core.step(attach(XL, xl()));
    // The start screen has the template too; "back" and "home" lead nowhere there and are dark, and the one
    // placement flows past "back".
    let (_, _, keys) = shown(&start, XL);
    assert_eq!(keys[..3], strings(&["", "Stories", ""]));
    assert_eq!(keys[7], "");
    let xl_first = core.step(press(XL, 1));
    assert_eq!(events(&xl_first), opened(XL, "stories"));
    core.step(attach(MINI, mini()));
    let mini_first = core.step(press(MINI, 1));
    assert_eq!(events(&mini_first), opened(MINI, "stories"));

    // The XL: 34 stories and two slots on 32 keys are two pages, with the paging keys at the paging slots. The
    // variant puts the newest story next to "back".
    let (page, pages, keys) = shown(&xl_first, XL);
    assert_eq!((page, pages), (0, 2));
    assert_eq!(keys[..3], strings(&["↩", "Story 34", "Story 1"]));
    assert_eq!(keys[7], "🏠");
    assert_eq!(keys[30..], strings(&["", "➡"]));
    let xl_pages = every_page(&mut core, XL, keys, pages, 31);
    for keys in &xl_pages {
        assert_eq!((keys[0].as_str(), keys[7].as_str()), ("↩", "🏠"));
    }
    assert_eq!(xl_pages[1][30..], strings(&["⬅", ""]));
    assert_eq!(stories_on(&xl_pages), all_stories(34));

    // The Mini has no variant: the same slots, at the same anchors, and two stories a page between them.
    let (page, pages, keys) = shown(&mini_first, MINI);
    assert_eq!((page, pages), (0, 17));
    assert_eq!(keys, ["↩", "Story 1", "🏠", "Story 2", "", "➡"]);
    let mini_pages = every_page(&mut core, MINI, keys, pages, 5);
    for keys in &mini_pages[1..] {
        assert_eq!(
            (keys[0].as_str(), keys[2].as_str(), keys[4].as_str()),
            ("↩", "🏠", "⬅")
        );
    }
    assert_eq!(stories_on(&mini_pages), all_stories(34));

    // "Back" on the last page of the XL returns to the start.
    let back = core.step(press(XL, 0));
    assert_eq!(events(&back), opened(XL, "start"));
    let again = core.step(press(XL, 1));
    assert_eq!(events(&again), opened(XL, "stories"));
    // "Home" from a later page of the Mini goes to the start too, and forgets the way.
    let home = core.step(press(MINI, 2));
    assert_eq!(events(&home), opened(MINI, "start"));
    assert_eq!(shown(&home, MINI).2, ["", "Stories", "", "", "", ""]);
    core.step(press(MINI, 1));

    // A user adds a story once; both devices show it, and neither loses one.
    let added = core.step(changed(templated(35, for_the_xl())));
    assert_eq!(
        sent(&added, XL),
        None,
        "the first page of the XL, which it shows, is as it was"
    );
    let xl_pages = every_page(&mut core, XL, xl_pages[0].clone(), 2, 31);
    assert_eq!(stories_on(&xl_pages), all_stories(35));
    let (page, pages, _) = shown(&added, MINI);
    assert_eq!((page, pages), (0, 18), "a page more on the Mini");
    let keys = mini_pages[0].clone();
    let mini_pages = every_page(&mut core, MINI, keys, 18, 5);
    assert_eq!(stories_on(&mini_pages), all_stories(35));
}

#[test]
fn a_paging_slot_turns_the_pages_and_holds_a_story_when_there_are_none_to_turn() {
    let mut core = Core::new(setup(templated(4, Layout::Automatic)));
    core.step(attach(MINI, mini()));
    let first = core.step(press(MINI, 1));
    // Four stories and two slots fill six keys; nothing to turn, so the paging slots hold stories.
    assert_eq!(
        shown(&first, MINI),
        (
            0,
            1,
            strings(&["↩", "Story 1", "🏠", "Story 2", "Story 3", "Story 4"])
        )
    );
    // A story more needs paging keys, and they go to the paging slots.
    let more = core.step(changed(templated(5, Layout::Automatic)));
    assert_eq!(
        shown(&more, MINI),
        (0, 3, strings(&["↩", "Story 1", "🏠", "Story 2", "", "➡"]))
    );
    // A press on the dark paging key does nothing.
    assert_eq!(core.step(press(MINI, 4)), []);
}

#[test]
fn a_template_added_changed_and_removed_redraws_only_the_surfaces_that_show_its_screens() {
    // The XL is on the stories, the Mini on the start; only the stories have a template.
    let stories_only = |slots: Vec<Slot>| library(4, Layout::Automatic, slots, Vec::new());
    let mut core = Core::new(setup(stories_only(Vec::new())));
    core.step(attach(XL, xl()));
    core.step(press(XL, 0));
    core.step(attach(MINI, mini()));

    let added = core.step(changed(stories_only(template())));
    assert_eq!(events(&added), [], "the surfaces stay where they are");
    assert_eq!(sent(&added, MINI), None, "the start has no template");
    let (_, _, keys) = shown(&added, XL);
    assert_eq!(keys[..3], strings(&["↩", "Story 1", "Story 2"]));
    assert_eq!(keys[7], "🏠");

    // "Home" moves to the bottom left: the XL is drawn again, the Mini is not.
    let mut moved = template();
    moved[2].anchor = "bottom-left".parse().unwrap();
    let changed_slot = core.step(changed(stories_only(moved)));
    assert_eq!(sent(&changed_slot, MINI), None);
    let (_, _, keys) = shown(&changed_slot, XL);
    assert_eq!((keys[7].as_str(), keys[24].as_str()), ("", "🏠"));

    // The same template again draws nothing.
    let mut same = template();
    same[2].anchor = "bottom-left".parse().unwrap();
    assert_eq!(core.step(changed(stories_only(same))), []);

    // Gone: the stories flow from the top left again.
    let removed = core.step(changed(stories_only(Vec::new())));
    assert_eq!(sent(&removed, MINI), None);
    assert_eq!(shown(&removed, XL).2[..2], strings(&["Story 1", "Story 2"]));
}

#[test]
fn slots_that_change_the_pages_keep_a_surface_on_its_page_or_turn_it_to_the_last() {
    // 31 stories fit on the XL without a template; with "back" and "home" they need a second page.
    let stories = |slots: Vec<Slot>| library(31, Layout::Automatic, slots, Vec::new());
    let mut core = Core::new(setup(stories(Vec::new())));
    core.step(attach(XL, xl()));
    let opened = core.step(press(XL, 0));
    assert_eq!(shown(&opened, XL).1, 1);

    let added = core.step(changed(stories(template())));
    assert_eq!(events(&added), []);
    assert_eq!(shown(&added, XL).0..shown(&added, XL).1, 0..2);
    let turned = core.step(press(XL, 31));
    assert_eq!(
        events(&turned),
        [Event::PageTurned {
            surface: XL,
            page: 1
        }]
    );
    assert_eq!(shown(&turned, XL).2[1], "Story 29");

    // A slot that moves keeps the surface on its later page.
    let mut moved = template();
    moved[0].anchor = "bottom-left".parse().unwrap();
    let kept = core.step(changed(stories(moved)));
    assert_eq!(events(&kept), []);
    let (page, pages, keys) = shown(&kept, XL);
    assert_eq!((page, pages), (1, 2));
    assert_eq!((keys[0].as_str(), keys[24].as_str()), ("Story 29", "↩"));

    // Without the template the second page is gone, and the surface is turned to the last page there is.
    let removed = core.step(changed(stories(Vec::new())));
    assert_eq!(
        events(&removed),
        [Event::PageTurned {
            surface: XL,
            page: 0
        }]
    );
    assert_eq!(shown(&removed, XL).0..shown(&removed, XL).1, 0..1);
}

#[test]
fn a_surface_that_left_comes_back_to_the_slots_of_its_screen_now() {
    let stories = |slots: Vec<Slot>| library(31, Layout::Automatic, slots, Vec::new());
    let mut core = Core::new(setup(stories(template())));
    core.step(attach(XL, xl()));
    core.step(press(XL, 0));
    core.step(press(XL, 31));
    core.step(Input::SurfaceDetached { surface: XL });

    // While it is away the template goes and the second page with it; it comes back to the nearest page.
    core.step(changed(stories(Vec::new())));
    let back = core.step(attach(XL, xl()));
    assert_eq!(events(&back), [Event::SurfaceAttached { surface: XL }]);
    let (page, pages, keys) = shown(&back, XL);
    assert_eq!((page, pages), (0, 1));
    assert_eq!(keys[0], "Story 1");

    // Away again on the stories, and back after the template returns: with the slots, on its page.
    core.step(Input::SurfaceDetached { surface: XL });
    core.step(changed(stories(template())));
    let back = core.step(attach(XL, xl()));
    let (page, pages, keys) = shown(&back, XL);
    assert_eq!((page, pages), (0, 2));
    assert_eq!((keys[0].as_str(), keys[7].as_str()), ("↩", "🏠"));
}

/// What validation refuses still loses nothing in the core: a variant's position at a slot's key flows, and a
/// template that leaves a small grid no room for content and paging keys is left off that grid.
#[test]
fn a_setup_that_validation_would_refuse_shows_every_story() {
    // The variant puts a story at the top left of the Mini, where "back" is.
    let at_back = Layout::Fixed(vec![Variant {
        grid: "3x2".parse().unwrap(),
        positions: [("story-3".parse().unwrap(), Position { row: 0, column: 0 })].into(),
    }]);
    let mut core = Core::new(setup(templated(3, at_back)));
    core.step(attach(MINI, mini()));
    let stories = core.step(press(MINI, 1));
    assert_eq!(
        shown(&stories, MINI).2,
        ["↩", "Story 1", "🏠", "Story 2", "Story 3", ""]
    );

    // Three keys in a row: "back" and two paging keys would leave none for the five stories. The start, with
    // one placement, fits between "back" and "home"; the stories are laid out without the slots.
    let row = SurfaceId(3);
    let mut core = Core::new(setup(templated(5, Layout::Automatic)));
    let start = core.step(attach(row, Grid::new(1, 3).unwrap()));
    assert_eq!(shown(&start, row).2, ["", "Stories", ""]);
    let stories = core.step(press(row, 1));
    assert_eq!(events(&stories), opened(row, "stories"));
    let (page, pages, keys) = shown(&stories, row);
    assert_eq!((page, pages), (0, 5));
    assert_eq!(keys, ["Story 1", "", "➡"]);
    let pages = every_page(&mut core, row, keys, 5, 2);
    assert_eq!(stories_on(&pages), all_stories(5));
}

/// A slot gives its key a label and an icon of its own, as a placement does: they stand in for those its action shows,
/// and its widget shows them while nothing plays. A slot without them looks as before.
#[test]
fn a_slot_shows_its_own_label_and_icon_in_place_of_those_of_its_action() {
    let own =
        |key: &str, anchor: &str, content: SlotContent, label: &str, emoji: Option<&str>| Slot {
            label: label.into(),
            icon: emoji.map(|emoji| Icon::Emoji(emoji.into())),
            ..slot(key, anchor, content)
        };
    let slots = vec![
        own(
            "oops",
            "top-left",
            SlotContent::Action(Action::Oops),
            "",
            Some("🙊"),
        ),
        own(
            "what",
            "row 1, column 2",
            SlotContent::Action(Action::SayNowPlaying),
            "Co gra?",
            None,
        ),
        own(
            "now",
            "row 1, last",
            SlotContent::Widget(Widget::NowPlaying),
            "Cisza",
            Some("🎵"),
        ),
        slot("undo", "bottom-left", SlotContent::Action(Action::Oops)),
    ];
    let mut core = Core::new(setup(library(1, Layout::Automatic, Vec::new(), slots)));
    let start = core.step(attach(MINI, mini()));
    let tiles = start
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { surface, tiles, .. }) if *surface == MINI => {
                Some(tiles.clone())
            }
            _ => None,
        })
        .expect("tiles are shown on the surface");
    let looks: Vec<(Option<Icon>, &str)> = (tiles.iter())
        .map(|tile| (tile.icon.clone(), tile.label.as_str()))
        .collect();
    let emoji = |emoji: &str| Some(Icon::Emoji(emoji.into()));
    assert_eq!(
        looks[..4],
        [
            // Its own icon in place of ⏪.
            (emoji("🙊"), ""),
            // Its own label, beside the icon of its action.
            (emoji("🎵"), "Co gra?"),
            // The widget, while nothing plays.
            (emoji("🎵"), "Cisza"),
            // Without either, as before.
            (emoji("⏪"), ""),
        ]
    );
    assert_eq!(tiles[2].widget, Some(Widget::NowPlaying));
    assert_eq!(looks[4].1, "Stories");
}
