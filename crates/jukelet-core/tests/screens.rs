//! Core scenarios for several screens: placements that open screens, "back" with its history, "home", a surface
//! that comes back where it was (S-26), and screens that change under a running node (ADR 0005, ADR 0011,
//! F-ACT-1).

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, HISTORY, Input, Output, REMEMBERED, Setup, StationSetup, SurfaceId,
};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::ScreenId;
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use jukelet_domain::tile::{Icon, Tile};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const REMOTE: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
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

fn opens(screen: &str) -> Option<Target> {
    Some(Target::Screen(key(screen)))
}

fn back() -> Option<Target> {
    Some(Target::Action(Action::Back))
}

fn home() -> Option<Target> {
    Some(Target::Action(Action::Home))
}

/// The screens of a small household:
///
/// - `start`, the home screen: "Stories" and "Music", which open those screens, and a "back" key;
/// - `stories`: "back", six stories and "Music", so that a deck of six keys has two pages, with "back" on the
///   first and "Music" on the second;
/// - `music`: "back", "home" and one song.
fn library() -> BTreeMap<ConfigKey, Screen> {
    let start = [
        // Without a label, the key is named after the screen it opens.
        placement("to-stories", 1, "", opens("stories")),
        placement("to-music", 2, "Music!", opens("music")),
        placement("back", 3, "", back()),
    ];
    let stories = [placement("back", 0, "Back", back())]
        .into_iter()
        .chain((1..=6).map(|n| placement(&format!("story-{n}"), n, &format!("Story {n}"), None)))
        .chain([placement("to-music", 20, "Music", opens("music"))]);
    let music = [
        placement("back", 0, "", back()),
        placement("home", 1, "", home()),
        placement("song", 2, "Song", None),
    ];
    [
        Screen::new(key("start"), "Start", start).unwrap(),
        Screen::new(key("stories"), "Stories", stories).unwrap(),
        Screen::new(key("music"), "Music", music).unwrap(),
    ]
    .into_iter()
    .map(|screen| (screen.key().clone(), screen))
    .collect()
}

fn setup(screens: BTreeMap<ConfigKey, Screen>, home: &str) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new("family".parse().unwrap(), "Family", key(home))),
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

fn core() -> Core {
    Core::new(setup(library(), "start"))
}

fn changed(screens: BTreeMap<ConfigKey, Screen>, home: &str) -> Input {
    Input::SetupChanged {
        setup: Box::new(setup(screens, home)),
    }
}

fn without(screens: &[&str]) -> BTreeMap<ConfigKey, Screen> {
    let mut library = library();
    library.retain(|key, _| !screens.contains(&key.to_string().as_str()));
    library
}

fn mini() -> Grid {
    Grid::new(2, 3).unwrap()
}

fn attach(surface: SurfaceId, name: &str) -> Input {
    Input::SurfaceAttached {
        surface,
        grid: mini(),
        name: name.into(),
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

fn shown_event(surface: SurfaceId, screen: &str, page: usize) -> Vec<Event> {
    vec![Event::ScreenShown {
        surface,
        screen: ScreenId::from(key(screen)),
        page,
    }]
}

/// The screen and page a surface was sent in these outputs, and what each key shows: the label, or the icon if
/// there is no label, or nothing.
fn shown(outputs: &[Output], on: SurfaceId) -> (String, usize, Vec<String>) {
    outputs
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface,
                screen,
                page,
                tiles,
                ..
            }) if *surface == on => {
                Some((screen.to_string(), *page, tiles.iter().map(text).collect()))
            }
            _ => None,
        })
        .expect("tiles are shown on the surface")
}

fn text(tile: &Tile) -> String {
    match (&tile.icon, tile.label.as_str()) {
        (_, label) if !label.is_empty() => label.to_string(),
        (Some(Icon::Emoji(emoji)), _) => emoji.clone(),
        (Some(Icon::Picture { image, .. }), _) => format!("{image:?}"),
        (None, _) => String::new(),
    }
}

fn screen(outputs: &[Output], on: SurfaceId) -> (String, usize) {
    let (screen, page, _) = shown(outputs, on);
    (screen, page)
}

/// A deck on `start` that went to `stories`, turned to its second page and opened `music` from there.
fn deep() -> Core {
    let mut core = core();
    core.step(attach(DECK, "deck"));
    core.step(press(DECK, 0));
    core.step(press(DECK, 5));
    let music = core.step(press(DECK, 3));
    assert_eq!(screen(&music, DECK), ("music".into(), 0));
    core
}

#[test]
fn a_placement_opens_its_screen_and_back_returns() {
    let mut core = core();
    let start = core.step(attach(DECK, "deck"));
    // "back" leads nowhere on the first screen: the key is there and dark.
    assert_eq!(
        shown(&start, DECK),
        (
            "start".into(),
            0,
            ["Stories", "Music!", "", "", "", ""]
                .map(String::from)
                .to_vec()
        )
    );

    let stories = core.step(press(DECK, 0));
    assert_eq!(events(&stories), shown_event(DECK, "stories", 0));
    assert_eq!(
        shown(&stories, DECK),
        (
            "stories".into(),
            0,
            ["Back", "Story 1", "Story 2", "Story 3", "", "➡"]
                .map(String::from)
                .to_vec()
        )
    );

    let returned = core.step(press(DECK, 0));
    assert_eq!(events(&returned), shown_event(DECK, "start", 0));
    assert_eq!(shown(&returned, DECK), shown(&start, DECK));
}

#[test]
fn back_and_home_have_icons_of_their_own() {
    let mut core = core();
    core.step(attach(DECK, "deck"));
    let music = core.step(press(DECK, 1));
    let (_, _, keys) = shown(&music, DECK);
    assert_eq!(keys[..3], ["↩", "🏠", "Song"]);
    let Some(Output::Effect(Effect::ShowTiles { tiles, .. })) = music.last() else {
        panic!("the deck is shown tiles");
    };
    assert_eq!(tiles[0].icon, Some(Icon::Emoji("↩".into())));
    assert_eq!(tiles[0].label, "");
}

#[test]
fn back_returns_to_the_page_it_left_and_paging_is_no_history() {
    let mut core = deep();
    let stories = core.step(press(DECK, 0));
    assert_eq!(events(&stories), shown_event(DECK, "stories", 1));
    assert_eq!(
        shown(&stories, DECK).2[..4],
        ["Story 4", "Story 5", "Story 6", "Music"]
    );
    // Turning pages added nothing: on the first page, "back" leads to the start.
    core.step(press(DECK, 4));
    let start = core.step(press(DECK, 0));
    assert_eq!(screen(&start, DECK), ("start".into(), 0));
    assert_eq!(core.step(press(DECK, 2)), [], "back leads nowhere now");
}

#[test]
fn home_goes_to_the_start_and_forgets_the_way() {
    let mut core = deep();
    let start = core.step(press(DECK, 1));
    assert_eq!(events(&start), shown_event(DECK, "start", 0));
    assert_eq!(shown(&start, DECK).2[2], "", "back is dark again");
    assert_eq!(core.step(press(DECK, 2)), []);
}

#[test]
fn home_on_another_page_of_the_home_screen_goes_to_its_first_page() {
    let mut core = Core::new(setup(library(), "stories"));
    core.step(attach(DECK, "deck"));
    let page = core.step(press(DECK, 5));
    assert_eq!(screen(&page, DECK), ("stories".into(), 1));
    let music = core.step(press(DECK, 3));
    assert_eq!(screen(&music, DECK), ("music".into(), 0));
    let home = core.step(press(DECK, 1));
    assert_eq!(events(&home), shown_event(DECK, "stories", 0));
    // On the first page of the home screen with no history, "home" would change nothing.
    let mut core = Core::new(setup(library(), "music"));
    let music = core.step(attach(DECK, "deck"));
    assert_eq!(shown(&music, DECK).2[..3], ["", "", "Song"]);
    assert_eq!(core.step(press(DECK, 1)), []);
}

#[test]
fn the_history_is_bounded() {
    // Two screens that lead to each other, and a "back" on each.
    let screens: BTreeMap<ConfigKey, Screen> = [("a", "b"), ("b", "a")]
        .into_iter()
        .map(|(this, other)| {
            let placements = [
                placement("back", 0, "Back", back()),
                placement("other", 1, "Other", opens(other)),
            ];
            (key(this), Screen::new(key(this), this, placements).unwrap())
        })
        .collect();
    let mut core = Core::new(setup(screens, "a"));
    core.step(attach(DECK, "deck"));
    // Far more often than the history holds.
    for _ in 0..HISTORY * 2 {
        assert!(!core.step(press(DECK, 1)).is_empty());
    }
    let mut backs = 0;
    while !core.step(press(DECK, 0)).is_empty() {
        backs += 1;
        assert!(
            backs <= HISTORY,
            "the history holds at most {HISTORY} screens"
        );
    }
    assert_eq!(backs, HISTORY);
}

#[test]
fn each_surface_has_its_own_screen_and_history() {
    let mut core = core();
    core.step(attach(DECK, "deck"));
    core.step(attach(REMOTE, "remote"));
    let stories = core.step(press(DECK, 0));
    assert!(
        stories.iter().all(|output| !matches!(
            output,
            Output::Effect(Effect::ShowTiles {
                surface: REMOTE,
                ..
            })
        )),
        "the remote stays where it is"
    );
    let music = core.step(press(REMOTE, 1));
    assert_eq!(screen(&music, REMOTE), ("music".into(), 0));
    let back = core.step(press(DECK, 0));
    assert_eq!(screen(&back, DECK), ("start".into(), 0));
    assert_eq!(
        core.step(press(DECK, 2)),
        [],
        "the remote's history is its own"
    );
}

/// S-26 in the core: the cable is pulled and plugged in again, and the surface shows its current screen.
#[test]
fn an_unplugged_surface_comes_back_to_its_screen_page_and_history() {
    let mut core = deep();
    core.step(Input::SurfaceDetached { surface: DECK });
    // The host knows the deck by another handle now; its name is the same.
    const AGAIN: SurfaceId = SurfaceId(9);
    let again = core.step(attach(AGAIN, "deck"));
    assert_eq!(events(&again), [Event::SurfaceAttached { surface: AGAIN }]);
    assert_eq!(screen(&again, AGAIN), ("music".into(), 0));
    let stories = core.step(press(AGAIN, 0));
    assert_eq!(screen(&stories, AGAIN), ("stories".into(), 1));

    // What was remembered is used once: a second deck under the same name later starts at home.
    core.step(Input::SurfaceDetached { surface: AGAIN });
    core.step(attach(SurfaceId(10), "deck"));
    let twin = core.step(attach(SurfaceId(11), "deck"));
    assert_eq!(screen(&twin, SurfaceId(11)), ("start".into(), 0));
}

#[test]
fn a_surface_that_comes_back_with_another_grid_keeps_its_screen() {
    let mut core = deep();
    core.step(Input::SurfaceDetached { surface: DECK });
    let xl = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 8).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    assert_eq!(screen(&xl, DECK), ("music".into(), 0));
    // Stories fit on one page of 32 keys; the page it left on is the last there is.
    let stories = core.step(press(DECK, 0));
    assert_eq!(screen(&stories, DECK), ("stories".into(), 0));
    // A surface that attaches again without leaving, with another grid, keeps where it is too.
    let mini = core.step(attach(DECK, "deck"));
    assert_eq!(screen(&mini, DECK), ("stories".into(), 0));
}

#[test]
fn only_the_surfaces_that_left_last_are_remembered() {
    let mut core = core();
    let surfaces: Vec<SurfaceId> = (1..=REMEMBERED as u32 + 1).map(SurfaceId).collect();
    for &surface in &surfaces {
        core.step(attach(surface, &format!("deck-{}", surface.0)));
        core.step(press(surface, 1));
    }
    for &surface in &surfaces {
        core.step(Input::SurfaceDetached { surface });
    }
    // The first one to leave was forgotten when one more left than are remembered.
    let first = core.step(attach(SurfaceId(1), "deck-1"));
    assert_eq!(screen(&first, SurfaceId(1)), ("start".into(), 0));
    let second = core.step(attach(SurfaceId(2), "deck-2"));
    assert_eq!(screen(&second, SurfaceId(2)), ("music".into(), 0));
}

#[test]
fn a_surface_whose_screen_is_removed_goes_back_through_its_history() {
    let mut core = deep();
    let gone = core.step(changed(without(&["music"]), "start"));
    assert_eq!(events(&gone), shown_event(DECK, "stories", 1));
    // The placement that opened music is still there. Validation keeps a configuration with such a placement
    // from a node; the core, given one all the same, does not open a screen that is not there.
    assert_eq!(shown(&gone, DECK).2[3], "Music");
    assert_eq!(
        core.step(press(DECK, 3)),
        [],
        "a screen that is not there is not opened"
    );
    core.step(press(DECK, 4));
    let start = core.step(press(DECK, 0));
    assert_eq!(screen(&start, DECK), ("start".into(), 0));
}

#[test]
fn a_screen_removed_from_the_history_is_passed_over_by_back() {
    let mut core = deep();
    let changed_ = core.step(changed(without(&["stories"]), "start"));
    assert_eq!(events(&changed_), [], "the screen shown is still there");
    let start = core.step(press(DECK, 0));
    assert_eq!(events(&start), shown_event(DECK, "start", 0));
}

#[test]
fn a_surface_whose_way_is_all_gone_goes_home() {
    let mut core = deep();
    // Music is gone, and so is stories, the newest screen of the history: the start is what is left.
    let gone = core.step(changed(without(&["stories", "music"]), "start"));
    assert_eq!(events(&gone), shown_event(DECK, "start", 0));
    assert_eq!(shown(&gone, DECK).2[2], "", "with no history");

    // A surface whose history has nothing left goes to the home screen, here a new one.
    let mut core = self::core();
    core.step(attach(DECK, "deck"));
    core.step(press(DECK, 1));
    let home = core.step(changed(without(&["start", "music"]), "stories"));
    assert_eq!(events(&home), shown_event(DECK, "stories", 0));
    assert_eq!(shown(&home, DECK).2[0], "", "with no history: back is dark");
}

#[test]
fn a_new_home_screen_takes_effect_at_the_next_home() {
    let mut core = core();
    core.step(attach(DECK, "deck"));
    core.step(press(DECK, 1));
    let changed_ = core.step(changed(library(), "stories"));
    assert_eq!(events(&changed_), [], "the surface stays where it is");
    let home = core.step(press(DECK, 1));
    assert_eq!(events(&home), shown_event(DECK, "stories", 0));
    // A surface that attaches now starts on the new home screen.
    let remote = core.step(attach(REMOTE, "remote"));
    assert_eq!(screen(&remote, REMOTE), ("stories".into(), 0));
}

#[test]
fn a_screen_with_fewer_pages_turns_the_surface_to_its_last_page() {
    let mut core = deep();
    core.step(press(DECK, 0));
    let mut library = library();
    let stories = Screen::new(
        key("stories"),
        "Stories",
        [
            placement("back", 0, "Back", back()),
            placement("one", 1, "One", None),
        ],
    )
    .unwrap();
    library.insert(key("stories"), stories);
    let shorter = core.step(changed(library, "start"));
    assert_eq!(
        events(&shorter),
        [Event::PageTurned {
            surface: DECK,
            page: 0
        }]
    );
    assert_eq!(shown(&shorter, DECK).2[..2], ["Back", "One"]);
}

#[test]
fn a_surface_that_left_is_brought_up_to_date_by_a_change() {
    let mut core = deep();
    core.step(Input::SurfaceDetached { surface: DECK });
    let changed_ = core.step(changed(without(&["music"]), "start"));
    assert_eq!(
        events(&changed_),
        [],
        "a surface that is not here is told nothing"
    );
    let again = core.step(attach(DECK, "deck"));
    assert_eq!(screen(&again, DECK), ("stories".into(), 1));
}

#[test]
fn a_change_to_another_screen_with_the_same_tiles_is_shown() {
    // Two screens that look alike: the surface is still sent the tiles, because the screen differs.
    let alike = |key_: &str| {
        Screen::new(
            key(key_),
            "Alike",
            [placement(
                "a",
                0,
                "Same",
                opens(if key_ == "one" { "two" } else { "one" }),
            )],
        )
        .unwrap()
    };
    let screens: BTreeMap<ConfigKey, Screen> = [alike("one"), alike("two")]
        .into_iter()
        .map(|s| (s.key().clone(), s))
        .collect();
    let mut core = Core::new(setup(screens, "one"));
    core.step(attach(DECK, "deck"));
    let one = core.step(Input::KeyChosen {
        surface: DECK,
        key: 1,
        gesture: Default::default(),
    });
    assert_eq!(one, [], "an empty key");
    let two = core.step(press(DECK, 0));
    assert_eq!(events(&two), shown_event(DECK, "two", 0));
    assert_eq!(screen(&two, DECK), ("two".into(), 0));
    assert_eq!(shown(&two, DECK).2[0], "Same");
}

#[test]
fn a_home_screen_that_is_not_there_shows_empty_keys() {
    let mut core = Core::new(setup(library(), "nowhere"));
    let empty = core.step(attach(DECK, "deck"));
    assert_eq!(
        shown(&empty, DECK),
        ("nowhere".into(), 0, vec![String::new(); 6])
    );
    assert_eq!(core.step(press(DECK, 0)), []);
}

#[test]
fn the_same_inputs_give_the_same_outputs() {
    let script = || {
        vec![
            attach(DECK, "deck"),
            attach(REMOTE, "remote"),
            press(DECK, 0),
            press(DECK, 5),
            press(REMOTE, 1),
            Input::SurfaceDetached { surface: DECK },
            changed(without(&["music"]), "start"),
            attach(DECK, "deck"),
            press(DECK, 0),
            press(REMOTE, 1),
        ]
    };
    let run = || {
        let mut core = core();
        script()
            .into_iter()
            .flat_map(|input| core.step(input))
            .collect::<Vec<Output>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_pruned_history_leads_back_to_each_screen_once() {
    // Three screens that each open the others; key 0 is "back", keys 1 and 2 open the other two.
    let all = || -> BTreeMap<ConfigKey, Screen> {
        [("a", ["b", "c"]), ("b", ["a", "c"]), ("c", ["a", "b"])]
            .into_iter()
            .map(|(this, others)| {
                let placements = [
                    placement("back", 0, "Back", back()),
                    placement("first", 1, others[0], opens(others[0])),
                    placement("second", 2, others[1], opens(others[1])),
                ];
                (key(this), Screen::new(key(this), this, placements).unwrap())
            })
            .collect()
    };
    let without_b = || {
        let mut screens = all();
        screens.remove(&key("b"));
        screens
    };

    // a, b, a and then c: without b, the history is a, a, which is one way back to a, not two.
    let mut core = Core::new(setup(all(), "a"));
    core.step(attach(DECK, "deck"));
    core.step(press(DECK, 1));
    core.step(press(DECK, 1));
    core.step(press(DECK, 2));
    core.step(changed(without_b(), "a"));
    assert_eq!(
        events(&core.step(press(DECK, 0))),
        shown_event(DECK, "a", 0)
    );
    assert_eq!(
        core.step(press(DECK, 0)),
        [],
        "a is shown and nothing is before it"
    );

    // a, b and then a: without b, "back" would lead to the screen that is shown.
    let mut core = Core::new(setup(all(), "a"));
    core.step(attach(DECK, "deck"));
    core.step(press(DECK, 1));
    core.step(press(DECK, 1));
    let changed_ = core.step(changed(without_b(), "a"));
    assert_eq!(
        shown(&changed_, DECK).2[0],
        "",
        "back leads nowhere and is dark"
    );
    assert_eq!(core.step(press(DECK, 0)), []);
}
