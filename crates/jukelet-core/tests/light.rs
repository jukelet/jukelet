//! Core scenarios for the brightness of surfaces (F-CS-6): scripted inputs, with time as one of them.

use jukelet_core::light::{Dim, Light};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, SurfaceId};
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::{Placement, Screen};

const DECK: SurfaceId = SurfaceId(1);
const REMOTE: SurfaceId = SurfaceId(2);

/// A node with nine stories on its home screen, so that a deck of six keys has a second page.
fn core(light: Option<Light>) -> Core {
    let placements = (1..=9).map(|number| Placement {
        key: format!("story-{number}").parse().unwrap(),
        order: number,
        label: format!("Story {number}"),
        icon: None,
        item: None,
    });
    Core::new(Setup {
        home: Screen::new("stories".parse().unwrap(), "Stories", placements).unwrap(),
        items: Vec::new(),
        default_output: "living-room".parse().unwrap(),
        transformers: Vec::new(),
        light,
    })
}

/// Awake at 60 per cent; after two minutes without a press, 5 per cent.
fn dimming() -> Option<Light> {
    Some(Light {
        awake: 60,
        dim: Some(Dim { after: 120, to: 5 }),
    })
}

fn attach(surface: SurfaceId) -> Input {
    let grid = Grid::new(2, 3).unwrap();
    Input::SurfaceAttached { surface, grid }
}

fn press(surface: SurfaceId, key: usize) -> Input {
    Input::KeyPressed { surface, key }
}

fn seconds(seconds: u32) -> Input {
    Input::TimePassed {
        millis: seconds * 1000,
    }
}

/// The brightness each surface is told in these outputs.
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

fn events(outputs: &[Output]) -> Vec<Event> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(event) => Some(event.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_surface_that_attaches_is_told_how_bright_to_be() {
    let mut core = core(dimming());
    assert_eq!(told(&core.step(attach(DECK))), [(DECK, 60)]);

    // A node that says nothing about brightness leaves its surfaces as they are, and never dims them.
    let mut silent = self::core(None);
    assert_eq!(told(&silent.step(attach(DECK))), []);
    assert_eq!(silent.step(seconds(100_000)), []);
}

#[test]
fn a_surface_left_alone_dims_once_and_the_first_press_only_wakes_it() {
    let mut core = core(dimming());
    core.step(attach(DECK));

    assert_eq!(core.step(seconds(119)), [], "not yet");
    let dimmed = core.step(seconds(1));
    assert_eq!(events(&dimmed), [Event::SurfaceDimmed { surface: DECK }]);
    assert_eq!(told(&dimmed), [(DECK, 5)]);
    assert_eq!(core.step(seconds(3600)), [], "it is dimmed already");

    // Key 5 turns the page on an awake deck. On a dimmed one it wakes the deck and does nothing else.
    let woke = core.step(press(DECK, 5));
    assert_eq!(events(&woke), [Event::SurfaceWoke { surface: DECK }]);
    assert_eq!(told(&woke), [(DECK, 60)]);
    assert_eq!(woke.len(), 2, "no page is turned and no tiles are sent");

    // The next press is a press.
    let turned = core.step(press(DECK, 5));
    assert_eq!(
        events(&turned),
        [Event::PageTurned {
            surface: DECK,
            page: 1
        }]
    );
    assert_eq!(told(&turned), []);
}

#[test]
fn every_press_starts_the_wait_again() {
    let mut core = core(dimming());
    core.step(attach(DECK));

    core.step(seconds(100));
    // A press that leads nowhere is still someone at the deck.
    assert_eq!(core.step(press(DECK, 0)), []);
    assert_eq!(
        core.step(seconds(100)),
        [],
        "200 s since the start, 100 since the press"
    );
    assert_eq!(told(&core.step(seconds(20))), [(DECK, 5)]);
}

#[test]
fn each_surface_waits_by_itself() {
    let mut core = core(dimming());
    core.step(attach(DECK));
    core.step(seconds(60));
    core.step(attach(REMOTE));

    assert_eq!(told(&core.step(seconds(60))), [(DECK, 5)]);
    assert_eq!(told(&core.step(seconds(60))), [(REMOTE, 5)]);

    // Waking one leaves the other dimmed.
    assert_eq!(told(&core.step(press(REMOTE, 0))), [(REMOTE, 60)]);
    assert_eq!(told(&core.step(press(DECK, 0))), [(DECK, 60)]);
}

#[test]
fn a_surface_that_comes_back_is_awake() {
    let mut core = core(dimming());
    core.step(attach(DECK));
    core.step(seconds(120));

    core.step(Input::SurfaceDetached { surface: DECK });
    assert_eq!(core.step(seconds(500)), [], "nothing to dim");
    assert_eq!(told(&core.step(attach(DECK))), [(DECK, 60)]);
    // Its first press is a press: it was plugged in a moment ago.
    assert_eq!(
        events(&core.step(press(DECK, 5))),
        [Event::PageTurned {
            surface: DECK,
            page: 1
        }]
    );
}

#[test]
fn a_brightness_without_dimming_is_set_once() {
    let mut core = core(Some(Light {
        awake: 40,
        dim: None,
    }));
    assert_eq!(told(&core.step(attach(DECK))), [(DECK, 40)]);
    assert_eq!(core.step(seconds(100_000)), []);
    assert_eq!(told(&core.step(press(DECK, 0))), []);
}

#[test]
fn time_in_small_steps_adds_up() {
    let mut core = core(dimming());
    core.step(attach(DECK));
    let mut dimmed_after = None;
    for step in 1..=1300 {
        if !core.step(Input::TimePassed { millis: 100 }).is_empty() {
            dimmed_after = Some(step);
            break;
        }
    }
    assert_eq!(
        dimmed_after,
        Some(1200),
        "two minutes in tenths of a second"
    );
}
