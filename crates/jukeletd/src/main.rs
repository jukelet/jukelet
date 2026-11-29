//! The Jukelet daemon.
//!
//! It does not start a node yet: the host it will run is built during milestone M0 (`docs/roadmap.md`).

use jukelet_api as _;
use jukelet_host as _;

fn main() {
    println!("jukeletd {}", env!("CARGO_PKG_VERSION"));
}
