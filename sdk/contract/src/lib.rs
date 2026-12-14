//! The Jukelet plugin SDK.
//!
//! For now it holds the **contract suites** (NF-TEST-1, F-PLG-6): one per extension point, in [`source`],
//! [`tree`], [`output`], [`surface`] and [`integration`]. A suite takes a plugin through the contract and panics, as
//! a test does, at the first thing the plugin gets wrong. Every plugin of a kind passes the same suite, a simulator
//! and a real one alike, which is what lets the core treat them the same.
//!
//! A suite checks what the WIT cannot say: that identifiers are stable, that pages do not overlap, that an
//! unknown device is reported as gone, that transport reports name their request, that an integration asks only
//! for operations the API has.
//!
//! [`settings`] holds the tests of the JSON Schema a plugin declares for its settings against the type it reads them
//! into.
//!
//! [`Recorder`] is the host's side for such tests: a [`HostEvents`] that remembers what a plugin reported.
//! [`integration::Asking`] is an integration's: a [`HostApi`](jukelet_plugin_api::host_api::HostApi) that numbers and
//! keeps what the integration asked.

pub mod integration;
pub mod output;
pub mod settings;
pub mod source;
pub mod surface;
pub mod tree;

use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{Foreign, NowPlaying, Position, Transport};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Something a plugin reported to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reported {
    DevicesChanged,
    KeyDown {
        device: String,
        row: u8,
        column: u8,
    },
    KeyUp {
        device: String,
        row: u8,
        column: u8,
    },
    TransportChanged {
        device: String,
        play: u64,
        state: Transport,
    },
    PositionChanged {
        device: String,
        play: u64,
        position: Position,
    },
    MetadataChanged {
        device: String,
        play: u64,
        metadata: NowPlaying,
    },
    VolumeChanged {
        device: String,
        percent: u8,
    },
    /// What the device plays that the host did not start (contract 0.12).
    ForeignChanged {
        device: String,
        playing: Option<Foreign>,
    },
}

/// A host that only listens. Clones share one list, so a test keeps one and gives the other to the plugin, also on
/// another thread, as a host may call a plugin there (ADR 0042).
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    reported: Arc<Mutex<Vec<Reported>>>,
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// What was reported since the last call, in order.
    pub fn take(&self) -> Vec<Reported> {
        std::mem::take(&mut *self.reported())
    }

    /// The list. A panic of a test or a plugin while it held the lock leaves nothing half done: each change is one
    /// push or one take.
    fn reported(&self) -> MutexGuard<'_, Vec<Reported>> {
        self.reported.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HostEvents for Recorder {
    fn devices_changed(&mut self) {
        self.reported().push(Reported::DevicesChanged);
    }

    fn key_down(&mut self, device: String, row: u8, column: u8) {
        self.reported().push(Reported::KeyDown {
            device,
            row,
            column,
        });
    }

    fn key_up(&mut self, device: String, row: u8, column: u8) {
        self.reported().push(Reported::KeyUp {
            device,
            row,
            column,
        });
    }

    fn transport_changed(&mut self, device: String, play: u64, state: Transport) {
        self.reported().push(Reported::TransportChanged {
            device,
            play,
            state,
        });
    }

    fn position_changed(&mut self, device: String, play: u64, position: Position) {
        self.reported().push(Reported::PositionChanged {
            device,
            play,
            position,
        });
    }

    fn metadata_changed(&mut self, device: String, play: u64, metadata: NowPlaying) {
        self.reported().push(Reported::MetadataChanged {
            device,
            play,
            metadata,
        });
    }

    fn volume_changed(&mut self, device: String, percent: u8) {
        self.reported()
            .push(Reported::VolumeChanged { device, percent });
    }

    fn foreign_changed(&mut self, device: String, playing: Option<Foreign>) {
        self.reported()
            .push(Reported::ForeignChanged { device, playing });
    }
}

/// A device identifier that no plugin has; suites use it to ask about a device that is gone.
pub(crate) const NO_SUCH_DEVICE: &str = "jukelet-sdk:no-such-device";

/// Whether a text is a word of an encoding or of what an output accepts: ASCII letters in lower case, digits and
/// hyphens, not starting with a hyphen, as the node reads them.
pub(crate) fn is_word(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .chars()
            .all(|character| matches!(character, 'a'..='z' | '0'..='9' | '-'))
}
