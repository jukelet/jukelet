//! Jukelet application core.
//!
//! Command and query handlers, the event bus, session and navigation state machines and service orchestration.
//! The core is driven by one loop that takes an input and returns domain events and effects; a host executes the
//! effects and feeds the results back as inputs.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

use jukelet_domain as _;
