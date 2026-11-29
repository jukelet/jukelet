//! Jukelet application core.
//!
//! The core is a state machine without I/O (ADR 0003). [`Core::step`] takes one [`Input`], a command or an
//! event, and returns [`Output`]s: domain events for the bus and effects for the host to execute. The host
//! feeds the results of effects back as further inputs, so the loop never waits for a device or a service.
//!
//! The core holds no clock and starts nothing by itself: what it does follows from its inputs alone, and the
//! same inputs always give the same outputs. Tests, simulators and replay rely on that.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

mod navigation;

use alloc::vec::Vec;
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::Screen;
use jukelet_domain::tile::Tile;
use navigation::Navigation;

/// A control surface attached to the node. The host gives each attached surface a handle and uses it in every
/// input about that surface; the core treats it as opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceId(pub u32);

/// What the core is told: a command to carry out or an event that happened outside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A surface with this key grid is ready to show tiles.
    SurfaceAttached { surface: SurfaceId, grid: Grid },
    /// The surface is gone, for example unplugged.
    SurfaceDetached { surface: SurfaceId },
    /// A key was pressed and released. Keys are counted along the rows from the top left, as in
    /// [`Grid::position`].
    KeyPressed { surface: SurfaceId, key: usize },
}

/// What the core answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// Something happened; published on the event bus (A-2).
    Event(Event),
    /// A request to the host.
    Effect(Effect),
}

/// A fact about the node, in the past tense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SurfaceAttached {
        surface: SurfaceId,
    },
    SurfaceDetached {
        surface: SurfaceId,
    },
    /// The surface now shows this page of its screen, counting from 0.
    PageTurned {
        surface: SurfaceId,
        page: usize,
    },
}

/// A side effect for the host to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Render these tiles and send them to the surface: one per key, along the rows from the top left.
    ShowTiles {
        surface: SurfaceId,
        tiles: Vec<Tile>,
    },
}

/// The application core of one node.
#[derive(Debug, Clone)]
pub struct Core {
    navigation: Navigation,
}

impl Core {
    /// A core whose surfaces show `home`.
    pub fn new(home: Screen) -> Self {
        Self {
            navigation: Navigation::new(home),
        }
    }

    /// Takes one input and returns what follows from it, in order.
    pub fn step(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::SurfaceAttached { surface, grid } => self.navigation.attach(surface, grid),
            Input::SurfaceDetached { surface } => self.navigation.detach(surface),
            Input::KeyPressed { surface, key } => self.navigation.press(surface, key),
        }
    }
}
