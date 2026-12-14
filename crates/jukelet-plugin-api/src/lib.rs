//! The Jukelet plugin contract (ADR 0004).
//!
//! The contract is the WIT package in `wit/plugin.wit`. This crate is its Rust form for **linked** plugins: one
//! module per WIT interface, with a trait for the interface's functions and plain types for its records, enums
//! and variants. The traits are written by hand and a test compares them with the WIT, name by name, in both
//! directions (ADR 0027).
//!
//! A plugin implements the traits of the extension points it provides: [`source::Source`],
//! [`output::Output`], [`surface::Surface`]; a source that offers a category tree also
//! [`tree_provider::TreeProvider`], which it hands over with [`source::Source::tree`]. It reports what happens on its
//! devices through [`host_events::HostEvents`], which the host hands to a linked plugin when it creates it. An
//! integration implements [`integration::Integration`] and asks the node through [`host_api::HostApi`], which the
//! host hands it likewise (contract 0.17).
//!
//! Calls into a plugin are short: they start work and return, and progress comes back as events, because the
//! core never waits for a plugin (ADR 0003).
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

/// The application API's types and the names of its operations (ADR 0007), for an integration, which speaks the API
/// (contract 0.17), and for its tests.
pub use jukelet_api as api;

pub mod host_api;
pub mod host_events;
pub mod integration;
pub mod log;
pub mod naming;
pub mod output;
pub mod settings;
pub mod sign_in;
pub mod source;
pub mod surface;
pub mod tree_provider;
pub mod types;

/// The version of the contract, as in the `package` line of the WIT.
pub const VERSION: &str = "0.18.0";

/// The contract itself, for hosts and tools that need the text.
pub const WIT: &str = include_str!("../wit/plugin.wit");
