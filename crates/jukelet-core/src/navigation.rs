//! Navigation and screens: which page of which screen each surface shows (ADR 0011), and the tiles for it.
//!
//! For now every surface shows the home screen and has its own page. Stations, which share navigation between
//! their surfaces, and the navigation stack arrive with profiles and with screens that lead to other screens.

use crate::{Effect, Event, Output, SurfaceId};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::layout::{Cell, Direction, Grid, Page, Turn};
use jukelet_domain::screen::Screen;
use jukelet_domain::tile::{Icon, Tile};

#[derive(Debug, Clone)]
pub(crate) struct Navigation {
    home: Screen,
    surfaces: BTreeMap<SurfaceId, Shown>,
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

    /// A press on a paging key that leads somewhere turns the page. A press on a placement does nothing yet,
    /// and a press on an empty key, on a key the grid does not have or on an unknown surface never does.
    pub(crate) fn press(&mut self, surface: SurfaceId, key: usize) -> Vec<Output> {
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Vec::new();
        };
        let current = self.home.page(shown.grid, shown.page);
        let Some(Cell::Turn(Turn { to: Some(to), .. })) = current.cells.get(key) else {
            return Vec::new();
        };
        let page = self.home.page(shown.grid, *to);
        shown.page = page.number;
        vec![
            Output::Event(Event::PageTurned {
                surface,
                page: page.number,
            }),
            self.show(surface, &page),
        ]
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
