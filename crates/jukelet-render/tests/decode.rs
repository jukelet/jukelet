//! The decoder of picture files (feature `decode`): bytes in, a picture or the reason out.

#![cfg(feature = "decode")]

use jukelet_render::{DecodeError, Limits, decode};

const LIMITS: Limits = Limits {
    longest_side: 64,
    most_pixels: 64 * 32,
};

fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
    file
}

#[test]
fn a_png_is_decoded_to_its_pixels() {
    let rgba = [10, 20, 30, 40, 50, 60, 70, 255];
    let picture = decode(&png(2, 1, &rgba), &LIMITS).unwrap();
    assert_eq!((picture.width(), picture.height()), (2, 1));
    assert_eq!(picture.as_rgba(), rgba);
}

#[test]
fn a_picture_is_checked_against_the_limits_from_its_header() {
    let wide = png(65, 1, &[0; 65 * 4]);
    assert!(matches!(
        decode(&wide, &LIMITS),
        Err(DecodeError::TooLarge {
            width: 65,
            height: 1,
            ..
        })
    ));
    let many = png(64, 33, &vec![0; 64 * 33 * 4]);
    let error = decode(&many, &LIMITS).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the picture has 64 × 33 pixels, and a picture has at most 64 a side and 0 megapixels"
    );
}

#[test]
fn what_is_neither_png_nor_jpeg_or_is_broken_is_refused() {
    assert_eq!(decode(b"GIF89a", &LIMITS), Err(DecodeError::UnknownFormat));
    assert_eq!(decode(b"", &LIMITS), Err(DecodeError::UnknownFormat));
    let mut broken = png(2, 2, &[0; 16]);
    broken.truncate(40);
    assert!(matches!(
        decode(&broken, &LIMITS),
        Err(DecodeError::Broken { format: "PNG", .. })
    ));
    assert!(matches!(
        decode(&[0xff, 0xd8, 0xff, 0, 0, 0], &LIMITS),
        Err(DecodeError::Broken { format: "JPEG", .. })
    ));
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut file = Vec::new();
    let pixels = [40, 90, 220].repeat(usize::from(width) * usize::from(height));
    jpeg_encoder::Encoder::new(&mut file, 90)
        .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    file
}

/// A JPEG that ends early is refused, not filled in, and the reason is said on one line without quotes (found by
/// the review of B4).
#[test]
fn a_truncated_jpeg_is_refused_in_plain_words() {
    let limits = Limits {
        longest_side: 4096,
        most_pixels: 16 * 1024 * 1024,
    };
    let whole = jpeg(64, 64);
    assert!(decode(&whole, &limits).is_ok());
    let mut truncated = whole.clone();
    truncated.truncate(whole.len() / 2);
    let error = decode(&truncated, &limits).unwrap_err();
    assert!(
        matches!(error, DecodeError::Broken { format: "JPEG", .. }),
        "{error:?}"
    );
    let said = error.to_string();
    assert!(!said.contains('\n') && !said.contains('"'), "{said:?}");
    // A header that claims a large picture over a small body.
    let mut claimed = jpeg(4000, 8);
    claimed.truncate(claimed.len() * 2 / 3);
    assert!(decode(&claimed, &limits).is_err());
}
