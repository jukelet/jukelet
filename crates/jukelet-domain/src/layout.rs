//! Layout resolution: which entry of a screen is shown at which key (ADR 0011).
//!
//! Resolution is a pure function of the screen's content, its layout, its template, the surface's geometry and
//! the page, and it is the same for every kind of surface. This module has the key grid with its two layouts:
//! the automatic one, in which entries flow along the rows and over pages, and a fixed variant, which puts
//! entries at keys of the first page and lets the others flow around them ([`Pinned`]). Both are one function
//! underneath, and both flow around the slots of a layout template ([`Slots`]), which hold their keys on every
//! page and are found on a grid by their [`Anchor`]s. The other zones of a geometry (dials, touch strip) are
//! added as they are built.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use core::num::NonZeroU8;
use core::str::FromStr;

/// The key grid of a surface: 2 × 3 on a Stream Deck Mini, 4 × 8 on an XL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Grid {
    rows: NonZeroU8,
    columns: NonZeroU8,
}

impl Grid {
    /// A grid of `rows` × `columns` keys, or nothing if either is zero.
    pub fn new(rows: u8, columns: u8) -> Option<Self> {
        Some(Self {
            rows: NonZeroU8::new(rows)?,
            columns: NonZeroU8::new(columns)?,
        })
    }

    pub fn rows(self) -> u8 {
        self.rows.get()
    }

    pub fn columns(self) -> u8 {
        self.columns.get()
    }

    /// The number of keys.
    pub fn keys(self) -> usize {
        usize::from(self.rows()) * usize::from(self.columns())
    }

    /// The position of the key with the given index, counting along the rows from the top left; nothing if the
    /// grid has no such key.
    pub fn position(self, index: usize) -> Option<Position> {
        let columns = usize::from(self.columns());
        (index < self.keys()).then(|| Position {
            row: (index / columns) as u8,
            column: (index % columns) as u8,
        })
    }

    /// The index of the key at a position, counting along the rows from the top left; nothing if the grid has
    /// no such key. The reverse of [`position`](Self::position).
    pub fn index(self, position: Position) -> Option<usize> {
        (position.row < self.rows() && position.column < self.columns()).then(|| {
            usize::from(position.row) * usize::from(self.columns()) + usize::from(position.column)
        })
    }
}

/// A grid is written as its columns and rows, `8x4` for a Stream Deck XL, as the variants of a fixed layout are
/// named (ADR 0011).
impl fmt::Display for Grid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.columns(), self.rows())
    }
}

/// Reads a grid as [`Display`](fmt::Display) writes it, and only so: two numbers from 1 to 255 without a sign or
/// leading zeros, and a small `x` between them. One grid has one name, so that a fixed layout cannot have two
/// variants for it.
impl FromStr for Grid {
    type Err = NotAGrid;

    fn from_str(written: &str) -> Result<Self, NotAGrid> {
        fn number(digits: &str) -> Option<u8> {
            let canonical = !digits.is_empty()
                && digits.bytes().all(|byte| byte.is_ascii_digit())
                && !digits.starts_with('0');
            canonical.then(|| digits.parse().ok()).flatten()
        }
        let (columns, rows) = written.split_once('x').ok_or(NotAGrid)?;
        let (columns, rows) = number(columns).zip(number(rows)).ok_or(NotAGrid)?;
        Self::new(rows, columns).ok_or(NotAGrid)
    }
}

/// Text that does not name a grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAGrid;

impl fmt::Display for NotAGrid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a grid is written as its columns and rows, such as '8x4'")
    }
}

impl core::error::Error for NotAGrid {}

/// A key of a grid; the top left key is row 0, column 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub row: u8,
    pub column: u8,
}

/// Where a slot of a layout template is, on a grid of any size (ADR 0011): a row and a column, each counted
/// from the top or the left, or from the bottom or the right. `top-left` is the first key on every grid and
/// `bottom-right` the last, so one template serves a Mini and an XL alike. An anchor that counts past the edge
/// of a small grid has no key there ([`key`](Self::key)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Anchor {
    pub row: Line,
    pub column: Line,
}

/// A row or a column of an [`Anchor`], counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Line {
    /// Counted from the top or the left: `First(0)` is the first.
    First(u8),
    /// Counted from the bottom or the right: `Last(0)` is the last.
    Last(u8),
}

impl Line {
    /// The index of the line among `length` lines, if there is such a line.
    fn on(self, length: u8) -> Option<u8> {
        match self {
            Line::First(index) => (index < length).then_some(index),
            Line::Last(index) => (index < length).then(|| length - 1 - index),
        }
    }

    /// The line as a document writes it: counted from 1, and negative from the end.
    fn written(self) -> i16 {
        match self {
            Line::First(index) => i16::from(index) + 1,
            Line::Last(index) => -i16::from(index) - 1,
        }
    }
}

impl Anchor {
    /// The index of the key the anchor is at on a grid, counting along the rows from the top left; nothing if the
    /// grid is too small for it.
    pub fn key(self, grid: Grid) -> Option<usize> {
        let row = self.row.on(grid.rows())?;
        let column = self.column.on(grid.columns())?;
        grid.index(Position { row, column })
    }
}

/// The four corners have names of their own; the other anchors are written as a row and a column.
const CORNERS: [(&str, Line, Line); 4] = [
    ("top-left", Line::First(0), Line::First(0)),
    ("top-right", Line::First(0), Line::Last(0)),
    ("bottom-left", Line::Last(0), Line::First(0)),
    ("bottom-right", Line::Last(0), Line::Last(0)),
];

/// An anchor is written as a corner (`top-left`, `bottom-right`) where it is one, and otherwise as
/// `row <n>, column <n>`, counted from 1, with negative numbers counted from the end.
impl fmt::Display for Anchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match CORNERS
            .iter()
            .find(|(_, row, column)| (*row, *column) == (self.row, self.column))
        {
            Some((name, _, _)) => f.write_str(name),
            None => write!(
                f,
                "row {}, column {}",
                self.row.written(),
                self.column.written()
            ),
        }
    }
}

/// White space as the reader of an anchor takes it, Rust's `char::is_whitespace`, as a class of a regular expression
/// of JSON Schema, whose `\s` takes other characters.
macro_rules! space {
    () => {
        "[\\t\\n\\v\\f\\r \\x85\\xA0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000]"
    };
}

/// A line of an anchor as a regular expression: `first`, `last`, or a whole number from 1 to 255, negative from the
/// end.
macro_rules! anchor_line {
    () => {
        "(first|last|-?(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9][0-9]?))"
    };
}

/// The pattern of the text [`Anchor`] reads, for the configuration's JSON Schema: a corner, or a row and a column,
/// with white space where the reader takes it.
pub const ANCHOR_PATTERN: &str = concat!(
    "^",
    space!(),
    "*(top-left|top-right|bottom-left|bottom-right|row",
    space!(),
    "+",
    anchor_line!(),
    space!(),
    "*,",
    space!(),
    "*(first|last|column",
    space!(),
    "+",
    anchor_line!(),
    "))",
    space!(),
    "*$",
);

/// Reads an anchor: a corner (`top-left`, `top-right`, `bottom-left`, `bottom-right`), or `row <line>, column
/// <line>`, where a line is a whole number from 1 to 255 counted from the top or the left, a negative one counted
/// from the bottom or the right (`-1` is the last), or `first` or `last`. `row <line>, first` and `row <line>,
/// last` say the column in short, as ADR 0011's `row 1, last` does. Spaces around the comma do not matter; the
/// words are written in small letters. `dial <n>`, which ADR 0011 names too, is recognised and refused, because
/// no surface has dials yet.
impl FromStr for Anchor {
    type Err = ParseAnchorError;

    fn from_str(written: &str) -> Result<Self, ParseAnchorError> {
        fn line(written: &str) -> Option<Line> {
            match written {
                "first" => return Some(Line::First(0)),
                "last" => return Some(Line::Last(0)),
                _ => {}
            }
            let (from_end, digits) = match written.strip_prefix('-') {
                Some(digits) => (true, digits),
                None => (false, written),
            };
            let canonical = !digits.is_empty()
                && digits.bytes().all(|byte| byte.is_ascii_digit())
                && !digits.starts_with('0');
            let number: u8 = canonical.then(|| digits.parse().ok()).flatten()?;
            Some(match from_end {
                true => Line::Last(number - 1),
                false => Line::First(number - 1),
            })
        }
        fn word<'a>(written: &'a str, word: &str) -> Option<&'a str> {
            let rest = written.strip_prefix(word)?;
            let trimmed = rest.trim_start();
            (trimmed.len() < rest.len()).then_some(trimmed)
        }

        let written = written.trim();
        if let Some((_, row, column)) = CORNERS.iter().find(|(name, _, _)| *name == written) {
            return Ok(Self {
                row: *row,
                column: *column,
            });
        }
        if word(written, "dial").is_some() {
            return Err(ParseAnchorError::Dial);
        }
        let (row, column) = written
            .split_once(',')
            .ok_or(ParseAnchorError::NotAnAnchor)?;
        let row = word(row.trim(), "row")
            .and_then(line)
            .ok_or(ParseAnchorError::NotAnAnchor)?;
        let column = match column.trim() {
            "first" => Line::First(0),
            "last" => Line::Last(0),
            column => word(column, "column")
                .and_then(line)
                .ok_or(ParseAnchorError::NotAnAnchor)?,
        };
        Ok(Self { row, column })
    }
}

/// Text that is not an anchor of a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseAnchorError {
    /// Not written as an anchor is written.
    NotAnAnchor,
    /// An anchor on a dial, which no surface has yet.
    Dial,
}

impl fmt::Display for ParseAnchorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParseAnchorError::NotAnAnchor => {
                "an anchor is a corner, such as 'top-left' or 'bottom-right', or a row and a column, such as \
                 'row 1, last' or 'row -1, column -3', counted from 1 and from the end when negative"
            }
            ParseAnchorError::Dial => {
                "slots on dials are not supported yet: no surface has dials so far; an anchor is a key of the grid"
            }
        })
    }
}

impl core::error::Error for ParseAnchorError {}

/// The keys that the slots of a layout template take on one grid. A slot holds its key on every page, whatever
/// the content; a paging slot only says where a paging key goes when the content needs paging keys, and its
/// key holds content otherwise, as ADR 0011 says the automatic layout adds paging slots only when the content
/// overflows.
///
/// A slot whose anchor is outside the grid is not on it. Of two slots whose anchors fall on one key of a small
/// grid, a slot that holds its key has it before a paging slot, which only says where a paging key may go; between
/// two slots of one kind the earlier has it. Only the slots that are on the grid are kept, so this costs memory
/// for the template's slots and not for the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slots {
    grid: Grid,
    /// The keys that slots hold on every page, each with the index of its slot, in the order of the keys.
    held: Vec<(usize, usize)>,
    /// Where the paging keys go, if a paging slot says so: the key and the index of the slot.
    previous: Option<(usize, usize)>,
    next: Option<(usize, usize)>,
}

impl Slots {
    /// The slots of a template on a grid. Each slot is its anchor and, for a paging slot, the direction it turns;
    /// a slot is referred to by its index in this sequence ([`Cell::Slot`]). The slots that hold their keys are
    /// placed first, so that a paging slot never takes a key from one of them, whatever their order. A second
    /// paging slot for one direction is passed over, as a configuration's validation refuses it.
    pub fn on(grid: Grid, slots: impl IntoIterator<Item = (Anchor, Option<Direction>)>) -> Self {
        // The key each slot is at on this grid, if it is on it, and the direction a paging slot turns.
        let slots: Vec<(Option<usize>, Option<Direction>)> = (slots.into_iter())
            .map(|(anchor, turns)| (anchor.key(grid), turns))
            .collect();
        let mut held: Vec<(usize, usize)> = Vec::new();
        for (index, &(key, turns)) in slots.iter().enumerate() {
            if let (Some(key), None) = (key, turns)
                && held.iter().all(|&(held, _)| held != key)
            {
                held.push((key, index));
            }
        }
        let mut previous: Option<(usize, usize)> = None;
        let mut next: Option<(usize, usize)> = None;
        for (index, &(key, turns)) in slots.iter().enumerate() {
            let (Some(key), Some(direction)) = (key, turns) else {
                continue;
            };
            let at = |paging: Option<(usize, usize)>| paging.is_some_and(|(at, _)| at == key);
            if held.iter().any(|&(held, _)| held == key) || at(previous) || at(next) {
                continue;
            }
            match direction {
                Direction::Previous if previous.is_none() => previous = Some((key, index)),
                Direction::Next if next.is_none() => next = Some((key, index)),
                _ => {}
            }
        }
        held.sort_unstable();
        Self {
            grid,
            held,
            previous,
            next,
        }
    }

    /// No slots on a grid.
    pub fn none(grid: Grid) -> Self {
        Self::on(grid, [])
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }

    /// How many keys the slots hold on every page; paging slots are not counted.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// The slot that holds a key on every page, if one does.
    pub fn holds(&self, key: usize) -> Option<usize> {
        let index = self.held.binary_search_by_key(&key, |&(key, _)| key);
        index.ok().map(|index| self.held[index].1)
    }

    /// Whether a slot holds the key or turns the pages there, so that a fixed variant cannot give it to an entry.
    pub fn takes(&self, key: usize) -> bool {
        self.slot_at(key).is_some()
    }

    /// The index of the slot that holds the key or turns the pages there, if one does.
    pub fn slot_at(&self, key: usize) -> Option<usize> {
        let paging = [self.previous, self.next].into_iter().flatten();
        (self.holds(key)).or_else(|| {
            paging
                .into_iter()
                .find(|&(at, _)| at == key)
                .map(|(_, slot)| slot)
        })
    }

    /// Where the paging key in a direction goes, if a paging slot says so.
    fn turn(&self, direction: Direction) -> Option<usize> {
        match direction {
            Direction::Previous => self.previous.map(|(key, _)| key),
            Direction::Next => self.next.map(|(key, _)| key),
        }
    }

    /// Whether the slots leave room for `entries` entries laid out automatically; see [`fits`].
    fn fit(&self, entries: usize) -> bool {
        let held = self.held.len();
        fits(self.grid.keys(), held, self.grid.keys() - held, entries)
    }

    /// Resolves one page of the automatic layout around the slots: `entries` entries, already in the screen's
    /// order, flow along the rows past the keys the slots hold and continue on further pages, with the paging
    /// keys where the paging slots say or on the last keys that are free. If the slots leave no room for that
    /// ([`fits`]), the page is laid out without them, so that no entry is lost.
    pub fn automatic(&self, entries: usize, page: usize) -> Page {
        if !self.fit(entries) {
            return automatic(entries, self.grid, page);
        }
        lay_out(page, self, |_| None, 0, entries, |entry| entry)
    }
}

/// What one key shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cell {
    /// Nothing.
    Empty,
    /// The entry with this index in the screen's content.
    Entry(usize),
    /// The slot of the screen's layout template with this index, which holds its key on every page.
    Slot(usize),
    /// A key that turns the page.
    Turn(Turn),
}

/// A paging key. On the first page there is no previous page and on the last no next one; the key keeps its
/// place and has no target, so that paging keys do not move under the finger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Turn {
    pub direction: Direction,
    /// The page the key leads to, if there is one.
    pub to: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Previous,
    Next,
}

/// One page of a screen resolved for a grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The page shown, counting from 0. It is the requested page, or the last one if the content has fewer.
    pub number: usize,
    /// How many pages the content takes on this grid; at least 1.
    pub count: usize,
    /// One cell per key, along the rows from the top left; see [`Grid::position`].
    pub cells: Vec<Cell>,
}

/// The number of keys that paging takes on a page.
const PAGING_KEYS: usize = 2;

/// Resolves the automatic layout: `entries` entries, already in the screen's order, flow along the rows of
/// `grid` and continue on further pages.
///
/// Paging keys appear only when the content does not fit on one page. They then take the last two keys of
/// every page, previous before next. A grid of one or two keys has no room for them next to content: its pages
/// hold content only, and something else on the surface has to turn them.
///
/// Every entry is on exactly one page, so no surface drops content (S-18). [`Slots::automatic`] is the same
/// around the slots of a layout template.
pub fn automatic(entries: usize, grid: Grid, page: usize) -> Page {
    lay_out(
        page,
        &Slots::none(grid),
        |_| None,
        0,
        entries,
        |entry| entry,
    )
}

/// A fixed variant of a screen's layout for one grid (ADR 0011), resolved against the screen's entries and its
/// layout template: the keys of the first page it gives to entries. The entries it does not position flow
/// around them, in their order, into the keys that are left and on to further pages, as in the automatic
/// layout; so a variant may position a few entries and leave the rest to flow, and no entry is ever dropped
/// (S-18). The keys the template's slots take ([`Slots`]) are the template's on every page; a position the
/// variant gives at such a key is passed over and its entry flows.
///
/// When the content does not fit on the first page, the paging keys go where the template's paging slots say,
/// or else to the last keys that the variant and the slots leave free, previous before next, and keep them on
/// every page, so that they do not move under the finger. The later pages hold flowing entries on every key
/// the slots leave; the entries the variant positions are on the first page only. A grid of one or two keys
/// without slots has no paging keys, as in the automatic layout.
///
/// A variant that leaves too few keys free for the paging keys its content needs, or a template that leaves no
/// key for content next to them ([`fits`]), has no room for the paging keys; the screen is then laid out
/// automatically around the slots, or without them if they do not fit either, which loses nothing. A
/// configuration's validation refuses such a variant, so that a layout never means less than it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// The slots of the screen's template on the variant's grid.
    slots: Slots,
    /// How many entries the screen has.
    entries: usize,
    /// The keys of the first page the variant gives to entries, each with its entry, in the order of the keys.
    /// Only these are kept, so that a variant costs memory for what it positions and not for the size of its
    /// grid, which may be up to 255 × 255 keys.
    pins: Vec<(usize, usize)>,
    /// The entries the variant does not position, in their order.
    flowing: Vec<usize>,
}

impl Pinned {
    /// A variant for `grid` of a screen with `entries` entries and no template, which puts the entry with the
    /// index of each pair at the pair's position; see [`around`](Self::around).
    pub fn new(
        grid: Grid,
        entries: usize,
        positions: impl IntoIterator<Item = (usize, Position)>,
    ) -> Self {
        Self::around(Slots::none(grid), entries, positions)
    }

    /// A variant for the grid of `slots` of a screen with `entries` entries, which puts the entry with the index
    /// of each pair at the pair's position. A pair whose entry is not there, whose position is outside the grid
    /// or taken by a slot, or whose entry or key an earlier pair took is passed over, and its entry flows with
    /// the others.
    pub fn around(
        slots: Slots,
        entries: usize,
        positions: impl IntoIterator<Item = (usize, Position)>,
    ) -> Self {
        let mut pins = BTreeMap::new();
        let mut positioned = vec![false; entries];
        for (entry, position) in positions {
            let Some(key) = slots.grid.index(position) else {
                continue;
            };
            if entry < entries
                && !positioned[entry]
                && !pins.contains_key(&key)
                && !slots.takes(key)
            {
                pins.insert(key, entry);
                positioned[entry] = true;
            }
        }
        let flowing = (0..entries).filter(|&entry| !positioned[entry]).collect();
        Self {
            slots,
            entries,
            pins: pins.into_iter().collect(),
            flowing,
        }
    }

    /// How many keys of the first page the variant and the slots leave free.
    fn free(&self) -> usize {
        self.slots.grid.keys() - self.slots.held.len() - self.pins.len()
    }

    /// The entry the variant puts at a key of the first page.
    fn pinned(&self, key: usize) -> Option<usize> {
        let index = self.pins.binary_search_by_key(&key, |&(key, _)| key);
        index.ok().map(|index| self.pins[index].1)
    }

    /// The grid the variant is for.
    pub fn grid(&self) -> Grid {
        self.slots.grid
    }

    /// Whether the variant leaves room for the paging keys its content needs; see [`Pinned`].
    pub fn fits(&self) -> bool {
        let keys = self.slots.grid.keys();
        fits(keys, self.slots.held.len(), self.free(), self.flowing.len())
    }

    /// Resolves one page.
    pub fn page(&self, page: usize) -> Page {
        if !self.fits() {
            return self.slots.automatic(self.entries, page);
        }
        lay_out(
            page,
            &self.slots,
            |key| self.pinned(key),
            self.pins.len(),
            self.flowing.len(),
            |index| self.flowing[index],
        )
    }
}

/// Whether a grid of `keys` keys, of which slots of a template hold `held` on every page and `free` are free on
/// the first page, has room for the paging keys that `flowing` entries need, and for at least one entry on
/// every page next to them. None are needed if the entries fit on the first page, and none can be had on a grid
/// of one or two keys without slots, whose pages hold content only; otherwise two keys must be free on the first
/// page, and the slots must leave more than two keys on the later ones.
pub fn fits(keys: usize, held: usize, free: usize, flowing: usize) -> bool {
    flowing <= free
        || (held == 0 && keys <= PAGING_KEYS)
        || (keys - held > PAGING_KEYS && free >= PAGING_KEYS)
}

/// Lays out one page of the grid of `slots`. The keys the slots hold are theirs on every page. `first` says which
/// entry the first page has at a key before anything flows, `pins` how many keys it gives so, and `entry` gives
/// the flowing entries in their order: `flowing` of them. They fill the keys of the first page that are left and
/// every key of later pages that the slots leave, apart from the paging keys, which go where the paging slots say
/// or else to the last keys free on the first page. The caller sees to it that they are there ([`fits`]).
fn lay_out(
    page: usize,
    slots: &Slots,
    first: impl Fn(usize) -> Option<usize>,
    pins: usize,
    flowing: usize,
    entry: impl Fn(usize) -> usize,
) -> Page {
    let keys = slots.grid.keys();
    let held = slots.held.len();
    let free = keys - held - pins;
    let paged = flowing > free && keys - held > PAGING_KEYS;
    // The paging keys, previous and next; none for a page without them.
    let (previous, next) = if paged {
        let mut spare = (0..keys)
            .rev()
            .filter(|&key| !slots.takes(key) && first(key).is_none());
        let next = slots.turn(Direction::Next).or_else(|| spare.next());
        (
            slots.turn(Direction::Previous).or_else(|| spare.next()),
            next,
        )
    } else {
        (None, None)
    };
    let reserved = if paged { PAGING_KEYS } else { 0 };
    // How many flowing entries the first page holds, and how many every later page.
    let on_first = free - reserved;
    let per_page = keys - held - reserved;

    let count = if flowing <= free {
        1
    } else {
        1 + (flowing - on_first).div_ceil(per_page)
    };
    let number = page.min(count - 1);
    let mut next_entry = match number {
        0 => 0,
        number => on_first + (number - 1) * per_page,
    };

    let cells = (0..keys)
        .map(|key| {
            if Some(key) == previous {
                Cell::Turn(Turn {
                    direction: Direction::Previous,
                    to: number.checked_sub(1),
                })
            } else if Some(key) == next {
                Cell::Turn(Turn {
                    direction: Direction::Next,
                    to: (number + 1 < count).then_some(number + 1),
                })
            } else if let Some(slot) = slots.holds(key) {
                Cell::Slot(slot)
            } else if let Some(entry) = first(key).filter(|_| number == 0) {
                Cell::Entry(entry)
            } else if next_entry < flowing {
                next_entry += 1;
                Cell::Entry(entry(next_entry - 1))
            } else {
                Cell::Empty
            }
        })
        .collect();

    Page {
        number,
        count,
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::Cell::{Empty, Entry};
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    fn grid(rows: u8, columns: u8) -> Grid {
        Grid::new(rows, columns).unwrap()
    }

    fn previous(to: Option<usize>) -> Cell {
        Cell::Turn(Turn {
            direction: Direction::Previous,
            to,
        })
    }

    fn next(to: Option<usize>) -> Cell {
        Cell::Turn(Turn {
            direction: Direction::Next,
            to,
        })
    }

    #[test]
    fn a_grid_has_at_least_one_key() {
        assert_eq!(Grid::new(0, 5), None);
        assert_eq!(Grid::new(3, 0), None);
        assert_eq!(grid(4, 8).keys(), 32);
    }

    #[test]
    fn keys_are_counted_along_the_rows() {
        let mini = grid(2, 3);
        assert_eq!(mini.position(0), Some(Position { row: 0, column: 0 }));
        assert_eq!(mini.position(2), Some(Position { row: 0, column: 2 }));
        assert_eq!(mini.position(3), Some(Position { row: 1, column: 0 }));
        assert_eq!(mini.position(5), Some(Position { row: 1, column: 2 }));
        assert_eq!(mini.position(6), None);
    }

    #[test]
    fn content_that_fits_has_no_paging_keys() {
        let page = automatic(4, grid(2, 3), 0);
        assert_eq!(page.count, 1);
        assert_eq!(
            page.cells,
            [Entry(0), Entry(1), Entry(2), Entry(3), Empty, Empty]
        );

        let full = automatic(6, grid(2, 3), 0);
        assert_eq!(full.count, 1);
        assert_eq!(full.cells, (0..6).map(Entry).collect::<Vec<_>>());
    }

    #[test]
    fn an_empty_screen_is_one_empty_page() {
        let page = automatic(0, grid(2, 3), 0);
        assert_eq!((page.number, page.count), (0, 1));
        assert_eq!(page.cells, vec![Empty; 6]);
    }

    #[test]
    fn overflowing_content_is_paged_with_two_keys_at_the_end() {
        let mini = grid(2, 3);
        assert_eq!(
            automatic(7, mini, 0),
            Page {
                number: 0,
                count: 2,
                cells: vec![
                    Entry(0),
                    Entry(1),
                    Entry(2),
                    Entry(3),
                    previous(None),
                    next(Some(1))
                ],
            }
        );
        assert_eq!(
            automatic(7, mini, 1),
            Page {
                number: 1,
                count: 2,
                cells: vec![
                    Entry(4),
                    Entry(5),
                    Entry(6),
                    Empty,
                    previous(Some(0)),
                    next(None)
                ],
            }
        );
    }

    #[test]
    fn a_page_past_the_end_is_the_last_page() {
        // The content shrank while the listener was on page 3.
        let page = automatic(7, grid(2, 3), 3);
        assert_eq!(page.number, 1);
        assert_eq!(page.cells[0], Entry(4));
    }

    #[test]
    fn a_grid_too_small_for_paging_keys_pages_content_only() {
        let one = grid(1, 1);
        assert_eq!(automatic(3, one, 0).cells, [Entry(0)]);
        assert_eq!(automatic(3, one, 2).cells, [Entry(2)]);
        assert_eq!(automatic(3, one, 0).count, 3);

        let two = grid(1, 2);
        assert_eq!(automatic(3, two, 1).cells, [Entry(2), Empty]);
    }

    /// Checked for every grid up to 6 × 9 and every content size up to 120, which covers one page, the page
    /// boundaries and many pages for each grid.
    #[test]
    fn every_entry_is_shown_exactly_once_and_in_order() {
        for rows in 1..=6 {
            for columns in 1..=9 {
                let grid = grid(rows, columns);
                for entries in 0..=120 {
                    let count = automatic(entries, grid, 0).count;
                    let mut shown = Vec::new();
                    for number in 0..count {
                        let page = automatic(entries, grid, number);
                        let context = (rows, columns, entries, number);
                        assert_eq!(page.number, number, "{context:?}");
                        assert_eq!(page.count, count, "{context:?}");
                        assert_eq!(page.cells.len(), grid.keys(), "{context:?}");

                        let turns: Vec<Turn> = page
                            .cells
                            .iter()
                            .filter_map(|cell| match cell {
                                Cell::Turn(turn) => Some(*turn),
                                _ => None,
                            })
                            .collect();
                        if entries <= grid.keys() || grid.keys() <= PAGING_KEYS {
                            assert!(turns.is_empty(), "{context:?}");
                        } else {
                            let before = number.checked_sub(1);
                            let after = (number + 1 < count).then_some(number + 1);
                            assert_eq!(
                                page.cells[grid.keys() - 2..],
                                [previous(before), next(after)]
                            );
                        }

                        let on_page: Vec<usize> = page
                            .cells
                            .iter()
                            .filter_map(|cell| match cell {
                                Entry(entry) => Some(*entry),
                                _ => None,
                            })
                            .collect();
                        assert!(
                            !on_page.is_empty() || entries == 0,
                            "an empty page: {context:?}"
                        );
                        // Entries come first on a page, without gaps.
                        assert!(
                            page.cells[..on_page.len()]
                                .iter()
                                .all(|cell| matches!(cell, Entry(_))),
                            "{context:?}"
                        );
                        shown.extend(on_page);
                    }
                    assert_eq!(
                        shown,
                        (0..entries).collect::<Vec<_>>(),
                        "{rows}x{columns}, {entries} entries"
                    );
                }
            }
        }
    }

    fn at(row: u8, column: u8) -> Position {
        Position { row, column }
    }

    #[test]
    fn a_grid_is_named_by_its_columns_and_rows() {
        let xl = grid(4, 8);
        assert_eq!(xl.to_string(), "8x4");
        assert_eq!("8x4".parse(), Ok(xl));
        assert_eq!("3x2".parse(), Ok(grid(2, 3)));
        assert_eq!("255x1".parse(), Ok(grid(1, 255)));
        for written in [
            "", "8", "8x", "x4", "08x4", "8x04", "0x4", "8x0", "256x1", "+8x4", "8X4", "8 x 4",
            "8x4x1", "-1x4",
        ] {
            assert_eq!(written.parse::<Grid>(), Err(NotAGrid), "{written:?}");
        }
    }

    #[test]
    fn a_position_is_the_index_of_its_key() {
        let mk2 = grid(3, 5);
        for index in 0..mk2.keys() {
            assert_eq!(mk2.index(mk2.position(index).unwrap()), Some(index));
        }
        assert_eq!(mk2.index(at(3, 0)), None);
        assert_eq!(mk2.index(at(0, 5)), None);
    }

    #[test]
    fn a_variant_puts_entries_where_it_says_and_the_others_flow_around_them() {
        // Six entries on 2 × 3 keys: entry 4 top left, entry 0 bottom right; the others flow in order.
        let pinned = Pinned::new(grid(2, 3), 6, [(4, at(0, 0)), (0, at(1, 2))]);
        assert!(pinned.fits());
        let page = pinned.page(0);
        assert_eq!((page.number, page.count), (0, 1));
        assert_eq!(
            page.cells,
            [Entry(4), Entry(1), Entry(2), Entry(3), Entry(5), Entry(0)]
        );

        // Fewer entries than keys: the keys that are left are empty, wherever they are.
        let sparse = Pinned::new(grid(2, 3), 3, [(0, at(1, 1))]);
        assert_eq!(
            sparse.page(0).cells,
            [Entry(1), Entry(2), Empty, Empty, Entry(0), Empty]
        );
    }

    #[test]
    fn a_variant_that_overflows_pages_with_two_keys_it_leaves_free() {
        // Nine entries on 2 × 3 keys; the variant takes the last key for entry 8, so the paging keys are the two
        // keys before it, on every page.
        let pinned = Pinned::new(grid(2, 3), 9, [(8, at(1, 2))]);
        let first = pinned.page(0);
        assert_eq!(first.count, 3);
        assert_eq!(
            first.cells,
            [
                Entry(0),
                Entry(1),
                Entry(2),
                previous(None),
                next(Some(1)),
                Entry(8)
            ]
        );
        assert_eq!(
            pinned.page(1).cells,
            [
                Entry(3),
                Entry(4),
                Entry(5),
                previous(Some(0)),
                next(Some(2)),
                Entry(6)
            ]
        );
        assert_eq!(
            pinned.page(2).cells,
            [Entry(7), Empty, Empty, previous(Some(1)), next(None), Empty]
        );
        // A page past the end is the last page.
        assert_eq!(pinned.page(7).number, 2);
    }

    #[test]
    fn a_variant_without_room_for_paging_keys_is_laid_out_automatically() {
        // Five of six keys positioned and two more entries: one free key cannot hold two paging keys.
        let positions = (0..5).map(|entry| (entry, grid(2, 3).position(entry).unwrap()));
        let crowded = Pinned::new(grid(2, 3), 7, positions.clone());
        assert!(!crowded.fits());
        for page in 0..3 {
            assert_eq!(crowded.page(page), automatic(7, grid(2, 3), page));
        }
        // With one entry fewer everything fits on the page, and the variant holds.
        let full = Pinned::new(grid(2, 3), 6, positions);
        assert!(full.fits());
        assert_eq!(full.page(0).cells, (0..6).map(Entry).collect::<Vec<_>>());
    }

    #[test]
    fn a_variant_keeps_only_what_it_positions_whatever_the_size_of_its_grid() {
        let largest = grid(255, 255);
        let pinned = Pinned::new(largest, 3, [(2, at(254, 254)), (0, at(0, 0))]);
        assert_eq!(pinned.pins, [(0, 0), (largest.keys() - 1, 2)]);
        let page = pinned.page(0);
        assert_eq!(page.cells[..3], [Entry(0), Entry(1), Empty]);
        assert_eq!(page.cells[largest.keys() - 1], Entry(2));
    }

    #[test]
    fn a_small_grid_with_a_variant_pages_content_only() {
        let two = Pinned::new(grid(1, 2), 4, [(3, at(0, 1))]);
        assert!(two.fits());
        assert_eq!(two.page(0).cells, [Entry(0), Entry(3)]);
        assert_eq!(two.page(1).cells, [Entry(1), Entry(2)]);
        assert_eq!(two.page(0).count, 2);
    }

    #[test]
    fn what_a_variant_cannot_mean_is_passed_over_and_its_entry_flows() {
        let pinned = Pinned::new(
            grid(2, 3),
            4,
            [
                (0, at(0, 2)),
                // Outside the grid, an entry that is not there, a key taken, an entry placed already.
                (1, at(2, 0)),
                (9, at(1, 0)),
                (2, at(0, 2)),
                (0, at(1, 1)),
            ],
        );
        assert_eq!(
            pinned.page(0).cells,
            [Entry(1), Entry(2), Entry(0), Entry(3), Empty, Empty]
        );
    }

    #[test]
    fn no_variant_is_the_automatic_layout() {
        for (rows, columns) in [(1, 1), (1, 2), (2, 3), (3, 5), (4, 8)] {
            for entries in 0..40 {
                let pinned = Pinned::new(grid(rows, columns), entries, []);
                for page in 0..4 {
                    assert_eq!(
                        pinned.page(page),
                        automatic(entries, grid(rows, columns), page)
                    );
                }
            }
        }
    }

    /// Checked for every grid up to 4 × 5, every content size up to 40, and many sets of positions taken from a
    /// fixed sequence of numbers: an entry is on exactly one page, an entry the variant positions is on the first
    /// page at its key, and the paging keys keep their places from page to page.
    #[test]
    fn a_variant_shows_every_entry_exactly_once() {
        // A linear congruential generator: the same numbers on every run, without a dependency.
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut random = move |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        for rows in 1..=4 {
            for columns in 1..=5 {
                let grid = grid(rows, columns);
                for entries in 0..=40 {
                    for _ in 0..8 {
                        let wanted = random(grid.keys() + 1);
                        let positions: Vec<(usize, Position)> = (0..wanted)
                            .map(|_| {
                                (
                                    random(entries.max(1)),
                                    grid.position(random(grid.keys())).unwrap(),
                                )
                            })
                            .collect();
                        let pinned = Pinned::new(grid, entries, positions.iter().copied());
                        let context = (rows, columns, entries, &positions);
                        let count = pinned.page(0).count;
                        let mut shown = Vec::new();
                        let mut turns = None;
                        for number in 0..count {
                            let page = pinned.page(number);
                            assert_eq!(
                                (page.number, page.count, page.cells.len()),
                                (number, count, grid.keys()),
                                "{context:?}"
                            );
                            let here: Vec<usize> = (page.cells.iter().enumerate())
                                .filter(|(_, cell)| matches!(cell, Cell::Turn(_)))
                                .map(|(key, _)| key)
                                .collect();
                            assert_eq!(*turns.get_or_insert(here.clone()), here, "{context:?}");
                            if count > 1 && grid.keys() > PAGING_KEYS {
                                assert_eq!(here.len(), 2, "{context:?}");
                            } else {
                                assert!(here.is_empty(), "{context:?}");
                            }
                            shown.extend(page.cells.iter().filter_map(|cell| match cell {
                                Entry(entry) => Some(*entry),
                                _ => None,
                            }));
                        }
                        shown.sort_unstable();
                        assert_eq!(shown, (0..entries).collect::<Vec<_>>(), "{context:?}");
                        if pinned.fits() {
                            let first = pinned.page(0);
                            for &(key, entry) in &pinned.pins {
                                assert_eq!(first.cells[key], Entry(entry), "{context:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    fn anchor(written: &str) -> Anchor {
        written.parse().unwrap()
    }

    #[test]
    fn an_anchor_is_a_corner_or_a_row_and_a_column_counted_from_either_end() {
        let first = Line::First(0);
        let last = Line::Last(0);
        for (written, row, column) in [
            ("top-left", first, first),
            ("top-right", first, last),
            ("bottom-left", last, first),
            ("bottom-right", last, last),
            ("row 1, last", first, last),
            ("row 2, first", Line::First(1), first),
            ("row -1, column -3", last, Line::Last(2)),
            ("row 255, column -255", Line::First(254), Line::Last(254)),
            ("row last, column 2", last, Line::First(1)),
            ("  row 1 ,  column   4 ", first, Line::First(3)),
        ] {
            assert_eq!(anchor(written), Anchor { row, column }, "{written:?}");
        }
        for written in [
            "",
            "top",
            "left-top",
            "Top-Left",
            "row 0, last",
            "row 1",
            "row 1, column 0",
            "row 01, last",
            "row +1, last",
            "row 256, last",
            "row -256, last",
            "row 1 last",
            "row1, last",
            "row 1, col 2",
            "row 1, column 2, column 3",
            "column 1, row 1",
            "row -0, last",
        ] {
            assert_eq!(
                written.parse::<Anchor>(),
                Err(ParseAnchorError::NotAnAnchor),
                "{written:?}"
            );
        }
        assert_eq!("dial 1".parse::<Anchor>(), Err(ParseAnchorError::Dial));
    }

    #[test]
    fn an_anchor_is_written_as_it_is_read() {
        for written in [
            "top-left",
            "bottom-right",
            "row 2, column -1",
            "row -2, column 3",
        ] {
            assert_eq!(anchor(written).to_string(), written);
            assert_eq!(anchor(&anchor(written).to_string()), anchor(written));
        }
        assert_eq!(anchor("row 1, last").to_string(), "top-right");
        assert_eq!(anchor("row -1, column 1").to_string(), "bottom-left");
    }

    #[test]
    fn an_anchor_is_at_one_key_on_every_grid_large_enough_for_it() {
        let (mini, mk2, xl) = (grid(2, 3), grid(3, 5), grid(4, 8));
        assert_eq!(anchor("top-left").key(mini), Some(0));
        assert_eq!(anchor("bottom-right").key(mini), Some(5));
        assert_eq!(anchor("bottom-right").key(xl), Some(31));
        assert_eq!(anchor("row 1, last").key(mk2), Some(4));
        assert_eq!(anchor("row -1, column -3").key(xl), Some(29));
        assert_eq!(anchor("row -1, column -3").key(mini), Some(3));
        // Past the edge of a small grid there is no key.
        assert_eq!(anchor("row 3, column 1").key(mini), None);
        assert_eq!(anchor("row 1, column -4").key(mini), None);
        assert_eq!(anchor("row 3, column 1").key(mk2), Some(10));
    }

    fn back_at(written: &str) -> (Anchor, Option<Direction>) {
        (anchor(written), None)
    }

    fn turn_at(written: &str, direction: Direction) -> (Anchor, Option<Direction>) {
        (anchor(written), Some(direction))
    }

    #[test]
    fn slots_outside_a_grid_or_on_a_key_taken_already_are_not_on_it() {
        // On one row, the top left and the bottom left are one key: the earlier slot has it.
        let row = Slots::on(
            grid(1, 4),
            [
                back_at("top-left"),
                back_at("bottom-left"),
                back_at("row 2, column 1"),
                turn_at("top-right", Direction::Next),
                turn_at("bottom-right", Direction::Previous),
                turn_at("row 1, column 2", Direction::Next),
            ],
        );
        assert_eq!(row.holds(0), Some(0));
        assert_eq!(
            (row.held.len(), row.previous, row.next),
            (1, None, Some((3, 3)))
        );
        assert!(row.takes(3) && !row.takes(1));
    }

    /// Deliberate, and decided by the owner for 0.1 (D10): the slots give way as a whole when the content overflows a
    /// grid they leave too few keys of, so the same grid shows them or not by the number of placements.
    #[test]
    fn a_template_gives_way_on_a_small_grid_only_when_the_content_overflows() {
        let slots = Slots::on(grid(2, 2), [back_at("top-left"), back_at("row 1, last")]);
        let (back, home) = (Cell::Slot(0), Cell::Slot(1));
        assert_eq!(
            slots.automatic(2, 0).cells,
            [back, home, Entry(0), Entry(1)]
        );
        // Three placements fit on the four keys only without the slots.
        let overflowing = slots.automatic(3, 0);
        assert_eq!(overflowing.cells, [Entry(0), Entry(1), Entry(2), Empty]);
        assert_eq!(overflowing, automatic(3, grid(2, 2), 0));
        // Five need paging keys, and get them where the automatic layout puts them.
        assert_eq!(
            slots.automatic(5, 0).cells,
            [Entry(0), Entry(1), previous(None), next(Some(1))]
        );
    }

    #[test]
    fn a_slot_that_holds_its_key_has_it_before_a_paging_slot_whatever_their_order() {
        // "back" at the top left and the key to the previous page at the bottom left are one key on a row.
        for paging_first in [true, false] {
            let back = back_at("top-left");
            let previous = turn_at("bottom-left", Direction::Previous);
            let (template, back_index) = match paging_first {
                true => ([previous, back], 1),
                false => ([back, previous], 0),
            };
            let slots = Slots::on(grid(1, 3), template);
            assert_eq!(slots.holds(0), Some(back_index), "{paging_first}");
            assert_eq!(slots.previous, None);
            assert_eq!(slots.slot_at(0), Some(back_index));
            assert_eq!(
                slots.automatic(1, 0).cells,
                [Cell::Slot(back_index), Entry(0), Empty],
                "{paging_first}"
            );
        }
    }

    #[test]
    fn slots_hold_their_keys_and_the_paging_keys_go_where_the_template_says() {
        let slots = Slots::on(
            grid(2, 3),
            [
                back_at("top-left"),
                turn_at("bottom-left", Direction::Previous),
                turn_at("bottom-right", Direction::Next),
            ],
        );
        let slot = Cell::Slot(0);
        assert_eq!(
            slots.automatic(6, 0).cells,
            [
                slot,
                Entry(0),
                Entry(1),
                previous(None),
                Entry(2),
                next(Some(1))
            ]
        );
        assert_eq!(
            slots.automatic(6, 1).cells,
            [
                slot,
                Entry(3),
                Entry(4),
                previous(Some(0)),
                Entry(5),
                next(None)
            ]
        );
        // Five entries fit beside "back", and the paging slots hold two of them.
        assert_eq!(
            slots.automatic(5, 0).cells,
            [slot, Entry(0), Entry(1), Entry(2), Entry(3), Entry(4)]
        );
        // A paging slot for one direction only: the other paging key takes the last free key.
        let next_only = Slots::on(grid(2, 3), [turn_at("top-left", Direction::Next)]);
        assert_eq!(
            next_only.automatic(7, 0).cells,
            [
                next(Some(1)),
                Entry(0),
                Entry(1),
                Entry(2),
                Entry(3),
                previous(None)
            ]
        );
    }

    #[test]
    fn slots_that_leave_no_room_for_content_are_left_off_that_grid() {
        // Three keys, "back" and paging keys leave none for content; the grid is laid out without the slot.
        let three = Slots::on(grid(1, 3), [back_at("top-left")]);
        assert_eq!(three.automatic(5, 0), automatic(5, grid(1, 3), 0));
        // Content that fits beside the slot needs no paging keys, and the slot stays.
        assert_eq!(
            three.automatic(2, 0).cells,
            [Cell::Slot(0), Entry(0), Entry(1)]
        );
        // Two keys, one of them "back": nothing turns the pages, so the slot gives way.
        let two = Slots::on(grid(1, 2), [back_at("top-left")]);
        assert_eq!(two.automatic(3, 1), automatic(3, grid(1, 2), 1));
        assert_eq!(two.automatic(1, 0).cells, [Cell::Slot(0), Entry(0)]);
        // A grid held by slots entirely shows them when there is nothing else.
        let one = Slots::on(grid(1, 1), [back_at("top-left")]);
        assert_eq!(one.automatic(0, 0).cells, [Cell::Slot(0)]);
        assert_eq!(one.automatic(1, 0).cells, [Entry(0)]);
    }

    #[test]
    fn a_variant_flows_around_the_slots_and_gives_way_to_them_where_it_does_not_fit() {
        let slots = || Slots::on(grid(2, 3), [back_at("top-left")]);
        // Entry 2 was to be at the top left, which "back" holds: it flows.
        let pinned = Pinned::around(slots(), 4, [(2, at(0, 0)), (3, at(0, 1))]);
        assert_eq!(
            pinned.page(0).cells,
            [Cell::Slot(0), Entry(3), Entry(0), Entry(1), Entry(2), Empty]
        );
        // Four positioned entries and "back" leave one key, too few for paging keys: laid out around the slot.
        let crowded = Pinned::around(
            slots(),
            7,
            (0..4).map(|entry| (entry, grid(2, 3).position(entry + 1).unwrap())),
        );
        assert!(!crowded.fits());
        for page in 0..4 {
            assert_eq!(crowded.page(page), slots().automatic(7, page));
        }
    }

    /// Checked for every grid up to 4 × 5, every content size up to 30, templates of up to five slots at anchors
    /// near every edge, and variants taken from a fixed sequence of numbers: an entry is on exactly one page, a
    /// slot that holds its key is at its anchor on every page, the paging keys keep their places from page to page
    /// and are at the paging slots' anchors, and an entry the variant positions is at its key on the first page.
    /// Where the slots leave no room for content, the page is the one without them.
    #[test]
    fn slots_are_on_their_anchors_on_every_page_and_every_entry_is_shown_exactly_once() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut random = move |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        let anchors = [
            "top-left",
            "top-right",
            "bottom-left",
            "bottom-right",
            "row 1, column 2",
            "row -1, column -2",
            "row 2, column 1",
            "row -2, column -1",
            "row 3, column 3",
            "row 1, column -3",
        ];
        for rows in 1..=4 {
            for columns in 1..=5 {
                let grid = grid(rows, columns);
                for entries in 0..=30 {
                    for _ in 0..6 {
                        let template: Vec<(Anchor, Option<Direction>)> = (0..random(6))
                            .map(|_| {
                                let turns = match random(4) {
                                    0 => Some(Direction::Previous),
                                    1 => Some(Direction::Next),
                                    _ => None,
                                };
                                (anchor(anchors[random(anchors.len())]), turns)
                            })
                            .collect();
                        let slots = Slots::on(grid, template.iter().copied());
                        // Every key that a slot holding something is anchored at is held, whatever paging slots
                        // come before it.
                        for (anchor, turns) in &template {
                            if let (None, Some(key)) = (turns, anchor.key(grid)) {
                                assert!(
                                    slots.holds(key).is_some(),
                                    "{rows}x{columns} {template:?}"
                                );
                            }
                        }
                        let positions: Vec<(usize, Position)> = (0..random(grid.keys() + 1))
                            .map(|_| {
                                (
                                    random(entries.max(1)),
                                    grid.position(random(grid.keys())).unwrap(),
                                )
                            })
                            .collect();
                        let pinned =
                            Pinned::around(slots.clone(), entries, positions.iter().copied());
                        let context = (rows, columns, entries, &template, &positions);
                        for variant in [false, true] {
                            let page = |number| match variant {
                                true => pinned.page(number),
                                false => slots.automatic(entries, number),
                            };
                            let with_slots = match variant {
                                true => pinned.fits() || slots.fit(entries),
                                false => slots.fit(entries),
                            };
                            let count = page(0).count;
                            let mut shown = Vec::new();
                            let mut turns = None;
                            for number in 0..count {
                                let page = page(number);
                                assert_eq!(
                                    (page.number, page.count, page.cells.len()),
                                    (number, count, grid.keys()),
                                    "{context:?}"
                                );
                                let here: Vec<(usize, Direction)> = (page.cells.iter().enumerate())
                                    .filter_map(|(key, cell)| match cell {
                                        Cell::Turn(turn) => Some((key, turn.direction)),
                                        _ => None,
                                    })
                                    .collect();
                                assert_eq!(*turns.get_or_insert(here.clone()), here, "{context:?}");
                                if with_slots {
                                    for &(key, slot) in &slots.held {
                                        assert_eq!(
                                            page.cells[key],
                                            Cell::Slot(slot),
                                            "{context:?}"
                                        );
                                    }
                                    for (key, direction) in &here {
                                        let wanted = slots.turn(*direction);
                                        assert!(
                                            wanted.is_none_or(|wanted| wanted == *key),
                                            "{context:?}"
                                        );
                                    }
                                    assert_eq!(
                                        page.cells
                                            .iter()
                                            .filter(|cell| matches!(cell, Cell::Slot(_)))
                                            .count(),
                                        slots.held.len(),
                                        "{context:?}"
                                    );
                                } else {
                                    assert!(
                                        !page
                                            .cells
                                            .iter()
                                            .any(|cell| matches!(cell, Cell::Slot(_))),
                                        "{context:?}"
                                    );
                                }
                                if count > 1 && !here.is_empty() {
                                    assert_eq!(here.len(), 2, "{context:?}");
                                }
                                let on_page: Vec<usize> = page
                                    .cells
                                    .iter()
                                    .filter_map(|cell| match cell {
                                        Entry(entry) => Some(*entry),
                                        _ => None,
                                    })
                                    .collect();
                                assert!(
                                    !on_page.is_empty() || entries == 0,
                                    "an empty page: {context:?}"
                                );
                                shown.extend(on_page);
                            }
                            shown.sort_unstable();
                            assert_eq!(shown, (0..entries).collect::<Vec<_>>(), "{context:?}");
                            if variant && pinned.fits() {
                                // A variant does not change how many pages the screen has.
                                assert_eq!(count, slots.automatic(entries, 0).count, "{context:?}");
                                let first = pinned.page(0);
                                for &(key, entry) in &pinned.pins {
                                    assert!(!slots.takes(key), "{context:?}");
                                    assert_eq!(first.cells[key], Entry(entry), "{context:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
