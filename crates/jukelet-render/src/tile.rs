//! Composition of a tile: where the icon and the label go.

use crate::font::FontSet;
use crate::image::{Image, Rgb};
use crate::picture::{self, Picture};
use crate::text::{Face, wrap};
use core::fmt;
use harfrust::ShapeError;
use jukelet_domain::tile::{BadgeKind, Corner, Icon, Live, OwnerMark, Tile};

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
    /// How many pixels the device shows the image moved by, to the right and down, negative for left and up: what
    /// moves out of the key is cut there. The tile is not drawn moved; a picture that is shown as given keeps clear
    /// of the strip that is cut, so that the device shows it whole.
    pub moved: (i16, i16),
}

impl Profile {
    /// A key of `size` pixels whose device shows all of it.
    pub fn new(size: u16) -> Self {
        Self {
            size,
            hidden: 0,
            moved: (0, 0),
        }
    }

    /// A key of `size` pixels whose device hides `percent` of its side at each edge, rounded to whole pixels.
    pub fn hiding(size: u16, percent: u8) -> Self {
        let hidden = round(f32::from(size) * f32::from(percent) / 100.0) as u16;
        Self {
            size,
            hidden,
            moved: (0, 0),
        }
    }

    /// The same key on a device that shows its image moved by `right` and `down` pixels.
    #[must_use]
    pub fn moved_by(self, right: i16, down: i16) -> Self {
        Self {
            moved: (right, down),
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
pub fn render(
    tile: &Tile,
    picture: Option<&Picture>,
    profile: &Profile,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<Image, RenderError> {
    let hidden = profile.hidden.min(profile.size.saturating_sub(1) / 2);
    // What the device cuts of the square that is drawn, at each of its edges.
    let cut = |moved: i16| f32::from((moved.max(0) as u16).saturating_sub(hidden));
    let (right, down) = profile.moved;
    let cut = Cut {
        left: cut(right.saturating_neg()),
        right: cut(right),
        top: cut(down.saturating_neg()),
        bottom: cut(down),
    };
    let shown = draw(tile, picture, profile.size - 2 * hidden, cut, theme, fonts)?;
    if hidden == 0 {
        return Ok(shown);
    }
    let mut image = Image::filled(profile.size, profile.size, theme.background);
    image.paste(&shown, i32::from(hidden), i32::from(hidden));
    Ok(image)
}

/// How many pixels of the square a tile is drawn in the device does not show, at each edge.
#[derive(Clone, Copy)]
struct Cut {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

/// Draws a tile on a key of `pixels` a side, of which the device shows all but `cut`.
fn draw(
    tile: &Tile,
    picture: Option<&Picture>,
    pixels: u16,
    cut: Cut,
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
    // The mark of a start that did not play takes the corner the hourglass does: a label keeps clear of both.
    let low = tile.icon.is_some() || !tile.badges.is_empty() || busy || tile.live == Live::Failed;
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
    // A picture that is shown as given is drawn last, where the marks of the tile leave room, and nothing over it.
    let mut given = None;
    let glyph = match (&tile.icon, picture) {
        (None, _) => None,
        (Some(Icon::Emoji(emoji)), _) => Some((emoji.as_str(), theme.foreground)),
        (Some(Icon::Picture { as_given: true, .. }), Some(picture)) => {
            given = Some(picture);
            None
        }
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
    // What the marks cover: how far those of the left corner reach to the right, those of the right corner to the
    // left, and all of them down.
    let mut marked = Marked {
        left: margin.max(cut.left),
        right: side - margin.max(cut.right),
        bottom: margin.max(cut.top),
    };
    for badge in &tile.badges {
        let index = badge.corner as usize;
        if !corners[index] {
            corners[index] = true;
            let mut letter = [0; 4];
            // A count is a line of text, wider than a disc: a pill of its own.
            if let BadgeKind::Count { done, total } = &badge.kind {
                let full = alloc::format!("{done}/{total}");
                let alone = alloc::format!("{done}");
                let width = draw_count(
                    &mut image,
                    [&full, &alone],
                    badge.corner,
                    margin,
                    side,
                    theme,
                    fonts,
                )?;
                marked.add(badge.corner, width, side, margin);
                continue;
            }
            // The ceiling of the volume is a word, as the PoC's volume key has it: a pill as a count is.
            if let BadgeKind::Max = &badge.kind {
                let width = draw_count(
                    &mut image,
                    ["max", "max"],
                    badge.corner,
                    margin,
                    side,
                    theme,
                    fonts,
                )?;
                marked.add(badge.corner, width, side, margin);
                continue;
            }
            let mark = match &badge.kind {
                BadgeKind::Unavailable => Mark {
                    sign: "⚠",
                    colour: theme.warning,
                    text: false,
                },
                // A plug: what the tile needs is not connected.
                BadgeKind::Offline => Mark {
                    sign: "🔌",
                    colour: theme.warning,
                    text: false,
                },
                // A key: the account the tile needs is not signed in.
                BadgeKind::AuthorisationNeeded => Mark {
                    sign: "🔑",
                    colour: theme.warning,
                    text: false,
                },
                BadgeKind::Finished => Mark {
                    sign: "✔",
                    colour: theme.foreground,
                    text: false,
                },
                // A bookmark: where the listener left it.
                BadgeKind::InProgress => Mark {
                    sign: "🔖",
                    colour: theme.foreground,
                    text: false,
                },
                // A heart in the theme's red, as the PoC's key of favourites has it.
                BadgeKind::Favourite => Mark {
                    sign: "❤",
                    colour: theme.warning,
                    text: false,
                },
                // A padlock: a rule keeps it from the active profile.
                BadgeKind::Lock => Mark {
                    sign: "🔒",
                    colour: theme.warning,
                    text: false,
                },
                // The moon of a limit reached, as F-RULE-1 has it.
                BadgeKind::Limit => Mark {
                    sign: "🌙",
                    colour: theme.foreground,
                    text: false,
                },
                BadgeKind::Count { .. } | BadgeKind::Max => unreachable!("drawn above"),
                BadgeKind::Owner { mark, .. } => match mark {
                    OwnerMark::Emoji(emoji) => Mark {
                        sign: emoji,
                        colour: theme.foreground,
                        text: false,
                    },
                    // A letter is drawn in the font of labels, which has letters; the emoji font may not.
                    OwnerMark::Letter(first) => Mark {
                        sign: first.encode_utf8(&mut letter),
                        colour: theme.foreground,
                        text: true,
                    },
                },
            };
            draw_mark(&mut image, mark, badge.corner, margin, side, theme, fonts)?;
            marked.add(badge.corner, round(side * BADGE), side, margin);
        }
    }

    // The busy indicator (ADR 0022: an overlay of the description): an hourglass in the top left corner, drawn as a
    // badge is, while the item is asked for and not audible yet. It is not animated: the tile changes when the start
    // does, and not with time, so that a starting tile costs the surface no images until it plays or gives up. It
    // covers a badge of the same corner: the heart of a favourite on the now-playing widget, and progress on an item.
    // A start that did not play is marked in the same corner, in the colour of a refusal, so that it is not taken for
    // a tile that plays, whose frame has the same shape.
    let failed = tile.live == Live::Failed;
    if busy || failed {
        let mark = match failed {
            true => Mark {
                sign: "⚠",
                colour: theme.warning,
                text: false,
            },
            false => Mark {
                sign: "⏳",
                colour: theme.foreground,
                text: false,
            },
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
        marked.add(Corner::TopLeft, round(side * BADGE), side, margin);
    }

    // The live state is a frame around the tile, in the margin that text and icons leave free.
    let frame = match tile.live {
        Live::Idle => None,
        Live::Starting => Some((theme.foreground, HALF)),
        Live::Playing => Some((theme.accent, FULL)),
        Live::Paused => Some((theme.accent, HALF)),
        Live::Refused | Live::Failed => Some((theme.warning, FULL)),
        Live::Pressed => None,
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

    // A key whose action waits for the window of a double press is dimmed as a whole, as a dimmed surface is: the
    // press shows at once, and the tile is still the one it was (D58).
    if tile.live == Live::Pressed {
        for y in 0..pixels {
            for x in 0..pixels {
                image.blend(x, y, Rgb(0, 0, 0), HALF);
            }
        }
    }

    // A picture shown as given: as large as an icon is, or as the room allows that the marks leave, either between
    // them or below them, whichever is larger. The frame of the live state is in the margin, which the picture
    // keeps clear of, and a pressed key dims what is around the picture.
    if let Some(picture) = given {
        let wanted = round(side * size);
        // The room, within the margins and what the device cuts.
        let (left, right) = (margin.max(cut.left), side - margin.max(cut.right));
        let top = margin.max(cut.top);
        let bottom = icon_bottom.min(side - margin.max(cut.bottom));
        let between = wanted.min(marked.right - marked.left).min(bottom - top);
        let below = wanted.min(right - left).min(bottom - marked.bottom);
        // Below the marks the picture is in the middle of the key; between them only if that leaves it larger.
        let (box_side, left, top) = match below >= between {
            true => (
                below,
                round((left + right - below) / 2.0),
                round((marked.bottom + bottom - below) / 2.0),
            ),
            false => (
                between,
                round((marked.left + marked.right - between) / 2.0),
                round((top + bottom - between) / 2.0),
            ),
        };
        if box_side >= 1.0 {
            picture::draw(
                &mut image,
                picture,
                left.max(0.0) as u16,
                top.max(0.0) as u16,
                box_side as u16,
            );
        }
    }

    Ok(image)
}

/// The room the marks in the corners of a tile take: the right edge of those in the left corner, the left edge of
/// those in the right corner, and the lower edge of them all; the margins where there is none.
struct Marked {
    left: f32,
    right: f32,
    bottom: f32,
}

impl Marked {
    /// A mark of `width` pixels in `corner`, as high as a badge, `inset` from the edges of the tile.
    fn add(&mut self, corner: Corner, width: f32, side: f32, inset: f32) {
        if width <= 0.0 {
            return;
        }
        match corner {
            Corner::TopLeft => self.left = self.left.max(inset + width),
            Corner::TopRight => self.right = self.right.min(side - inset - width),
        }
        self.bottom = self.bottom.max(inset + round(side * BADGE));
    }
}

/// What is drawn in a corner: a badge's sign, or the busy indicator's, in its colour; `text` for a sign of the font
/// of labels rather than of emoji.
#[derive(Clone, Copy)]
struct Mark<'a> {
    sign: &'a str,
    colour: Rgb,
    text: bool,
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
    let Mark { sign, colour, text } = mark;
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
    let font = match text {
        true => &fonts.text,
        false => &fonts.emoji,
    };
    let face = Face::new(font, round(diameter * 0.72));
    let line = face.shape(sign)?;
    if let Some(ink) = face.ink(&line) {
        let x = round(left + diameter / 2.0 - (ink.left + ink.right) / 2.0);
        let baseline = round(top + diameter / 2.0 + (ink.bottom + ink.top) / 2.0);
        face.draw(&line, x, baseline, colour, image);
    }
    Ok(())
}

/// Draws a count in a corner: its text in the font of labels, in the foreground colour, on a pill in the background
/// colour as high as a badge's disc and as wide as the text needs, at most the tile's width within its margins. The
/// text is the first of `texts` that fits, in a smaller size if need be; the last is drawn in the smallest size,
/// and whatever of it does not fit in the pill is left out. The pill stands `inset` pixels from the edges of its
/// corner. Returns the width of the pill, 0 if nothing was drawn.
fn draw_count(
    image: &mut Image,
    texts: [&str; 2],
    corner: Corner,
    inset: f32,
    side: f32,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<f32, RenderError> {
    let height = round(side * BADGE);
    let widest = side - 2.0 * inset;
    let (face, line, ink) = 'found: {
        let mut last = None;
        for (index, text) in texts.into_iter().enumerate() {
            let mut size = round(height * 0.6);
            loop {
                let face = Face::new(&fonts.text, size);
                let line = face.shape(text)?;
                let Some(ink) = face.ink(&line) else {
                    return Ok(0.0);
                };
                // Half a pill's height of room beside the text, so that its round ends do not touch it.
                if ink.right - ink.left + height / 2.0 <= widest {
                    break 'found (face, line, ink);
                }
                if size <= 6.0 {
                    if index == texts.len() - 1 {
                        last = Some((face, line, ink));
                    }
                    break;
                }
                size -= 1.0;
            }
        }
        match last {
            Some(found) => found,
            None => return Ok(0.0),
        }
    };
    let width = round(
        (ink.right - ink.left + height / 2.0)
            .max(height)
            .min(widest),
    );
    let left = match corner {
        Corner::TopLeft => inset,
        Corner::TopRight => side - inset - width,
    };
    let top = inset;
    // Two discs for the ends, and the band between them.
    disc(
        image,
        left as u16,
        top as u16,
        height as u16,
        theme.background,
    );
    disc(
        image,
        (left + width - height) as u16,
        top as u16,
        height as u16,
        theme.background,
    );
    let middle = (height / 2.0) as u16;
    for y in 0..height as u16 {
        for x in middle..(width as u16).saturating_sub(middle) {
            image.blend(left as u16 + x, top as u16 + y, theme.background, FULL);
        }
    }
    let x = round(left + width / 2.0 - (ink.left + ink.right) / 2.0);
    let baseline = round(top + height / 2.0 + (ink.bottom + ink.top) / 2.0);
    // Drawn on a copy, of which only the pill is taken, so that a text too wide for it stays inside it.
    let mut text = image.clone();
    face.draw(&line, x, baseline, theme.foreground, &mut text);
    for y in top as u16..(top + height) as u16 {
        for x in left as u16..(left + width) as u16 {
            if let Some(colour) = text.pixel(x, y) {
                image.blend(x, y, colour, FULL);
            }
        }
    }
    Ok(width)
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
