//! What the node does when the renderer refuses a tile. No tile the configuration can describe is refused by
//! the renderer, so these tests put a renderer that refuses one in its place.

use super::*;
use crate::config::parse;
use jukelet_api::surface::Screen;
use jukelet_domain::tile::Live;
use jukelet_plugin_api::output::Device as Speaker;
use jukelet_plugin_api::surface::Device as Deck;
use jukelet_plugin_simulators::{SimulatedOutput, VirtualSurface};
use jukelet_render::RenderError;

const HOUSEHOLD: &str = "
schema: 1
outputs: { room: { plugin: simulated-output } }
stations:
  home:
    surfaces: [{ plugin: virtual-surface }]
    output: room/speaker
    default-profile: everyone
profiles: { everyone: { name: Everyone, home: music } }
screens:
  music:
    name: Music
    placements:
      a: { order: 1, label: Radio }
      b: { order: 2, label: Kind of Blue }
      c: { order: 3, label: Bajki }
      d: { order: 4, label: Jazz }
";

/// A simulated output and a virtual deck of 2 × 3 keys, which the test keeps a hand on.
#[derive(Default)]
struct Simulated {
    deck: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
}

/// The deck, lent to the node.
struct Lent(Rc<RefCell<VirtualSurface>>);

impl Surface for Lent {
    fn devices(&mut self) -> Result<Vec<Deck>, PluginError> {
        self.0.borrow_mut().devices()
    }
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), PluginError> {
        self.0
            .borrow_mut()
            .set_key_image(device, row, column, image)
    }
    fn clear(&mut self, device: String) -> Result<(), PluginError> {
        self.0.borrow_mut().clear(device)
    }
    fn set_brightness(&mut self, device: String, percent: u8) -> Result<(), PluginError> {
        self.0.borrow_mut().set_brightness(device, percent)
    }
}

impl Plugins for Simulated {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        Err(format!("no source '{plugin}' here"))
    }

    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let speaker = Speaker {
            id: "speaker".into(),
            name: "Speaker".into(),
            accepts: Default::default(),
        };
        Ok(Box::new(SimulatedOutput::new(vec![speaker], host)))
    }

    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        let keys = KeyGrid {
            rows: 2,
            columns: 3,
            image_width: 72,
            image_height: 72,
        };
        let deck = Deck {
            id: "deck".into(),
            name: "Deck".into(),
            keys,
        };
        let deck = Rc::new(RefCell::new(VirtualSurface::new(vec![deck], host)));
        *self.deck.borrow_mut() = Some(deck.clone());
        Ok(Box::new(Lent(deck)))
    }
}

/// The renderer, except that it refuses every tile labelled "Kind of Blue", as it would a text it cannot shape.
fn refusing(
    tile: &Tile,
    picture: Option<&Picture>,
    profile: &Profile,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<jukelet_render::Image, RenderError> {
    if tile.label == "Kind of Blue" {
        return Err(RenderError::Shaping(harfrust::ShapeError::DirectionUnset));
    }
    render(tile, picture, profile, theme, fonts)
}

fn drawn(tile: &Tile) -> Image {
    image_of(
        &render(
            tile,
            None,
            &Profile { size: 72 },
            &Theme::default(),
            &FontSet::bundled(),
        )
        .unwrap(),
    )
}

/// A tile that cannot be rendered keeps its key: the keys after it stay where they are in what the API says, the
/// deck is sent an empty key with the tile's frame in its place, and the log says why, once (found by the review
/// of A3: the key was left out, and a client that presses by position pressed the next one).
#[test]
fn a_tile_that_cannot_be_rendered_keeps_its_key_in_what_the_api_says() {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulated::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let deck = plugins.deck.borrow().clone().unwrap();
    node.renderer = refusing;
    node.rendered.clear();
    node.take_log();

    let tiles: Vec<Tile> = ["Radio", "Kind of Blue", "Bajki", "Jazz", "", ""]
        .into_iter()
        .map(|label| Tile {
            label: label.into(),
            live: if label == "Kind of Blue" {
                Live::Playing
            } else {
                Live::Idle
            },
            ..Tile::default()
        })
        .collect();
    let music: ConfigKey = "music".parse().unwrap();
    let surface = SurfaceId(1);
    node.show(surface, &music, 0, 1, tiles.clone());

    let deck_key = "deck".parse().unwrap();
    let shown = node.screen(&Screen { surface: deck_key }).unwrap();
    let labels: Vec<&str> = shown.keys.iter().map(|key| key.label.as_str()).collect();
    assert_eq!(labels, ["Radio", "Kind of Blue", "Bajki", "Jazz", "", ""]);
    assert_eq!(shown.keys[1].text, "Kind of Blue, playing");
    let empty_but_playing = Tile {
        live: Live::Playing,
        ..Tile::default()
    };
    assert_eq!(
        deck.borrow().image("deck", 0, 1),
        Some(&drawn(&empty_but_playing))
    );
    assert_eq!(shown.keys[1].tile, api::hash(&drawn(&empty_but_playing)));
    assert_eq!(
        deck.borrow().image("deck", 0, 2),
        Some(&drawn(&tiles[2])),
        "the key after it shows its own tile"
    );
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].contains("Kind of Blue") && log[0].contains("empty key"),
        "{log:?}"
    );

    // What cannot be rendered is kept like what can: it is not tried, and said, again.
    node.show(surface, &music, 0, 1, tiles.clone());
    assert_eq!(node.take_log(), Vec::<String>::new());
    assert_eq!(node.screens[&surface], shown);
}
