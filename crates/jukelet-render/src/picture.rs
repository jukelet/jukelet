//! Pictures: decoded images that a tile shows as its icon (ADR 0022).
//!
//! The host reads and decodes a picture, off the thread that draws tiles; this crate does no I/O and decodes no
//! file format. It scales a picture to the place it gets on a tile and lays it over what is there.

use crate::image::Image;
use alloc::vec;
use alloc::vec::Vec;

/// A decoded picture: rows of pixels from the top, four bytes per pixel (red, green, blue, and alpha, which the
/// colours are not multiplied by).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Picture {
    width: u16,
    height: u16,
    pixels: Vec<u8>,
}

impl Picture {
    /// A picture of `width` × `height` pixels, or nothing if it has no pixels or `rgba` is not four bytes for each.
    pub fn new(width: u16, height: u16, rgba: Vec<u8>) -> Option<Self> {
        let count = usize::from(width) * usize::from(height);
        (count > 0 && rgba.len() == count * 4).then_some(Self {
            width,
            height,
            pixels: rgba,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// The pixels, row by row from the top, as red, green, blue and alpha bytes.
    pub fn as_rgba(&self) -> &[u8] {
        &self.pixels
    }

    /// The picture made smaller, with its proportions, so that neither side is longer than `side` pixels. A
    /// picture that fits is returned as it is. A host keeps pictures at this size, so that one that was large on
    /// disk costs no more than the tiles need.
    #[must_use]
    pub fn fit_within(self, side: u16) -> Self {
        if self.width <= side && self.height <= side {
            return self;
        }
        let (width, height) = fitted(self.width, self.height, side.max(1));
        let resampled = resample(&self, width, height);
        let pixels = (resampled.as_chunks::<4>().0.iter())
            .flat_map(|pixel| {
                let alpha = pixel[3];
                let colour = |premultiplied: f32| match alpha > 0.0 {
                    true => byte(premultiplied * 255.0 / alpha),
                    false => 0,
                };
                [
                    colour(pixel[0]),
                    colour(pixel[1]),
                    colour(pixel[2]),
                    byte(alpha),
                ]
            })
            .collect();
        Self {
            width,
            height,
            pixels,
        }
    }
}

/// Lays `picture` over `image`, scaled with its proportions into the square of `side` pixels whose top left is at
/// (`left`, `top`) and centred in it.
pub(crate) fn draw(image: &mut Image, picture: &Picture, left: u16, top: u16, side: u16) {
    let (width, height) = fitted(picture.width, picture.height, side.max(1));
    let left = left + (side.saturating_sub(width)) / 2;
    let top = top + (side.saturating_sub(height)) / 2;
    let resampled = resample(picture, width, height);
    for (index, pixel) in resampled.as_chunks::<4>().0.iter().enumerate() {
        let x = left + (index % usize::from(width)) as u16;
        let y = top + (index / usize::from(width)) as u16;
        image.over(x, y, [pixel[0], pixel[1], pixel[2]], pixel[3]);
    }
}

/// The size of a picture of `width` × `height` scaled, with its proportions, so that its longer side is `side`.
fn fitted(width: u16, height: u16, side: u16) -> (u16, u16) {
    let (width, height, side) = (u32::from(width), u32::from(height), u32::from(side));
    let (long, short) = (width.max(height), width.min(height));
    let scaled = ((short * side + long / 2) / long).max(1) as u16;
    match width >= height {
        true => (side as u16, scaled),
        false => (scaled, side as u16),
    }
}

/// The picture resampled to `width` × `height` by area: each pixel of the result is the mean of the part of the
/// picture it covers, the colours weighted by their alpha. The result has four values per pixel, from 0 to 255:
/// the colours multiplied by alpha, and alpha.
///
/// Weights are `f32` quotients of whole numbers, which are rounded, not exact; the result is the same on every
/// machine all the same, because every step is a basic operation of IEEE 754 in a fixed order, which Rust neither
/// reorders nor fuses, so every host rounds alike (the reference images check it). Rows are narrowed
/// first, straight from the picture's bytes, so that a large picture needs memory for its narrowed rows only.
fn resample(picture: &Picture, width: u16, height: u16) -> Vec<f32> {
    let (from_width, from_height) = (usize::from(picture.width), usize::from(picture.height));
    let (to_width, to_height) = (usize::from(width), usize::from(height));

    // Along the rows, then down the columns.
    let across = weights(from_width, to_width);
    let mut rows = vec![0.0; from_height * to_width * 4];
    for y in 0..from_height {
        for (x, sources) in across.iter().enumerate() {
            let to = (y * to_width + x) * 4;
            for &(source, weight) in sources {
                let from = (y * from_width + source) * 4;
                let pixel = &picture.pixels[from..from + 4];
                let alpha = f32::from(pixel[3]);
                let share = weight * alpha / 255.0;
                rows[to] += f32::from(pixel[0]) * share;
                rows[to + 1] += f32::from(pixel[1]) * share;
                rows[to + 2] += f32::from(pixel[2]) * share;
                rows[to + 3] += alpha * weight;
            }
        }
    }
    let down = weights(from_height, to_height);
    let mut result = vec![0.0; to_height * to_width * 4];
    for (y, sources) in down.iter().enumerate() {
        for &(source, weight) in sources {
            for x in 0..to_width {
                let from = (source * to_width + x) * 4;
                let to = (y * to_width + x) * 4;
                for channel in 0..4 {
                    result[to + channel] += rows[from + channel] * weight;
                }
            }
        }
    }
    result
}

/// For each of `to` pixels in a line, the pixels of a line of `from` that it covers and the share of each. In
/// units of 1 / (`from` · `to`) of the line, source pixel `i` spans `[i·to, (i+1)·to)` and target pixel `d` spans
/// `[d·from, (d+1)·from)`; the shares of a target pixel add up to one.
fn weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    (0..to)
        .map(|target| {
            let (start, end) = (target * from, (target + 1) * from);
            (start / to..end.div_ceil(to).min(from))
                .filter_map(|source| {
                    let overlap = end.min((source + 1) * to) - start.max(source * to);
                    (overlap > 0).then(|| (source, overlap as f32 / from as f32))
                })
                .collect()
        })
        .collect()
}

/// A value from 0 to 255, rounded to the nearest byte.
fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 255.0) + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_of_every_pixel_add_up_to_one() {
        for (from, to) in [(1, 1), (3, 7), (7, 3), (128, 40), (40, 128), (5, 5)] {
            for sources in weights(from, to) {
                let sum: f32 = sources.iter().map(|(_, share)| share).sum();
                assert!((sum - 1.0).abs() < 1e-5, "{from} to {to}: {sum}");
            }
        }
    }

    #[test]
    fn a_picture_keeps_its_proportions_and_its_colour() {
        let red = Picture::new(300, 100, [200, 10, 10, 255].repeat(300 * 100)).unwrap();
        let small = red.fit_within(64);
        assert_eq!((small.width(), small.height()), (64, 21));
        assert!(
            small
                .as_rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [200, 10, 10, 255])
        );
    }

    #[test]
    fn a_transparent_edge_does_not_darken_the_colour_beside_it() {
        // Half the picture is fully transparent black; the colour of the other half must stay as it is.
        let mut rgba = Vec::new();
        for x in 0..4 {
            rgba.extend_from_slice(if x < 2 {
                &[0, 0, 0, 0]
            } else {
                &[255, 255, 255, 255]
            });
        }
        let half = Picture::new(4, 1, rgba).unwrap().fit_within(2);
        assert_eq!(half.as_rgba(), [0, 0, 0, 0, 255, 255, 255, 255]);
        let blurred = Picture::new(4, 1, half.as_rgba().repeat(2))
            .unwrap()
            .fit_within(1);
        assert_eq!(blurred.as_rgba(), [255, 255, 255, 128]);
    }

    #[test]
    fn a_picture_needs_four_bytes_for_each_of_its_pixels() {
        assert!(Picture::new(2, 2, vec![0; 15]).is_none());
        assert!(Picture::new(0, 2, Vec::new()).is_none());
        assert!(Picture::new(2, 2, vec![0; 16]).is_some());
    }
}
