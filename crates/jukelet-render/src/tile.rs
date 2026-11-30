//! Composition of a tile: where the icon and the label go.

use crate::font::FontSet;
use crate::image::{Image, Rgb};
use crate::picture::{self, Picture};
use crate::text::{Face, wrap};
use core::fmt;
use harfrust::ShapeError;
use jukelet_domain::tile::{Icon, Live, Tile};

/// The properties of the surface a tile is rendered for (ADR 0022). Rotation and colour formats other than
/// 24-bit RGB are added with the first surface that needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Profile {
    /// The side of the square tile in pixels: 72 on a Stream Deck MK.2, 96 on an XL.
    pub size: u16,
}

/// The colours of a tile. One household theme for now; tokens per role come with themes (F-TILE-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Theme {
    pub background: Rgb,
    pub foreground: Rgb,
    /// The colour of the frame around what is playing.
    pub accent: Rgb,
    /// The colour of the frame around a tile whose press was refused.
    pub warning: Rgb,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Rgb(0x1b, 0x1f, 0x2a),
            foreground: Rgb(0xf2, 0xf2, 0xf2),
            accent: Rgb(0x3d, 0xb8, 0xf5),
            warning: Rgb(0xff, 0x6b, 0x57),
        }
    }
}

/// The tile could not be rendered.
#[derive(Debug)]
pub enum RenderError {
    /// The shaper refused the text.
    Shaping(ShapeError),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shaping(error) => write!(f, "the text could not be shaped: {error:?}"),
        }
    }
}

impl core::error::Error for RenderError {}

impl From<ShapeError> for RenderError {
    fn from(error: ShapeError) -> Self {
        Self::Shaping(error)
    }
}

// Proportions of the tile, as fractions of its side. Unhinted text is soft at these sizes, so labels are set
// rather large (ADR 0022).
const MARGIN: f32 = 0.06;
const LABEL_SIZE_UNDER_ICON: f32 = 0.17;
const LABEL_SIZE_ALONE: f32 = 0.18;
const LABEL_LINES_UNDER_ICON: usize = 2;
const LABEL_LINES_ALONE: usize = 3;
const ICON_SIZE_WITH_LABEL: f32 = 0.42;
const ICON_SIZE_ALONE: f32 = 0.6;
const FRAME: f32 = 0.04;

/// What stands in for a picture that cannot be had and has no emoji to stand in for it: a framed picture, drawn
/// in a colour between the foreground and the background, so that the key does not look empty.
const PLACEHOLDER: &str = "🖼";

/// Renders a tile. `picture` is the picture of its icon, if the icon is one and the host has it; without it a
/// picture icon is drawn as the emoji the tile gives instead, or as a placeholder. The same arguments give the
/// same image on every machine.
pub fn render(
    tile: &Tile,
    picture: Option<&Picture>,
    profile: &Profile,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<Image, RenderError> {
    let mut image = Image::filled(profile.size, profile.size, theme.background);
    let side = f32::from(profile.size);
    let margin = round(side * MARGIN);
    let inner = side - 2.0 * margin;
    let has_label = !tile.label.trim().is_empty();

    // The label: under the icon it stands on the bottom margin, alone it is centred.
    let mut icon_bottom = side - margin;
    if has_label {
        let (size, max_lines) = match tile.icon {
            Some(_) => (LABEL_SIZE_UNDER_ICON, LABEL_LINES_UNDER_ICON),
            None => (LABEL_SIZE_ALONE, LABEL_LINES_ALONE),
        };
        let face = Face::new(&fonts.text, round(side * size));
        let (ascent, descent) = face.ascent_and_descent();
        let line_height = round(ascent + descent);
        let lines = wrap(&face, &tile.label, inner, max_lines)?;
        let block = line_height * lines.len() as f32;
        let top = match tile.icon {
            Some(_) => side - margin - block,
            None => round((side - block) / 2.0),
        };
        for (index, line) in lines.iter().enumerate() {
            let x = round((side - line.width) / 2.0);
            let baseline = top + line_height * index as f32 + round(ascent);
            face.draw(line, x, baseline, theme.foreground, &mut image);
        }
        icon_bottom = top;
    }

    // The icon: centred in what the label leaves free, an emoji by its ink and not by its advance.
    let size = if has_label {
        ICON_SIZE_WITH_LABEL
    } else {
        ICON_SIZE_ALONE
    };
    let centre_y = (margin + icon_bottom) / 2.0;
    let glyph = match (&tile.icon, picture) {
        (None, _) => None,
        (Some(Icon::Emoji(emoji)), _) => Some((emoji.as_str(), theme.foreground)),
        (Some(Icon::Picture { .. }), Some(picture)) => {
            let box_side = round(side * size);
            let left = round((side - box_side) / 2.0);
            let top = round(centre_y - box_side / 2.0).max(0.0);
            picture::draw(
                &mut image,
                picture,
                left as u16,
                top as u16,
                box_side as u16,
            );
            None
        }
        (Some(Icon::Picture { instead, .. }), None) => Some(match instead {
            Some(emoji) => (emoji.as_str(), theme.foreground),
            None => (PLACEHOLDER, between(theme.foreground, theme.background)),
        }),
    };
    if let Some((emoji, colour)) = glyph {
        let face = Face::new(&fonts.emoji, round(side * size));
        let line = face.shape(emoji)?;
        if let Some(ink) = face.ink(&line) {
            let x = round(side / 2.0 - (ink.left + ink.right) / 2.0);
            let baseline = round(centre_y + (ink.bottom + ink.top) / 2.0);
            face.draw(&line, x, baseline, colour, &mut image);
        }
    }

    // The live state is a frame around the tile, in the margin that text and icons leave free.
    let frame = match tile.live {
        Live::Idle => None,
        Live::Starting => Some((theme.foreground, HALF)),
        Live::Playing => Some((theme.accent, FULL)),
        Live::Paused => Some((theme.accent, HALF)),
        Live::Refused => Some((theme.warning, FULL)),
    };
    if let Some((colour, coverage)) = frame {
        let thickness = (round(side * FRAME) as u16).max(2);
        for y in 0..profile.size {
            for x in 0..profile.size {
                let from_edge = x.min(y).min(profile.size - 1 - x).min(profile.size - 1 - y);
                if from_edge < thickness {
                    image.blend(x, y, colour, coverage);
                }
            }
        }
    }

    Ok(image)
}

/// The colour halfway between two.
fn between(one: Rgb, other: Rgb) -> Rgb {
    let mean = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
    Rgb(
        mean(one.0, other.0),
        mean(one.1, other.1),
        mean(one.2, other.2),
    )
}

const FULL: u8 = 255;
const HALF: u8 = 128;

/// Rounds to the nearest whole pixel. `core` has no rounding for floats, and the values here are a few hundred
/// at most, so a cast is exact.
fn round(value: f32) -> f32 {
    let half = if value < 0.0 { -0.5 } else { 0.5 };
    (value + half) as i32 as f32
}
