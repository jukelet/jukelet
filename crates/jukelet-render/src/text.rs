//! Shaping, measuring, breaking and drawing of text.

use crate::image::{Image, Rgb};
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use alloc::string::String;
use alloc::vec::Vec;
use harfrust::font::glyph::outline::{ControlBoundsSink, DrawMemory, DrawOptions, PathSink};
use harfrust::{Buffer, Font, GlyphId, ShapeError, ShapeOptions, ShaperFont, shape};

/// A font at a size in pixels per em.
pub(crate) struct Face<'a> {
    font: &'a Font,
    shaper: ShaperFont<'a, 'a>,
    size: f32,
    /// Pixels per font unit.
    scale: f32,
}

/// A run of text shaped into glyphs. Positions are in pixels, x to the right and y up from the baseline.
pub(crate) struct Line {
    glyphs: Vec<Placed>,
    pub(crate) width: f32,
    /// Byte offsets in the text where it may be cut without splitting what was shaped together.
    cuts: Vec<usize>,
}

struct Placed {
    id: GlyphId,
    x: f32,
    y: f32,
}

/// The box around the ink of a line, relative to its origin on the baseline; y is up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ink {
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) top: f32,
}

impl<'a> Face<'a> {
    pub(crate) fn new(font: &'a Font, size: f32) -> Self {
        Self {
            font,
            shaper: ShaperFont::new(font),
            size,
            scale: size / f32::from(font.units_per_em().max(1)),
        }
    }

    /// The height above and the depth below the baseline that the font asks a line to reserve, in pixels, both
    /// positive.
    pub(crate) fn ascent_and_descent(&self) -> (f32, f32) {
        match self.font.metrics().hhea_line {
            Some(line) => (
                line.ascender.to_f32() * self.scale,
                -line.descender.to_f32() * self.scale,
            ),
            None => (0.8 * self.size, 0.2 * self.size),
        }
    }

    pub(crate) fn shape(&self, text: &str) -> Result<Line, ShapeError> {
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        shape(&self.shaper, &mut buffer, ShapeOptions::new())?;

        let mut glyphs = Vec::with_capacity(buffer.len());
        let mut cuts = Vec::with_capacity(buffer.len());
        let mut pen = 0.0;
        for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
            glyphs.push(Placed {
                id: GlyphId::new(info.glyph_id),
                x: pen + position.x_offset as f32 * self.scale,
                y: position.y_offset as f32 * self.scale,
            });
            pen += position.x_advance as f32 * self.scale;
            cuts.push(info.cluster as usize);
        }
        cuts.sort_unstable();
        cuts.dedup();
        Ok(Line {
            glyphs,
            width: pen,
            cuts,
        })
    }

    /// The box around the ink of a shaped line, or nothing if it draws nothing.
    pub(crate) fn ink(&self, line: &Line) -> Option<Ink> {
        let outlines = self.font.outline_glyphs();
        let options = self.draw_options();
        let mut ink: Option<Ink> = None;
        for glyph in &line.glyphs {
            let Some(outline) = outlines.get(glyph.id) else {
                continue;
            };
            let mut bounds = ControlBoundsSink::new();
            if outline
                .draw(&options, DrawMemory::Scratch, &mut bounds)
                .is_err()
            {
                continue;
            }
            let Some(bounds) = bounds.bounding_box() else {
                continue;
            };
            let glyph_ink = Ink {
                left: glyph.x + bounds.x_min,
                right: glyph.x + bounds.x_max,
                bottom: glyph.y + bounds.y_min,
                top: glyph.y + bounds.y_max,
            };
            ink = Some(match ink {
                None => glyph_ink,
                Some(ink) => Ink {
                    left: ink.left.min(glyph_ink.left),
                    right: ink.right.max(glyph_ink.right),
                    bottom: ink.bottom.min(glyph_ink.bottom),
                    top: ink.top.max(glyph_ink.top),
                },
            });
        }
        ink
    }

    /// Draws a shaped line with its origin at (`x`, `baseline`) in image coordinates, y down. Ink outside the
    /// image is cut off.
    pub(crate) fn draw(&self, line: &Line, x: f32, baseline: f32, colour: Rgb, image: &mut Image) {
        let (width, height) = (usize::from(image.width()), usize::from(image.height()));
        let outlines = self.font.outline_glyphs();
        let options = self.draw_options();
        for glyph in &line.glyphs {
            let Some(outline) = outlines.get(glyph.id) else {
                continue;
            };
            let mut pen = Pen {
                raster: Rasterizer::new(width, height),
                origin: point(x + glyph.x, baseline - glyph.y),
                limit: point(width as f32, height as f32),
                start: point(0.0, 0.0),
                at: point(0.0, 0.0),
            };
            if outline
                .draw(&options, DrawMemory::Scratch, &mut pen)
                .is_err()
            {
                continue;
            }
            pen.raster.for_each_pixel_2d(|x, y, coverage| {
                let coverage = (coverage.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                if coverage > 0 {
                    image.blend(x as u16, y as u16, colour, coverage);
                }
            });
        }
    }

    fn draw_options(&self) -> DrawOptions {
        DrawOptions::new().with_ppem(Some(self.size))
    }
}

/// Feeds a glyph outline to the rasteriser, turned from font coordinates (y up) to image coordinates (y down)
/// and kept inside the image, because the rasteriser does not accept points outside its area.
struct Pen {
    raster: Rasterizer,
    origin: Point,
    limit: Point,
    start: Point,
    at: Point,
}

impl Pen {
    fn place(&self, x: f32, y: f32) -> Point {
        point(
            (self.origin.x + x).clamp(0.0, self.limit.x),
            (self.origin.y - y).clamp(0.0, self.limit.y),
        )
    }
}

impl PathSink for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = self.place(x, y);
        self.at = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.place(x, y);
        self.raster.draw_line(self.at, to);
        self.at = to;
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let to = self.place(x, y);
        self.raster.draw_quad(self.at, self.place(cx0, cy0), to);
        self.at = to;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let to = self.place(x, y);
        self.raster
            .draw_cubic(self.at, self.place(cx0, cy0), self.place(cx1, cy1), to);
        self.at = to;
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.raster.draw_line(self.at, self.start);
            self.at = self.start;
        }
    }
}

const ELLIPSIS: &str = "…";

/// Breaks `text` into at most `max_lines` lines no wider than `max_width` pixels.
///
/// Lines break at white space; a word wider than a line is cut where the shaper allows. Text that does not fit
/// in the lines ends with an ellipsis.
pub(crate) fn wrap(
    face: &Face<'_>,
    text: &str,
    max_width: f32,
    max_lines: usize,
) -> Result<Vec<Line>, ShapeError> {
    let mut lines: Vec<String> = Vec::new();
    let mut words = text
        .split_whitespace()
        .map(String::from)
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    let mut truncated = false;

    while let Some(word) = words.next() {
        // Try the word on the current line.
        if let Some(current) = lines.last_mut() {
            let mut candidate = current.clone();
            candidate.push(' ');
            candidate.push_str(&word);
            if face.shape(&candidate)?.width <= max_width {
                *current = candidate;
                continue;
            }
        }
        if lines.len() == max_lines {
            truncated = true;
            break;
        }
        // The word starts a line; cut it if it is wider than one.
        let shaped = face.shape(&word)?;
        if shaped.width <= max_width {
            lines.push(word);
            continue;
        }
        let cut = longest_fitting(face, &word, &shaped.cuts, "", max_width)?;
        let (head, tail) = word.split_at(cut);
        lines.push(head.into());
        // The rest of the word goes back to the front of what is left.
        let rest: Vec<String> = core::iter::once(tail.into()).chain(words).collect();
        words = rest.into_iter().peekable();
    }

    if truncated && let Some(last) = lines.last_mut() {
        let cuts = face.shape(last)?.cuts;
        let keep = longest_fitting(face, last, &cuts, ELLIPSIS, max_width)?;
        last.truncate(keep);
        let trimmed = last.trim_end().len();
        last.truncate(trimmed);
        last.push_str(ELLIPSIS);
    }

    lines.iter().map(|line| face.shape(line)).collect()
}

/// The longest prefix of `text`, ending at one of `cuts`, that fits in `max_width` together with `suffix`. At
/// least one cluster is kept when no suffix is asked for, so that breaking a word always makes progress.
fn longest_fitting(
    face: &Face<'_>,
    text: &str,
    cuts: &[usize],
    suffix: &str,
    max_width: f32,
) -> Result<usize, ShapeError> {
    let ends = cuts
        .iter()
        .copied()
        .skip(1)
        .chain(core::iter::once(text.len()));
    let mut best = if suffix.is_empty() { None } else { Some(0) };
    for end in ends {
        if !text.is_char_boundary(end) {
            continue;
        }
        let mut candidate = String::from(&text[..end]);
        candidate.push_str(suffix);
        if face.shape(&candidate)?.width > max_width {
            return Ok(best.unwrap_or(end));
        }
        best = Some(end);
    }
    Ok(best.unwrap_or(text.len()))
}
