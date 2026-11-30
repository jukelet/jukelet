//! Screens and placements (ADR 0011).
//!
//! A screen has content and a layout. This module has the library screen, whose content is a list of
//! placements, with the automatic layout; dynamic screens, fixed layout variants and templates are added to it
//! as they are built.

use crate::id::{ConfigKey, ItemId, Slug};
use crate::layout::{self, Grid, Page};
use crate::tile::Icon;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// One entry of a library screen: what is shown at a key and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The placement's own key within its screen, so that statistics and undo can refer to a tile even when two
    /// tiles of one screen show the same item (ADR 0020).
    pub key: Slug,
    /// Where the placement comes in the screen's manual order; lower is earlier. Placements with the same
    /// order are sorted by key. A number instead of a list position lets a higher configuration layer move one
    /// placement without restating the others (ADR 0005).
    pub order: i32,
    pub label: String,
    pub icon: Option<Icon>,
    /// The item the placement shows, if it shows one and is not a bare action.
    pub item: Option<ItemId>,
}

/// A library screen: placements in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    key: ConfigKey,
    name: String,
    placements: Vec<Placement>,
}

impl Screen {
    /// A screen with the given placements, which are put in the screen's order. Two placements with the same
    /// key are refused.
    pub fn new(
        key: ConfigKey,
        name: impl Into<String>,
        placements: impl IntoIterator<Item = Placement>,
    ) -> Result<Self, DuplicatePlacement> {
        let mut placements: Vec<Placement> = placements.into_iter().collect();
        placements.sort_by(|a, b| (a.order, &a.key).cmp(&(b.order, &b.key)));
        // Equal keys are next to each other only if their order is equal too, so look at all of them.
        let mut keys: Vec<&Slug> = placements.iter().map(|placement| &placement.key).collect();
        keys.sort();
        if let Some(pair) = keys.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(DuplicatePlacement {
                screen: key,
                placement: pair[0].clone(),
            });
        }
        Ok(Self {
            key,
            name: name.into(),
            placements,
        })
    }

    pub fn key(&self) -> &ConfigKey {
        &self.key
    }

    /// The name shown to people; the key never is (ADR 0020).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The placements in the screen's order.
    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    /// Resolves one page of the screen for a key grid. An entry of the page is an index into
    /// [`placements`](Self::placements).
    pub fn page(&self, grid: Grid, page: usize) -> Page {
        layout::automatic(self.placements.len(), grid, page)
    }
}

/// Two placements of one screen have the same key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicatePlacement {
    pub screen: ConfigKey,
    pub placement: Slug,
}

impl fmt::Display for DuplicatePlacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "screen '{}' has two placements with the key '{}'",
            self.screen, self.placement
        )
    }
}

impl core::error::Error for DuplicatePlacement {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Cell;
    use alloc::string::ToString;
    use alloc::vec;

    fn placement(key: &str, order: i32) -> Placement {
        Placement {
            key: key.parse().unwrap(),
            order,
            label: key.to_string(),
            icon: None,
            item: None,
        }
    }

    fn screen(placements: Vec<Placement>) -> Result<Screen, DuplicatePlacement> {
        Screen::new("stories".parse().unwrap(), "Stories", placements)
    }

    fn keys(screen: &Screen) -> Vec<&str> {
        screen
            .placements()
            .iter()
            .map(|placement| placement.key.as_str())
            .collect()
    }

    #[test]
    fn placements_follow_their_order_not_the_order_they_were_given_in() {
        let screen = screen(vec![
            placement("lullabies", 30),
            placement("fireman-sam", 10),
            placement("bookworm", 20),
        ])
        .unwrap();
        assert_eq!(keys(&screen), ["fireman-sam", "bookworm", "lullabies"]);
        assert_eq!(screen.name(), "Stories");
        assert_eq!(screen.key().to_string(), "stories");
    }

    #[test]
    fn equal_orders_are_sorted_by_key() {
        let screen = screen(vec![
            placement("b", 0),
            placement("c", -5),
            placement("a", 0),
        ])
        .unwrap();
        assert_eq!(keys(&screen), ["c", "a", "b"]);
    }

    #[test]
    fn a_placement_key_is_unique_in_its_screen() {
        let error = screen(vec![
            placement("monk", 10),
            placement("beatles", 20),
            placement("monk", 30),
        ])
        .unwrap_err();
        assert_eq!(error.placement.as_str(), "monk");
        assert_eq!(
            error.to_string(),
            "screen 'stories' has two placements with the key 'monk'"
        );
    }

    #[test]
    fn two_placements_may_show_the_same_item() {
        let item = ItemId::derive(&"radio".parse().unwrap(), "trojka");
        let twice = ["morning", "evening"].map(|key| Placement {
            item: Some(item),
            ..placement(key, 0)
        });
        assert!(screen(twice.to_vec()).is_ok());
    }

    #[test]
    fn a_page_refers_to_placements_in_screen_order() {
        let screen = screen(
            (0..7)
                .map(|n| placement(&alloc::format!("p{n}"), 70 - n * 10))
                .collect(),
        )
        .unwrap();
        // 7 placements on 2 × 3 keys: four per page and two paging keys.
        let second = screen.page(Grid::new(2, 3).unwrap(), 1);
        assert_eq!(second.count, 2);
        let shown: Vec<&str> = second
            .cells
            .iter()
            .filter_map(|cell| match cell {
                Cell::Entry(index) => Some(screen.placements()[*index].key.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(shown, ["p2", "p1", "p0"]);
    }
}
