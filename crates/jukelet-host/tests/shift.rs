//! A station's shift: how many device pixels what is drawn on the keys of its surfaces is moved, for a device whose
//! image is off-centre against its key windows (ADR 0022: the render profile; plan for 0.1, section 4: the frame on
//! the owner's Stream Deck XL, clipped on the left of keys at both sides of the deck).

mod common;

use common::*;
use jukelet_core::config::{Config, Shift};
use jukelet_domain::tile::{Icon, Live, Tile};
use jukelet_host::config::{Layer, Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_simulators::VirtualSurface;
use jukelet_render::{FontSet, Profile, Theme, render};
use std::cell::RefCell;
use std::rc::Rc;

/// Two decks with keys of 72 and 96 pixels, both on the stories of [`HOUSEHOLD`].
fn two_sizes() -> String {
    HOUSEHOLD.replacen(
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n",
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n      \
         - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 96 } }\n",
        1,
    )
}

/// [`HOUSEHOLD`] with `lines` written under the station's default profile.
fn with_station(document: &str, lines: &str) -> String {
    document.replacen(
        "    default-profile: family\n",
        &format!("    default-profile: family\n{lines}"),
        1,
    )
}

fn config(document: &str) -> Config {
    parse(document, "home.yaml").expect("the document is valid")
}

fn problems(document: &str) -> Vec<String> {
    parse(document, "home.yaml")
        .unwrap_err()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn drawn(tile: &Tile, profile: Profile) -> Option<Image> {
    let image = render(tile, None, &profile, &Theme::default(), &FontSet::bundled()).unwrap();
    Some(Image {
        width: profile.size,
        height: profile.size,
        rgb: image.as_rgb().to_vec(),
    })
}

fn sam(live: Live) -> Tile {
    Tile {
        icon: Some(Icon::Emoji("🚒".into())),
        label: "Wielki pożar".into(),
        live,
        ..Tile::default()
    }
}

#[test]
fn a_shift_is_read_and_a_value_that_cannot_be_one_is_refused_at_its_line() {
    assert_eq!(
        config(HOUSEHOLD).station.shift,
        Shift::default(),
        "nothing moved"
    );
    let document = with_station(HOUSEHOLD, "    shift: { right: 1, down: -2 }\n");
    assert_eq!(
        config(&document).station.shift,
        Shift { right: 1, down: -2 }
    );
    // Either value alone; the other is 0.
    let down = with_station(HOUSEHOLD, "    shift: { down: 1 }\n");
    assert_eq!(config(&down).station.shift, Shift { right: 0, down: 1 });
    // The extremes are allowed.
    let extremes = with_station(HOUSEHOLD, "    shift: { right: -8, down: 8 }\n");
    assert_eq!(
        config(&extremes).station.shift,
        Shift { right: -8, down: 8 }
    );

    let wrong = with_station(HOUSEHOLD, "    shift:\n      right: 9\n      down: -96\n");
    assert_eq!(
        problems(&wrong),
        [
            "home.yaml:14:14: stations.demo.shift.right: a shift is from -8 to 8 pixels; found 9",
            "home.yaml:15:13: stations.demo.shift.down: a shift is from -8 to 8 pixels; found -96",
        ]
    );
}

#[test]
fn a_shift_of_the_wrong_kind_is_refused_at_its_line() {
    let cases = [
        (
            "{ right: one }",
            "home.yaml:13:21: stations.demo.shift.right: invalid type: string \"one\", expected i16",
        ),
        (
            "{ down: 1.5 }",
            "home.yaml:13:20: stations.demo.shift.down: invalid type: floating point `1.5`, expected i16",
        ),
        (
            "1",
            "home.yaml:13:12: stations.demo.shift: invalid type: integer `1`, expected struct ShiftDocument",
        ),
        (
            "{ left: 1 }",
            "home.yaml:13:14: stations.demo.shift.left: unknown field `left`, expected `right` or `down`",
        ),
        (
            "{ right: 100000 }",
            "home.yaml:13:21: stations.demo.shift.right: invalid value: integer `100000`, expected i16",
        ),
    ];
    for (shift, expected) in cases {
        let document = with_station(HOUSEHOLD, &format!("    shift: {shift}\n"));
        assert_eq!(problems(&document), [expected], "{shift}");
    }
}

/// The hand-written file moves the tiles one pixel right and down; the managed layer overrides one of the two values
/// alone, as the owner may try it through the API, and the other stays as the file says. Every key of both decks is
/// drawn again, at each deck's size, and the browser gets the same image; dropping the override draws them as before.
#[test]
fn a_shift_overridden_on_a_running_node_draws_every_key_again_moved() {
    let file = with_station(
        &two_sizes(),
        "    hidden-edge: 2\n    shift: { right: 1, down: 1 }\n",
    );
    let layers = |managed: Option<&str>| {
        let layers = Layers::new().with(Layer::Files, "home.yaml", file.as_str());
        match managed {
            Some(managed) => layers.with(Layer::Managed, "managed.yaml", managed),
            None => layers,
        }
    };
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&file), &plugins, None).unwrap();
    let decks = plugins.surfaces.borrow().clone();
    let (small, large) = (&decks[0], &decks[1]);
    small.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let image = |deck: &Rc<RefCell<VirtualSurface>>| deck.borrow().image("deck", 0, 0).cloned();
    let profile = |size, right, down| Profile::hiding(size, 2).shifted(right, down);
    assert_eq!(image(small), drawn(&sam(Live::Starting), profile(72, 1, 1)));
    assert_eq!(image(large), drawn(&sam(Live::Starting), profile(96, 1, 1)));
    let received = || {
        (
            small.borrow().received("deck"),
            large.borrow().received("deck"),
        )
    };
    let before = received();

    // The same configuration again changes no image and sends none.
    let same = layers(None).config().unwrap();
    assert_eq!(node.apply(&same, &plugins), Ok(false));
    assert_eq!(received(), before);

    let one_value = "schema: 1\nstations:\n  demo:\n    shift: { right: -2 }\n";
    let overridden = layers(Some(one_value));
    let overrides = overridden.overrides().unwrap();
    assert_eq!(overrides.len(), 1, "one value: {overrides:?}");
    let config = overridden.config().expect("the override is valid");
    assert_eq!(config.station.shift, Shift { right: -2, down: 1 });
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(
        image(small),
        drawn(&sam(Live::Starting), profile(72, -2, 1))
    );
    assert_eq!(
        image(large),
        drawn(&sam(Live::Starting), profile(96, -2, 1))
    );
    // Every key with a tile is sent again; an empty key is the background, moved or not, and is not.
    assert_eq!(
        received(),
        (before.0 + 4, before.1 + 4),
        "the four keys with a tile"
    );
    // The API serves the images the deck has, by their hashes (ADR 0022: "The WebUI shows the same rendered image,
    // fetched by hash").
    let shown = node
        .screen(&jukelet_api::surface::Screen {
            surface: "deck".parse().unwrap(),
        })
        .unwrap();
    let served = node.tile(&shown.keys[0].tile).expect("the image is served");
    let mut reader = png::Decoder::new(std::io::Cursor::new(served))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgb).unwrap();
    assert_eq!(Some(rgb), image(small).map(|image| image.rgb));

    // The other value alone overrides the file too.
    let other = "schema: 1\nstations:\n  demo:\n    shift: { down: 0 }\n";
    let config = layers(Some(other)).config().unwrap();
    assert_eq!(config.station.shift, Shift { right: 1, down: 0 });
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(image(large), drawn(&sam(Live::Starting), profile(96, 1, 0)));

    let config = layers(None).config().unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(image(small), drawn(&sam(Live::Starting), profile(72, 1, 1)));
    assert_eq!(image(large), drawn(&sam(Live::Starting), profile(96, 1, 1)));
}
