//! The tile description: what a key shows, as plain data (ADR 0022).
//!
//! The core computes a description for each position, the renderer turns it into pixels, and the WebUI reads the
//! same description for the accessible name of the key. A description is never stored.
//!
//! This is its first part: an icon and a label. Background images, badges, overlays and theme tokens are added
//! as the features that need them are built.

use alloc::string::String;

/// What one key shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Tile {
    pub icon: Option<Icon>,
    /// The text under the icon, or the whole tile if there is no icon. Empty for none.
    pub label: String,
}

/// The picture on a tile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Icon {
    /// One emoji, which may be a sequence of several code points.
    Emoji(String),
}
