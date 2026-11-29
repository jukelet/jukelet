//! Host-side tests: the code that builds for the Embedded targets also works.
//!
//! The render test needs a font. Set `NO_STD_CHECK_FONT` to a TrueType or
//! OpenType file; without it the test looks in a few usual places.

use no_std_check::domain::{Badge, Rgb, TileDescription};
use no_std_check::layout::{Grid, Slot, layout};
use no_std_check::render::{PixelFormat, RenderProfile, render};

fn font() -> Vec<u8> {
    if let Ok(path) = std::env::var("NO_STD_CHECK_FONT") {
        return std::fs::read(&path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    }
    let candidates = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ];
    candidates
        .iter()
        .find_map(|path| std::fs::read(path).ok())
        .expect("no font found; set NO_STD_CHECK_FONT")
}

fn tile(label: &str, badge: Option<Badge>) -> TileDescription {
    TileDescription { label: label.into(), background: Rgb(0, 0, 0), foreground: Rgb(255, 255, 255), badge }
}

#[test]
fn items_that_fit_need_no_navigation() {
    let slots = layout(Grid { columns: 3, rows: 2 }, 4, 0);
    assert_eq!(slots, [Slot::Item(0), Slot::Item(1), Slot::Item(2), Slot::Item(3), Slot::Empty, Slot::Empty]);
}

#[test]
fn pages_cover_every_item_exactly_once() {
    let grid = Grid { columns: 5, rows: 3 };
    let item_count = 40;
    let mut seen = Vec::new();
    for page in 0..10 {
        let slots = layout(grid, item_count, page);
        assert_eq!(slots.len(), 15);
        assert_eq!(slots.contains(&Slot::Previous), page > 0, "page {page}");
        seen.extend(slots.iter().filter_map(|slot| match slot {
            Slot::Item(index) => Some(*index),
            _ => None,
        }));
        if !slots.contains(&Slot::Next) {
            break;
        }
    }
    assert_eq!(seen, (0..item_count).collect::<Vec<_>>());
}

#[test]
fn renders_a_label_in_both_pixel_formats() {
    let font = font();
    let profile = RenderProfile { size: 96, format: PixelFormat::Rgb888, font_px: 18.0 };

    let rgb = render(&tile("Bajki", None), profile, &font).unwrap();
    assert_eq!(rgb.len(), 96 * 96 * 3);
    let lit = rgb.chunks(3).filter(|p| p[0] > 128).count();
    assert!(lit > 50, "the label drew only {lit} bright pixels");
    assert!(lit < 96 * 96 / 4, "the label covers too much: {lit} pixels");

    let blank = render(&tile("", None), profile, &font).unwrap();
    assert!(blank.iter().all(|&byte| byte == 0));

    let rgb565 = render(&tile("Bajki", None), RenderProfile { format: PixelFormat::Rgb565, ..profile }, &font).unwrap();
    assert_eq!(rgb565.len(), 96 * 96 * 2);
}

#[test]
fn shapes_polish_diacritics_and_draws_the_badge() {
    let font = font();
    let profile = RenderProfile { size: 96, format: PixelFormat::Rgb888, font_px: 18.0 };
    let pixels = render(&tile("Żółw", Some(Badge::LimitReached)), profile, &font).unwrap();
    let top_right = &pixels[(95 * 3)..(96 * 3)];
    assert_eq!(top_right, [220, 40, 40]);
}

#[test]
fn rejects_bytes_that_are_not_a_font() {
    let profile = RenderProfile { size: 96, format: PixelFormat::Rgb888, font_px: 18.0 };
    assert!(render(&tile("x", None), profile, b"not a font").is_err());
}
