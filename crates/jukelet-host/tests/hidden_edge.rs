//! A station's hidden edge: how much of each edge of their keys its surfaces do not show, so that the frame of what
//! plays, the badges and the busy indicator are drawn where they can be seen (ADR 0022: the render profile; plan
//! for 0.1, section 4: the frame on the owner's Stream Deck XL).

mod common;

use common::*;
use jukelet_core::config::Config;
use jukelet_domain::tile::{Icon, Live, Tile};
use jukelet_host::caller::Caller;
use jukelet_host::config::{Layer, Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_render::{FontSet, Profile, Theme, render};

/// Two decks with keys of 72 and 96 pixels, both on the stories of [`HOUSEHOLD`].
fn two_sizes() -> String {
    HOUSEHOLD.replacen(
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n",
        "      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n      \
         - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 96 } }\n",
        1,
    )
}

fn config(document: &str) -> Config {
    parse(document, "home.yaml").expect("the document is valid")
}

fn drawn_hiding(tile: &Tile, size: u16, percent: u8) -> Option<Image> {
    let image = render(
        tile,
        None,
        &Profile::hiding(size, percent),
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    Some(Image {
        width: size,
        height: size,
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
fn a_hidden_edge_is_read_and_a_value_that_cannot_be_one_is_refused_at_its_line() {
    assert_eq!(
        config(HOUSEHOLD).stations[0].hidden_edge,
        0,
        "nothing hidden"
    );
    let document = HOUSEHOLD.replacen(
        "    default-profile: family\n",
        "    default-profile: family\n    hidden-edge: 3\n",
        1,
    );
    assert_eq!(config(&document).stations[0].hidden_edge, 3);
    let wrong = document.replacen("hidden-edge: 3", "hidden-edge: 21", 1);
    let problems: Vec<String> = parse(&wrong, "home.yaml")
        .unwrap_err()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        problems,
        [
            "home.yaml:13:18: stations.demo.hidden-edge: a hidden edge is from 0 to 20 per cent of a key's side; \
             found 21"
        ]
    );
}

/// A document over it sets the edge over a hand-written file with one value, as the owner may try it through the API;
/// every key of both decks is drawn again inside it, at each deck's size, and dropping the value draws them as before.
#[test]
fn a_hidden_edge_set_on_a_running_node_draws_every_key_again_inside_it() {
    let file = two_sizes();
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
    let image = |deck: &std::rc::Rc<
        std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>,
    >| { deck.borrow().image("deck", 0, 0).cloned() };
    assert_eq!(image(small), drawn_hiding(&sam(Live::Starting), 72, 0));
    let before = (
        small.borrow().received("deck"),
        large.borrow().received("deck"),
    );

    let hidden = "schema: 1\nstations:\n  demo:\n    hidden-edge: 4\n";
    let config = layers(Some(hidden))
        .config()
        .expect("the override is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(image(small), drawn_hiding(&sam(Live::Starting), 72, 4));
    assert_eq!(image(large), drawn_hiding(&sam(Live::Starting), 96, 4));
    // Every key with a tile is sent again; an empty key is the background, edge or not, and is not.
    let after = (
        small.borrow().received("deck"),
        large.borrow().received("deck"),
    );
    assert_eq!(
        after,
        (before.0 + 4, before.1 + 4),
        "the four keys with a tile"
    );
    // The API serves the images the deck has, by their hashes, so the browser's copy of a surface shows the hidden
    // edge too (ADR 0022: "The WebUI shows the same rendered image, fetched by hash").
    let shown = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    let file = node
        .tile(&Caller::local(), &shown.keys[0].tile)
        .expect("the image is served");
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgb).unwrap();
    assert_eq!(Some(rgb), image(small).map(|image| image.rgb));

    let config = layers(None).config().unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(image(small), drawn_hiding(&sam(Live::Starting), 72, 0));
    assert_eq!(image(large), drawn_hiding(&sam(Live::Starting), 96, 0));
}
