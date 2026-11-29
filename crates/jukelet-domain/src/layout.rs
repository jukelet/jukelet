//! Layout resolution: which entry of a screen is shown at which key (ADR 0011).
//!
//! Resolution is a pure function of the screen's content, its layout, the surface's geometry and the page, and
//! it is the same for every kind of surface. This module has the automatic layout over a key grid; fixed
//! variants, template slots and the other zones of a geometry (dials, touch strip) are added to the same
//! function as they are built.

use alloc::vec::Vec;
use core::num::NonZeroU8;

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
}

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
    let keys = grid.keys();
    let paged = entries > keys;
    let paging_keys = if paged && keys > PAGING_KEYS {
        PAGING_KEYS
    } else {
        0
    };
    let per_page = keys - paging_keys;

    let count = entries.div_ceil(per_page).max(1);
    let number = page.min(count - 1);
    let first = number * per_page;

    let mut cells: Vec<Cell> = (first..first + per_page)
        .map(|entry| {
            if entry < entries {
                Cell::Entry(entry)
            } else {
                Cell::Empty
            }
        })
        .collect();
    if paging_keys > 0 {
        cells.push(Cell::Turn(Turn {
            direction: Direction::Previous,
            to: number.checked_sub(1),
        }));
        cells.push(Cell::Turn(Turn {
            direction: Direction::Next,
            to: (number + 1 < count).then_some(number + 1),
        }));
    }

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
}
