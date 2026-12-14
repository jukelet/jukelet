//! Jukelet simulators (NF-TEST-1, NF-DEV-1): a source, an output, a control surface and an integration that need no
//! device, no account and no network.
//!
//! Each is a plugin that implements the real contract and passes the contract suite of its kind, so what works
//! against a simulator is held to the same rules as what works against a speaker or a Stream Deck. Tests script
//! them, and demo mode runs on them.
//!
//! This is their first cut. The source has accounts whose sign-in runs out (F-SRC-9). The test strategy also asks for
//! latency, errors and rate limits in the source, stalls and dropped events in the output, and dials, long presses
//! and card readers on the surface; each is added with the scenario that needs it. A takeover of an output by someone else exists, as
//! the output suite needs it, and so do groups of the output's devices (contract 0.16). The integration's service is the
//! test, which says what it asks for (contract 0.17).
//!
//! Beside them, [`Faulty`] wraps any plugin so that a call a test names panics or stalls, for the tests of how a host
//! contains a plugin that fails (F-PLG-4).

mod faulty;
mod integration;
mod output;
pub mod settings;
mod source;
mod surface;

pub use faulty::{Fault, Faults, Faulty};
pub use integration::SimulatedIntegration;
pub use output::{START_VOLUME, SimulatedOutput};
pub use source::{Accounts, Favourites, Node, SimulatedSource, Throttle};
pub use surface::VirtualSurface;
