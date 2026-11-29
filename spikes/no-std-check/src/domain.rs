//! A domain type: what a tile shows, independent of any surface.

use alloc::string::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Unavailable,
    LimitReached,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileDescription {
    pub label: String,
    pub background: Rgb,
    pub foreground: Rgb,
    pub badge: Option<Badge>,
}
