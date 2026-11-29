//! Types of the Jukelet application API.
//!
//! Commands, queries, events and errors; the source for OpenAPI, AsyncAPI and JSON Schema (ADR 0007).
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

use jukelet_domain as _;
