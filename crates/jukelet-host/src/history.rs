//! The history of what each profile listened to (ADR 0017), which the core records in the journals
//! `history/<profile>`: how the node reads it, and makes totals of it.

pub mod fold;
pub(crate) mod read;
#[cfg(feature = "native")]
pub mod redo;
pub(crate) mod trim;

/// The collection of the replacements of automatic snapshots that deletions owe (NF-PRIV-1). A deletion that a person
/// asked for puts a record here in its batch, under a key of its own, such as the deletion's record identifier; the
/// program that keeps the snapshots replaces those taken before with one taken after, and then deletes the record. So
/// a replacement owed when the program stopped is made when it runs again. It is here, where every host has it, as the
/// node writes it wherever it runs; the program that keeps the snapshots reads it as [`crate::storage::SNAPSHOTS_OWED`].
pub const SNAPSHOTS_OWED: &str = "snapshots-owed";

/// What a part of a deletion of history that erases something owes, in the batch of its erasures: a purge of the
/// database (ADR 0040), and a replacement of the snapshots ([`SNAPSHOTS_OWED`]) under `key`, a key of its own.
pub(crate) fn owed(key: String) -> [jukelet_core::storage::Write; 2] {
    [
        jukelet_core::storage::Write::Put {
            collection: trim::PURGE_OWED.into(),
            key: trim::PURGE_KEY.into(),
            value: Vec::new(),
        },
        jukelet_core::storage::Write::Put {
            collection: SNAPSHOTS_OWED.into(),
            key,
            value: Vec::new(),
        },
    ]
}
