//! Navigation and screens: which page of which screen each surface shows (ADR 0011), and the tiles for it.
//!
//! For now every surface shows the home screen and has its own page. Stations, which share navigation between
//! their surfaces, and the navigation stack arrive with profiles and with screens that lead to other screens.

use crate::{Effect, Event, Output, SurfaceId};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::ItemId;
use jukelet_domain::layout::{Cell, Direction, Grid, Page, Turn};
use jukelet_domain::screen::Screen;
use jukelet_domain::tile::{Icon, Tile};

#[derive(Debug, Clone)]
pub(crate) struct Navigation {
    home: Screen,
    surfaces: BTreeMap<SurfaceId, Shown>,
}

/// What a press on a surface turned out to be.
pub(crate) enum Pressed {
    /// Navigation dealt with it; these are the outputs.
    Handled(Vec<Output>),
    /// The key shows this item.
    Item(ItemId),
}

/// What an attached surface shows.
#[derive(Debug, Clone, Copy)]
struct Shown {
    grid: Grid,
    page: usize,
}

impl Navigation {
    pub(crate) fn new(home: Screen) -> Self {
        Self {
            home,
            surfaces: BTreeMap::new(),
        }
    }

    /// A surface that attaches, also one that attaches again with another grid, starts on the first page.
    pub(crate) fn attach(&mut self, surface: SurfaceId, grid: Grid) -> Vec<Output> {
        self.surfaces.insert(surface, Shown { grid, page: 0 });
        vec![
            Output::Event(Event::SurfaceAttached { surface }),
            self.show(surface, &self.home.page(grid, 0)),
        ]
    }

    pub(crate) fn detach(&mut self, surface: SurfaceId) -> Vec<Output> {
        match self.surfaces.remove(&surface) {
            Some(_) => vec![Output::Event(Event::SurfaceDetached { surface })],
            None => Vec::new(),
        }
    }

    /// What a press means. A paging key that leads somewhere turns the page; a placement with an item asks for
    /// that item. A press on an empty key, on a key the grid does not have, on a placement without an item or
    /// on an unknown surface does nothing.
    pub(crate) fn press(&mut self, surface: SurfaceId, key: usize) -> Pressed {
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Pressed::Handled(Vec::new());
        };
        let current = self.home.page(shown.grid, shown.page);
        match current.cells.get(key) {
            Some(Cell::Turn(Turn { to: Some(to), .. })) => {
                let page = self.home.page(shown.grid, *to);
                shown.page = page.number;
                Pressed::Handled(vec![
                    Output::Event(Event::PageTurned {
                        surface,
                        page: page.number,
                    }),
                    self.show(surface, &page),
                ])
            }
            Some(Cell::Entry(index)) => match self.home.placements()[*index].item {
                Some(item) => Pressed::Item(item),
                None => Pressed::Handled(Vec::new()),
            },
            _ => Pressed::Handled(Vec::new()),
        }
    }

    fn show(&self, surface: SurfaceId, page: &Page) -> Output {
        let tiles = page.cells.iter().map(|cell| self.tile(cell)).collect();
        Output::Effect(Effect::ShowTiles { surface, tiles })
    }

    /// The tile composer: what a cell of a resolved page looks like.
    fn tile(&self, cell: &Cell) -> Tile {
        match cell {
            Cell::Empty => Tile::default(),
            Cell::Entry(index) => {
                let placement = &self.home.placements()[*index];
                Tile {
                    icon: placement.icon.clone(),
                    label: placement.label.clone(),
                }
            }
            // A paging key that leads nowhere keeps its place and stays dark.
            Cell::Turn(Turn { to: None, .. }) => Tile::default(),
            Cell::Turn(Turn { direction, .. }) => Tile {
                icon: Some(Icon::Emoji(String::from(match direction {
                    Direction::Previous => "◀",
                    Direction::Next => "▶",
                }))),
                label: String::new(),
            },
        }
    }
}
