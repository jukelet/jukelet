//! Identifiers (ADR 0020).
//!
//! There are three kinds, by who creates the thing: configuration keys, written by people; item identifiers,
//! derived by any node from what a source reports; and record identifiers, created by the node that records
//! something, which carry the identifier of that node.

mod digits;
mod item;
mod key;
mod record;
#[cfg(feature = "schema")]
mod schema;
mod text;

pub use item::{ItemId, ParseItemIdError};
pub use key::{ConfigKey, ParseKeyError, Slug};
pub use record::{NodeId, ParseRecordIdError, RecordId, RecordKind};
#[cfg(feature = "schema")]
pub use schema::{CONFIG_KEY_PATTERN, ITEM_ID_PATTERN, SLUG_PATTERN};
