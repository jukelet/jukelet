//! The artwork of items (NF-OFF-3, D43): the picture a source has of an item is its tile's icon where nothing else
//! gives one, and the cache keeps it, so that a node that restarts while its sources cannot be reached shows the
//! cover art it showed before (S-16, its second criterion).

mod common;

use common::*;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, ImageRef, Live, Tile};
use jukelet_host::cache::Cache;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_api::types::Picture as Handed;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use jukelet_render::{FontSet, Picture, Profile, Theme, render};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a test waits for a picture to be read.
const PATIENCE: Duration = Duration::from_secs(20);

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("artwork")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn cached(folder: &Path, plugins: &Simulators) -> Node {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts")
}

/// An opaque picture of 40 × 40 pixels in one colour.
fn cover() -> Picture {
    Picture::new(40, 40, [200, 40, 60, 255].repeat(40 * 40)).unwrap()
}

fn png_of(picture: &Picture) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, picture.width().into(), picture.height().into());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(picture.as_rgba()).unwrap();
    writer.finish().unwrap();
    file
}

/// The catalogue of the tests, with a cover on the album, which the source hands over.
fn with_cover() -> SimulatedSource {
    let handed = Handed {
        media_type: "image/png".into(),
        bytes: png_of(&cover()),
    };
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track("album", "Kind of Blue", stream("http://files/album.flac"))
            .with_picture(handed),
    ])
}

/// The image of the album's tile with its cover, at the deck's size.
fn covered(badges: Vec<Badge>) -> Option<Image> {
    let tile = Tile {
        // The renderer draws any picture the same way; which one it is, the host knows.
        icon: Some(Icon::Picture {
            image: ImageRef::File("cover".into()),
            instead: None,
            as_given: false,
        }),
        label: "Kind of Blue".into(),
        badges,
        ..Tile::default()
    };
    let picture = cover().fit_within(jukelet_host::pictures::kept_side());
    let image = render(
        &tile,
        Some(&picture),
        &Profile::new(72),
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    Some(Image {
        width: 72,
        height: 72,
        rgb: image.as_rgb().to_vec(),
    })
}

#[test]
fn an_items_artwork_is_its_icon_and_the_cache_keeps_it_for_a_restart_without_the_source() {
    let folder = folder("restart");
    let first = Simulators::default();
    first.changed.set(Some(with_cover));
    let mut node = cached(&folder, &first);
    let surface = first.surface.borrow().clone().unwrap();
    // Until the picture is had, the tile is drawn as it was without one.
    node.wait_for_pictures(PATIENCE);
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        covered(Vec::new())
    );
    // The placement's own icon comes before the item's artwork.
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    drop(node);

    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut node = cached(&folder, &plugins);
    node.wait_for_pictures(PATIENCE);
    let surface = plugins.surface.borrow().clone().unwrap();
    let offline = vec![Badge {
        kind: BadgeKind::Offline,
        corner: Corner::TopRight,
    }];
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        covered(offline)
    );
}

#[test]
fn without_its_artwork_an_item_is_drawn_as_without_an_icon() {
    let folder = folder("none");
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_cover));
    // A node without a cache, whose source is away when it starts: there is nothing to show yet.
    plugins.offline.set(true);
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let mut node = Node::start_in(&folder, &config, &plugins, None).unwrap();
    node.wait_for_pictures(PATIENCE);
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle)
    );
}

/// Artwork that could not be had when its tile was first drawn is shown once its source is back, without a restart
/// (NF-OFF-5; found by the review of A3's artwork): here the cache kept the album's description but not its cover.
#[test]
fn artwork_that_could_not_be_had_is_shown_once_its_source_is_back() {
    let folder = folder("back");
    let first = Simulators::default();
    first.changed.set(Some(with_cover));
    let mut node = cached(&folder, &first);
    node.wait_for_pictures(PATIENCE);
    drop(node);
    for file in std::fs::read_dir(folder.join("cache/items")).unwrap() {
        let path = file.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "picture")
        {
            std::fs::remove_file(path).unwrap();
        }
    }

    let plugins = Simulators::default();
    plugins.changed.set(Some(with_cover));
    plugins.offline.set(true);
    let mut node = cached(&folder, &plugins);
    node.wait_for_pictures(PATIENCE);
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("Kind of Blue", Live::Idle)
    );

    plugins.offline.set(false);
    for _ in 0..13 {
        node.advance(jukelet_host::pictures::LOOK);
        node.wait_for_pictures(PATIENCE);
    }
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        covered(Vec::new())
    );
}

/// The catalogue of the tests, with a cover on the album that its source lets be shown only as given.
fn with_cover_as_given() -> SimulatedSource {
    use jukelet_plugin_api::types::ContentPolicy;
    let handed = Handed {
        media_type: "image/png".into(),
        bytes: png_of(&cover()),
    };
    SimulatedSource::new(vec![
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        )
        .with_picture(handed.clone()),
        Entry::track("album", "Kind of Blue", stream("http://files/album.flac"))
            .with_picture(handed)
            .with_policy(ContentPolicy {
                artwork_as_given: true,
                ..ContentPolicy::default()
            }),
    ])
}

/// An item whose source says that its picture is shown as given (contract 0.11, D169) has a tile that says so, to
/// the renderer and, once its image has the picture, to a client that shows the tile; the other items of the source
/// do not.
#[test]
fn the_tile_of_an_item_says_that_its_artwork_is_shown_as_given() {
    let folder = folder("as-given");
    let plugins = Simulators::default();
    plugins.changed.set(Some(with_cover_as_given));
    let mut node = cached(&folder, &plugins);
    let surface: jukelet_domain::id::ConfigKey = "deck".parse().unwrap();
    // Until the node has the picture the image has none, and the key does not say that it shows one as given.
    let before = node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: surface.clone(),
            },
        )
        .unwrap();
    assert!(
        before.keys.iter().all(|key| !key.artwork_as_given),
        "{:?}",
        before.keys
    );
    node.wait_for_pictures(PATIENCE);
    let shown = node
        .screen(&Caller::local(), &jukelet_api::surface::Screen { surface })
        .unwrap();
    let given: Vec<(&str, bool)> = (shown.keys.iter())
        .filter(|key| !key.label.is_empty())
        .map(|key| (key.label.as_str(), key.artwork_as_given))
        .collect();
    assert!(given.contains(&("Kind of Blue", true)), "{given:?}");
    assert_eq!(
        given.iter().filter(|(_, given)| *given).count(),
        1,
        "{given:?}"
    );

    // The image is the renderer's for a picture as given.
    let tile = Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("cover".into()),
            instead: None,
            as_given: true,
        }),
        label: "Kind of Blue".into(),
        ..Tile::default()
    };
    let picture = cover().fit_within(jukelet_host::pictures::kept_side());
    let image = render(
        &tile,
        Some(&picture),
        &Profile::new(72),
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    let deck = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        deck.borrow().image("deck", 0, 2).map(|image| &image.rgb),
        Some(&image.as_rgb().to_vec())
    );
}
