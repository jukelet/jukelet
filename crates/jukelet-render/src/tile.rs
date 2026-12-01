//! Composition of a tile: where the icon and the label go.

use crate::font::FontSet;
use crate::image::{Image, Rgb};
use crate::picture::{self, Picture};
use crate::text::{Face, wrap};
use core::fmt;
use harfrust::ShapeError;
use jukelet_domain::tile::{BadgeKind, Corner, Icon, Live, Tile};

/// The properties of the surface a tile is rendered for (ADR 0022). Rotation and colour formats other than
/// 24-bit RGB are added with the first surface that needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Profile {
    /// The side of the square tile in pixels: 72 on a Stream Deck MK.2, 96 on an XL.
    pub size: u16,
    /// How many pixels at each edge of the key the device does not show, because its window covers them. The tile
    /// is drawn whole in the square that is left, frame, badges and all, and the edge is the background colour. At
    /// most so much that one pixel is left.
    pub hidden: u16,
    /// How many pixels what is drawn is moved to the right on the key, for a device whose window is not centred on
    /// its key; negative moves it to the left. It applies after the hidden edge: what moves out of the key is cut,
    /// and the strip that opens on the other side is the background colour.
    pub right: i16,
    /// How many pixels what is drawn is moved down on the key; negative moves it up. As [`Profile::right`].
    pub down: i16,
}

impl Profile {
    /// A key of `size` pixels whose device shows all of it.
    pub fn new(size: u16) -> Self {
        Self {
            size,
            hidden: 0,
            right: 0,
            down: 0,
        }
    }

    /// A key of `size` pixels whose device hides `percent` of its side at each edge, rounded to whole pixels.
    pub fn hiding(size: u16, percent: u8) -> Self {
        let hidden = round(f32::from(size) * f32::from(percent) / 100.0) as u16;
        Self {
            hidden,
            ..Self::new(size)
        }
    }

    /// This profile with what is drawn moved `right` and `down` pixels on the key (negative: left and up).
    pub fn shifted(self, right: i16, down: i16) -> Self {
        Self {
            right,
            down,
            ..self
        }
    }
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
/// The side of a badge's disc.
const BADGE: f32 = 0.3;

/// The side of the largest tile a host draws, in pixels: the one bound on the size of a key, which the plugin
/// contract does not bound. A Stream Deck has 72 or 96; the virtual surface of the demo takes any size up to this.
/// A picture kept at [`icon_side`] of this size is never enlarged on a tile (ADR 0022: a larger tile is rendered at
/// its size, not scaled up from a smaller one).
pub const LARGEST_TILE: u16 = 512;

/// The side of the largest square an icon takes on a tile of `tile_side` pixels: a picture kept at this size is
/// drawn at that size without being enlarged.
pub fn icon_side(tile_side: u16) -> u16 {
    round(f32::from(tile_side) * ICON_SIZE_ALONE) as u16
}

/// What stands in for a picture that cannot be had and has no emoji to stand in for it: a framed picture, drawn
/// in a colour between the foreground and the background, so that the key does not look empty.
const PLACEHOLDER: &str = "🖼";

/// Renders a tile. `picture` is the picture of its icon, if the icon is one and the host has it; without it a
/// picture icon is drawn as the emoji the tile gives instead, or as a placeholder. The same arguments give the
/// same image on every machine.
///
/// A profile that hides an edge of the key has the tile drawn as on a key of the side that is shown, in the middle
/// of a key of the profile's side, so that everything on it keeps its proportions and stays where it can be seen.
/// A profile that shifts the tile moves that drawing on the key afterwards: what moves out of the key is cut, and
/// the strip that opens on the other side is the background colour. A shift larger than the hidden edge cuts the
/// tile on the side it moves towards.
pub fn render(
    tile: &Tile,
    picture: Option<&Picture>,
    profile: &Profile,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<Image, RenderError> {
    let hidden = profile.hidden.min(profile.size.saturating_sub(1) / 2);
    let shown = draw(tile, picture, profile.size - 2 * hidden, theme, fonts)?;
    if hidden == 0 && profile.right == 0 && profile.down == 0 {
        return Ok(shown);
    }
    let mut image = Image::filled(profile.size, profile.size, theme.background);
    let hidden = i32::from(hidden);
    image.paste(
        &shown,
        hidden + i32::from(profile.right),
        hidden + i32::from(profile.down),
    );
    Ok(image)
}

/// Draws a tile on a key of `pixels` a side that the device shows whole.
fn draw(
    tile: &Tile,
    picture: Option<&Picture>,
    pixels: u16,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<Image, RenderError> {
    let mut image = Image::filled(pixels, pixels, theme.background);
    let side = f32::from(pixels);
    let margin = round(side * MARGIN);
    let inner = side - 2.0 * margin;
    let has_label = !tile.label.trim().is_empty();

    // The label: under the icon it stands on the bottom margin, alone it is centred. A tile with a badge, or with the
    // busy indicator, has its label where it would be under an icon, so that what is drawn in the top corners never
    // covers it (found by the review of B4: a label of three lines lost the end of its first line under the badge).
    let busy = tile.live == Live::Starting;
    let low = tile.icon.is_some() || !tile.badges.is_empty() || busy;
    let mut icon_bottom = side - margin;
    if has_label {
        let (size, max_lines) = match low {
            true => (LABEL_SIZE_UNDER_ICON, LABEL_LINES_UNDER_ICON),
            false => (LABEL_SIZE_ALONE, LABEL_LINES_ALONE),
        };
        let face = Face::new(&fonts.text, round(side * size));
        let (ascent, descent) = face.ascent_and_descent();
        let line_height = round(ascent + descent);
        let lines = wrap(&face, &tile.label, inner, max_lines)?;
        let block = line_height * lines.len() as f32;
        let top = match low {
            true => side - margin - block,
            false => round((side - block) / 2.0),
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

    // Badges, one a corner, the first of a corner if there are more, inside the margin: the frame of the live state
    // is drawn in the margin and must not cover them, and a key's window may hide its outermost pixels.
    let mut corners: [bool; 2] = [false; 2];
    for badge in &tile.badges {
        let index = badge.corner as usize;
        if !corners[index] {
            corners[index] = true;
            let (sign, colour) = match badge.kind {
                BadgeKind::Unavailable => ("⚠", theme.warning),
            };
            let mark = Mark { sign, colour };
            draw_mark(&mut image, mark, badge.corner, margin, side, theme, fonts)?;
        }
    }

    // The busy indicator (ADR 0022: an overlay of the description): an hourglass in the top left corner, drawn as a
    // badge is, while the item is asked for and not audible yet. It is not animated: the tile changes when the start
    // does, and not with time, so that a starting tile costs the surface no images until it plays or gives up. It
    // covers a badge of the same corner, of which there is none yet.
    if busy {
        let mark = Mark {
            sign: "⏳",
            colour: theme.foreground,
        };
        draw_mark(
            &mut image,
            mark,
            Corner::TopLeft,
            margin,
            side,
            theme,
            fonts,
        )?;
    }

    // The live state is a frame around the tile, in the margin that text and icons leave free.
    let frame = match tile.live {
        Live::Idle => None,
        Live::Starting => Some((theme.foreground, HALF)),
        Live::Playing => Some((theme.accent, FULL)),
        Live::Paused => Some((theme.accent, HALF)),
        Live::Refused | Live::Failed => Some((theme.warning, FULL)),
    };
    if let Some((colour, coverage)) = frame {
        let thickness = (round(side * FRAME) as u16).max(2);
        for y in 0..pixels {
            for x in 0..pixels {
                let from_edge = x.min(y).min(pixels - 1 - x).min(pixels - 1 - y);
                if from_edge < thickness {
                    image.blend(x, y, colour, coverage);
                }
            }
        }
    }

    Ok(image)
}

/// What is drawn in a corner: a badge's sign, or the busy indicator's, in its colour.
#[derive(Clone, Copy)]
struct Mark {
    sign: &'static str,
    colour: Rgb,
}

/// Draws a mark in a corner: a disc in the background colour, which keeps it apart from what is under it, and the
/// sign on it. The disc stands `inset` pixels from the edges of its corner.
fn draw_mark(
    image: &mut Image,
    mark: Mark,
    corner: Corner,
    inset: f32,
    side: f32,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<(), RenderError> {
    let Mark { sign, colour } = mark;
    let diameter = round(side * BADGE);
    let left = match corner {
        Corner::TopLeft => inset,
        Corner::TopRight => side - inset - diameter,
    };
    let top = inset;
    disc(
        image,
        left as u16,
        top as u16,
        diameter as u16,
        theme.background,
    );
    let face = Face::new(&fonts.emoji, round(diameter * 0.72));
    let line = face.shape(sign)?;
    if let Some(ink) = face.ink(&line) {
        let x = round(left + diameter / 2.0 - (ink.left + ink.right) / 2.0);
        let baseline = round(top + diameter / 2.0 + (ink.bottom + ink.top) / 2.0);
        face.draw(&line, x, baseline, colour, image);
    }
    Ok(())
}

/// Fills a disc of `diameter` pixels whose bounding square has its top left at (`left`, `top`), with edges smoothed
/// by sampling each pixel at sixteen points; whole numbers only, so the edge is the same on every machine.
fn disc(image: &mut Image, left: u16, top: u16, diameter: u16, colour: Rgb) {
    // In units of an eighth of a pixel, from the centre of the disc.
    let radius = i32::from(diameter) * 4;
    for y in 0..diameter {
        for x in 0..diameter {
            let mut inside = 0;
            for sub_y in 0..4 {
                for sub_x in 0..4 {
                    let dx = i32::from(x) * 8 + sub_x * 2 + 1 - radius;
                    let dy = i32::from(y) * 8 + sub_y * 2 + 1 - radius;
                    inside += i32::from(dx * dx + dy * dy <= radius * radius);
                }
            }
            if inside > 0 {
                let coverage = (inside * 255 / 16) as u8;
                image.blend(left + x, top + y, colour, coverage);
            }
        }
    }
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
