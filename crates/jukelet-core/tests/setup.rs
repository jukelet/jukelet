//! Core scenarios for a configuration that changes while the node runs (ADR 0005, S-25): the new setup takes
//! the place of the old one in one step, and only what it changes shows.

use jukelet_core::light::{Dim, Light};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Placement, Screen, Target};
use jukelet_domain::tile::Live;
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const REMOTE: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// A story that an HTTP speaker can play.
fn story(number: usize) -> Item {
    let external = format!("story-{number}");
    Item {
        id: ItemId::derive(&"radio".parse().unwrap(), &external),
        title: format!("Story {number}"),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Https,
            url: format!("https://stream.example/{external}"),
            encoding: Encoding::default(),
            live: true,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A setup whose home screen has these stories, each named after itself or as `renamed` says.
fn setup(
    stories: &[usize],
    renamed: &[(usize, &str)],
    output: &str,
    light: Option<Light>,
) -> Setup {
    let placements = stories.iter().map(|&number| Placement {
        key: format!("story-{number}").parse().unwrap(),
        order: number as i32,
        label: renamed
            .iter()
            .find(|(story, _)| *story == number)
            .map_or_else(|| format!("Story {number}"), |(_, name)| (*name).into()),
        icon: None,
        target: Some(Target::Item(story(number).id)),
        gestures: Default::default(),
    });
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                key("stories"),
            )),
            output: key(output),
            light,
        }],
        screens: BTreeMap::from([(
            key("stories"),
            Screen::new(key("stories"), "Stories", placements).unwrap(),
        )]),
        items: stories.iter().map(|&number| story(number)).collect(),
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

fn nine() -> Vec<usize> {
    (1..=9).collect()
}

fn changed(setup: Setup) -> Input {
    Input::SetupChanged {
        setup: Box::new(setup),
    }
}

fn attach(surface: SurfaceId) -> Input {
    let grid = Grid::new(2, 3).unwrap();
    Input::SurfaceAttached {
        surface,
        grid,
        name: format!("{surface:?}"),
        station: "home".parse().unwrap(),
    }
}

fn speaker(output: &str) -> Input {
    Input::OutputAttached {
        output: key(output),
        accepts: Accepts {
            schemes: [Scheme::Http, Scheme::Https].into(),
            ..Accepts::default()
        },
    }
}

/// The labels each surface is shown in these outputs, with the page they are of.
fn shown(outputs: &[Output]) -> Vec<(SurfaceId, usize, Vec<String>)> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface,
                page,
                tiles,
                ..
            }) => {
                let labels = tiles.iter().map(|tile| tile.label.clone());
                Some((
                    *surface,
                    *page,
                    labels.filter(|label| !label.is_empty()).collect(),
                ))
            }
            _ => None,
        })
        .collect()
}

/// The key of a surface that shows this label, in what the surface was last sent.
fn key_of(outputs: &[Output], label: &str) -> usize {
    outputs
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => {
                tiles.iter().position(|tile| tile.label == label)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no tile says {label:?}"))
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

fn told(outputs: &[Output]) -> Vec<(SurfaceId, u8)> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Effect(Effect::SetBrightness { surface, percent }) => {
                Some((*surface, *percent))
            }
            _ => None,
        })
        .collect()
}

/// Turns the surface to its next page and returns what it is shown there.
fn next_page(core: &mut Core, surface: SurfaceId) -> Vec<Output> {
    // The paging key of a full page is its last key.
    let outputs = core.step(Input::KeyPressed { surface, key: 5 });
    assert!(
        matches!(events(&outputs)[..], [Event::PageTurned { .. }]),
        "{outputs:?}"
    );
    outputs
}

#[test]
fn only_the_surfaces_whose_tiles_change_are_redrawn() {
    let mut core = Core::new(setup(&nine(), &[], "living-room", None));
    let first = core.step(attach(DECK));
    core.step(attach(REMOTE));
    let second = next_page(&mut core, REMOTE);
    let (on_first, on_second) = (&shown(&first)[0].2, &shown(&second)[0].2);
    assert!(on_first.contains(&"Story 1".into()), "{on_first:?}");
    // A story that only the second page shows.
    let other: usize = on_second[0].trim_start_matches("Story ").parse().unwrap();
    assert!(!on_first.contains(&on_second[0]));

    // The same setup again changes nothing and shows nothing.
    assert_eq!(
        core.step(changed(setup(&nine(), &[], "living-room", None))),
        []
    );

    // A story of the second page is renamed: the surface on the first page is left alone.
    let renamed = [(other, "Another name")];
    let outputs = core.step(changed(setup(&nine(), &renamed, "living-room", None)));
    let redrawn = shown(&outputs);
    assert_eq!(redrawn.len(), 1, "{redrawn:?}");
    assert_eq!((redrawn[0].0, redrawn[0].1), (REMOTE, 1));
    assert!(redrawn[0].2.contains(&"Another name".into()));
    assert_eq!(
        events(&outputs),
        [],
        "a redrawn screen is no event of the node"
    );

    // One of the first page: the other surface.
    let renamed = [(other, "Another name"), (1, "The first")];
    let outputs = core.step(changed(setup(&nine(), &renamed, "living-room", None)));
    let surfaces: Vec<SurfaceId> = shown(&outputs).iter().map(|shown| shown.0).collect();
    assert_eq!(surfaces, [DECK]);
}

#[test]
fn a_surface_stays_on_its_page_while_the_screen_has_it() {
    let mut core = Core::new(setup(&nine(), &[], "living-room", None));
    core.step(attach(DECK));
    next_page(&mut core, DECK);

    // The screen shrinks to one page: the surface shows that page, and the node says that it turned.
    let outputs = core.step(changed(setup(&[1, 2, 3], &[], "living-room", None)));
    assert_eq!(
        events(&outputs),
        [Event::PageTurned {
            surface: DECK,
            page: 0
        }]
    );
    assert_eq!(
        shown(&outputs),
        [(
            DECK,
            0,
            vec!["Story 1".into(), "Story 2".into(), "Story 3".into()]
        )]
    );
    // It grows again: the surface stays where it is.
    let outputs = core.step(changed(setup(&nine(), &[], "living-room", None)));
    assert_eq!(shown(&outputs)[0].1, 0);
    assert_eq!(events(&outputs), []);
}

/// A client shows "page 1 of 2" from what the surface was sent, so a screen that gains or loses a page is
/// sent again, also to a surface whose own page looks the same.
#[test]
fn a_surface_learns_that_its_screen_has_more_or_fewer_pages() {
    let pages = |outputs: &[Output]| {
        outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { page, pages, .. }) => Some((*page, *pages)),
            _ => None,
        })
    };
    let stories = |count: usize| (1..=count).collect::<Vec<_>>();
    let mut core = Core::new(setup(&stories(8), &[], "living-room", None));
    let first = core.step(attach(DECK));
    let (_, count) = pages(&first).unwrap();
    assert!(count > 1);

    // More stories until the screen has another page; the first page shows the same stories all along.
    let mut more = 8;
    let grown = loop {
        more += 1;
        let outputs = core.step(changed(setup(&stories(more), &[], "living-room", None)));
        if let Some(told) = pages(&outputs) {
            break told;
        }
        assert!(more < 30, "the screen never gained a page");
    };
    assert_eq!(grown, (0, count + 1));
    assert_eq!(
        pages(&core.step(changed(setup(&stories(8), &[], "living-room", None)))),
        Some((0, count))
    );
}

#[test]
fn what_plays_goes_on_and_the_next_press_follows_the_new_setup() {
    let mut core = Core::new(setup(&[1, 2], &[], "living-room", None));
    core.step(speaker("living-room"));
    core.step(speaker("kitchen"));
    let tiles = core.step(attach(DECK));
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: key_of(&tiles, "Story 1"),
    });
    assert!(matches!(
        events(&outputs)[..],
        [Event::PlayRequested { .. }]
    ));

    // Story 1 leaves the screen and presses now play in the kitchen. The living room is not told to stop.
    let outputs = core.step(changed(setup(&[2, 3], &[], "kitchen", None)));
    assert_eq!(events(&outputs), []);
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::Stop { .. }))),
        "{outputs:?}"
    );
    // Its transport is still followed to the end. It played first: a start that stops before it is audible did
    // not play, which is another story (`busy.rs`).
    core.step(Input::TransportChanged {
        output: key("living-room"),
        play: PlayId(1),
        state: Transport::Playing,
    });
    let outputs = core.step(Input::TransportChanged {
        output: key("living-room"),
        play: PlayId(1),
        state: Transport::Stopped,
    });
    assert_eq!(
        events(&outputs),
        [Event::PlaybackChanged {
            output: key("living-room"),
            item: story(1).id,
            state: Transport::Stopped
        }]
    );

    // A press plays an item of the new setup on the new output.
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 1,
    });
    assert_eq!(
        events(&outputs),
        [Event::PlayRequested {
            surface: Some(DECK),
            output: key("kitchen"),
            item: story(3).id
        }]
    );
}

#[test]
fn the_mark_of_a_refused_press_does_not_outlive_the_setup() {
    // No output is attached, so a press is refused and its key is marked.
    let mut core = Core::new(setup(&[1, 2], &[], "living-room", None));
    core.step(attach(DECK));
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    let marked = |outputs: &[Output]| {
        outputs.iter().any(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => {
                tiles.iter().any(|tile| tile.live == Live::Refused)
            }
            _ => false,
        })
    };
    assert!(marked(&outputs));
    // The key may show something else now; the surface is redrawn without the mark.
    let outputs = core.step(changed(setup(
        &[2, 1],
        &[(2, "Second")],
        "living-room",
        None,
    )));
    assert_eq!(shown(&outputs).len(), 1);
    assert!(!marked(&outputs));
}

/// The mark of a refused press stays through a setup in which every key means and plays what it did, and goes when
/// an item behind the keys changed, as the node finds every minute (D20): a key that did not play may play now
/// (found by the reviews of C5).
#[test]
fn the_mark_of_a_refused_press_goes_only_with_what_the_keys_play() {
    let marked = |outputs: &[Output]| {
        outputs.iter().any(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => {
                tiles.iter().any(|tile| tile.live == Live::Refused)
            }
            _ => false,
        })
    };
    let mut core = Core::new(setup(&[1, 2], &[], "living-room", None));
    core.step(attach(DECK));
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    // Only the ceiling of the volume changes: nothing is redrawn.
    let mut ceiling = setup(&[1, 2], &[], "living-room", None);
    ceiling.stations[0].profiles = Profiles::one(
        Profile::new("family".parse().unwrap(), "Family", key("stories")).with_volume_ceiling(80),
    );
    assert!(shown(&core.step(changed(ceiling))).is_empty());
    let mut removed = setup(&[1, 2], &[], "living-room", None);
    removed.stations[0].profiles = Profiles::one(
        Profile::new("family".parse().unwrap(), "Family", key("stories")).with_volume_ceiling(80),
    );
    removed.items.remove(1);
    let outputs = core.step(changed(removed));
    assert_eq!(shown(&outputs).len(), 1);
    assert!(!marked(&outputs), "{outputs:?}");
}

#[test]
fn a_changed_brightness_wakes_every_surface_and_tells_it() {
    let light = |awake, to| {
        Some(Light {
            awake,
            dim: Some(Dim { after: 120, to }),
        })
    };
    let with = |light| changed(setup(&[1], &[], "living-room", light));
    let mut core = Core::new(setup(&[1], &[], "living-room", light(60, 5)));
    core.step(attach(DECK));
    core.step(attach(REMOTE));
    // The remote takes no brightness; the deck dims.
    core.step(Input::BrightnessNotSet { surface: REMOTE });
    let outputs = core.step(Input::TimePassed { millis: 120_000 });
    assert_eq!(told(&outputs), [(DECK, 5)]);

    // The same brightness: nothing, and the deck stays dimmed.
    assert_eq!(core.step(with(light(60, 5))), []);

    // Another one: the deck is awake at the new brightness, and counts its two minutes from now.
    let outputs = core.step(with(light(80, 10)));
    assert_eq!(events(&outputs), [Event::SurfaceWoke { surface: DECK }]);
    assert_eq!(told(&outputs), [(DECK, 80)]);
    assert_eq!(told(&core.step(Input::TimePassed { millis: 119_000 })), []);
    assert_eq!(
        told(&core.step(Input::TimePassed { millis: 1_000 })),
        [(DECK, 10)]
    );

    // No brightness any more: a dimmed deck is not left dark, and nothing dims after that.
    let outputs = core.step(with(None));
    assert_eq!(events(&outputs), [Event::SurfaceWoke { surface: DECK }]);
    assert_eq!(told(&outputs), [(DECK, 80)]);
    assert!(!core.waits());
    // An awake deck is left as it is.
    core.step(with(light(40, 0)));
    assert_eq!(told(&core.step(with(None))), []);
}
