//! The history of what each profile listened to (ADR 0017), which the core records in the journals
//! `history/<profile>`: how the node reads it.

pub(crate) mod read;
pub(crate) mod trim;
