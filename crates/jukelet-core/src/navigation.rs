//! Navigation and screens: which page of which screen each surface shows (ADR 0011), and the tiles for it.
//!
//! For now every surface shows the home screen and has its own page. Stations, which share navigation between
//! their surfaces, and the navigation stack arrive with profiles and with screens that lead to other screens.

use crate::playback::Playback;
use crate::{Effect, Event, Output, SurfaceId};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use jukelet_domain::id::ItemId;
use jukelet_domain::layout::{Cell, Direction, Grid, Turn};
use jukelet_domain::screen::Screen;
use jukelet_domain::tile::{Icon, Live, Tile};

#[derive(Debug, Clone)]
pub(crate) struct Navigation {
    home: Screen,
    surfaces: BTreeMap<SurfaceId, Shown>,
}

/// What an attached surface shows.
#[derive(Debug, Clone)]
struct Shown {
    grid: Grid,
    page: usize,
    /// The key whose last press was refused. The mark stays until the next press on the surface; it will fade
    /// by itself once the core has timers.
    refused: Option<usize>,
    /// What the surface was last sent, so that it is sent tiles only when something changes: the page, the
    /// number of pages, and the tiles. The number of pages can change while the tiles stay.
    sent: Option<(usize, usize, Vec<Tile>)>,
}

/// What a press on a surface turned out to be.
pub(crate) enum Pressed {
    /// Navigation dealt with it; these are the events.
    Handled(Vec<Output>),
    /// The key shows this item.
    Item(ItemId),
}

impl Navigation {
    pub(crate) fn new(home: Screen) -> Self {
        Self {
            home,
            surfaces: BTreeMap::new(),
        }
    }

    /// The home screen changed. A surface stays on the page it shows, or goes to the last one the screen now
    /// has, which is an event as a turned page is. What a key meant when a press on it was refused may be
    /// something else now, so the mark goes.
    pub(crate) fn set_home(&mut self, home: Screen) -> Vec<Output> {
        self.home = home;
        let mut events = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            let page = self.home.page(shown.grid, shown.page).number;
            if page != shown.page {
                shown.page = page;
                events.push(Output::Event(Event::PageTurned { surface, page }));
            }
            shown.refused = None;
        }
        events
    }

    /// A surface that attaches, also one that attaches again with another grid, starts on the first page.
    pub(crate) fn attach(&mut self, surface: SurfaceId, grid: Grid) -> Vec<Output> {
        self.surfaces.insert(
            surface,
            Shown {
                grid,
                page: 0,
                refused: None,
                sent: None,
            },
        );
        vec![Output::Event(Event::SurfaceAttached { surface })]
    }

    pub(crate) fn detach(&mut self, surface: SurfaceId) -> Vec<Output> {
        match self.surfaces.remove(&surface) {
            Some(_) => vec![Output::Event(Event::SurfaceDetached { surface })],
            None => Vec::new(),
        }
    }

    /// What a press means. A paging key that leads somewhere turns the page; a placement with an item asks for
    /// that item. A press on an empty key, on a key the grid does not have, on a placement without an item or
    /// on an unknown surface does nothing. Every press clears the mark of an earlier refusal.
    pub(crate) fn press(&mut self, surface: SurfaceId, key: usize) -> Pressed {
        let Some(shown) = self.surfaces.get_mut(&surface) else {
            return Pressed::Handled(Vec::new());
        };
        shown.refused = None;
        let current = self.home.page(shown.grid, shown.page);
        match current.cells.get(key) {
            Some(Cell::Turn(Turn { to: Some(to), .. })) => {
                shown.page = self.home.page(shown.grid, *to).number;
                Pressed::Handled(vec![Output::Event(Event::PageTurned {
                    surface,
                    page: shown.page,
                })])
            }
            Some(Cell::Entry(index)) => match self.home.placements()[*index].item {
                Some(item) => Pressed::Item(item),
                None => Pressed::Handled(Vec::new()),
            },
            _ => Pressed::Handled(Vec::new()),
        }
    }

    /// Marks the key as refused, as feedback on the surface that asked (invariant 5).
    pub(crate) fn refuse(&mut self, surface: SurfaceId, key: usize) {
        if let Some(shown) = self.surfaces.get_mut(&surface) {
            shown.refused = Some(key);
        }
    }

    /// Composes the tiles of every surface from the screens and from what is playing, and returns an effect
    /// for each surface whose tiles differ from what it was last sent.
    pub(crate) fn refresh(&mut self, playback: &Playback) -> Vec<Output> {
        let mut effects = Vec::new();
        for (&surface, shown) in &mut self.surfaces {
            let page = self.home.page(shown.grid, shown.page);
            let tiles: Vec<Tile> = page
                .cells
                .iter()
                .enumerate()
                .map(|(key, cell)| compose(&self.home, cell, shown.refused == Some(key), playback))
                .collect();
            let now = (page.number, page.count, tiles);
            if shown.sent.as_ref() != Some(&now) {
                let tiles = now.2.clone();
                shown.sent = Some(now);
                effects.push(Output::Effect(Effect::ShowTiles {
                    surface,
                    page: page.number,
                    pages: page.count,
                    tiles,
                }));
            }
        }
        effects
    }
}

/// The tile composer: what a cell of a resolved page looks like now.
fn compose(screen: &Screen, cell: &Cell, refused: bool, playback: &Playback) -> Tile {
    match cell {
        Cell::Empty => Tile::default(),
        Cell::Entry(index) => {
            let placement = &screen.placements()[*index];
            let live = match placement.item {
                _ if refused => Live::Refused,
                Some(item) => playback.live(item),
                None => Live::Idle,
            };
            // A placement without a label of its own is named after its item.
            let label = match (placement.label.is_empty(), placement.item) {
                (true, Some(item)) => playback.title(item).unwrap_or_default().into(),
                _ => placement.label.clone(),
            };
            Tile {
                icon: placement.icon.clone(),
                label,
                live,
            }
        }
        // A paging key that leads nowhere keeps its place and stays dark.
        Cell::Turn(Turn { to: None, .. }) => Tile::default(),
        Cell::Turn(Turn { direction, .. }) => Tile {
            icon: Some(Icon::Emoji(String::from(match direction {
                Direction::Previous => "◀",
                Direction::Next => "▶",
            }))),
            ..Tile::default()
        },
    }
}
