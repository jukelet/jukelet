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

/// What kind of thing an item is (`docs/domain-model.md`, section 2). Behaviours are set by item type (ADR 0010,
/// rungs 3 and 5), so that "entering an album plays it" needs no setting on every album.
///
/// Sources do not say yet what type their items are; until they do, an item has no type and the rungs of item
/// types do not apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemType {
    Artist,
    Album,
    Track,
    Playlist,
    Podcast,
    Episode,
    Station,
    File,
    Folder,
    Collection,
    Series,
}

impl ItemType {
    /// Every type, in the order of the domain model.
    pub const ALL: [ItemType; 11] = [
        ItemType::Artist,
        ItemType::Album,
        ItemType::Track,
        ItemType::Playlist,
        ItemType::Podcast,
        ItemType::Episode,
        ItemType::Station,
        ItemType::File,
        ItemType::Folder,
        ItemType::Collection,
        ItemType::Series,
    ];

    /// The type as configuration writes it: `album`, `podcast`.
    pub fn as_str(self) -> &'static str {
        match self {
            ItemType::Artist => "artist",
            ItemType::Album => "album",
            ItemType::Track => "track",
            ItemType::Playlist => "playlist",
            ItemType::Podcast => "podcast",
            ItemType::Episode => "episode",
            ItemType::Station => "station",
            ItemType::File => "file",
            ItemType::Folder => "folder",
            ItemType::Collection => "collection",
            ItemType::Series => "series",
        }
    }
}

impl core::str::FromStr for ItemType {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        (ItemType::ALL.into_iter())
            .find(|kind| kind.as_str() == text)
            .ok_or(())
    }
}

impl core::fmt::Display for ItemType {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}
