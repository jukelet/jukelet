//! Jukelet host for Linux, macOS and Windows.
//!
//! Executes the effects that the core returns: runtime, HTTP and WebSocket server, storage, plugin hosting, file
//! server and stream proxy (ADR 0003). This is the only library crate that uses `std`.

use jukelet_api as _;
use jukelet_core as _;
use jukelet_domain as _;
use jukelet_plugin_api as _;
use jukelet_render as _;

pub mod audit;
pub mod cache;
pub mod caller;
pub mod clock;
pub mod config;
pub mod connectivity;
#[cfg(feature = "native")]
pub mod export;
pub mod history;
pub mod http;
pub mod identity;
#[cfg(feature = "native")]
pub mod mcp;
pub mod messages;
pub mod node;
pub mod permissions;
pub mod pictures;
#[cfg(feature = "native")]
mod proxy;

#[cfg(feature = "test-support")]
pub use http::reach_a_test_server;
#[cfg(feature = "native")]
pub mod server;
pub mod setup;
pub mod speech;
#[cfg(feature = "native")]
pub mod storage;
pub mod users;
pub mod watch;
