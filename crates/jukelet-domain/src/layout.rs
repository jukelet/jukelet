//! Layout resolution: which entry of a screen is shown at which key (ADR 0011).
//!
//! Resolution is a pure function of the screen's content, its layout, the surface's geometry and the page, and
//! it is the same for every kind of surface. This module has the key grid with its two layouts: the automatic
//! one, in which entries flow along the rows and over pages, and a fixed variant, which puts entries at keys of
//! the first page and lets the others flow around them ([`Pinned`]). Both are one function underneath, whose
//! keys that are taken on the first page are where layout templates (row B3) will also reserve their slots. The
//! other zones of a geometry (dials, touch strip) are added as they are built.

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

/// What one key shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cell {
    /// Nothing.
    Empty,
    /// The entry with this index in the screen's content.
    Entry(usize),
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
/// hold content only, and something else on the surface or in the layout template has to turn them.
///
/// Every entry is on exactly one page, so no surface drops content (S-18).
pub fn automatic(entries: usize, grid: Grid, page: usize) -> Page {
    lay_out(grid, page, |_| None, grid.keys(), entries, |entry| entry)
}

/// A fixed variant of a screen's layout for one grid (ADR 0011), resolved against the screen's entries: the
/// keys of the first page it gives to entries. The entries it does not position flow around them, in their
/// order, into the keys that are left and on to further pages, as in the automatic layout; so a variant may
/// position a few entries and leave the rest to flow, and no entry is ever dropped (S-18).
///
/// When the content does not fit on the first page, the paging keys take the last two keys that the variant
/// leaves free, previous before next, and keep them on every page, so that they do not move under the finger.
/// The later pages hold flowing entries on every other key; the entries the variant positions are on the first
/// page only. A grid of one or two keys has no paging keys, as in the automatic layout.
///
/// A variant that leaves fewer than two keys free on a grid of more than two, while there are entries that do
/// not fit, has no room for the paging keys; the screen is then laid out automatically, which loses nothing.
/// A configuration's validation refuses such a variant, so that a layout never means less than it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    grid: Grid,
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
    /// A variant for `grid` of a screen with `entries` entries, which puts the entry with the index of each
    /// pair at the pair's position. A pair whose entry is not there, whose position is outside the grid, or
    /// whose entry or key an earlier pair took is passed over, and its entry flows with the others.
    pub fn new(
        grid: Grid,
        entries: usize,
        positions: impl IntoIterator<Item = (usize, Position)>,
    ) -> Self {
        let mut pins = BTreeMap::new();
        let mut positioned = vec![false; entries];
        for (entry, position) in positions {
            let Some(key) = grid.index(position) else {
                continue;
            };
            if entry < entries && !positioned[entry] && !pins.contains_key(&key) {
                pins.insert(key, entry);
                positioned[entry] = true;
            }
        }
        let flowing = (0..entries).filter(|&entry| !positioned[entry]).collect();
        Self {
            grid,
            entries,
            pins: pins.into_iter().collect(),
            flowing,
        }
    }

    /// How many keys of the first page the variant leaves free.
    fn free(&self) -> usize {
        self.grid.keys() - self.pins.len()
    }

    /// The entry the variant puts at a key of the first page.
    fn pinned(&self, key: usize) -> Option<usize> {
        let index = self.pins.binary_search_by_key(&key, |&(key, _)| key);
        index.ok().map(|index| self.pins[index].1)
    }

    /// The grid the variant is for.
    pub fn grid(&self) -> Grid {
        self.grid
    }

    /// Whether the variant leaves room for the paging keys its content needs; see [`Pinned`].
    pub fn fits(&self) -> bool {
        fits(self.grid.keys(), self.free(), self.flowing.len())
    }

    /// Resolves one page.
    pub fn page(&self, page: usize) -> Page {
        if !self.fits() {
            return automatic(self.entries, self.grid, page);
        }
        lay_out(
            self.grid,
            page,
            |key| self.pinned(key),
            self.free(),
            self.flowing.len(),
            |index| self.flowing[index],
        )
    }
}

/// Whether a grid of `keys` keys, of which `free` are free on the first page, has room for the paging keys that
/// `flowing` entries need: none are needed if they fit on the first page or if the grid is too small for paging
/// keys, and two otherwise.
pub fn fits(keys: usize, free: usize, flowing: usize) -> bool {
    flowing <= free || keys <= PAGING_KEYS || free >= PAGING_KEYS
}

/// Lays out one page of a grid. `first` says which entry the first page has at a key before anything flows,
/// `free` is how many keys of the first page it leaves, and `entry` gives the flowing entries in their order:
/// `flowing` of them. They fill the free keys of the first page and every key of later pages, apart from the
/// paging keys, which are the last two keys free on the first page. The caller sees to it that they are there
/// ([`fits`]).
fn lay_out(
    grid: Grid,
    page: usize,
    first: impl Fn(usize) -> Option<usize>,
    free: usize,
    flowing: usize,
    entry: impl Fn(usize) -> usize,
) -> Page {
    let keys = grid.keys();
    let paged = flowing > free && keys > PAGING_KEYS;
    // The paging keys, previous and next; none for a page without them.
    let (previous, next) = if paged {
        let mut free_keys = (0..keys).rev().filter(|&key| first(key).is_none());
        let next = free_keys.next();
        (free_keys.next(), next)
    } else {
        (None, None)
    };
    let reserved = if paged { PAGING_KEYS } else { 0 };
    // How many flowing entries the first page holds, and how many every later page.
    let on_first = free - reserved;
    let per_page = keys - reserved;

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
}
