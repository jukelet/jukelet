//! Placeholder for the ESP32 host, which is built after 1.0 (ADR 0019).
//!
//! Until then this crate exists for the portability check (OSS-4): it depends on every portable crate, so
//! building it for `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf` builds all of them together, as
//! a firmware would.

#![no_std]

extern crate alloc;

use jukelet_api as _;
use jukelet_core as _;
use jukelet_domain as _;
use jukelet_plugin_api as _;
use jukelet_render as _;
