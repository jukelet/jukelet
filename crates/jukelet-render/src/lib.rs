//! Jukelet tile renderer.
//!
//! Turns a tile description into pixels (ADR 0022): [`render`] takes a [`Tile`](jukelet_domain::tile::Tile), the
//! [`Picture`] of its icon if it has one and the host has it, a [`Profile`], a [`Theme`] and a [`FontSet`], and
//! returns an [`Image`]. Text is shaped and rasterised without hinting by the fonts it is given and by nothing from
//! the machine, so the same input gives the same pixels on every host. Pictures come decoded: reading and decoding
//! files is the host's; decoding them is this crate's, with the feature `decode` (ADR 0022).
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;
#[cfg(feature = "decode")]
extern crate std;

#[cfg(feature = "decode")]
mod decode;
mod font;
mod image;
mod picture;
mod text;
mod tile;

#[cfg(feature = "decode")]
pub use decode::{DecodeError, Limits, decode};
pub use font::{FontError, FontSet};
pub use image::{Image, Rgb};
pub use picture::Picture;
pub use tile::{LARGEST_TILE, Profile, RenderError, Theme, icon_side, render};
