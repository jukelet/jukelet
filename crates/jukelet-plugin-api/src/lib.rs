//! The Jukelet plugin contract.
//!
//! The contract in WIT and the Rust traits that linked plugins implement (ADR 0004).
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

use jukelet_api as _;
