//! A notice: what the host shows on every surface of every station for a while, in place of what each shows, such as
//! the setup code of a node without users (ADR 0023), which a person at the device reads off the keys and enters in the
//! WebUI. It is a dialogue: a press on any of its keys leaves it on that surface, and when its time is over every
//! surface that still shows it shows again what it showed before.
//!
//! Its characters are drawn one a key, each as large as an icon, every group on a row of its own under a key of words,
//! where every attached surface of the station has the room; on a station with a smaller surface each group is a key of
//! its own, with its characters as the key's label.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::layout::{Grid, Position};
use jukelet_domain::screen::{Layout, Placement, Screen, Variant};
use jukelet_domain::tile::Icon;

/// What a notice says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The name of its screen, as the API tells it.
    pub name: String,
    /// What its first key says: what the characters are.
    pub words: String,
    /// The characters a person reads off the keys, in groups, as `["7KQM", "2XRB"]`.
    pub groups: Vec<String>,
}

/// A notice that surfaces show, and for how long yet.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub(crate) notice: Notice,
    /// Milliseconds until it is over.
    pub(crate) left: u64,
}

/// The screen of a notice on a station whose attached surfaces have the grids `grids`.
pub(crate) fn screen(notice: &Notice, grids: &[Grid]) -> Screen {
    let longest = (notice.groups.iter())
        .map(|group| group.chars().count())
        .max()
        .unwrap_or(0);
    let rows = notice.groups.len() + 1;
    let fits =
        |grid: &Grid| usize::from(grid.rows()) >= rows && usize::from(grid.columns()) >= longest;
    let placement = |key: String, order: usize, label: String, icon: Option<Icon>| Placement {
        key: key.parse().expect("a valid key"),
        order: order as i32,
        label,
        icon,
        target: None,
        gestures: Default::default(),
    };
    let words = placement("words".into(), 0, notice.words.clone(), None);
    let key = "notice".parse().expect("a valid key");
    if grids.is_empty() || !grids.iter().all(fits) {
        let groups = (notice.groups.iter().enumerate())
            .map(|(g, group)| placement(format!("group-{g}"), g + 1, group.clone(), None));
        return Screen::new(key, notice.name.clone(), [words].into_iter().chain(groups))
            .expect("the keys of a notice are distinct");
    }
    let mut placements = Vec::from([words]);
    // Where each placement is, by row and by column from the first column of the groups.
    let mut at = Vec::from([(0, 0)]);
    for (g, group) in notice.groups.iter().enumerate() {
        for (c, character) in group.chars().enumerate() {
            let order = placements.len();
            placements.push(placement(
                format!("character-{g}-{c}"),
                order,
                String::new(),
                Some(Icon::Character(character)),
            ));
            at.push((g + 1, c));
        }
    }
    let mut variants: Vec<Variant> = Vec::new();
    for grid in grids {
        if variants.iter().any(|variant| variant.grid == *grid) {
            continue;
        }
        // The groups stand in the middle of the rows, with the words above their first character.
        let offset = (usize::from(grid.columns()) - longest) / 2;
        let positions = (placements.iter().zip(&at))
            .map(|(placement, &(row, column))| {
                let position = Position {
                    row: row as u8,
                    column: (offset + column) as u8,
                };
                (placement.key.clone(), position)
            })
            .collect();
        variants.push(Variant {
            grid: *grid,
            positions,
        });
    }
    Screen::new(key, notice.name.clone(), placements)
        .expect("the keys of a notice are distinct")
        .with_layout(Layout::Fixed(variants))
}
