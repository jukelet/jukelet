//! Core scenarios for the now-playing widget (F-ACT-6, roadmap 0.1): in a slot of a layout template and as a
//! placement, on every page and screen, on surfaces of different grids, on a dimmed surface and on one that comes
//! back, and under a configuration that changes. Only surfaces whose tiles change are sent tiles.

use jukelet_core::light::{Dim, Light};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, STARTING_TIMEOUT, Setup, StationSetup, SurfaceId,
    Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Screen, Slot, SlotContent, Target};
use jukelet_domain::tile::{Icon, Live, Tile, Widget};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const XL: SurfaceId = SurfaceId(2);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn speaker() -> ConfigKey {
    key("living-room")
}

fn radio(name: &str, title: &str) -> Item {
    Item {
        id: ItemId::derive(&"radio".parse().unwrap(), name),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://stream.example/{name}.aac"),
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

fn sam() -> Item {
    radio("sam", "Wielki pożar")
}

fn jazz() -> Item {
    radio("jazz", "Kind of Blue")
}

fn emoji(text: &str) -> Option<Icon> {
    Some(Icon::Emoji(text.into()))
}

fn placement(key: &str, order: i32, icon: Option<Icon>, label: &str, target: Target) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: label.into(),
        icon,
        target: Some(target),
        gestures: Default::default(),
    }
}

/// Two screens. The stories show the fire engine, the jazz, the way to the music, and the template's now-playing
/// slot at the bottom right. The music screen opts out of the template and has "back" and the widget as a
/// placement, which shows "Cisza" with a note while nothing plays.
fn screens(sam_icon: Option<Icon>) -> BTreeMap<ConfigKey, Screen> {
    let now = Slot {
        key: "now".parse().unwrap(),
        anchor: "bottom-right".parse().unwrap(),
        content: SlotContent::Widget(Widget::NowPlaying),
        label: String::new(),
        icon: None,
        gestures: Default::default(),
    };
    let stories = Screen::new(
        key("stories"),
        "Bajki",
        [
            placement("sam", 10, sam_icon, "", Target::Item(sam().id)),
            placement("jazz", 20, None, "", Target::Item(jazz().id)),
            placement("to-music", 30, None, "", Target::Screen(key("music"))),
        ],
    )
    .unwrap()
    .with_slots([now]);
    let music = Screen::new(
        key("music"),
        "Muzyka",
        [
            placement("back", 0, None, "", Target::Action(Action::Back)),
            placement(
                "playing",
                10,
                emoji("🎵"),
                "Cisza",
                Target::Widget(Widget::NowPlaying),
            ),
        ],
    )
    .unwrap();
    BTreeMap::from([(key("stories"), stories), (key("music"), music)])
}

fn setup(screens: BTreeMap<ConfigKey, Screen>, light: Option<Light>) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::one(Profile::new(
                "family".parse().unwrap(),
                "Family",
                key("stories"),
            )),
            output: speaker(),
            light,
        }],
        screens,
        items: vec![sam(), jazz()],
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

/// A node with a deck of 2 × 3 keys and the speaker.
fn node(light: Option<Light>) -> Core {
    let mut core = Core::new(setup(screens(emoji("🚒")), light));
    attach(&mut core, DECK, 2, 3, "deck");
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core
}

fn attach(core: &mut Core, surface: SurfaceId, rows: u8, columns: u8, name: &str) -> Vec<Output> {
    core.step(Input::SurfaceAttached {
        surface,
        grid: Grid::new(rows, columns).unwrap(),
        name: name.into(),
        station: "home".parse().unwrap(),
    })
}

fn press(surface: SurfaceId, key: usize) -> Input {
    Input::KeyPressed { surface, key }
}

fn report(play: u64, state: Transport) -> Input {
    Input::TransportChanged {
        output: speaker(),
        play: PlayId(play),
        state,
    }
}

/// The tiles these outputs send a surface, if they send it any.
fn tiles(outputs: &[Output], surface: SurfaceId) -> Option<Vec<Tile>> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: to, tiles, ..
        }) if *to == surface => Some(tiles.clone()),
        _ => None,
    })
}

/// The widget showing nothing, in a slot: a dark key that says what it is.
fn nothing() -> Tile {
    Tile {
        widget: Some(Widget::NowPlaying),
        ..Tile::default()
    }
}

/// The widget showing the fire engine in this state, with the icon of the placement that was pressed.
fn showing_sam(live: Live) -> Tile {
    Tile {
        icon: emoji("🚒"),
        label: "Wielki pożar".into(),
        live,
        widget: Some(Widget::NowPlaying),
        ..Tile::default()
    }
}

#[test]
fn the_widget_follows_what_plays_from_the_press_to_the_end() {
    let mut core = node(None);
    core.step(Input::SurfaceDetached { surface: DECK });
    let deck = tiles(&attach(&mut core, DECK, 2, 3, "deck"), DECK).unwrap();
    assert_eq!(deck[5], nothing(), "the slot at the bottom right");

    // The press: the pressed tile and the widget are busy in the same step, as feedback.
    let outputs = core.step(press(DECK, 0));
    let deck = tiles(&outputs, DECK).unwrap();
    assert_eq!(deck[0].live, Live::Starting);
    assert_eq!(deck[5], showing_sam(Live::Starting));

    let deck = tiles(&core.step(report(1, Transport::Playing)), DECK).unwrap();
    assert_eq!(deck[5], showing_sam(Live::Playing));
    let deck = tiles(&core.step(report(1, Transport::Paused)), DECK).unwrap();
    assert_eq!(deck[5], showing_sam(Live::Paused));

    // Another item replaces it; jazz has no icon of its own, so neither has the widget.
    let deck = tiles(&core.step(press(DECK, 1)), DECK).unwrap();
    assert_eq!(
        deck[5],
        Tile {
            label: "Kind of Blue".into(),
            live: Live::Starting,
            widget: Some(Widget::NowPlaying),
            ..Tile::default()
        }
    );
    core.step(report(2, Transport::Playing));
    let deck = tiles(&core.step(report(2, Transport::Stopped)), DECK).unwrap();
    assert_eq!(deck[5], nothing(), "it played and ended");

    // A start that the output stops before it was audible did not play, and the widget says so.
    core.step(press(DECK, 0));
    let deck = tiles(&core.step(report(3, Transport::Stopped)), DECK).unwrap();
    assert_eq!(deck[5], showing_sam(Live::Failed));
}

#[test]
fn the_widget_shows_a_start_that_timed_out_until_the_next_press() {
    let mut core = node(None);
    core.step(press(DECK, 0));
    let millis = u32::try_from(STARTING_TIMEOUT.as_millis()).unwrap();
    let deck = tiles(&core.step(Input::TimePassed { millis }), DECK).unwrap();
    assert_eq!(deck[0].live, Live::Failed);
    assert_eq!(deck[5], showing_sam(Live::Failed));
    // A press on the widget does nothing else.
    let deck = tiles(&core.step(press(DECK, 5)), DECK).unwrap();
    assert_eq!((deck[0].live, &deck[5]), (Live::Idle, &nothing()));
}

#[test]
fn a_press_on_the_widget_does_nothing() {
    let mut core = node(None);
    assert_eq!(core.step(press(DECK, 5)), Vec::new());
    core.step(press(DECK, 0));
    core.step(report(1, Transport::Playing));
    assert_eq!(
        core.step(press(DECK, 5)),
        Vec::new(),
        "it shows, it does not play"
    );
}

#[test]
fn the_widget_is_on_every_screen_that_has_it_and_a_placement_shows_its_own_look_while_nothing_plays()
 {
    let mut core = node(None);
    let music = tiles(&core.step(press(DECK, 2)), DECK).unwrap();
    assert_eq!(
        music[1],
        Tile {
            icon: emoji("🎵"),
            label: "Cisza".into(),
            widget: Some(Widget::NowPlaying),
            ..Tile::default()
        },
        "the placement's label and icon while nothing plays"
    );
    // Back, play, and to the music again: the widget there shows what plays.
    core.step(press(DECK, 0));
    core.step(press(DECK, 0));
    core.step(report(1, Transport::Playing));
    let music = tiles(&core.step(press(DECK, 2)), DECK).unwrap();
    assert_eq!(music[1], showing_sam(Live::Playing));
}

#[test]
fn only_surfaces_whose_tiles_change_are_sent_tiles() {
    let mut core = node(None);
    // An XL on the music screen, which shows neither the fire engine nor, after this, anything that changes when
    // the widget does not.
    attach(&mut core, XL, 4, 8, "xl");
    core.step(press(XL, 2));

    // The press on the deck: the deck changes, and the XL's widget placement too.
    let outputs = core.step(press(DECK, 0));
    assert_eq!(
        tiles(&outputs, DECK).unwrap()[5],
        showing_sam(Live::Starting)
    );
    assert_eq!(tiles(&outputs, XL).unwrap()[1], showing_sam(Live::Starting));

    // Transitioning looks like starting: nobody is sent anything.
    assert_eq!(
        core.step(report(1, Transport::Transitioning)),
        [Output::Event(Event::PlaybackChanged {
            output: speaker(),
            item: sam().id,
            state: Transport::Transitioning
        })]
    );

    // The XL opts its screen out of the widget: a configuration without the placement. The deck is not drawn.
    let mut changed = screens(emoji("🚒"));
    let music = Screen::new(
        key("music"),
        "Muzyka",
        [placement("back", 0, None, "", Target::Action(Action::Back))],
    )
    .unwrap();
    changed.insert(key("music"), music);
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(changed, None)),
    });
    assert_eq!(tiles(&outputs, DECK), None);
    assert_eq!(tiles(&outputs, XL).unwrap()[1], Tile::default());
    let outputs = core.step(report(1, Transport::Playing));
    assert!(tiles(&outputs, DECK).is_some());
    assert_eq!(tiles(&outputs, XL), None);
}

#[test]
fn a_change_of_the_placement_that_started_it_shows_in_the_widget() {
    let mut core = node(None);
    core.step(press(DECK, 0));
    core.step(report(1, Transport::Playing));

    // Another icon on the fire engine: the widget follows the configuration as it is now.
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(screens(emoji("🚑")), None)),
    });
    let deck = tiles(&outputs, DECK).unwrap();
    assert_eq!(deck[5].icon, emoji("🚑"));

    // The placement and its item gone: the widget keeps the title of what still plays, without an icon.
    let mut gone = screens(None);
    let stories = Screen::new(
        key("stories"),
        "Bajki",
        [placement("jazz", 20, None, "", Target::Item(jazz().id))],
    )
    .unwrap()
    .with_slots(gone[&key("stories")].slots().to_vec());
    gone.insert(key("stories"), stories);
    let mut without = setup(gone, None);
    without.items = vec![jazz()];
    let deck = tiles(
        &core.step(Input::SetupChanged {
            setup: Box::new(without),
        }),
        DECK,
    )
    .unwrap();
    assert_eq!(
        deck[5],
        Tile {
            icon: None,
            ..showing_sam(Live::Playing)
        }
    );
    // Nothing changes for a configuration that is the same.
    let again = core.step(Input::SetupChanged {
        setup: Box::new({
            let mut gone = screens(None);
            let stories = Screen::new(
                key("stories"),
                "Bajki",
                [placement("jazz", 20, None, "", Target::Item(jazz().id))],
            )
            .unwrap()
            .with_slots(gone[&key("stories")].slots().to_vec());
            gone.insert(key("stories"), stories);
            let mut same = setup(gone, None);
            same.items = vec![jazz()];
            same
        }),
    });
    assert_eq!(tiles(&again, DECK), None);
}

#[test]
fn a_dimmed_surface_shows_the_widget_change_without_waking() {
    let light = Light {
        awake: 80,
        dim: Some(Dim { after: 10, to: 5 }),
    };
    let mut core = node(Some(light));
    // An API client starts the item, so the deck's own press is not spent; the deck then dims.
    core.step(Input::KeyChosen {
        surface: DECK,
        key: 0,
        gesture: Default::default(),
    });
    let outputs = core.step(Input::TimePassed { millis: 10_000 });
    assert!(outputs.contains(&Output::Event(Event::SurfaceDimmed { surface: DECK })));
    // The time that passed while it dimmed was a tick with the widget on screen: no tiles.
    assert_eq!(tiles(&outputs, DECK), None);

    let outputs = core.step(report(1, Transport::Playing));
    assert_eq!(
        tiles(&outputs, DECK).unwrap()[5],
        showing_sam(Live::Playing)
    );
    assert!(!outputs.iter().any(|output| matches!(
        output,
        Output::Event(Event::SurfaceWoke { .. }) | Output::Effect(Effect::SetBrightness { .. })
    )));
}

#[test]
fn a_surface_that_comes_back_while_something_plays_shows_it() {
    let mut core = node(None);
    core.step(press(DECK, 2));
    core.step(Input::SurfaceDetached { surface: DECK });
    // While the deck is away, an XL starts the jazz.
    attach(&mut core, XL, 4, 8, "xl");
    core.step(press(XL, 1));
    core.step(report(1, Transport::Playing));

    // The deck comes back to the music screen (D7) and its widget shows what plays now.
    let deck = tiles(&attach(&mut core, SurfaceId(3), 2, 3, "deck"), SurfaceId(3)).unwrap();
    assert_eq!(
        deck[1],
        Tile {
            label: "Kind of Blue".into(),
            live: Live::Playing,
            widget: Some(Widget::NowPlaying),
            ..Tile::default()
        }
    );
}

/// The widget slot is on every page of a screen that pages, at the same key.
#[test]
fn the_widget_slot_is_on_every_page() {
    let now = Slot {
        key: "now".parse().unwrap(),
        anchor: "bottom-right".parse().unwrap(),
        content: SlotContent::Widget(Widget::NowPlaying),
        label: String::new(),
        icon: None,
        gestures: Default::default(),
    };
    // Eight stations on a deck of six keys: two pages, the widget at the bottom right of both.
    let items: Vec<Item> = (0..8)
        .map(|index| radio(&format!("station-{index}"), &format!("Station {index}")))
        .collect();
    let placements = (items.iter().enumerate()).map(|(index, item)| {
        placement(
            &format!("p{index}"),
            index as i32,
            None,
            "",
            Target::Item(item.id),
        )
    });
    let stations = Screen::new(key("stories"), "Radio", placements)
        .unwrap()
        .with_slots([now]);
    let mut setup = setup([(key("stories"), stations)].into(), None);
    setup.items = items;
    let mut core = Core::new(setup);
    attach(&mut core, DECK, 2, 3, "deck");
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });

    let deck = tiles(&core.step(press(DECK, 1)), DECK).unwrap();
    let starting = Tile {
        label: "Station 1".into(),
        live: Live::Starting,
        widget: Some(Widget::NowPlaying),
        ..Tile::default()
    };
    assert_eq!(deck[5], starting);
    let next = deck
        .iter()
        .position(|tile| tile.icon == emoji("➡"))
        .unwrap();
    let deck = tiles(&core.step(press(DECK, next)), DECK).unwrap();
    assert_eq!(deck[5], starting, "the next page has it at the same key");
    let deck = tiles(&core.step(report(1, Transport::Playing)), DECK).unwrap();
    assert_eq!(deck[5].live, Live::Playing);
}

/// A widget placement that a fixed variant positions is where the variant puts it on that grid, and where the
/// automatic layout puts it on another.
#[test]
fn a_widget_placement_is_where_a_fixed_variant_puts_it() {
    use jukelet_domain::layout::Position;
    use jukelet_domain::screen::{Layout, Variant};
    let mut screens = screens(emoji("🚒"));
    let music = screens.remove(&key("music")).unwrap();
    let variant = Variant {
        grid: "3x2".parse().unwrap(),
        positions: [("playing".parse().unwrap(), Position { row: 0, column: 2 })].into(),
    };
    screens.insert(
        key("music"),
        music.with_layout(Layout::Fixed(vec![variant])),
    );
    let mut core = Core::new(setup(screens, None));
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    // A deck of 3 × 2 and an XL on the music screen, and a third deck on the stories.
    attach(&mut core, DECK, 2, 3, "deck");
    attach(&mut core, XL, 4, 8, "xl");
    core.step(press(DECK, 2));
    core.step(press(XL, 2));
    let third = SurfaceId(3);
    attach(&mut core, third, 2, 3, "third");

    let outputs = core.step(press(third, 0));
    let starting = showing_sam(Live::Starting);
    assert_eq!(
        tiles(&outputs, DECK).unwrap()[2],
        starting,
        "the variant's key"
    );
    assert_eq!(tiles(&outputs, XL).unwrap()[1], starting, "after 'back'");
}

/// The widget shows the look of the placement that started what plays only while that placement still plays it: a
/// change that keeps the placement's key and gives it another item, removes the placement, or removes its screen
/// leaves the widget with the item's title and no icon (found by the review of B5: the widget showed the other
/// item's label and icon over the first item's state).
#[test]
fn the_widget_shows_the_placements_look_only_while_it_plays_the_item() {
    let title_alone = Tile {
        icon: None,
        ..showing_sam(Live::Playing)
    };
    let stories_with = |placements: Vec<Placement>| {
        let mut screens = screens(emoji("🚒"));
        let slots = screens[&key("stories")].slots().to_vec();
        let stories = Screen::new(key("stories"), "Bajki", placements)
            .unwrap()
            .with_slots(slots);
        screens.insert(key("stories"), stories);
        screens
    };
    let retargeted = stories_with(vec![
        placement("sam", 10, emoji("🎷"), "Jazz!", Target::Item(jazz().id)),
        placement("jazz", 20, None, "", Target::Item(jazz().id)),
    ]);
    let removed = stories_with(vec![placement(
        "jazz",
        20,
        None,
        "",
        Target::Item(jazz().id),
    )]);
    for (case, changed) in [("retargeted", retargeted), ("removed", removed)] {
        let mut core = node(None);
        core.step(press(DECK, 0));
        core.step(report(1, Transport::Playing));
        let outputs = core.step(Input::SetupChanged {
            setup: Box::new(setup(changed, None)),
        });
        let deck = tiles(&outputs, DECK).unwrap();
        assert_eq!(deck[5], title_alone, "{case}");
        assert_eq!(
            deck[0].live,
            Live::Idle,
            "{case}: the placement plays something else"
        );
    }

    // The screen of the placement gone: a deck on the music screen keeps showing the fire engine's title.
    let mut core = Core::new(setup(screens(emoji("🚒")), None));
    attach(&mut core, DECK, 2, 3, "deck");
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(press(DECK, 0));
    core.step(report(1, Transport::Playing));
    core.step(press(DECK, 2));
    let mut music_home = screens(emoji("🚒"));
    music_home.remove(&key("stories"));
    let mut changed = setup(music_home, None);
    changed.stations[0].profiles = Profiles::one(Profile::new(
        "family".parse().unwrap(),
        "Family",
        key("music"),
    ));
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(changed),
    });
    assert_eq!(tiles(&outputs, DECK).unwrap()[1], title_alone);
}
