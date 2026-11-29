//! Portability check 3 of ADR 0002.
//!
//! A domain type, the layout function and the tile renderer in one `no_std`
//! crate that uses `alloc` only, built for the two Embedded targets. The
//! renderer uses the shaping and rasterising libraries of the Rust prototype
//! (`rustybuzz`, `ab_glyph`), because the question is whether that stack
//! builds without `std`.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod domain;
pub mod layout;
pub mod render;
