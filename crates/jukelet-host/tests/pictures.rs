//! Icons from picture files (F-TILE-1, ADR 0022): a node reads them off its thread, shows what stands in for a
//! picture until it is read and for good when it cannot be, says why once, and shows a file that changes on disk.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_domain::tile::{Icon, ImageRef, Live, Tile};
use jukelet_host::caller::Caller;
use jukelet_host::config::{Layer, Layers, parse};
use jukelet_host::node::Node;
use jukelet_plugin_api::surface::Image;
use jukelet_render::{FontSet, Picture, Profile, Theme, render};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Long enough for a thread to read a few small files on a busy machine.
const PATIENCE: Duration = Duration::from_secs(20);
/// How often the node reads the pictures in use again; `jukelet_host` keeps it private.
const LOOK: Duration = Duration::from_secs(5);

/// A household whose screen shows pictures. `{icons}` is replaced by the placements' icons, one line each.
fn household_with(icons: &[(&str, &str)]) -> String {
    let mut document = String::from(
        "schema: 1
sources: { catalogue: { plugin: simulated-source } }
outputs: { browser: { plugin: simulated-output } }
stations:
  demo:
    surfaces: [{ plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }]
    output: browser/tab
    default-profile: family
profiles: { family: { name: Rodzina, home: stories } }
screens:
  stories:
    name: Stories
    placements:
",
    );
    for (index, (label, icon)) in icons.iter().enumerate() {
        document.push_str(&format!(
            "      p{index}: {{ order: {index}, label: \"{label}\", icon: {icon} }}\n"
        ));
    }
    document
}

/// A fresh folder for a test's configuration and pictures.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("pictures")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("tiles")).unwrap();
    folder
}

/// A started node whose configuration is in `folder`, with the simulators.
fn started(folder: &Path, document: &str) -> (Node, Simulators) {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    let node = Node::start_in(folder, &config, &plugins, None).expect("the node starts");
    (node, plugins)
}

/// An opaque picture of `width` × `height` pixels in one colour.
fn plain(width: u16, height: u16, colour: [u8; 3]) -> Picture {
    let pixels = usize::from(width) * usize::from(height);
    Picture::new(
        width,
        height,
        [colour[0], colour[1], colour[2], 255].repeat(pixels),
    )
    .unwrap()
}

/// A PNG file of a picture.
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

/// A JPEG file of `width` × `height` pixels in one colour.
fn jpeg_of(width: u16, height: u16, colour: [u8; 3]) -> Vec<u8> {
    let mut file = Vec::new();
    let pixels = colour.repeat(usize::from(width) * usize::from(height));
    jpeg_encoder::Encoder::new(&mut file, 90)
        .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    file
}

fn picture_tile(file: &str, instead: Option<&str>, label: &str) -> Tile {
    Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File(file.into()),
            instead: instead.map(Into::into),
            as_given: false,
        }),
        label: label.into(),
        ..Tile::default()
    }
}

/// The image of a tile at the deck's size, with the picture the node keeps of what was on disk.
fn drawn_with(tile: &Tile, picture: Option<Picture>) -> Option<Image> {
    let picture = picture.map(|picture| picture.fit_within(jukelet_host::pictures::kept_side()));
    let image = render(
        tile,
        picture.as_ref(),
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

fn key(plugins: &Simulators, row: u8, column: u8) -> Option<Image> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow().image("deck", row, column).cloned()
}

fn received(plugins: &Simulators) -> usize {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow().received("deck")
}

/// What the API says the deck shows, as label and image hash per key.
fn api_keys(node: &Node) -> Vec<(String, String)> {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    shown
        .keys
        .into_iter()
        .map(|key| (key.text, key.tile))
        .collect()
}

#[test]
fn a_png_and_a_jpeg_file_are_shown_on_their_tiles() {
    let folder = folder("shown");
    let sun = plain(40, 30, [250, 200, 40]);
    std::fs::write(folder.join("tiles/sun.png"), png_of(&sun)).unwrap();
    std::fs::write(folder.join("tiles/sea.jpg"), jpeg_of(64, 64, [40, 90, 220])).unwrap();
    // A JPEG picture in a file named as PNG: what the file holds counts, not its name.
    std::fs::write(
        folder.join("tiles/photo.png"),
        jpeg_of(64, 64, [40, 90, 220]),
    )
    .unwrap();
    let document = household_with(&[
        ("Słońce", "{ file: tiles/sun.png }"),
        ("Morze", "{ file: tiles/sea.jpg, emoji: \"🌊\" }"),
        ("Morze", "{ file: tiles/photo.png, emoji: \"🌊\" }"),
    ]);
    let (mut node, plugins) = started(&folder, &document);
    assert!(node.wait_for_pictures(PATIENCE));

    let sun_tile = picture_tile("tiles/sun.png", None, "Słońce");
    assert_eq!(key(&plugins, 0, 0), drawn_with(&sun_tile, Some(sun)));
    // A JPEG is not exact: the middle of its icon is the colour it was written in, give or take.
    let sea = key(&plugins, 0, 1).unwrap();
    // The icon's square, above the label, is around (36, 20).
    let at = (20 * 72 + 36) * 3;
    let middle = &sea.rgb[at..at + 3];
    assert!(
        middle[0].abs_diff(40) < 8 && middle[1].abs_diff(90) < 8 && middle[2].abs_diff(220) < 8,
        "{middle:?}"
    );
    assert_eq!(key(&plugins, 0, 2).as_ref(), Some(&sea));
    assert_ne!(
        Some(sea),
        drawn_with(&picture_tile("tiles/sea.jpg", Some("🌊"), "Morze"), None),
        "not what stands in for the picture"
    );
    // The API names the keys by their labels, and their images by the hashes of what was drawn last.
    let keys = api_keys(&node);
    assert_eq!(keys[0].0, "Słońce");
    let hash = &keys[0].1;
    let png = node
        .tile(&Caller::local(), hash)
        .expect("the drawn tile is served");
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// Every way a picture can fail to be had: the tile shows the emoji given instead, or the placeholder, and the
/// node says why, once, and not again when it reads the files again.
#[test]
fn a_picture_that_cannot_be_had_shows_what_stands_in_for_it_and_is_said_once() {
    let folder = folder("failing");
    let tiles = folder.join("tiles");
    // Broken: the signature of a PNG and nothing that follows it.
    let mut broken = b"\x89PNG\r\n\x1a\n".to_vec();
    broken.extend_from_slice(&[0; 64]);
    std::fs::write(tiles.join("broken.png"), broken).unwrap();
    // Of another type than its name says: a GIF.
    std::fs::write(
        tiles.join("gif.png"),
        b"GIF89a\x01\x00\x01\x00\x00\x00\x00;",
    )
    .unwrap();
    // Wider than a picture may be, although a small file.
    std::fs::write(tiles.join("wide.png"), png_of(&plain(4097, 1, [0, 0, 0]))).unwrap();
    // More bytes than a picture file may have.
    let mut large = b"\x89PNG\r\n\x1a\n".to_vec();
    large.resize(8 * 1024 * 1024 + 1, 0);
    std::fs::write(tiles.join("large.png"), large).unwrap();
    // Not a file.
    std::fs::create_dir_all(tiles.join("folder.png")).unwrap();

    let document = household_with(&[
        ("Missing", "{ file: tiles/missing.png }"),
        ("Broken", "{ file: tiles/broken.png, emoji: \"📖\" }"),
        ("Gif", "{ file: tiles/gif.png }"),
        ("Wide", "{ file: tiles/wide.png }"),
        ("Large", "{ file: tiles/large.png }"),
        ("Folder", "{ file: tiles/folder.png }"),
    ]);
    let (mut node, plugins) = started(&folder, &document);
    assert!(node.wait_for_pictures(PATIENCE));

    let stands_in = [
        ("tiles/missing.png", None, "Missing"),
        ("tiles/broken.png", Some("📖"), "Broken"),
        ("tiles/gif.png", None, "Gif"),
        ("tiles/wide.png", None, "Wide"),
        ("tiles/large.png", None, "Large"),
        ("tiles/folder.png", None, "Folder"),
    ];
    for (index, (file, instead, label)) in stands_in.into_iter().enumerate() {
        let (row, column) = ((index / 3) as u8, (index % 3) as u8);
        assert_eq!(
            key(&plugins, row, column),
            drawn_with(&picture_tile(file, instead, label), None),
            "{file}"
        );
    }
    let log = node.take_log();
    assert_eq!(log.len(), 6, "{log:#?}");
    let said = |file: &str, reason: &str| {
        assert!(
            log.iter()
                .any(|line| line.contains(&format!("'{file}'")) && line.contains(reason)),
            "{file}: {reason} in {log:#?}"
        )
    };
    said("tiles/missing.png", "there is no such file");
    said("tiles/broken.png", "the PNG picture is broken");
    said("tiles/gif.png", "neither a PNG nor a JPEG");
    said("tiles/wide.png", "4097 × 1 pixels");
    said("tiles/large.png", "at most 8 MiB");
    said("tiles/folder.png", "not a file");

    // Read again after a while: the same reasons are not said again, and nothing is drawn again.
    let sent = received(&plugins);
    node.advance(LOOK);
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(node.take_log(), Vec::<String>::new());
    assert_eq!(received(&plugins), sent);
}

/// A link inside the folder that leads out of it is not followed: a configuration names files of its own
/// folder only.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_folder_of_the_configuration_is_not_followed() {
    let outside = folder("outside");
    std::fs::write(
        outside.join("tiles/secret.png"),
        png_of(&plain(8, 8, [255, 0, 0])),
    )
    .unwrap();
    let folder = folder("linked");
    std::os::unix::fs::symlink(outside.join("tiles"), folder.join("tiles/elsewhere")).unwrap();
    let inside = folder.join("tiles/inside.png");
    std::fs::write(&inside, png_of(&plain(8, 8, [0, 255, 0]))).unwrap();
    std::os::unix::fs::symlink(&inside, folder.join("tiles/link.png")).unwrap();
    let document = household_with(&[
        ("Out", "{ file: tiles/elsewhere/secret.png }"),
        ("In", "{ file: tiles/link.png }"),
    ]);
    let (mut node, plugins) = started(&folder, &document);
    assert!(node.wait_for_pictures(PATIENCE));

    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(
            &picture_tile("tiles/elsewhere/secret.png", None, "Out"),
            None
        )
    );
    // A link that stays inside the folder is followed.
    assert_eq!(
        key(&plugins, 0, 1),
        drawn_with(
            &picture_tile("tiles/link.png", None, "In"),
            Some(plain(8, 8, [0, 255, 0]))
        )
    );
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(
        log[0].contains("outside the folder of the configuration"),
        "{log:#?}"
    );
}

/// The node reads the pictures in use again every few seconds: a file replaced under the same name is shown, one
/// that appears is shown, and one that disappears gives way to what stands in for it. Only its key is sent again.
#[test]
fn a_picture_that_changes_on_disk_is_shown_after_the_next_look() {
    let folder = folder("changing");
    let file = folder.join("tiles/sun.png");
    std::fs::write(&file, png_of(&plain(16, 16, [250, 200, 40]))).unwrap();
    let document = household_with(&[
        ("Słońce", "{ file: tiles/sun.png }"),
        ("Księżyc", "{ file: tiles/moon.png }"),
        ("Radio", "{ emoji: \"📻\" }"),
    ]);
    let (mut node, plugins) = started(&folder, &document);
    assert!(node.wait_for_pictures(PATIENCE));
    let sun = picture_tile("tiles/sun.png", None, "Słońce");
    let moon = picture_tile("tiles/moon.png", None, "Księżyc");
    assert_eq!(key(&plugins, 0, 1), drawn_with(&moon, None));
    node.take_log();

    // Nothing changed on disk: nothing is drawn again.
    let sent = received(&plugins);
    node.advance(LOOK);
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(received(&plugins), sent);

    // The file is replaced, and the missing one appears.
    let red = plain(16, 16, [220, 30, 30]);
    std::fs::write(&file, png_of(&red)).unwrap();
    std::fs::write(
        folder.join("tiles/moon.png"),
        png_of(&plain(12, 12, [200, 200, 220])),
    )
    .unwrap();
    // Before the next look nothing is read.
    node.advance(LOOK - Duration::from_millis(100));
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(received(&plugins), sent);
    node.advance(Duration::from_millis(100));
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(key(&plugins, 0, 0), drawn_with(&sun, Some(red)));
    assert_eq!(
        key(&plugins, 0, 1),
        drawn_with(&moon, Some(plain(12, 12, [200, 200, 220])))
    );
    assert_eq!(
        received(&plugins),
        sent + 2,
        "only the two keys are sent again"
    );
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:#?}");
    assert!(log[0].contains("'tiles/moon.png'") && log[0].contains("can be shown now"));

    // The file is removed: what stands in for it comes back, and the reason is said.
    std::fs::remove_file(&file).unwrap();
    node.advance(LOOK);
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(key(&plugins, 0, 0), drawn_with(&sun, None));
    let log = node.take_log();
    assert!(
        log.len() == 1 && log[0].contains("there is no such file"),
        "{log:#?}"
    );
}

/// A change of the configuration under a running node: an icon that becomes a picture, another picture, or an
/// emoji again redraws the deck that shows it, and a change on a screen no deck shows draws nothing.
#[test]
fn an_icon_changed_under_a_running_node_is_drawn_where_it_is_shown() {
    let folder = folder("applied");
    std::fs::write(
        folder.join("tiles/a.png"),
        png_of(&plain(8, 8, [10, 200, 10])),
    )
    .unwrap();
    std::fs::write(
        folder.join("tiles/b.png"),
        png_of(&plain(8, 8, [10, 10, 200])),
    )
    .unwrap();
    let other =
        "  other:\n    name: Other\n    placements:\n      x: { order: 1, label: X, icon: ICON }\n";
    let document = |first: &str, second: &str| {
        format!(
            "{}{}",
            household_with(&[("A", first), ("B", "{ emoji: \"📻\" }")]),
            other.replace("ICON", second)
        )
    };
    let config = |first: &str, second: &str| parse(&document(first, second), "home.yaml").unwrap();
    let (mut node, plugins) = started(&folder, &document("{ emoji: \"🌞\" }", "{ emoji: \"🌙\" }"));
    let a = picture_tile("tiles/a.png", None, "A");

    let sent = received(&plugins);
    assert_eq!(
        node.apply(
            &config("{ file: tiles/a.png }", "{ emoji: \"🌙\" }"),
            &plugins
        ),
        Ok(true)
    );
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(&a, Some(plain(8, 8, [10, 200, 10])))
    );
    assert!(received(&plugins) > sent);

    // A picture on a screen the deck does not show is read, and nothing is drawn.
    let sent = received(&plugins);
    assert_eq!(
        node.apply(
            &config("{ file: tiles/a.png }", "{ file: tiles/b.png }"),
            &plugins
        ),
        Ok(true)
    );
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(received(&plugins), sent);

    // Back to the emoji.
    assert_eq!(
        node.apply(
            &config("{ emoji: \"🌞\" }", "{ file: tiles/b.png }"),
            &plugins
        ),
        Ok(true)
    );
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(key(&plugins, 0, 0), drawn(Some("🌞"), "A", Live::Idle));
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// A document over it turns a file's emoji into a picture with one value, as a change through the API writes it,
/// and dropping that value brings the emoji back (ADR 0005). The picture is read for the running node.
#[test]
fn a_document_over_a_file_turns_an_emoji_into_a_picture_with_one_value() {
    let folder = folder("layers");
    std::fs::write(
        folder.join("tiles/sam.png"),
        png_of(&plain(20, 20, [200, 40, 40])),
    )
    .unwrap();
    let file = household_with(&[("Sam", "{ emoji: \"🚒\" }")]);
    // What the panel wrote over the household's file: the file stands below it, as a pack's documents would.
    let layers = |changed: Option<&str>| match changed {
        Some(changed) => Layers::new()
            .with(Layer::Packs, "home.yaml", file.as_str())
            .with(Layer::Files, "changed.yaml", changed),
        None => Layers::new().with(Layer::Files, "home.yaml", file.as_str()),
    };
    let (mut node, plugins) = started(&folder, &file);
    assert_eq!(key(&plugins, 0, 0), drawn(Some("🚒"), "Sam", Live::Idle));

    let managed = "schema: 1\nscreens:\n  stories:\n    placements:\n      p0:\n        icon: { file: tiles/sam.png }\n";
    let overridden = layers(Some(managed))
        .config()
        .expect("one value is a valid override");
    assert_eq!(node.apply(&overridden, &plugins), Ok(true));
    assert!(node.wait_for_pictures(PATIENCE));
    // The file's emoji stands in for the picture, which is shown.
    let sam = picture_tile("tiles/sam.png", Some("🚒"), "Sam");
    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(&sam, Some(plain(20, 20, [200, 40, 40])))
    );

    let dropped = layers(None).config().unwrap();
    assert_eq!(node.apply(&dropped, &plugins), Ok(true));
    assert_eq!(key(&plugins, 0, 0), drawn(Some("🚒"), "Sam", Live::Idle));
}

/// A node that was not given the folder of its configuration reads no picture file, and says so.
#[test]
fn a_node_without_a_folder_shows_what_stands_in_for_pictures() {
    let document = household_with(&[("Sam", "{ file: tiles/sam.png, emoji: \"🚒\" }")]);
    let config = parse(&document, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(&picture_tile("tiles/sam.png", Some("🚒"), "Sam"), None)
    );
    let log = node.take_log();
    assert!(
        log.len() == 1 && log[0].contains("started without the folder"),
        "{log:#?}"
    );
}

/// A JPEG picture wider than a picture may be is refused from its header, with the same words as a PNG one.
#[test]
fn a_jpeg_picture_too_large_is_refused_by_its_size() {
    let folder = folder("wide-jpeg");
    std::fs::write(folder.join("tiles/wide.jpg"), jpeg_of(4100, 8, [0, 0, 0])).unwrap();
    let (mut node, _plugins) = started(
        &folder,
        &household_with(&[("Wide", "{ file: tiles/wide.jpg }")]),
    );
    assert!(node.wait_for_pictures(PATIENCE));
    let log = node.take_log();
    assert!(
        log.len() == 1 && log[0].contains("4100 × 8 pixels"),
        "{log:#?}"
    );
}

/// A named pipe under a picture's name is refused without being opened: opening it would wait for a writer, and the
/// thread that reads pictures with it.
#[cfg(unix)]
#[test]
fn a_named_pipe_is_not_opened() {
    let folder = folder("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(folder.join("tiles/pipe.png"))
        .status()
        .unwrap();
    assert!(made.success());
    let read = jukelet_host::pictures::read(&folder, &ImageRef::File("tiles/pipe.png".into()));
    assert_eq!(read.err().as_deref(), Some("it is not a file"));
}

/// A file is read again only when its size or time changed, so that looking at many large pictures every few
/// seconds costs little; a file rewritten with the same size and given back its old time is therefore seen only at
/// the next full look, once a minute (`pictures::FULL_LOOK`).
#[test]
fn a_file_with_the_same_size_and_time_is_read_again_at_the_full_look() {
    let folder = folder("stamp");
    let file = folder.join("tiles/sun.png");
    std::fs::write(&file, png_of(&plain(16, 16, [250, 200, 40]))).unwrap();
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    let (mut node, plugins) = started(
        &folder,
        &household_with(&[("Słońce", "{ file: tiles/sun.png }")]),
    );
    assert!(node.wait_for_pictures(PATIENCE));
    let sun = picture_tile("tiles/sun.png", None, "Słońce");

    // One step of green less: a picture of the same size on disk.
    let other = plain(16, 16, [250, 199, 40]);
    let bytes = png_of(&other);
    assert_eq!(
        bytes.len() as u64,
        std::fs::metadata(&file).unwrap().len(),
        "the same size"
    );
    std::fs::write(&file, &bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    for _ in 1..jukelet_host::pictures::FULL_LOOK {
        node.advance(LOOK);
        assert!(node.wait_for_pictures(PATIENCE));
    }
    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(&sun, Some(plain(16, 16, [250, 200, 40])))
    );
    node.advance(LOOK);
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(key(&plugins, 0, 0), drawn_with(&sun, Some(other)));
}

/// A picture is kept as large as an icon is on the largest tile a host draws, so that it is never enlarged, also on
/// a virtual surface with the largest keys it takes (found by the review of B4: pictures were kept for 144-pixel
/// tiles, and enlarged 2.5 times on keys of 512).
#[test]
fn a_picture_is_not_enlarged_on_the_largest_tile() {
    use jukelet_render::{LARGEST_TILE, icon_side};
    let folder = folder("largest");
    std::fs::write(
        folder.join("tiles/big.png"),
        png_of(&plain(1000, 1000, [10, 120, 200])),
    )
    .unwrap();
    let kept =
        jukelet_host::pictures::read(&folder, &ImageRef::File("tiles/big.png".into())).unwrap();
    assert_eq!(jukelet_host::pictures::kept_side(), icon_side(LARGEST_TILE));
    assert_eq!(
        (kept.width(), kept.height()),
        (icon_side(LARGEST_TILE), icon_side(LARGEST_TILE))
    );
    // On the largest tile the picture's square is exactly the kept picture: drawn at its own size.
    let tile = picture_tile("tiles/big.png", None, "");
    let image = render(
        &tile,
        Some(&kept),
        &Profile::new(LARGEST_TILE),
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    let background = Theme::default().background;
    let coloured = (0..LARGEST_TILE)
        .filter(|&x| image.pixel(x, LARGEST_TILE / 2) != Some(background))
        .count();
    assert_eq!(coloured, usize::from(kept.width()));
    // A surface whose keys are larger than any tile drawn is not drawn, and the log says why.
    let document = household_with(&[("Big", "{ file: tiles/big.png }")])
        .replace("size: 72", &format!("size: {}", LARGEST_TILE + 1));
    let (mut node, plugins) = started(&folder, &document);
    assert_eq!(key(&plugins, 0, 0), None);
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("no tile is drawn larger than 512")),
        "{log:#?}"
    );
    // It is said once, not at every change of what the surface would show (left by the review of B4).
    for label in ["Bigger", "Biggest"] {
        let changed = parse(
            &document.replace("\"Big\"", &format!("\"{label}\"")),
            "home.yaml",
        )
        .unwrap();
        assert_eq!(node.apply(&changed, &plugins), Ok(true));
    }
    let log = node.take_log();
    assert!(
        !log.iter().any(|line| line.contains("larger than")),
        "{log:#?}"
    );
}

/// The now-playing widget shows the picture of the placement whose press started what plays, through the same image
/// service and the same kept picture (ADR 0022), and a picture that changes on disk is drawn again on the widget's
/// key too. No other picture is read for it.
#[test]
fn the_now_playing_widget_shows_the_picture_of_what_was_pressed() {
    use jukelet_domain::tile::Widget;
    let folder = folder("widget");
    let sun = plain(16, 16, [250, 200, 40]);
    std::fs::write(folder.join("tiles/sun.png"), png_of(&sun)).unwrap();
    let document = household_with(&[("Słońce", "{ file: tiles/sun.png }")]).replacen(
        "label: \"Słońce\"",
        "label: \"Słońce\", item: { source: catalogue, path: sam/1 }",
        1,
    ) + "household: { layout-template: player }
templates:
  player:
    slots:
      now: { anchor: bottom-right, widget: now-playing }
";
    let (mut node, plugins) = started(&folder, &document);
    assert!(node.wait_for_pictures(PATIENCE));
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let widget = |live| Tile {
        live,
        widget: Some(Widget::NowPlaying),
        ..picture_tile("tiles/sun.png", None, "Słońce")
    };
    assert_eq!(
        key(&plugins, 1, 2),
        drawn_with(&widget(Live::Starting), Some(sun))
    );

    // Another picture under the same name, of another size so that the next look sees it: the placement's key
    // and the widget's are drawn again.
    let moon = plain(20, 20, [200, 200, 230]);
    std::fs::write(folder.join("tiles/sun.png"), png_of(&moon)).unwrap();
    node.advance(LOOK);
    assert!(node.wait_for_pictures(PATIENCE));
    assert_eq!(
        key(&plugins, 1, 2),
        drawn_with(&widget(Live::Starting), Some(moon.clone()))
    );
    assert_eq!(
        key(&plugins, 0, 0),
        drawn_with(
            &Tile {
                live: Live::Starting,
                ..picture_tile("tiles/sun.png", None, "Słońce")
            },
            Some(moon)
        )
    );
    let _ = std::fs::remove_dir_all(&folder);
}
