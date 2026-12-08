//! The persistent cache of what sources said of their items (NF-OFF-3, D43): a node that restarts while its sources
//! cannot be reached shows the tiles of its library screens as they were, from the first image on (S-16, its first
//! criterion), asks the sources again, and takes what they say once they answer.

mod common;

use common::*;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::cache::Cache;
use jukelet_host::config::parse;
use jukelet_host::node::{DESCRIBE_AGAIN, DESCRIBE_EVERY, DESCRIBE_SOON, Node};
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::path::{Path, PathBuf};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cache")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A node over the cache in `folder`, with the simulators the test holds.
fn node(folder: &Path, plugins: &Simulators) -> Node {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts")
}

fn retagged() -> SimulatedSource {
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
        Entry::track(
            "album",
            "Kind of Blue (Legacy)",
            stream("http://files/album.flac"),
        ),
    ])
}

/// The tile of an item, as the cache kept it, whose source cannot reach it: the offline badge on what it showed.
fn offline_with(icon: Option<&str>, label: &str) -> Option<jukelet_plugin_api::surface::Image> {
    drawn_tile(&Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live: Live::Idle,
        badges: vec![Badge {
            kind: BadgeKind::Offline,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

/// A node that described its items once, with the source out of reach since and the cache it filled.
fn restarted(test: &str) -> (Simulators, Node) {
    let folder = folder(test);
    let first = Simulators::default();
    drop(node(&folder, &first));
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let node = node(&folder, &plugins);
    (plugins, node)
}

#[test]
fn s16_a_restart_without_the_sources_shows_the_tiles_as_the_cache_kept_them() {
    let (plugins, mut node) = restarted("restart");
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    // The titles are those the source gave, the album's too, which the placement does not repeat; as the source says
    // it cannot reach them, the tiles are offline (NF-OFF-2).
    assert_eq!(key(0, 2), offline_with(None, "Kind of Blue"));
    assert_eq!(key(0, 0), offline_with(Some("🚒"), "Wielki pożar"));
    assert_eq!(key(0, 1), offline_with(None, "Radio"));
    let said = node.take_log();
    assert!(
        said.iter().any(|line| line
            .contains("items shown as the cache kept them until their sources say them: 3")),
        "{said:?}"
    );

    // The source answers again, with an album retagged meanwhile: the tile follows it without waiting for the minute.
    plugins.offline.set(false);
    plugins.changed.set(Some(retagged));
    node.advance(DESCRIBE_SOON);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
    assert_eq!(key(0, 1), drawn(None, "Radio", Live::Idle));
}

/// The catalogue of a service whose terms allow temporary caching only: an episode that may be kept for an hour, and
/// an album that may not be kept at all.
fn kept_for_a_while() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![
                Entry::track("sam/1", "Wielki pożar", stream("http://files/sam-1.mp3"))
                    .kept_for(3600),
            ],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track("album", "Kind of Blue", stream("http://files/album.flac")).kept_for(0),
    ])
}

/// What a source says may not be kept is not in the cache after a restart, and what the cache held of it before is
/// removed; what may be kept for a while is there within that while (D90, `cache-for` of contract 0.11).
#[test]
fn what_a_source_lets_be_kept_for_no_time_is_not_kept() {
    let folder = folder("cache-for");
    // Kept once by the cache's own rule, as before the service's terms were known.
    let first = Simulators::default();
    drop(node(&folder, &first));
    let files = || {
        std::fs::read_dir(folder.join("cache/items"))
            .unwrap()
            .count()
    };
    assert_eq!(files(), 3);
    let second = Simulators::default();
    second.changed.set(Some(kept_for_a_while));
    drop(node(&folder, &second));
    assert_eq!(files(), 2, "the album's file is removed");

    let plugins = Simulators::default();
    plugins.offline.set(true);
    let _node = node(&folder, &plugins);
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    // Kept a moment ago for an hour, so taken as its source would say it now: the source is not asked, and the tile
    // does not know it is away (D223).
    assert_eq!(key(0, 0), drawn(Some("🚒"), "Wielki pożar", Live::Idle));
    // The album has no title of its source's: its placement gives none, and the cache kept none.
    assert_ne!(key(0, 2), offline_with(None, "Kind of Blue"));
}

/// The radio of the household, which its tile shows with its artwork, kept for a while, with a picture that the
/// source hands over.
fn pictured_for_a_while() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        )
        .kept_for(3600)
        .with_picture(picture()),
    ])
}

/// The same item, whose picture the source cannot hand over now, as a source whose pictures are at an address it
/// gives with the description: asked for it, it answers `not-found`.
fn unpictured_for_a_while() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        )
        .kept_for(3600),
    ])
}

/// A picture of 2 × 2 pixels, as a PNG file.
fn picture() -> jukelet_plugin_api::types::Picture {
    let mut file = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut file, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[40, 60, 200, 255].repeat(4))
            .unwrap();
        writer.finish().unwrap();
    }
    jukelet_plugin_api::types::Picture {
        media_type: "image/png".into(),
        bytes: file,
    }
}

/// The picture of an item the cache trusts is the cache's too: its source, which is not asked for the description,
/// is not asked for the picture either, and the log says nothing of it (D223; found by the second reading of the
/// review of C1).
#[test]
fn the_picture_of_a_trusted_item_comes_from_the_cache() {
    let folder = folder("trusted-picture");
    let first = Simulators::default();
    first.changed.set(Some(pictured_for_a_while));
    let mut node_before = node(&folder, &first);
    node_before.advance(DESCRIBE_SOON);
    assert!(node_before.wait_for_pictures(std::time::Duration::from_secs(5)));
    node_before.advance(DESCRIBE_SOON);
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let id = jukelet_domain::id::ItemId::derive(&"simulated-source".parse().unwrap(), "trojka");
    assert!(cache.has_artwork(id), "the first node kept the picture");
    drop(node_before);
    let plugins = Simulators::default();
    plugins.changed.set(Some(unpictured_for_a_while));
    let mut node = node(&folder, &plugins);
    assert!(node.wait_for_pictures(std::time::Duration::from_secs(5)));
    node.advance(DESCRIBE_SOON);
    assert!(node.wait_for_pictures(std::time::Duration::from_secs(5)));
    let log = node.take_log();
    assert!(!log.iter().any(|line| line.contains("artwork")), "{log:?}");
    assert!(!plugins.gotten.borrow().contains(&"trojka".to_owned()));
}

/// The radio of the household with a picture its source hands over, of the colour given, and no lifetime: it is
/// described again at each start.
fn pictured_in(colour: [u8; 4]) -> SimulatedSource {
    let mut picture = picture();
    let mut file = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut file, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&colour.repeat(4)).unwrap();
        writer.finish().unwrap();
    }
    picture.bytes = file;
    SimulatedSource::new(vec![
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        )
        .with_picture(picture),
    ])
}

/// A node that starts again takes the picture its cache kept in the run before, of an item whose source gives no
/// lifetime and hands its pictures over, rather than ask the source for it again (D230): its tile shows the kept one
/// though the source would hand another now. Only one the cache says was handed over less than its life ago.
#[test]
fn a_restart_takes_a_kept_picture_without_asking_its_source() {
    let folder = folder("kept-picture");
    let first = Simulators::default();
    first.changed.set(Some(|| pictured_in([40, 60, 200, 255])));
    let mut node_before = node(&folder, &first);
    assert!(node_before.wait_for_pictures(std::time::Duration::from_secs(5)));
    let surface = first.surface.borrow().clone().unwrap();
    let screen =
        |surface: &std::rc::Rc<std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>>| {
            (0..2)
                .flat_map(|row| (0..3).map(move |column| (row, column)))
                .map(|(row, column)| surface.borrow().image("deck", row, column).cloned())
                .collect::<Vec<_>>()
        };
    let before = screen(&surface);
    drop(node_before);
    let plugins = Simulators::default();
    plugins
        .changed
        .set(Some(|| pictured_in([200, 60, 40, 255])));
    let mut node = node(&folder, &plugins);
    assert!(node.wait_for_pictures(std::time::Duration::from_secs(5)));
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_eq!(screen(&surface), before, "the kept picture is shown");
    drop(node);

    // A picture kept before the cache said where it was had from and when, as by an older node, is had again.
    for entry in std::fs::read_dir(folder.join("cache").join("items")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".picture-from") {
            std::fs::remove_file(path).unwrap();
        }
    }
    let plugins = Simulators::default();
    plugins
        .changed
        .set(Some(|| pictured_in([200, 60, 40, 255])));
    let mut node = self::node(&folder, &plugins);
    assert!(node.wait_for_pictures(std::time::Duration::from_secs(5)));
    node.pump();
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_ne!(
        screen(&surface),
        before,
        "the picture handed over now is shown"
    );
}

/// A description its source let be kept for a while is taken from the cache in the first half of that while: a node
/// that restarts does not ask for it, nor does the minute's pass; what its source let be kept by the cache's own rule
/// is asked as before (D223).
#[test]
fn a_restart_takes_what_was_kept_a_short_while_ago_without_asking() {
    let folder = folder("trusted");
    let first = Simulators::default();
    first.changed.set(Some(kept_for_a_while));
    drop(node(&folder, &first));
    let plugins = Simulators::default();
    plugins.changed.set(Some(kept_for_a_while));
    let mut node = node(&folder, &plugins);
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    assert_eq!(key(0, 0), drawn(Some("🚒"), "Wielki pożar", Live::Idle));
    let asked = plugins.gotten.borrow().clone();
    assert!(!asked.contains(&"sam/1".to_owned()), "{asked:?}");
    assert!(asked.contains(&"trojka".to_owned()), "{asked:?}");
    plugins.gotten.borrow_mut().clear();
    node.advance(DESCRIBE_EVERY + DESCRIBE_SOON);
    let asked = plugins.gotten.borrow().clone();
    assert!(!asked.contains(&"sam/1".to_owned()), "{asked:?}");
    assert!(asked.contains(&"trojka".to_owned()), "{asked:?}");
}

/// An item that came from the cache stays offline, and asked for again, while its source is away, even when its file
/// is gone meanwhile (found by the second review of A3).
#[test]
fn an_item_from_the_cache_stays_offline_while_its_source_is_away() {
    let (plugins, mut node) = restarted("gone");
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    let items = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache/gone/cache/items");
    std::fs::remove_dir_all(&items).unwrap();
    std::fs::create_dir_all(&items).unwrap();
    for _ in 0..3 {
        node.advance(DESCRIBE_EVERY);
    }
    assert_eq!(key(0, 2), offline_with(None, "Kind of Blue"));

    plugins.offline.set(false);
    plugins.changed.set(Some(retagged));
    node.advance(DESCRIBE_AGAIN);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
}

/// A change of the configuration while the source is away does not take what the cache gave for what the source
/// said: the items are asked for again, and follow the source once it answers.
#[test]
fn items_from_the_cache_are_asked_for_again_after_a_change_of_the_configuration() {
    let (plugins, mut node) = restarted("reload");
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    let renamed = HOUSEHOLD.replace(r#"label: "Radio""#, r#"label: "Radio 3""#);
    assert_eq!(
        node.apply(&parse(&renamed, "home.yaml").unwrap(), &plugins),
        Ok(true)
    );
    assert_eq!(key(0, 1), offline_with(None, "Radio 3"));
    assert_eq!(key(0, 2), offline_with(None, "Kind of Blue"));

    plugins.offline.set(false);
    plugins.changed.set(Some(retagged));
    node.advance(DESCRIBE_AGAIN);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
}

/// A cache that cannot be written is said once, even when what fails is the rewrite of an item that did not change,
/// whose life is half gone (found by the third review of A3).
#[cfg(unix)]
#[test]
fn a_cache_that_cannot_be_written_is_said_when_an_unchanged_item_is_kept_again() {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("unchanged");
    let plugins = Simulators::default();
    let mut node = node(&folder, &plugins);
    node.take_log();
    let items = folder.join("cache/items");
    let days_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(20 * 24 * 3600);
    let days_ago = days_ago
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for file in std::fs::read_dir(&items).unwrap() {
        let path = file.unwrap().path();
        let mut kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        kept["kept-s"] = days_ago.into();
        std::fs::write(&path, serde_json::to_vec(&kept).unwrap()).unwrap();
    }
    let writable = |yes: bool| {
        let mode = if yes { 0o755 } else { 0o555 };
        std::fs::set_permissions(&items, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    if std::fs::write(items.join("probe"), b"").is_ok() {
        writable(true);
        return;
    }
    node.advance(DESCRIBE_EVERY);
    node.advance(DESCRIBE_EVERY);
    writable(true);
    let said = node.take_log();
    let failures = (said.iter())
        .filter(|line| line.contains("cannot be written"))
        .count();
    assert_eq!(failures, 1, "{said:?}");
}

/// What the node knows of an item is never replaced by an older description from the cache, as one it could not
/// write: when the source is away a minute, the tile keeps what the source last said.
#[cfg(unix)]
#[test]
fn the_sweep_keeps_what_the_node_knows_over_what_the_cache_kept() {
    use std::os::unix::fs::PermissionsExt;
    let folder = folder("sweep");
    let plugins = Simulators::default();
    let mut node = node(&folder, &plugins);
    let surface = plugins.surface.borrow().clone().unwrap();
    let key = |row, column| surface.borrow().image("deck", row, column).cloned();
    // A cache that cannot be written any more, as on a card that is full.
    let items = folder.join("cache/items");
    let writable = |yes: bool| {
        let mode = if yes { 0o755 } else { 0o555 };
        std::fs::set_permissions(&items, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    // A user whom a folder's permissions do not hold, as root, cannot make it fail so.
    if std::fs::write(items.join("probe"), b"").is_ok() {
        writable(true);
        return;
    }
    plugins.changed.set(Some(retagged));
    node.advance(DESCRIBE_EVERY);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
    let said = node.take_log();
    let failures = (said.iter())
        .filter(|line| line.contains("cannot be written"))
        .count();
    writable(true);
    assert_eq!(
        failures, 1,
        "a cache that cannot be written is said once: {said:?}"
    );

    plugins.offline.set(true);
    node.advance(DESCRIBE_EVERY);
    assert_eq!(key(0, 2), drawn(None, "Kind of Blue (Legacy)", Live::Idle));
}

#[test]
fn without_a_cache_a_restart_without_the_sources_shows_them_offline() {
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).unwrap();
    drop(node);
    let surface = plugins.surface.borrow().clone().unwrap();
    assert_eq!(
        surface.borrow().image("deck", 0, 2).cloned(),
        offline("", Live::Idle)
    );
}
