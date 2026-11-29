//! Identifiers (ADR 0020).
//!
//! There are three kinds, by who creates the thing: configuration keys, written by people; item identifiers,
//! derived by any node from what a source reports; and record identifiers, created by the node that records
//! something. This module has the first two; record identifiers arrive with the first records.

mod item;
mod key;
mod text;

pub use item::{ItemId, ParseItemIdError};
pub use key::{ConfigKey, ParseKeyError, Slug};
