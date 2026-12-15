//! Types of the Jukelet application API (ADR 0007).
//!
//! There is one application API: commands, queries and a stream of events. The panel, the CLI, MCP and third
//! parties are its clients (A-3). This crate defines the operations and their JSON form; OpenAPI, AsyncAPI and
//! JSON Schema are generated from it, so that documentation, clients and the server cannot drift apart.
//!
//! - A **command** changes something: `POST /api/v1/commands/{name}` with the command as the body.
//! - A **query** reads: `GET /api/v1/queries/{name}` with the query's fields as parameters.
//! - The **stream** at `/api/v1/stream` carries events to subscribed clients ([`stream`]).
//! - Every operation can fail with an [`error::Error`].
//! - Every operation says who may call it ([`Permission`]); a browser signs in with a [`session`].
//!
//! Field and variant names are in kebab case, as in configuration documents.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

pub mod account;
pub mod audit;
pub mod behaviour;
pub mod collection;
pub mod config;
pub mod confirmation;
pub mod document;
pub mod error;
pub mod favourite;
pub mod history;
pub mod item;
pub mod node;
pub mod permission;
pub mod playback;
pub mod profile;
pub mod rule;
pub mod rules;
pub mod screen;
pub mod search;
pub mod series;
pub mod session;
pub mod setup;
pub mod station;
pub mod stream;
pub mod surface;
pub mod tile;
pub mod token;
pub mod tree;
pub mod user;

pub use permission::{ByToken, Permission};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Whether an operation changes something or only reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Command,
    Query,
}

/// One operation of the API: its input is the implementing type.
///
/// The name is the stable identifier of the operation (`surface.press`); it appears in the path, in the CLI and
/// in MCP tool names, and changing it is a new major version of the API.
pub trait Operation: Serialize + DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    const KIND: Kind;
    /// Who may call the operation. The node refuses every other caller: one who has not signed in as not signed in,
    /// any other as not permitted.
    const PERMISSION: Permission;
    /// What a call made with a token may do with the operation (ADR 0023): every operation says it, so that none is
    /// open to tokens because nobody thought of them.
    const BY_TOKEN: ByToken;
    /// What a successful call returns.
    type Output: Serialize + DeserializeOwned + JsonSchema;
}

/// The major version in the path, `/api/v1`. Within it changes are additive.
pub const VERSION: u32 = 1;
