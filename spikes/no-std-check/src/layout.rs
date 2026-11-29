//! The layout function: which item lands on which key of a page.

use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub columns: u8,
    pub rows: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Item(usize),
    Previous,
    Next,
    Empty,
}

/// Lays `item_count` items out on `page` of a grid.
///
/// When the items do not fit on one page, the last key of the bottom row
/// becomes "next" and, from the second page on, the first key of the bottom
/// row becomes "previous".
pub fn layout(grid: Grid, item_count: usize, page: usize) -> Vec<Slot> {
    let keys = usize::from(grid.columns) * usize::from(grid.rows);
    let mut slots = Vec::with_capacity(keys);
    if keys == 0 {
        return slots;
    }
    if item_count <= keys {
        slots.extend((0..keys).map(|key| if key < item_count { Slot::Item(key) } else { Slot::Empty }));
        return slots;
    }

    let previous_key = keys - usize::from(grid.columns);
    let next_key = keys - 1;
    // The first page loses one key to "next", every later page loses two.
    let first_page = keys - 1;
    let later_page = keys.saturating_sub(2).max(1);
    let offset = if page == 0 { 0 } else { first_page + (page - 1) * later_page };
    let capacity = if page == 0 { first_page } else { later_page };
    let has_next = offset + capacity < item_count;

    let mut item = offset;
    for key in 0..keys {
        let slot = if page > 0 && key == previous_key && previous_key != next_key {
            Slot::Previous
        } else if key == next_key && (has_next || (page > 0 && previous_key == next_key)) {
            if has_next { Slot::Next } else { Slot::Previous }
        } else if item < item_count && item < offset + capacity {
            item += 1;
            Slot::Item(item - 1)
        } else {
            Slot::Empty
        };
        slots.push(slot);
    }
    slots
}
