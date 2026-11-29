//! The tile renderer: a description plus a render profile gives pixels.
//!
//! Text is shaped with `rustybuzz` and rasterised with `ab_glyph`, as in the
//! Rust prototype. The font arrives as bytes, so nothing here reads a file.

use alloc::vec;
use alloc::vec::Vec;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, point};

use crate::domain::{Badge, Rgb, TileDescription};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// Three bytes per pixel.
    Rgb888,
    /// Two bytes per pixel, big-endian, as small displays expect.
    Rgb565,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderProfile {
    pub size: u16,
    pub format: PixelFormat,
    pub font_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderError {
    InvalidFont,
}

pub fn render(tile: &TileDescription, profile: RenderProfile, font: &[u8]) -> Result<Vec<u8>, RenderError> {
    let shaping_face = rustybuzz::Face::from_slice(font, 0).ok_or(RenderError::InvalidFont)?;
    let outline_font = FontRef::try_from_slice(font).map_err(|_| RenderError::InvalidFont)?;

    let size = usize::from(profile.size);
    let mut canvas = vec![tile.background; size * size];

    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(&tile.label);
    let shaped = rustybuzz::shape(&shaping_face, &[], buffer);

    let scale = PxScale::from(profile.font_px);
    // ab_glyph scales by line height, rustybuzz reports font units.
    let factor = profile.font_px / outline_font.height_unscaled();
    let width: f32 = shaped.glyph_positions().iter().map(|p| p.x_advance as f32 * factor).sum();
    let mut pen_x = (f32::from(profile.size) - width) / 2.0;
    let baseline = f32::from(profile.size) - 6.0 + outline_font.descent_unscaled() * factor;

    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let glyph = GlyphId(info.glyph_id as u16).with_scale_and_position(
            scale,
            point(pen_x + position.x_offset as f32 * factor, baseline - position.y_offset as f32 * factor),
        );
        if let Some(outline) = outline_font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|x, y, coverage| {
                let px = bounds.min.x as i32 + x as i32;
                let py = bounds.min.y as i32 + y as i32;
                if px >= 0 && py >= 0 && (px as usize) < size && (py as usize) < size {
                    let pixel = &mut canvas[py as usize * size + px as usize];
                    *pixel = blend(*pixel, tile.foreground, coverage);
                }
            });
        }
        pen_x += position.x_advance as f32 * factor;
    }

    if let Some(badge) = tile.badge {
        let colour = match badge {
            Badge::Unavailable => Rgb(255, 176, 0),
            Badge::LimitReached => Rgb(220, 40, 40),
        };
        let side = size / 5;
        for y in 0..side {
            for x in size - side..size {
                canvas[y * size + x] = colour;
            }
        }
    }

    Ok(encode(&canvas, profile.format))
}

fn blend(under: Rgb, over: Rgb, coverage: f32) -> Rgb {
    let coverage = coverage.clamp(0.0, 1.0);
    let mix = |u: u8, o: u8| (f32::from(u) + (f32::from(o) - f32::from(u)) * coverage + 0.5) as u8;
    Rgb(mix(under.0, over.0), mix(under.1, over.1), mix(under.2, over.2))
}

fn encode(canvas: &[Rgb], format: PixelFormat) -> Vec<u8> {
    match format {
        PixelFormat::Rgb888 => canvas.iter().flat_map(|p| [p.0, p.1, p.2]).collect(),
        PixelFormat::Rgb565 => canvas
            .iter()
            .flat_map(|p| {
                let value = (u16::from(p.0 >> 3) << 11) | (u16::from(p.1 >> 2) << 5) | u16::from(p.2 >> 3);
                value.to_be_bytes()
            })
            .collect(),
    }
}
