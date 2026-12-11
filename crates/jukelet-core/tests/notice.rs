//! Core scenarios for a notice that the host shows on every surface for a while, such as the setup code of a node
//! without users (ADR 0023): scripted inputs, with time as one of them.

use jukelet_core::light::{Dim, Light};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Notice, Output, Setup, StationSetup, SurfaceId, Taken,
};
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::{Placement, Screen, ScreenId};
use jukelet_domain::tile::Icon;
use std::collections::BTreeMap;

/// A deck of three rows of five keys in the living room.
const DECK: SurfaceId = SurfaceId(1);
/// A second deck alike in the living room.
const OTHER: SurfaceId = SurfaceId(2);
/// A deck of two rows of three keys in the kitchen.
const MINI: SurfaceId = SurfaceId(3);

const TWO_MINUTES: u64 = 120_000;

/// Two stations, each with twenty stories on its home screen; with `dims`, surfaces that dim after a minute without a
/// press.
fn core_dimming(dims: bool) -> Core {
    let placements = (1..=20).map(|number| Placement {
        key: format!("story-{number}").parse().unwrap(),
        order: number,
        label: format!("Story {number}"),
        icon: None,
        target: None,
        gestures: Default::default(),
    });
    let station = |key: &str, output: &str| StationSetup {
        light: dims.then_some(Light {
            awake: 60,
            dim: Some(Dim { after: 60, to: 5 }),
        }),
        ..StationSetup::new(
            key.parse().unwrap(),
            Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                "stories".parse().unwrap(),
            )),
            output.parse().unwrap(),
        )
    };
    let mut core = Core::new(Setup {
        stations: vec![
            station("living-room", "speaker"),
            station("kitchen", "radio"),
        ],
        screens: BTreeMap::from([(
            "stories".parse().unwrap(),
            Screen::new("stories".parse().unwrap(), "Stories", placements).unwrap(),
        )]),
        ..Default::default()
    });
    for (surface, rows, columns, station) in [
        (DECK, 3, 5, "living-room"),
        (OTHER, 3, 5, "living-room"),
        (MINI, 2, 3, "kitchen"),
    ] {
        core.step(Input::SurfaceAttached {
            surface,
            grid: Grid::new(rows, columns).unwrap(),
            name: format!("{surface:?}"),
            station: station.parse().unwrap(),
        });
    }
    core
}

fn core() -> Core {
    core_dimming(false)
}

fn code(groups: [&str; 2]) -> Notice {
    Notice {
        name: "Setup".into(),
        words: "Setup code".into(),
        groups: groups.map(String::from).into(),
    }
}

fn show(groups: [&str; 2]) -> Input {
    Input::ShowNotice {
        notice: code(groups),
        millis: TWO_MINUTES,
    }
}

fn seconds(seconds: u32) -> Input {
    Input::TimePassed {
        millis: seconds * 1000,
    }
}

/// What the surface was sent in these outputs: its screen and what each key shows, a character as itself.
fn shown(outputs: &[Output], surface: SurfaceId) -> Option<(ScreenId, Vec<String>)> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: to,
            screen,
            tiles,
            ..
        }) if *to == surface => Some((
            screen.clone(),
            (tiles.iter())
                .map(|tile| match (&tile.icon, tile.label.as_str()) {
                    (Some(Icon::Character(character)), "") => character.to_string(),
                    (_, label) => label.to_owned(),
                })
                .collect(),
        )),
        _ => None,
    })
}

fn screen_of(outputs: &[Output], surface: SurfaceId) -> Option<ScreenId> {
    shown(outputs, surface).map(|(screen, _)| screen)
}

#[test]
fn a_notice_shows_its_characters_one_a_key_where_there_is_room_and_by_groups_elsewhere() {
    let mut core = core();
    assert!(!core.waits(), "nothing counts the time yet");
    let outputs = core.step(show(["7KQM", "2XRB"]));

    // Fifteen keys: the words on the first row, each group on a row of its own, one character a key, in the middle.
    let (screen, keys) = shown(&outputs, DECK).unwrap();
    assert_eq!(screen, ScreenId::Notice);
    assert_eq!(
        keys,
        [
            "Setup code",
            "",
            "",
            "",
            "", //
            "7",
            "K",
            "Q",
            "M",
            "", //
            "2",
            "X",
            "R",
            "B",
            "",
        ]
    );
    assert_eq!(shown(&outputs, OTHER).unwrap().1, keys);
    // Six keys have no room for a group on a row: each group is a key of its own, and nothing turns a page.
    let (screen, keys) = shown(&outputs, MINI).unwrap();
    assert_eq!(screen, ScreenId::Notice);
    assert_eq!(keys, ["Setup code", "7KQM", "2XRB", "", "", ""]);
    assert!(core.waits(), "the notice counts its time");
}

#[test]
fn a_press_on_a_notice_leaves_it_on_its_surface_only_and_does_nothing_else() {
    let mut core = core();
    // The deck shows the second page of the stories before the notice.
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 14,
    });
    core.step(show(["7KQM", "2XRB"]));

    let left = core.step(Input::KeyPressed {
        surface: DECK,
        key: 6,
    });
    assert_eq!(
        core.acts().iter().map(|act| act.taken).collect::<Vec<_>>(),
        [Taken::Notice]
    );
    assert!(left.contains(&Output::Event(Event::ScreenShown {
        surface: DECK,
        screen: ScreenId::Library("stories".parse().unwrap()),
        page: 1,
    })));
    assert_eq!(
        screen_of(&left, DECK),
        Some(ScreenId::Library("stories".parse().unwrap()))
    );
    assert_eq!(shown(&left, OTHER), None, "the other deck still shows it");
    assert!(core.waits());

    // A key chosen through the API leaves it as well; once no surface shows it, it is over.
    core.step(Input::KeyChosen {
        surface: OTHER,
        key: 0,
        gesture: jukelet_core::Gesture::Press,
    });
    let last = core.step(Input::KeyPressed {
        surface: MINI,
        key: 1,
    });
    assert_eq!(
        screen_of(&last, MINI),
        Some(ScreenId::Library("stories".parse().unwrap()))
    );
    assert!(!core.waits(), "no surface shows the notice");
    assert_eq!(core.step(seconds(120)).len(), 0, "nothing is left to end");
}

#[test]
fn a_notice_keeps_its_surfaces_lit_for_its_time_and_then_leaves_them() {
    let mut core = core_dimming(true);
    // The kitchen's deck dimmed before the notice; the notice wakes it.
    let dimmed = core.step(seconds(60));
    assert!(dimmed.contains(&Output::Event(Event::SurfaceDimmed { surface: MINI })));
    let outputs = core.step(show(["7KQM", "2XRB"]));
    assert!(outputs.contains(&Output::Event(Event::SurfaceWoke { surface: MINI })));
    assert!(outputs.contains(&Output::Effect(Effect::SetBrightness {
        surface: MINI,
        percent: 60
    })));

    // Surfaces that show it do not dim while it lasts; one that left it does.
    core.step(Input::KeyPressed {
        surface: OTHER,
        key: 0,
    });
    // The host tells the time in small steps while something waits for it.
    let passed: Vec<Output> = (0..90).flat_map(|_| core.step(seconds(1))).collect();
    assert!(passed.contains(&Output::Event(Event::SurfaceDimmed { surface: OTHER })));
    assert!(!passed.contains(&Output::Event(Event::SurfaceDimmed { surface: DECK })));
    assert!(!passed.contains(&Output::Event(Event::SurfaceDimmed { surface: MINI })));

    // Two minutes after it was shown it is over: every surface shows what it showed before.
    let ended: Vec<Output> = (0..30).flat_map(|_| core.step(seconds(1))).collect();
    for surface in [DECK, MINI] {
        assert!(
            ended.contains(&Output::Event(Event::ScreenShown {
                surface,
                screen: ScreenId::Library("stories".parse().unwrap()),
                page: 0,
            })),
            "{surface:?}: {ended:?}"
        );
    }
}

#[test]
fn a_notice_that_changes_is_shown_anew_where_it_is_shown_and_ends_when_asked() {
    let mut core = core();
    core.step(show(["7KQM", "2XRB"]));
    core.step(Input::KeyPressed {
        surface: OTHER,
        key: 0,
    });

    let changed = core.step(Input::ChangeNotice {
        notice: code(["H4NW", "9P0D"]),
    });
    assert_eq!(shown(&changed, DECK).unwrap().1[5..9], ["H", "4", "N", "W"]);
    assert_eq!(
        shown(&changed, MINI).unwrap().1[..3],
        ["Setup code", "H4NW", "9P0D"]
    );
    assert_eq!(shown(&changed, OTHER), None, "it left the notice");
    // The change keeps the time: what is left of the two minutes.
    core.step(seconds(100));
    assert!(core.waits());

    let ended = core.step(Input::EndNotice);
    assert_eq!(
        screen_of(&ended, DECK),
        Some(ScreenId::Library("stories".parse().unwrap()))
    );
    assert_eq!(
        screen_of(&ended, MINI),
        Some(ScreenId::Library("stories".parse().unwrap()))
    );
    assert!(!core.waits());
    assert_eq!(
        core.step(Input::ChangeNotice {
            notice: code(["AAAA", "BBBB"]),
        }),
        [],
        "no notice is shown to change"
    );

    // Shown again, it is shown where it was left too, for its whole time.
    let again = core.step(show(["7KQM", "2XRB"]));
    assert_eq!(screen_of(&again, OTHER), Some(ScreenId::Notice));
    core.step(seconds(119));
    assert!(core.waits());
}
