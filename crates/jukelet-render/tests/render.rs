//! The renderer seen from outside: a tile description in, pixels out.
//!
//! These tests check properties of the image. Comparison with reference images, with the difference shown in
//! the pull request (NF-TEST-2), is a separate harness.

use jukelet_domain::tile::{Icon, Tile};
use jukelet_render::{FontSet, Image, Profile, Rgb, Theme, render};

fn fonts() -> FontSet {
    FontSet::new(
        include_bytes!("../fonts/NotoSans-Regular.ttf"),
        include_bytes!("../fonts/NotoEmoji[wght].ttf"),
    )
    .expect("the bundled fonts are readable")
}

fn tile(icon: Option<&str>, label: &str) -> Tile {
    Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
    }
}

fn draw(tile: &Tile, size: u16) -> Image {
    render(tile, &Profile { size }, &Theme::default(), &fonts()).expect("the tile renders")
}

/// The smallest box around the pixels that are not background: left, top, right, bottom, inclusive.
fn ink(image: &Image) -> Option<(u16, u16, u16, u16)> {
    let background = Theme::default().background;
    let mut found: Option<(u16, u16, u16, u16)> = None;
    for y in 0..image.height() {
        for x in 0..image.width() {
            if image.pixel(x, y) != Some(background) {
                let (left, top, right, bottom) = found.unwrap_or((x, y, x, y));
                found = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
            }
        }
    }
    found
}

/// FNV-1a over the pixels: enough to tell whether two machines drew the same image.
fn fingerprint(image: &Image) -> u64 {
    image
        .as_rgb()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

const SIZES: [u16; 3] = [72, 96, 144];

#[test]
fn an_empty_tile_is_the_background() {
    let image = draw(&Tile::default(), 96);
    assert_eq!((image.width(), image.height()), (96, 96));
    assert_eq!(image.as_rgb().len(), 96 * 96 * 3);
    assert_eq!(ink(&image), None);
    assert_eq!(image.pixel(0, 0), Some(Rgb(0x1b, 0x1f, 0x2a)));
    assert_eq!(image.pixel(96, 0), None);
}

#[test]
fn a_label_of_spaces_is_no_label() {
    assert_eq!(draw(&tile(None, "   "), 96), draw(&Tile::default(), 96));
}

#[test]
fn text_is_drawn_in_the_foreground_colour() {
    let image = draw(&tile(None, "Radio"), 96);
    let foreground = Theme::default().foreground;
    let full = (0..96)
        .flat_map(|y| (0..96).map(move |x| (x, y)))
        .filter(|&(x, y)| image.pixel(x, y) == Some(foreground));
    assert!(
        full.count() > 20,
        "the stems of the letters are fully covered"
    );
}

#[test]
fn polish_letters_have_their_own_glyphs() {
    // A font without the letters would draw the same box for each of them.
    let letters = [
        "ą", "ć", "ę", "ł", "ń", "ó", "ś", "ź", "ż", "Ą", "Ć", "Ę", "Ł", "Ń", "Ó", "Ś", "Ź", "Ż",
    ];
    let images: Vec<Image> = letters
        .iter()
        .map(|letter| draw(&tile(None, letter), 96))
        .collect();
    for (index, image) in images.iter().enumerate() {
        assert!(ink(image).is_some(), "{} draws nothing", letters[index]);
        for other in index + 1..images.len() {
            assert_ne!(
                image, &images[other],
                "{} and {} look the same",
                letters[index], letters[other]
            );
        }
    }
    // The diacritic is ink that the plain letter does not have.
    let (_, plain_top, _, _) = ink(&draw(&tile(None, "Z"), 96)).unwrap();
    let (_, dotted_top, _, _) = ink(&draw(&tile(None, "Ż"), 96)).unwrap();
    assert!(dotted_top < plain_top);
}

#[test]
fn an_emoji_sequence_is_one_picture() {
    // Man, woman and girl joined into a family: one glyph, not three side by side.
    let family = ink(&draw(&tile(Some("👨\u{200d}👩\u{200d}👧"), ""), 96)).unwrap();
    let man = ink(&draw(&tile(Some("👨"), ""), 96)).unwrap();
    let three = ink(&draw(&tile(Some("👨👩👧"), ""), 96)).unwrap();
    let width = |(left, _, right, _): (u16, u16, u16, u16)| right - left + 1;
    assert!(
        width(family) < width(man) * 2,
        "family {family:?}, man {man:?}"
    );
    // Three separate people are wider than the tile and are cut at its edges.
    assert!(
        width(three) > width(family),
        "three people {three:?}, family {family:?}"
    );
}

#[test]
fn an_icon_alone_is_centred() {
    for size in SIZES {
        let (left, top, right, bottom) = ink(&draw(&tile(Some("📖"), ""), size)).unwrap();
        let (space_left, space_right) = (left, size - 1 - right);
        let (space_top, space_bottom) = (top, size - 1 - bottom);
        assert!(
            space_left.abs_diff(space_right) <= 2,
            "{size}: {left}..{right}"
        );
        assert!(
            space_top.abs_diff(space_bottom) <= 2,
            "{size}: {top}..{bottom}"
        );
    }
}

#[test]
fn the_label_stands_under_the_icon() {
    for size in SIZES {
        let (_, _, _, icon_bottom) = ink(&draw(&tile(Some("🚒"), ""), size)).unwrap();
        let (_, label_top, _, _) = ink(&draw(&tile(None, "Sam"), size)).unwrap();
        let both = draw(&tile(Some("🚒"), "Sam"), size);
        let (_, top, _, bottom) = ink(&both).unwrap();
        // With a label the icon moves up and gets smaller, and the label is below the middle.
        assert!(top < size / 4, "{size}: the icon starts at {top}");
        assert!(bottom > size * 3 / 4, "{size}: the label ends at {bottom}");
        assert!(icon_bottom > size / 2 && label_top < size / 2);
    }
}

#[test]
fn nothing_is_drawn_in_the_margin() {
    let cases = [
        tile(None, "Mól książkowy"),
        tile(
            None,
            "Zażółć gęślą jaźń w Szczebrzeszynie chrząszcz brzmi w trzcinie",
        ),
        tile(None, "Konstantynopolitańczykowianeczka"),
        tile(
            Some("📖"),
            "Baśnie braci Grimm i inne opowieści na dobranoc",
        ),
        tile(Some("🚒"), "Strażak Sam"),
        tile(Some("👨\u{200d}👩\u{200d}👧"), "WWWWWWWWWWWWWWWWWWWWWWWW"),
    ];
    for size in SIZES {
        // One pixel less than the margin: anti-aliasing may touch the pixel next to the outline.
        let margin = (f32::from(size) * 0.06).round() as u16 - 1;
        for case in &cases {
            let (left, top, right, bottom) = ink(&draw(case, size)).unwrap();
            assert!(
                left >= margin && top >= margin && right < size - margin && bottom < size - margin,
                "{size}: {case:?} draws in {left}..{right} × {top}..{bottom}"
            );
        }
    }
}

#[test]
fn a_label_that_does_not_fit_ends_with_an_ellipsis() {
    // Three lines fit; a longer text is cut, so adding more words at the end changes nothing.
    let long = draw(
        &tile(
            None,
            "raz dwa trzy cztery pięć sześć siedem osiem dziewięć dziesięć",
        ),
        96,
    );
    let longer = draw(
        &tile(
            None,
            "raz dwa trzy cztery pięć sześć siedem osiem dziewięć dziesięć jedenaście",
        ),
        96,
    );
    assert_eq!(long, longer);
    // A text that fits is not cut: adding a word changes the image.
    assert_ne!(
        draw(&tile(None, "raz dwa"), 96),
        draw(&tile(None, "raz dwa trzy"), 96)
    );
}

#[test]
fn a_word_wider_than_the_tile_is_broken_not_lost() {
    let word = draw(&tile(None, "Konstantynopol"), 72);
    let (_, top, _, bottom) = ink(&word).unwrap();
    let (_, short_top, _, short_bottom) = ink(&draw(&tile(None, "Konstan"), 72)).unwrap();
    assert!(
        bottom - top > (short_bottom - short_top) * 3 / 2,
        "the word takes a second line"
    );
}

#[test]
fn tiny_and_empty_profiles_do_not_panic() {
    for size in [0, 1, 2, 7, 16] {
        let image = draw(&tile(Some("📖"), "Baśnie braci Grimm"), size);
        assert_eq!((image.width(), image.height()), (size, size));
    }
}

/// The renderer promises the same pixels on every machine (ADR 0022). These values were produced on macOS on
/// arm64; CI repeats them on Linux on x86_64 and arm64. A deliberate change to the renderer or the fonts changes
/// them, together with the reference images.
#[test]
fn pixels_are_the_same_on_every_machine() {
    let cases = [
        (tile(Some("🚒"), "Strażak Sam"), 96, 0x9a240d53e21a598c_u64),
        (tile(None, "Zażółć gęślą jaźń"), 72, 0x06285bd1355d6429),
        (
            tile(Some("👨\u{200d}👩\u{200d}👧"), ""),
            144,
            0x55c8dffac4bf0ae3,
        ),
    ];
    for (case, size, expected) in cases {
        let image = draw(&case, size);
        assert_eq!(image, draw(&case, size), "two runs differ");
        assert_eq!(
            fingerprint(&image),
            expected,
            "{case:?} at {size}: got {:#018x}",
            fingerprint(&image)
        );
    }
}
