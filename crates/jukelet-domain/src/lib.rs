//! Jukelet domain.
//!
//! Entities, value types, identifiers and pure functions: cascade resolution, layout resolution, rule evaluation,
//! playback resolution, series derivation and merge rules.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

pub mod id;
pub mod item;
pub mod layout;
pub mod playback;
pub mod screen;
pub mod tile;
pub mod tree;
