//! The now-playing widget through the node: two decks with keys of different sizes, only the keys that change
//! sent to a deck, the words the API gives it, a deck that comes back while something plays, and a document over it
//! that adds the widget to a hand-written template with one value (ADR 0005).

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::config::Config;
use jukelet_domain::tile::{Icon, Live, Tile, Widget};
use jukelet_host::caller::Caller;
use jukelet_host::config::{Layer, Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_simulators::VirtualSurface;
use jukelet_render::{FontSet, Profile, Theme, render};
use std::cell::RefCell;
use std::rc::Rc;

/// A small deck of 3 × 2 keys of 72 pixels and a larger one of 4 × 2 keys of 96, both on the stories, with a
/// template whose now-playing slot is at the bottom right; the music screen has the widget as a placement.
const PLAYER: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
      - { plugin: virtual-surface, settings: { rows: 2, columns: 4, size: 96 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
household: { layout-template: player }
templates:
  player:
    slots:
      now: { anchor: bottom-right, widget: now-playing }
screens:
  stories:
    name: Bajki
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: Radio }
      to-music: { order: 30, screen: music }
  music:
    name: Muzyka
    template: false
    placements:
      back: { order: 0, action: nav.back }
      playing: { order: 10, widget: now-playing, label: Cisza, icon: { emoji: "🎵" } }
"#;

type Deck = Rc<RefCell<VirtualSurface>>;

fn config(document: &str) -> Config {
    parse(document, "home.yaml").expect("the document is valid")
}

fn started(document: &str) -> (Node, Simulators, Deck, Deck) {
    let plugins = Simulators::default();
    let node = Node::start(&config(document), &plugins, None).expect("the node starts");
    let decks = plugins.surfaces.borrow().clone();
    let (small, large) = (decks[0].clone(), decks[1].clone());
    (node, plugins, small, large)
}

/// The image of a tile at a size, as a deck must have received it.
fn drawn_at(tile: &Tile, size: u16) -> Option<Image> {
    let image = render(
        tile,
        None,
        &Profile::new(size),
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

fn showing(icon: Option<&str>, label: &str, live: Live) -> Tile {
    Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
        widget: Some(Widget::NowPlaying),
        ..Tile::default()
    }
}

fn press(node: &mut Node, deck: &Deck, row: u8, column: u8) {
    deck.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
}

fn tick(node: &mut Node, plugins: &Simulators) {
    plugins
        .output
        .borrow()
        .as_ref()
        .unwrap()
        .borrow_mut()
        .tick();
    node.pump();
}

fn received(deck: &Deck) -> usize {
    deck.borrow().received("deck")
}

/// What the first deck's keys say, as the API says it; the API reaches the first of two decks named alike.
fn words(node: &Node) -> Vec<String> {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    shown.keys.into_iter().map(|key| key.text).collect()
}

#[test]
fn two_decks_of_different_sizes_are_sent_only_the_keys_that_change() {
    let (mut node, plugins, small, large) = started(PLAYER);
    let nothing = showing(None, "", Live::Idle);
    assert_eq!(
        small.borrow().image("deck", 1, 2).cloned(),
        drawn_at(&nothing, 72)
    );
    assert_eq!(
        large.borrow().image("deck", 1, 3).cloned(),
        drawn_at(&nothing, 96)
    );
    assert_eq!(words(&node)[5], "now playing, nothing");

    // The large deck goes to the music screen, where the widget is a placement with a look of its own.
    press(&mut node, &large, 0, 2);
    let quiet = showing(Some("🎵"), "Cisza", Live::Idle);
    assert_eq!(
        large.borrow().image("deck", 0, 1).cloned(),
        drawn_at(&quiet, 96)
    );

    // A press on the small deck: the pressed key and the widget on the small deck, the widget on the large one.
    let (small_before, large_before) = (received(&small), received(&large));
    press(&mut node, &small, 0, 0);
    let starting = showing(Some("🚒"), "Wielki pożar", Live::Starting);
    assert_eq!(
        small.borrow().image("deck", 1, 2).cloned(),
        drawn_at(&starting, 72)
    );
    assert_eq!(
        large.borrow().image("deck", 0, 1).cloned(),
        drawn_at(&starting, 96)
    );
    assert_eq!(received(&small), small_before + 2);
    assert_eq!(received(&large), large_before + 1);
    assert_eq!(words(&node)[5], "now playing, Wielki pożar, starting");

    // Transitioning looks like starting: nothing is sent. Playing: the same keys again.
    tick(&mut node, &plugins);
    assert_eq!(received(&small), small_before + 2);
    tick(&mut node, &plugins);
    assert_eq!(received(&small), small_before + 4);
    assert_eq!(received(&large), large_before + 2);
    let playing = showing(Some("🚒"), "Wielki pożar", Live::Playing);
    assert_eq!(
        large.borrow().image("deck", 0, 1).cloned(),
        drawn_at(&playing, 96)
    );
    assert_eq!(words(&node)[5], "now playing, Wielki pożar, playing");

    // A press on the widget does nothing, and time that goes by while it plays sends nothing.
    press(&mut node, &small, 1, 2);
    for _ in 0..50 {
        node.advance(std::time::Duration::from_millis(20));
    }
    assert_eq!(received(&small), small_before + 4);
    assert_eq!(received(&large), large_before + 2);
}

#[test]
fn a_deck_that_comes_back_while_something_plays_shows_it() {
    let (mut node, plugins, small, _) = started(PLAYER);
    press(&mut node, &small, 0, 2);
    small.borrow_mut().unplug("deck");
    node.pump();
    // The large deck starts the radio while the small one is away.
    let large = plugins.surfaces.borrow()[1].clone();
    press(&mut node, &large, 0, 1);
    tick(&mut node, &plugins);
    tick(&mut node, &plugins);

    small.borrow_mut().plug("deck");
    node.pump();
    // Back on the music screen (D7), with the widget showing what plays.
    assert_eq!(
        small.borrow().image("deck", 0, 1).cloned(),
        drawn_at(&showing(None, "Radio", Live::Playing), 72)
    );
    assert_eq!(words(&node)[1], "now playing, Radio, playing");
}

/// A document over it adds the widget to a template written in a file, and takes it away again, each with one value
/// (ADR 0005); the change redraws only the keys that change.
#[test]
fn a_household_s_document_adds_the_widget_to_a_template_of_a_file_with_one_value() {
    let file = PLAYER.replace(
        "      now: { anchor: bottom-right, widget: now-playing }\n",
        "      back: { anchor: bottom-left, action: nav.back }\n",
    );
    // What the panel wrote over the household's file: the file stands below it, as a pack's documents would.
    let layers = |changed: Option<&str>| match changed {
        Some(changed) => Layers::new()
            .with(Layer::Packs, "home.yaml", file.as_str())
            .with(Layer::Files, "changed.yaml", changed),
        None => Layers::new().with(Layer::Files, "home.yaml", file.as_str()),
    };
    let (mut node, plugins, small, large) = started(&file);
    press(&mut node, &small, 0, 0);
    tick(&mut node, &plugins);
    tick(&mut node, &plugins);
    assert_eq!(words(&node)[5], "");

    let (small_before, large_before) = (received(&small), received(&large));
    let added = "schema: 1\ntemplates:\n  player:\n    slots:\n      \
                 now: { anchor: bottom-right, widget: now-playing }\n";
    let config = layers(Some(added)).config().expect("the override is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(words(&node)[5], "now playing, Wielki pożar, playing");
    let playing = showing(Some("🚒"), "Wielki pożar", Live::Playing);
    assert_eq!(
        small.borrow().image("deck", 1, 2).cloned(),
        drawn_at(&playing, 72)
    );
    assert_eq!(received(&small), small_before + 1, "one key changed");
    assert_eq!(received(&large), large_before + 1);

    // A slot of the file turned into the widget needs its action removed in the same change: a slot has one or the
    // other. With the removal it is one change of two values.
    let turned =
        "schema: 1\ntemplates:\n  player:\n    slots:\n      back: { widget: now-playing }\n";
    let refused = layers(Some(turned)).config().unwrap_err();
    assert_eq!(
        refused.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "changed.yaml:5:7: templates.player.slots.back: a slot has an action or a widget, not both"
        ]
    );
    let removed = "schema: 1\ntemplates:\n  player:\n    slots:\n      \
                   back: { widget: now-playing, action: { $remove: true } }\n";
    let config = layers(Some(removed))
        .config()
        .expect("the override is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(words(&node)[3], "now playing, Wielki pożar, playing");

    // Dropping the document over it brings the file's template back.
    let config = layers(None).config().unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(words(&node)[3], "");
    assert_eq!(words(&node)[5], "");
}

/// The words of a widget are true while nothing plays: a placement's own label and icon are not what plays (found
/// by the review of B5, where the idle placement read "now playing, Cisza").
#[test]
fn an_idle_widget_says_that_nothing_plays() {
    let (mut node, plugins, small, _) = started(PLAYER);
    press(&mut node, &small, 0, 2);
    assert_eq!(words(&node)[1], "Cisza, now playing, nothing");
    let large = plugins.surfaces.borrow()[1].clone();
    press(&mut node, &large, 0, 1);
    assert_eq!(words(&node)[1], "now playing, Radio, starting");
}

/// The player of the other tests on a station that offers the family and Mia.
fn with_mia() -> String {
    PLAYER
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  mia: { name: Mia, home: stories, icon: { emoji: \"🦄\" } }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        )
}

#[test]
fn the_widget_and_the_api_say_whose_session_plays() {
    let (mut node, plugins, small, _) = started(&with_mia());
    press(&mut node, &small, 0, 0);
    tick(&mut node, &plugins);
    tick(&mut node, &plugins);
    // The family's session, whoever is active now.
    node.switch_profile(
        &Caller::local(),
        &jukelet_api::station::SwitchProfile {
            station: "demo".parse().unwrap(),
            profile: "mia".parse().unwrap(),
        },
    )
    .unwrap();
    assert_eq!(
        words(&node)[5],
        "now playing, Wielki pożar, playing, for Rodzina"
    );
    let playing = node
        .now_playing(
            &Caller::local(),
            &jukelet_api::playback::NowPlaying {
                output: "browser/tab".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(
        playing.now.and_then(|now| now.owner),
        Some("family".parse().unwrap())
    );
}
