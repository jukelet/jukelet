//! Composition of a tile: where the icon and the label go.

use crate::font::FontSet;
use crate::image::{Image, Rgb};
use crate::picture::{self, Picture};
use crate::text::{Face, Ink, Line, wrap};
use alloc::string::String;
use alloc::vec::Vec;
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
/// The least side of the square a picture shown as given is fitted in, as a part of the tile's side, rounded down:
/// below it the label gives way, to one line first, then entirely unless the tile's label is required (D206 of
/// `plan-0.4.md`). Rounded down, so that a pixel lost to rounding never takes a label away.
const LEAST_GIVEN: f32 = 1.0 / 3.0;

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
    // A picture that is shown as given is drawn last, where the marks of the tile leave room, and nothing over it.
    let given = match (&tile.icon, picture) {
        (Some(Icon::Picture { as_given: true, .. }), Some(picture)) => Some(picture),
        _ => None,
    };
    let mut label = match has_label {
        true => Some(Label::set(tile, low, side, inner, fonts, None)?),
        false => None,
    };
    // What the marks in the corners take, which a picture shown as given keeps clear of.
    let marked = marks(tile, margin, side, cut, fonts)?;
    // A picture shown as given that the label leaves less than the least room has the label give way: one line
    // first, then, unless the label is required, all of it. The count and the other marks stay.
    if given.is_some() {
        // A side is never negative: dropping the fraction rounds it down.
        let least = (side * LEAST_GIVEN) as i32 as f32;
        let room = |label: &Option<Label>| {
            let bottom = label.as_ref().map_or(side - margin, |label| label.top);
            given_room(label.is_some(), bottom, margin, side, cut, &marked).0
        };
        if room(&label) < least && label.as_ref().is_some_and(|label| label.lines.len() > 1) {
            label = Some(Label::set(tile, low, side, inner, fonts, Some(1))?);
        }
        if room(&label) < least && !tile.label_required {
            label = None;
        }
    }
    let has_label = label.is_some();
    let mut icon_bottom = side - margin;
    if let Some(label) = &label {
        for (index, line) in label.lines.iter().enumerate() {
            let x = round((side - line.width) / 2.0);
            let baseline = label.top + label.line_height * index as f32 + round(label.ascent);
            label
                .face
                .draw(line, x, baseline, theme.foreground, &mut image);
        }
        icon_bottom = label.top;
    }

    // The icon: centred in what the label leaves free, an emoji by its ink and not by its advance. A character is drawn
    // so too, in the font of labels, which has the letters and digits the emoji font lacks.
    let size = if has_label {
        ICON_SIZE_WITH_LABEL
    } else {
        ICON_SIZE_ALONE
    };
    let centre_y = (margin + icon_bottom) / 2.0;
    let mut character = [0; 4];
    let glyph = match (&tile.icon, picture) {
        (None, _) => None,
        (Some(Icon::Emoji(emoji)), _) => Some((emoji.as_str(), theme.foreground, &fonts.emoji)),
        (Some(Icon::Character(drawn)), _) => Some((
            &*drawn.encode_utf8(&mut character),
            theme.foreground,
            &fonts.text,
        )),
        (Some(Icon::Picture { as_given: true, .. }), Some(_)) => None,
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
            Some(emoji) => (emoji.as_str(), theme.foreground, &fonts.emoji),
            None => (
                PLACEHOLDER,
                between(theme.foreground, theme.background),
                &fonts.emoji,
            ),
        }),
    };
    if let Some((text, colour, font)) = glyph {
        let face = Face::new(font, round(side * size));
        let line = face.shape(text)?;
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
            let mut letter = [0; 4];
            if let Some([full, alone]) = pill(&badge.kind) {
                draw_count(
                    &mut image,
                    [&full, &alone],
                    badge.corner,
                    margin,
                    side,
                    theme,
                    fonts,
                )?;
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
        let (box_side, left, top) = given_room(has_label, icon_bottom, margin, side, cut, &marked);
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

/// The label of a tile, set in its face and broken into lines: at most as many as the tile has room for, or
/// `lines` if that is given. `top` is where the first line begins: on the bottom margin if the label is `low`, under
/// an icon or the marks, and in the middle otherwise.
struct Label<'a> {
    face: Face<'a>,
    ascent: f32,
    line_height: f32,
    lines: Vec<Line>,
    top: f32,
}

impl<'a> Label<'a> {
    fn set(
        tile: &Tile,
        low: bool,
        side: f32,
        inner: f32,
        fonts: &'a FontSet,
        lines: Option<usize>,
    ) -> Result<Self, RenderError> {
        let (size, max_lines) = match low {
            true => (LABEL_SIZE_UNDER_ICON, LABEL_LINES_UNDER_ICON),
            false => (LABEL_SIZE_ALONE, LABEL_LINES_ALONE),
        };
        let face = Face::new(&fonts.text, round(side * size));
        let (ascent, descent) = face.ascent_and_descent();
        let line_height = round(ascent + descent);
        let lines = wrap(&face, &tile.label, inner, lines.unwrap_or(max_lines))?;
        let block = line_height * lines.len() as f32;
        let margin = round(side * MARGIN);
        let top = match low {
            true => side - margin - block,
            false => round((side - block) / 2.0),
        };
        Ok(Self {
            face,
            ascent,
            line_height,
            lines,
            top,
        })
    }
}

/// Where a picture shown as given goes on a tile whose label, if it has one, begins at `bottom`: the side of the
/// square it is fitted in, as large as an icon is or as the room the marks leave allows, and the left and top of
/// that square. Below the marks the picture is in the middle of the key; between them only if that leaves it larger.
fn given_room(
    has_label: bool,
    bottom: f32,
    margin: f32,
    side: f32,
    cut: Cut,
    marked: &Marked,
) -> (f32, f32, f32) {
    let size = match has_label {
        true => ICON_SIZE_WITH_LABEL,
        false => ICON_SIZE_ALONE,
    };
    let wanted = round(side * size);
    // The room, within the margins and what the device cuts.
    let (left, right) = (margin.max(cut.left), side - margin.max(cut.right));
    let top = margin.max(cut.top);
    let bottom = bottom.min(side - margin.max(cut.bottom));
    let between = wanted.min(marked.right - marked.left).min(bottom - top);
    let below = wanted.min(right - left).min(bottom - marked.bottom);
    match below >= between {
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
    }
}

/// What the marks in the top corners of a tile cover: the first badge of each corner, and the busy indicator or the
/// mark of a start that did not play, which take the top left one. Measured before anything is drawn, so that the
/// label can give way to a picture shown as given.
fn marks(
    tile: &Tile,
    margin: f32,
    side: f32,
    cut: Cut,
    fonts: &FontSet,
) -> Result<Marked, RenderError> {
    let mut marked = Marked {
        left: margin.max(cut.left),
        right: side - margin.max(cut.right),
        bottom: margin.max(cut.top),
    };
    let mut corners: [bool; 2] = [false; 2];
    for badge in &tile.badges {
        let index = badge.corner as usize;
        if corners[index] {
            continue;
        }
        corners[index] = true;
        let width = match pill(&badge.kind) {
            Some([full, alone]) => match fit_count([&full, &alone], margin, side, fonts)? {
                Some(fitted) => fitted.width,
                None => 0.0,
            },
            None => round(side * BADGE),
        };
        marked.add(badge.corner, width, side, margin);
    }
    if matches!(tile.live, Live::Starting | Live::Failed) {
        marked.add(Corner::TopLeft, round(side * BADGE), side, margin);
    }
    Ok(marked)
}

/// The texts of a badge drawn as a pill, the full one and the short one: a count is a line of text, wider than a
/// disc, and the ceiling of the volume is a word, as the PoC's volume key has it. `None` for a badge drawn on a disc.
fn pill(kind: &BadgeKind) -> Option<[String; 2]> {
    match kind {
        BadgeKind::Count { done, total } => {
            Some([alloc::format!("{done}/{total}"), alloc::format!("{done}")])
        }
        BadgeKind::Max => Some(["max".into(), "max".into()]),
        _ => None,
    }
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

/// A count's text set to fit its pill: in the face it is drawn in, its ink, and the pill's width.
struct Fitted<'a> {
    face: Face<'a>,
    line: Line,
    ink: Ink,
    width: f32,
}

/// Sets a count for its pill, as high as a badge's disc and as wide as the text needs, at most the tile's width
/// within its margins: the first of `texts` that fits, in a smaller size if need be; the last in the smallest size,
/// of which whatever does not fit in the pill is left out. `None` if there is nothing to draw.
fn fit_count<'a>(
    texts: [&str; 2],
    inset: f32,
    side: f32,
    fonts: &'a FontSet,
) -> Result<Option<Fitted<'a>>, RenderError> {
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
                    return Ok(None);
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
            None => return Ok(None),
        }
    };
    let width = round(
        (ink.right - ink.left + height / 2.0)
            .max(height)
            .min(widest),
    );
    Ok(Some(Fitted {
        face,
        line,
        ink,
        width,
    }))
}

/// Draws a count in a corner: its text in the font of labels, in the foreground colour, on a pill in the background
/// colour, set as [`fit_count`] sets it. The pill stands `inset` pixels from the edges of its corner.
fn draw_count(
    image: &mut Image,
    texts: [&str; 2],
    corner: Corner,
    inset: f32,
    side: f32,
    theme: &Theme,
    fonts: &FontSet,
) -> Result<(), RenderError> {
    let Some(Fitted {
        face,
        line,
        ink,
        width,
    }) = fit_count(texts, inset, side, fonts)?
    else {
        return Ok(());
    };
    let height = round(side * BADGE);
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
