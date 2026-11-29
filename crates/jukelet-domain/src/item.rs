//! Items: anything that can be shown or played (`docs/domain-model.md`, section 2).

use crate::id::ItemId;
use crate::playback::Form;
use alloc::string::String;
use alloc::vec::Vec;

/// An album, a track, a station, a file, an episode: one thing a source offers.
///
/// For now an item is what playing it needs. Its type, artwork, children, content policy and its binding to
/// source references, which lets it keep its identifier when a source renumbers it, are added as they are used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub title: String,
    /// The playable forms the source offers, in the source's order of preference (ADR 0015).
    pub forms: Vec<Form>,
}
