//! The tile description: what a key shows, as plain data (ADR 0022).
//!
//! The core computes a description for each position, the renderer turns it into pixels, and the WebUI reads the
//! same description for the accessible name of the key. A description is never stored.
//!
//! So far it has an icon, a label and a live state. Background images, badges, progress and theme tokens are
//! added as the features that need them are built.

use alloc::string::String;

/// What one key shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Tile {
    pub icon: Option<Icon>,
    /// The text under the icon, or the whole tile if there is no icon. Empty for none.
    pub label: String,
    /// What is happening with the thing the tile stands for.
    pub live: Live,
}

/// The live state of a tile: feedback for a press and the mark of what is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Live {
    /// Nothing to show.
    #[default]
    Idle,
    /// The item was asked for and the output has not started it yet.
    Starting,
    Playing,
    Paused,
    /// The last press on this tile was refused.
    Refused,
}

/// The picture on a tile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Icon {
    /// One emoji, which may be a sequence of several code points.
    Emoji(String),
    /// A picture that the host reads (ADR 0022: one image service resolves every image reference), and the emoji
    /// to show instead while the picture cannot be had: before it has been read, or when it cannot be read at
    /// all. Without such an emoji a placeholder stands in.
    Picture {
        image: ImageRef,
        instead: Option<String>,
    },
}

/// Where a picture comes from. The core and the renderer carry the reference; the host reads what it names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImageRef {
    /// A picture file, by its path relative to the folder of the configuration, with `/` between folders.
    File(String),
}
