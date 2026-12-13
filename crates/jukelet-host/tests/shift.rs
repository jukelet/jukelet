//! A station's shift: how many device pixels what its surfaces' devices are sent is moved, for a device whose image is
//! off-centre against its key windows (plan for 0.1, section 4: the frame on the owner's Stream Deck XL, clipped on
//! the left of keys at both sides of the deck). The owner decided on 2026-12-01 that the shift applies on the device
//! only: the rendered tile, its hash and the image the API serves stay centred (D14).

mod common;

use common::*;
use jukelet_core::config::{Config, Shift};
use jukelet_domain::tile::{Icon, Live, Tile};
use jukelet_host::caller::Caller;
use jukelet_host::config::{Layer, Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_simulators::VirtualSurface;
use jukelet_render::{FontSet, Profile, Theme, render};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Deck = Rc<RefCell<VirtualSurface>>;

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

/// The tile as the renderer draws it for a profile: centred.
fn drawn(tile: &Tile, profile: Profile) -> Image {
    let image = render(tile, None, &profile, &Theme::default(), &FontSet::bundled()).unwrap();
    Image {
        width: profile.size,
        height: profile.size,
        rgb: image.as_rgb().to_vec(),
    }
}

/// `image` moved `right` and `down` pixels, written out pixel by pixel here rather than with the code under test:
/// what moves out is cut, and the strip that opens is the theme's background, the colour of a tile's own edge.
fn moved(image: &Image, right: i32, down: i32) -> Image {
    placed(image, image.width, right, down)
}

/// A square of `side` pixels in the theme's background with `image` laid on it with its top left at (`right`,
/// `down`), cut at the square's edges.
fn placed(image: &Image, side: u16, right: i32, down: i32) -> Image {
    let background = Theme::default().background;
    let (width, height) = (i32::from(image.width), i32::from(image.height));
    let mut rgb = Vec::with_capacity(usize::from(side) * usize::from(side) * 3);
    for y in 0..i32::from(side) {
        for x in 0..i32::from(side) {
            let (from_x, from_y) = (x - right, y - down);
            if (0..width).contains(&from_x) && (0..height).contains(&from_y) {
                let at = ((from_y * width + from_x) * 3) as usize;
                rgb.extend_from_slice(&image.rgb[at..at + 3]);
            } else {
                rgb.extend_from_slice(&[background.0, background.1, background.2]);
            }
        }
    }
    Image {
        width: side,
        height: side,
        rgb,
    }
}

/// The image the API serves for the key at `index` of what the surface `deck` shows, decoded.
fn served(node: &Node, index: usize) -> Image {
    let shown = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    let file = node
        .tile(&Caller::local(), &shown.keys[index].tile)
        .expect("the image is served");
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    Image {
        width: info.width as u16,
        height: info.height as u16,
        rgb,
    }
}

/// The hashes of the images that the API says the surface `deck` shows.
fn hashes(node: &Node) -> Vec<String> {
    let shown = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    shown.keys.into_iter().map(|key| key.tile).collect()
}

fn key(deck: &Deck, row: u8, column: u8) -> Image {
    deck.borrow()
        .image("deck", row, column)
        .cloned()
        .expect("the key has an image")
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
        config(HOUSEHOLD).stations[0].shift,
        Shift::default(),
        "nothing moved"
    );
    let document = with_station(HOUSEHOLD, "    shift: { right: 1, down: -2 }\n");
    assert_eq!(
        config(&document).stations[0].shift,
        Shift { right: 1, down: -2 }
    );
    // Either value alone; the other is 0.
    let down = with_station(HOUSEHOLD, "    shift: { down: 1 }\n");
    assert_eq!(config(&down).stations[0].shift, Shift { right: 0, down: 1 });
    // The extremes are allowed.
    let extremes = with_station(HOUSEHOLD, "    shift: { right: -8, down: 8 }\n");
    assert_eq!(
        config(&extremes).stations[0].shift,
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
            "home.yaml:13:21: stations.demo.shift.right: invalid type: string \"one\", expected i64",
        ),
        (
            "{ down: 1.5 }",
            "home.yaml:13:20: stations.demo.shift.down: invalid type: floating point `1.5`, expected i64",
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
            "home.yaml:13:21: stations.demo.shift.right: a shift is from -8 to 8 pixels; found 100000",
        ),
        (
            "{ down: -9223372036854775808 }",
            "home.yaml:13:20: stations.demo.shift.down: a shift is from -8 to 8 pixels; found -9223372036854775808",
        ),
    ];
    for (shift, expected) in cases {
        let document = with_station(HOUSEHOLD, &format!("    shift: {shift}\n"));
        assert_eq!(problems(&document), [expected], "{shift}");
    }
}

/// The values the owner found fine on the Stream Deck XL on 2026-12-01 ("jest ok"), `hidden-edge: 2` and one pixel
/// right and down, were seen with the shift inside the render profile. The device is sent the same pixels now: the tile
/// drawn with the hidden edge of 2 per cent and moved by one pixel each way, so that trial holds without another one.
/// The API serves the centred tile.
#[test]
fn the_device_gets_the_pixels_of_the_trial_and_the_api_the_centred_tile() {
    let document = with_station(
        &HOUSEHOLD.replace("size: 72", "size: 96"),
        "    hidden-edge: 2\n    shift: { right: 1, down: 1 }\n",
    );
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&document), &plugins, None).unwrap();
    let deck = plugins.surfaces.borrow()[0].clone();
    deck.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();

    let centred = drawn(&sam(Live::Starting), Profile::hiding(96, 2));
    let sent = key(&deck, 0, 0);
    assert_eq!(sent, moved(&centred, 1, 1), "the trial's pixels");
    // What the trial was shown, as the profile with the shift drew it (commit 1217843): the background, and the tile
    // drawn for the 92 pixels inside the edge of 2, laid at the edge plus the shift, (3, 3).
    let inner = drawn(&sam(Live::Starting), Profile::new(92));
    assert_eq!(sent, placed(&inner, 96, 3, 3));
    assert_eq!(served(&node, 0), centred, "the browser's copy is not moved");
    assert_ne!(served(&node, 0), sent);
}

/// The hand-written file moves what both decks are sent one pixel right and down; the document over it overrides one of
/// the two values alone, as the owner may try it through the API, and the other stays as the file says. Each change
/// of the shift sends every key of both decks again, at each deck's size, moved; the images the API serves, and
/// their hashes, do not change. The same configuration applied again sends nothing, and dropping the override sends
/// what the file says.
#[test]
fn a_shift_changed_on_a_running_node_resends_every_key_and_leaves_the_api_alone() {
    let file = with_station(
        &two_sizes(),
        "    hidden-edge: 2\n    shift: { right: 1, down: 1 }\n",
    );
    // What the panel wrote over the household's file: the file stands below it, as a pack's documents would.
    let layers = |changed: Option<&str>| match changed {
        Some(changed) => Layers::new()
            .with(Layer::Packs, "home.yaml", file.as_str())
            .with(Layer::Files, "changed.yaml", changed),
        None => Layers::new().with(Layer::Files, "home.yaml", file.as_str()),
    };
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&file), &plugins, None).unwrap();
    let decks = plugins.surfaces.borrow().clone();
    let (small, large) = (&decks[0], &decks[1]);
    small.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let centred = |size| drawn(&sam(Live::Starting), Profile::hiding(size, 2));
    let empty = |size| drawn(&Tile::default(), Profile::hiding(size, 2));
    let check = |right, down| {
        assert_eq!(key(small, 0, 0), moved(&centred(72), right, down));
        assert_eq!(key(large, 0, 0), moved(&centred(96), right, down));
        // A key with no tile is the background, moved or not.
        assert_eq!(key(large, 1, 2), empty(96));
    };
    check(1, 1);
    let received = || {
        (
            small.borrow().received("deck"),
            large.borrow().received("deck"),
        )
    };
    let (before, served_before, hashes_before) = (received(), served(&node, 0), hashes(&node));

    // The same configuration again changes nothing and sends nothing.
    let same = layers(None).config().unwrap();
    assert_eq!(node.apply(&same, &plugins), Ok(false));
    assert_eq!(received(), before);

    let one_value = "schema: 1\nstations:\n  demo:\n    shift: { right: -2 }\n";
    let overridden = layers(Some(one_value));
    let overrides = overridden.overrides().unwrap();
    assert_eq!(overrides.len(), 1, "one value: {overrides:?}");
    let config = overridden.config().expect("the override is valid");
    assert_eq!(config.stations[0].shift, Shift { right: -2, down: 1 });
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    check(-2, 1);
    // Every key of both decks of 2 × 3 is sent again: what a key is sent is the rendered image and the shift.
    assert_eq!(received(), (before.0 + 6, before.1 + 6));
    // What the API says and serves is the centred tile, as before the change (the browser's copy is not moved).
    assert_eq!(hashes(&node), hashes_before);
    assert_eq!(served(&node, 0), served_before);
    assert_eq!(served_before, centred(72));
    let after = received();
    assert_eq!(node.apply(&config, &plugins), Ok(false));
    assert_eq!(received(), after, "the same shift again sends nothing");

    // The other value alone overrides the file too.
    let other = "schema: 1\nstations:\n  demo:\n    shift: { down: 0 }\n";
    let config = layers(Some(other)).config().unwrap();
    assert_eq!(config.stations[0].shift, Shift { right: 1, down: 0 });
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    check(1, 0);

    let config = layers(None).config().unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    check(1, 1);
    assert_eq!(hashes(&node), hashes_before);
}

/// A deck that is unplugged and plugged in again is sent its keys moved, as it was before.
#[test]
fn a_surface_that_comes_back_is_sent_its_keys_moved() {
    let document = with_station(HOUSEHOLD, "    shift: { right: -1, down: 2 }\n");
    let plugins = Simulators::default();
    let mut node = Node::start(&config(&document), &plugins, None).unwrap();
    let deck = plugins.surfaces.borrow()[0].clone();
    let centred = drawn(&sam(Live::Idle), Profile::new(72));
    assert_eq!(key(&deck, 0, 0), moved(&centred, -1, 2));

    deck.borrow_mut().unplug("deck");
    node.pump();
    assert_eq!(deck.borrow().image("deck", 0, 0), None);
    deck.borrow_mut().plug("deck");
    node.pump();
    assert_eq!(key(&deck, 0, 0), moved(&centred, -1, 2));
    assert_eq!(served(&node, 0), centred);
}

/// A fresh folder for a test's configuration and pictures.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("shift")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("tiles")).unwrap();
    folder
}

/// A PNG file of 40 × 40 pixels in one colour.
fn png_file(colour: [u8; 3]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 40, 40);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&colour.repeat(40 * 40)).unwrap();
    writer.finish().unwrap();
    file
}

/// A picture that appears after the deck was drawn without it is sent moved too, and served centred.
#[test]
fn a_picture_that_arrives_late_is_sent_moved() {
    let folder = folder("late-picture");
    let document = with_station(HOUSEHOLD, "    shift: { right: 2, down: -1 }\n").replace(
        "icon: { emoji: \"🚒\" }",
        "icon: { emoji: \"🚒\", file: tiles/sam.png }",
    );
    let plugins = Simulators::default();
    let mut node = Node::start_in(&folder, &config(&document), &plugins, None).unwrap();
    let deck = plugins.surfaces.borrow()[0].clone();
    let patience = std::time::Duration::from_secs(20);
    assert!(node.wait_for_pictures(patience));
    let before = key(&deck, 0, 0);
    assert_eq!(
        before,
        moved(&served(&node, 0), 2, -1),
        "the emoji stands in"
    );

    // The file appears, and is read at the next look, five seconds on.
    std::fs::write(folder.join("tiles/sam.png"), png_file([200, 40, 40])).unwrap();
    node.advance(std::time::Duration::from_secs(5));
    assert!(node.wait_for_pictures(patience));
    let after = key(&deck, 0, 0);
    assert_ne!(after, before, "the picture is shown");
    let centred = served(&node, 0);
    assert_eq!(after, moved(&centred, 2, -1));
    // The red of the picture is on the centred tile the API serves.
    assert!(centred.rgb.chunks(3).any(|pixel| pixel == [200, 40, 40]));
}
