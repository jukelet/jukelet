//! The renderer seen from outside: a tile description in, pixels out.
//!
//! These tests check properties of the image; `reference.rs` compares whole images with stored ones.

use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, ImageRef, Live, Tile};
use jukelet_render::{FontSet, Image, Picture, Profile, Rgb, Theme, render};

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
        ..Tile::default()
    }
}

fn draw(tile: &Tile, size: u16) -> Image {
    render(tile, None, &Profile::new(size), &Theme::default(), &fonts()).expect("the tile renders")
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

const SIZES: [u16; 3] = [72, 96, 144];
/// What a crowded tile of 72 pixels leaves of a square picture shown as given, and of one three times as wide, once
/// its label has given way to one line.
const SQUARE_AT_72: u16 = 26;
const WIDE_AT_72: (u16, u16) = (26, 9);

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
        // Badges stay inside the margin, where the frame of the live state does not cover them.
        Tile {
            badges: [Corner::TopLeft, Corner::TopRight]
                .map(|corner| Badge {
                    kind: BadgeKind::Unavailable,
                    corner,
                })
                .to_vec(),
            ..tile(Some("📖"), "Bajki")
        },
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

fn picture_tile(instead: Option<&str>, label: &str) -> Tile {
    Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("tiles/a.png".into()),
            instead: instead.map(Into::into),
            as_given: false,
        }),
        label: label.into(),
        ..Tile::default()
    }
}

/// An opaque grey picture of `width` × `height` pixels.
fn grey(width: u16, height: u16) -> Picture {
    let pixels = usize::from(width) * usize::from(height);
    Picture::new(width, height, [128, 128, 128, 255].repeat(pixels)).unwrap()
}

fn with_picture(tile: &Tile, picture: &Picture, size: u16) -> Image {
    render(
        tile,
        Some(picture),
        &Profile::new(size),
        &Theme::default(),
        &fonts(),
    )
    .expect("the tile renders")
}

#[test]
fn a_picture_alone_is_centred_and_keeps_its_proportions() {
    for size in SIZES {
        let (left, top, right, bottom) = ink(&with_picture(
            &picture_tile(None, ""),
            &grey(300, 100),
            size,
        ))
        .unwrap();
        let (width, height) = (right - left + 1, bottom - top + 1);
        assert!(
            width.abs_diff(height * 3) <= 3,
            "{size}: {width} × {height}"
        );
        assert!(
            left.abs_diff(size - 1 - right) <= 1,
            "{size}: {left}..{right}"
        );
        assert!(
            top.abs_diff(size - 1 - bottom) <= 1,
            "{size}: {top}..{bottom}"
        );
        let margin = (f32::from(size) * 0.06).round() as u16;
        assert!(
            left >= margin && right < size - margin,
            "{size}: {left}..{right}"
        );
    }
}

#[test]
fn a_small_picture_is_enlarged_to_the_size_of_an_icon() {
    let small = with_picture(&picture_tile(None, ""), &grey(4, 4), 96);
    let large = with_picture(&picture_tile(None, ""), &grey(400, 400), 96);
    assert_eq!(small, large);
}

#[test]
fn a_picture_that_is_not_there_is_not_an_empty_key() {
    for size in SIZES {
        let missing = draw(&picture_tile(None, ""), size);
        assert!(ink(&missing).is_some(), "{size}: a placeholder stands in");
        // The emoji a placement gives to stand in for its picture is drawn as an emoji icon would be.
        assert_eq!(
            draw(&picture_tile(Some("📖"), "Bajki"), size),
            draw(&tile(Some("📖"), "Bajki"), size)
        );
        // The label stays where it is when the picture arrives.
        let label_only = |image: &Image| {
            let lower = (size * 2 / 3..size).flat_map(|y| (0..size).map(move |x| (x, y)));
            lower.map(|(x, y)| image.pixel(x, y)).collect::<Vec<_>>()
        };
        assert_eq!(
            label_only(&draw(&picture_tile(None, "Bajki"), size)),
            label_only(&with_picture(
                &picture_tile(None, "Bajki"),
                &grey(10, 10),
                size
            ))
        );
    }
}

#[test]
fn tiny_and_empty_profiles_do_not_panic_with_a_picture() {
    for size in [0, 1, 2, 7, 16] {
        let image = with_picture(
            &picture_tile(None, "Baśnie braci Grimm"),
            &grey(30, 7),
            size,
        );
        assert_eq!((image.width(), image.height()), (size, size));
    }
}

/// A badge never covers the label: a tile with a badge has its label where it would be under an icon, below the
/// badges (found by the review of B4: the disc covered the end of the first line of a label of three lines).
#[test]
fn a_badge_does_not_cover_the_label() {
    let unavailable = |corner| Badge {
        kind: BadgeKind::Unavailable,
        corner,
    };
    for size in SIZES {
        let label = tile(None, "Wielki pożar w kuchni strażaka");
        let badged = Tile {
            badges: vec![unavailable(Corner::TopRight), unavailable(Corner::TopLeft)],
            ..label.clone()
        };
        let badges_only = Tile {
            badges: badged.badges.clone(),
            ..Tile::default()
        };
        let (_, _, _, badge_bottom) = ink(&draw(&badges_only, size)).unwrap();
        let below = draw(
            &Tile {
                badges: Vec::new(),
                ..tile(Some("📖"), "Wielki pożar w kuchni strażaka")
            },
            size,
        );
        // The label is drawn as under an icon: every pixel of it is below the badges.
        let drawn = draw(&badged, size);
        let alone = draw(&badges_only, size);
        for y in 0..=badge_bottom {
            for x in 0..size {
                let (with, plain) = (drawn.pixel(x, y), alone.pixel(x, y));
                assert_eq!(
                    with, plain,
                    "{size}: the label reaches ({x}, {y}) among the badges"
                );
            }
        }
        let rows = |image: &Image| {
            (badge_bottom + 1..size)
                .map(|y| (0..size).map(|x| image.pixel(x, y)).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        let lowest = size * 3 / 5;
        assert_eq!(
            rows(&drawn)[usize::from(lowest - badge_bottom)..],
            rows(&below)[usize::from(lowest - badge_bottom)..],
            "{size}: the label stands where it stands under an icon"
        );
    }
}

/// The busy indicator of a starting tile never covers the label either: the label stands as it does under an icon,
/// and the hourglass is drawn inside the margin, where the frame of the live state does not cover it.
#[test]
fn the_busy_indicator_does_not_cover_the_label() {
    let starting = |tile: Tile| Tile {
        live: Live::Starting,
        ..tile
    };
    for size in SIZES {
        let indicator = draw(&starting(Tile::default()), size);
        // Inside the margin only the hourglass differs from an empty key; the frame is at the edge.
        let margin = (f32::from(size) * 0.06).round() as u16;
        let empty = draw(&Tile::default(), size);
        let mut bottom = None;
        for y in margin..size - margin {
            for x in margin..size - margin {
                if indicator.pixel(x, y) != empty.pixel(x, y) {
                    bottom = Some(y);
                    assert!(
                        x < size / 2,
                        "{size}: the hourglass is in the top left corner"
                    );
                }
            }
        }
        let bottom = bottom.expect("the hourglass is drawn");
        assert!(
            bottom < size / 2,
            "{size}: the hourglass is in the top left corner"
        );

        let drawn = draw(
            &starting(tile(None, "Wielki pożar w kuchni strażaka")),
            size,
        );
        for y in 0..=bottom {
            for x in 0..size {
                assert_eq!(
                    drawn.pixel(x, y),
                    indicator.pixel(x, y),
                    "{size}: the label reaches ({x}, {y}) beside the hourglass"
                );
            }
        }
        let under_icon = draw(
            &starting(tile(Some("📖"), "Wielki pożar w kuchni strażaka")),
            size,
        );
        for y in size * 3 / 5..size {
            for x in 0..size {
                assert_eq!(
                    drawn.pixel(x, y),
                    under_icon.pixel(x, y),
                    "{size}: the label stands where it stands under an icon, at ({x}, {y})"
                );
            }
        }
    }
}

/// A key whose device hides an edge shows the tile drawn for the side it shows, in its middle, and the background on
/// the edge: the frame, the badges and the busy indicator move inside with everything else.
#[test]
fn a_hidden_edge_moves_the_whole_tile_inside() {
    let theme = Theme::default();
    let cases = [
        Tile {
            live: Live::Playing,
            ..tile(Some("🚒"), "Strażak Sam")
        },
        Tile {
            live: Live::Starting,
            badges: vec![Badge {
                kind: BadgeKind::Unavailable,
                corner: Corner::TopRight,
            }],
            ..tile(None, "Wielki pożar w kuchni strażaka")
        },
    ];
    for size in SIZES {
        for percent in [1, 3, 10] {
            let profile = Profile::hiding(size, percent);
            let hidden = profile.hidden;
            assert_eq!(
                hidden,
                (f32::from(size) * f32::from(percent) / 100.0).round() as u16
            );
            for case in &cases {
                let drawn = render(case, None, &profile, &theme, &fonts()).unwrap();
                let shown = draw(case, size - 2 * hidden);
                assert_eq!((drawn.width(), drawn.height()), (size, size));
                for y in 0..size {
                    for x in 0..size {
                        let inside = (hidden..size - hidden).contains(&x)
                            && (hidden..size - hidden).contains(&y);
                        let expected = match inside {
                            true => shown.pixel(x - hidden, y - hidden),
                            false => Some(theme.background),
                        };
                        assert_eq!(
                            drawn.pixel(x, y),
                            expected,
                            "{size}, {percent} %: ({x}, {y})"
                        );
                    }
                }
            }
        }
    }
    // Nothing hidden is the key as it was, and an edge larger than half the key leaves a pixel.
    assert_eq!(Profile::hiding(96, 0), Profile::new(96));
    let all = Profile {
        size: 16,
        hidden: 40,
        moved: (0, 0),
    };
    let drawn = render(&cases[0], None, &all, &theme, &fonts()).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (16, 16));
}

/// A shifted image is the image moved within its bounds: what moves out of it is cut, and the strip that opens on the
/// other side is the fill colour. A host shifts a rendered tile, hidden edge included, for a device whose image sits
/// off-centre; the extremes of what a station may write (8 pixels each way, with an edge of 20 per cent) stay inside
/// the tile at every size.
#[test]
fn a_shifted_image_is_the_image_moved_with_a_strip_of_the_fill() {
    let theme = Theme::default();
    let cases = [
        Tile {
            live: Live::Playing,
            ..tile(Some("🚒"), "Strażak Sam")
        },
        Tile {
            live: Live::Starting,
            badges: vec![Badge {
                kind: BadgeKind::Unavailable,
                corner: Corner::TopRight,
            }],
            ..tile(None, "Wielki pożar w kuchni strażaka")
        },
    ];
    let shifts: [(u8, i16, i16); 8] = [
        (0, 1, 1),
        (0, -1, 0),
        (2, 1, 1),
        (4, -3, 2),
        (0, 8, -8),
        (0, -8, 8),
        (20, 8, 8),
        (20, -8, -8),
    ];
    for size in SIZES {
        for (percent, right, down) in shifts {
            for case in &cases {
                let still = render(
                    case,
                    None,
                    &Profile::hiding(size, percent),
                    &theme,
                    &fonts(),
                )
                .unwrap();
                let moved = still.shifted(right, down, theme.background);
                assert_eq!((moved.width(), moved.height()), (size, size));
                assert_eq!(
                    moved.as_rgb().len(),
                    usize::from(size) * usize::from(size) * 3
                );
                for y in 0..size {
                    for x in 0..size {
                        let from = (
                            i32::from(x) - i32::from(right),
                            i32::from(y) - i32::from(down),
                        );
                        let expected = match (u16::try_from(from.0), u16::try_from(from.1)) {
                            (Ok(x), Ok(y)) if x < size && y < size => still.pixel(x, y),
                            _ => Some(theme.background),
                        };
                        assert_eq!(
                            moved.pixel(x, y),
                            expected,
                            "{size}, {percent} %, {right} right, {down} down: ({x}, {y})"
                        );
                    }
                }
            }
        }
    }
}

/// No shift is the image as it was.
#[test]
fn no_shift_changes_nothing() {
    let theme = Theme::default();
    let playing = Tile {
        live: Live::Playing,
        ..tile(Some("🚒"), "Strażak Sam")
    };
    for size in SIZES {
        for percent in [0, 3] {
            let drawn = render(
                &playing,
                None,
                &Profile::hiding(size, percent),
                &theme,
                &fonts(),
            )
            .unwrap();
            assert_eq!(drawn.shifted(0, 0, Rgb(255, 0, 0)), drawn);
        }
    }
}

/// An edge of 2 per cent and a shift of one pixel right and down, the values the owner found fine on the Stream Deck XL
/// on 2026-12-01 ("jest ok"), leave a band of three pixels at the left and the top and of one at the right and the
/// bottom, and the frame of what plays is whole on all four sides.
#[test]
fn a_hidden_edge_and_a_shift_together_keep_the_frame_whole() {
    let theme = Theme::default();
    let playing = Tile {
        live: Live::Playing,
        ..tile(Some("🚒"), "Strażak Sam")
    };
    let drawn = render(&playing, None, &Profile::hiding(96, 2), &theme, &fonts()).unwrap();
    let moved = drawn.shifted(1, 1, theme.background);
    assert_eq!(ink(&moved), Some((3, 3, 94, 94)));
    for along in [3, 48, 94] {
        for (x, y) in [(3, along), (94, along), (along, 3), (along, 94)] {
            assert_eq!(moved.pixel(x, y), Some(theme.accent), "({x}, {y})");
        }
    }
}

/// A shift as large as the image or larger leaves only the fill, and does not panic, also on a tiny image.
#[test]
fn a_shift_larger_than_the_image_leaves_the_fill() {
    let theme = Theme::default();
    let playing = Tile {
        live: Live::Playing,
        ..tile(Some("🚒"), "Strażak Sam")
    };
    let drawn = render(&playing, None, &Profile::new(72), &theme, &fonts()).unwrap();
    for (right, down) in [
        (72, 0),
        (0, -72),
        (i16::MAX, i16::MIN),
        (i16::MIN, i16::MAX),
    ] {
        let moved = drawn.shifted(right, down, theme.background);
        assert_eq!((moved.width(), moved.height()), (72, 72));
        assert_eq!(ink(&moved), None, "{right}, {down}");
    }
    let tiny = render(
        &playing,
        None,
        &Profile {
            size: 16,
            hidden: 40,
            moved: (0, 0),
        },
        &theme,
        &fonts(),
    )
    .unwrap();
    assert_eq!(
        tiny.shifted(8, -8, theme.background).as_rgb().len(),
        16 * 16 * 3
    );
    let empty = render(&playing, None, &Profile::new(0), &theme, &fonts()).unwrap();
    assert_eq!(empty.shifted(1, 1, theme.background).as_rgb().len(), 0);
}

/// An image is made from its bytes only when there are exactly as many as its pixels take.
#[test]
fn an_image_is_made_from_exactly_its_bytes() {
    let drawn = draw(&tile(None, "Radio"), 72);
    let copy =
        Image::from_rgb(72, 72, drawn.as_rgb().to_vec()).expect("the bytes of a 72-pixel tile");
    assert_eq!(copy, drawn);
    assert_eq!(Image::from_rgb(72, 72, vec![0; 72 * 72 * 3 - 1]), None);
    assert_eq!(Image::from_rgb(2, 1, vec![0; 2 * 3 + 1]), None);
    assert_eq!(
        Image::from_rgb(0, 0, Vec::new()).map(|image| image.as_rgb().len()),
        Some(0)
    );
}

/// A tile with a picture that is shown as given.
fn given_tile(label: &str, live: Live, badges: Vec<Badge>) -> Tile {
    Tile {
        icon: Some(Icon::Picture {
            image: ImageRef::File("tiles/a.png".into()),
            instead: None,
            as_given: true,
        }),
        label: label.into(),
        live,
        badges,
        ..Tile::default()
    }
}

/// An opaque picture of `width` × `height` pixels in a colour nothing else on a tile has.
const OWN: Rgb = Rgb(1, 254, 3);
fn own(width: u16, height: u16) -> Picture {
    let pixels = usize::from(width) * usize::from(height);
    Picture::new(width, height, [1, 254, 3, 255].repeat(pixels)).unwrap()
}

/// Where a tile has the colour of [`own`]: left, top, right and bottom, inclusive, and how many pixels.
fn own_pixels(image: &Image) -> Option<(u16, u16, u16, u16, usize)> {
    let at: Vec<(u16, u16)> = (0..image.height())
        .flat_map(|y| (0..image.width()).map(move |x| (x, y)))
        .filter(|&(x, y)| image.pixel(x, y) == Some(OWN))
        .collect();
    Some((
        at.iter().map(|at| at.0).min()?,
        at.iter().map(|at| at.1).min()?,
        at.iter().map(|at| at.0).max()?,
        at.iter().map(|at| at.1).max()?,
        at.len(),
    ))
}

/// A picture that is shown as given is whole, and it is drawn over nothing and under nothing: whatever marks, live
/// state and label the tile has, its pixels are a rectangle of the picture's proportions, clear of the margin, and
/// the same tile with a picture that cannot be seen has there nothing but its ground, and is the same everywhere
/// else, marks and label and all.
#[test]
fn a_picture_as_given_is_whole_beside_the_marks_and_under_nothing() {
    let badge = |kind, corner| Badge { kind, corner };
    let count = || BadgeKind::Count {
        done: 12,
        total: 120,
    };
    let marks = [
        vec![],
        vec![badge(BadgeKind::Favourite, Corner::TopRight)],
        vec![badge(BadgeKind::Unavailable, Corner::TopLeft)],
        vec![
            badge(BadgeKind::InProgress, Corner::TopLeft),
            badge(BadgeKind::Favourite, Corner::TopRight),
        ],
        vec![badge(count(), Corner::TopRight)],
        vec![
            badge(BadgeKind::InProgress, Corner::TopLeft),
            badge(count(), Corner::TopRight),
        ],
        vec![badge(BadgeKind::Max, Corner::TopLeft)],
    ];
    let lives = [
        Live::Idle,
        Live::Starting,
        Live::Playing,
        Live::Refused,
        Live::Failed,
        Live::Pressed,
    ];
    for size in SIZES {
        for (width, height) in [(40, 40), (90, 30), (30, 90)] {
            let picture = own(width, height);
            let unseen = Picture::new(
                width,
                height,
                vec![0; usize::from(width) * usize::from(height) * 4],
            )
            .unwrap();
            for badges in &marks {
                for live in lives {
                    for label in ["", "Kind of Blue"] {
                        let tile = given_tile(label, live, badges.clone());
                        let image = with_picture(&tile, &picture, size);
                        let without = with_picture(&tile, &unseen, size);
                        let said =
                            format!("{size} px, {width}×{height}, {badges:?}, {live:?}, '{label}'");
                        let (left, top, right, bottom, pixels) = own_pixels(&image)
                            .unwrap_or_else(|| panic!("the picture is drawn: {said}"));
                        let (across, down) = (right - left + 1, bottom - top + 1);
                        assert_eq!(
                            pixels,
                            usize::from(across) * usize::from(down),
                            "nothing is drawn over the picture: {said}"
                        );
                        // The proportions, within a pixel of rounding.
                        let expected = u32::from(across.max(down)) * u32::from(width.min(height))
                            / u32::from(width.max(height));
                        assert!(
                            u32::from(across.min(down)).abs_diff(expected) <= 1,
                            "the picture keeps its proportions: {across}×{down}, {said}"
                        );
                        let margin = size * 6 / 100;
                        assert!(
                            left >= margin && top >= margin && right < size - margin,
                            "the picture keeps clear of the margin and its frame: {said}"
                        );
                        // Under the picture is the tile's ground alone, and around it the tile is as it is without.
                        let ground = without.pixel(left, top);
                        for y in 0..size {
                            for x in 0..size {
                                let inside =
                                    (left..=right).contains(&x) && (top..=bottom).contains(&y);
                                match inside {
                                    true => assert_eq!(
                                        without.pixel(x, y),
                                        ground,
                                        "the picture covers no mark and no label at {x}, {y}: {said}"
                                    ),
                                    false => assert_eq!(
                                        image.pixel(x, y),
                                        without.pixel(x, y),
                                        "the tile around the picture is as without it at {x}, {y}: {said}"
                                    ),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A device that shows its image moved cuts what leaves the key: a picture shown as given keeps clear of that strip,
/// whichever way and however far a station may move it, so that the device shows it whole.
#[test]
fn a_picture_as_given_keeps_clear_of_what_a_moved_device_cuts() {
    let badge = |kind, corner| Badge { kind, corner };
    let picture = own(40, 40);
    for size in SIZES {
        for hidden in [0, 3] {
            for (right, down) in [(-8, 0), (8, 0), (0, -8), (0, 8), (-8, 8), (8, -8), (3, 2)] {
                for badges in [
                    vec![],
                    vec![badge(BadgeKind::Favourite, Corner::TopRight)],
                    vec![badge(BadgeKind::InProgress, Corner::TopLeft)],
                ] {
                    for label in ["", "Kind of Blue"] {
                        let tile = given_tile(label, Live::Idle, badges.clone());
                        let profile = Profile {
                            size,
                            hidden,
                            moved: (0, 0),
                        }
                        .moved_by(right, down);
                        let centred =
                            render(&tile, Some(&picture), &profile, &Theme::default(), &fonts())
                                .unwrap();
                        let whole = own_pixels(&centred).expect("the picture is drawn");
                        let sent = centred.shifted(right, down, Theme::default().background);
                        let shown = own_pixels(&sent).expect("the picture is shown");
                        assert_eq!(
                            shown.4, whole.4,
                            "{size} px, hidden {hidden}, moved {right}, {down}, {badges:?}, '{label}'"
                        );
                    }
                }
            }
        }
    }
}

/// The least size of a picture shown as given (D206 of `plan-0.4.md`): the square it is fitted in is never smaller
/// than a third of the side the key shows, rounded down, unless the label is required. Below that the label gives
/// way, one line first and then all of it, and the marks stay. Checked on every side from 12 to 160 pixels and on
/// the largest ones, with the hidden edges and shifts a station may set and the marks a tile of an item has.
#[test]
fn a_picture_as_given_is_never_smaller_than_a_third_of_the_key() {
    let badge = |kind, corner| Badge { kind, corner };
    let count = || BadgeKind::Count {
        done: 12,
        total: 120,
    };
    let marks = [
        (Live::Idle, vec![badge(count(), Corner::TopRight)]),
        (
            Live::Idle,
            vec![
                badge(BadgeKind::InProgress, Corner::TopLeft),
                badge(count(), Corner::TopRight),
            ],
        ),
        (Live::Starting, vec![badge(count(), Corner::TopRight)]),
    ];
    let picture = own(40, 40);
    let mut smaller = Vec::new();
    for size in (12..=160).chain([256, 512]) {
        for percent in [0, 7, 20] {
            for (right, down) in [(0, 0), (8, -8), (-8, 8)] {
                for (live, badges) in &marks {
                    let profile = Profile::hiding(size, percent).moved_by(right, down);
                    let shown = size - 2 * profile.hidden;
                    // What the device cuts of a small key leaves no room for a picture of a third of it.
                    if shown < 72 && (right, down) != (0, 0) {
                        continue;
                    }
                    let tile =
                        given_tile("Baśnie braci Grimm i inne opowieści", *live, badges.clone());
                    let image =
                        render(&tile, Some(&picture), &profile, &Theme::default(), &fonts())
                            .unwrap();
                    let (left, top, right_edge, bottom, _) =
                        own_pixels(&image).expect("the picture is drawn");
                    let least = (f32::from(shown) / 3.0).floor() as u16;
                    let side = (right_edge - left + 1).max(bottom - top + 1);
                    if side < least {
                        smaller.push((size, percent, (right, down), side, least));
                    }
                }
            }
        }
    }
    assert!(smaller.is_empty(), "{smaller:?}");
}

/// What the marks and the label leave of a picture shown as given on a key of 72 pixels with a count and a long
/// label: the label gives way to one line, cut with an ellipsis, and the picture is twice as large as under two
/// lines (13 pixels before D206); a picture three times as wide as high keeps its proportions in that room.
#[test]
fn a_crowded_tile_gives_its_picture_as_given_the_room_of_a_line_of_its_label() {
    let crowded = |required| Tile {
        label_required: required,
        ..given_tile(
            "Baśnie braci Grimm i inne opowieści",
            Live::Idle,
            vec![
                Badge {
                    kind: BadgeKind::InProgress,
                    corner: Corner::TopLeft,
                },
                Badge {
                    kind: BadgeKind::Count {
                        done: 12,
                        total: 120,
                    },
                    corner: Corner::TopRight,
                },
            ],
        )
    };
    for required in [false, true] {
        let size_of = |picture: &Picture| {
            own_pixels(&with_picture(&crowded(required), picture, 72))
                .map(|(left, top, right, bottom, _)| (right - left + 1, bottom - top + 1))
        };
        assert_eq!(size_of(&own(40, 40)), Some((SQUARE_AT_72, SQUARE_AT_72)));
        assert_eq!(size_of(&own(90, 30)), Some(WIDE_AT_72));
        let image = with_picture(&crowded(required), &own(40, 40), 72);
        assert_eq!(
            label_lines_under_the_picture(&image, 72),
            1,
            "required: {required}"
        );
    }
}

/// A pixel lost to rounding takes no label away: a key of 96 pixels whose station hides 2 of each edge shows 92, a
/// third of which is 30.67, and a picture of 30 pixels with one line of the label under it is enough (the review of
/// 2026-12-07 found the label gone where the least was rounded to 31).
#[test]
fn a_pixel_lost_to_rounding_keeps_the_label() {
    let profile = Profile::hiding(96, 2);
    assert_eq!(profile.hidden, 2);
    let tile = given_tile(
        "Baśnie braci Grimm i inne opowieści",
        Live::Idle,
        vec![Badge {
            kind: BadgeKind::Count {
                done: 12,
                total: 120,
            },
            corner: Corner::TopRight,
        }],
    );
    let image = render(
        &tile,
        Some(&own(40, 40)),
        &profile,
        &Theme::default(),
        &fonts(),
    )
    .unwrap();
    let (left, _, right, _, _) = own_pixels(&image).expect("the picture is drawn");
    assert!(right - left + 1 >= 30, "{}", right - left + 1);
    assert!(label_lines_under_the_picture(&image, 96) >= 1);
}

/// Where one line of the label still leaves less than the least size, the label goes, unless it is required: an
/// item whose source asks that it be named where it is shown (`metadata-required`) keeps its line, and its picture
/// is as small as the marks and that line leave. A key of 75 pixels is such a key, one of the three sides from 40 to
/// 200 where the label still goes (42, 45 and 75 since the least is rounded down, 2026-12-07).
#[test]
fn a_required_label_keeps_its_line_where_any_other_gives_way() {
    let profile = Profile::hiding(75, 0);
    let shown = 75 - 2 * profile.hidden;
    let least = (f32::from(shown) / 3.0).floor() as u16;
    let tile = |required| Tile {
        label_required: required,
        ..given_tile(
            "Baśnie braci Grimm i inne opowieści",
            Live::Idle,
            vec![Badge {
                kind: BadgeKind::Count {
                    done: 12,
                    total: 120,
                },
                corner: Corner::TopRight,
            }],
        )
    };
    let draw = |required| {
        render(
            &tile(required),
            Some(&own(40, 40)),
            &profile,
            &Theme::default(),
            &fonts(),
        )
        .unwrap()
    };
    let side = |image: &Image| {
        let (left, _, right, _, _) = own_pixels(image).expect("the picture is drawn");
        right - left + 1
    };
    let (other, required) = (draw(false), draw(true));
    assert!(side(&other) >= least, "{} < {least}", side(&other));
    assert_eq!(label_lines_under_the_picture(&other, 75), 0);
    assert!(side(&required) < least, "{} >= {least}", side(&required));
    assert_eq!(label_lines_under_the_picture(&required, 75), 1);
}

/// How many lines of text a tile of `size` pixels has under its picture shown as given: the height of what is
/// drawn there nearer the foreground colour than the background, in lines of a label under an icon.
fn label_lines_under_the_picture(image: &Image, size: u16) -> u16 {
    let (_, _, _, bottom, _) = own_pixels(image).expect("the picture is drawn");
    let (ground, ink) = (Theme::default().background.0, Theme::default().foreground.0);
    let inked = |x, y| {
        image
            .pixel(x, y)
            .is_some_and(|pixel| pixel.0.abs_diff(ink) < pixel.0.abs_diff(ground))
    };
    let rows: Vec<u16> = (bottom + 1..image.height())
        .filter(|&y| (0..image.width()).any(|x| inked(x, y)))
        .collect();
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return 0;
    };
    // A line of a label under an icon is 17 per cent of the side; its ink is a little less than that.
    let line = f32::from(size) * 0.17;
    (f32::from(last - first + 1) / line).round() as u16
}
