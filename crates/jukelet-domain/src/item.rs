//! Items: anything that can be shown or played (`docs/domain-model.md`, section 2).

use crate::id::ItemId;
use crate::playback::Form;
use alloc::string::String;
use alloc::vec::Vec;

/// An album, a track, a station, a file, an episode: one thing a source offers.
///
/// For now an item is what playing, opening and showing it needs, and its content policy. Its binding to source
/// references, which lets it keep its identifier when a source renumbers it, are added as they are used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub title: String,
    /// The playable forms the source offers, in the source's order of preference (ADR 0015).
    pub forms: Vec<Form>,
    /// What kind of item it is, if its source says.
    pub item_type: Option<ItemType>,
    /// Whether it has entries to list, as an album or a folder has.
    pub has_children: bool,
    /// Whether its source has a picture of it, as an album's cover or a station's logo: its tile shows it
    /// ([`ImageRef::Artwork`](crate::tile::ImageRef::Artwork)) where nothing else gives the tile an icon.
    pub artwork: bool,
    /// What its source asks of how it is played (ADR 0021): the household's own items ask nothing.
    pub policy: Policy,
    /// The containers its source keeps it in, the nearest first, as the folders above a file are; empty for an item
    /// that is in none. A rule that names a container selects what is inside it by them (D95, D99).
    pub ancestors: Vec<ItemId>,
}

/// What a source asks of how its content is played and shown, as its service's terms require (ADR 0021, Q-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Policy {
    /// No other sound may be heard over it: an announcement over it ends it, plays alone, and plays it again from
    /// where it was, never mixed with it or over it lowered.
    pub no_overlap: bool,
    /// It may not be used as an alarm: nothing plays it by itself at a set time. A rule of the clock that would
    /// play it is refused, when it is saved and when it fires.
    pub no_alarm: bool,
    /// What plays must be named where it is shown, with its title and whose it is. A tile of the item keeps at least
    /// one line of its label beside a picture shown as given ([`crate::tile::Tile::label_required`]).
    pub metadata_required: bool,
    /// Its picture is shown as the source gives it: whole, not cut to a shape and with nothing drawn over it. A tile
    /// that shows the picture is drawn so ([`crate::tile::Icon::Picture`]).
    pub artwork_as_given: bool,
}

/// What kind of thing an item is (`docs/domain-model.md`, section 2). Behaviours are set by item type (ADR 0010,
/// rungs 3 and 5), so that "entering an album plays it" needs no setting on every album.
///
/// A source says the type of its items if it knows it (contract 0.4); an item without one is passed over by the rungs
/// of item types.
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
