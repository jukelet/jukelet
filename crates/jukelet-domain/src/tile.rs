//! The tile description: what a key shows, as plain data (ADR 0022).
//!
//! The core computes a description for each position, the renderer turns it into pixels, and the WebUI reads the
//! same description for the accessible name of the key. A description is never stored.
//!
//! So far it has an icon, a label, a live state, badges, and the widget it is, if it is one. Background images,
//! progress and theme tokens are added as the features that need them are built.

use crate::id::ItemId;
use alloc::string::String;
use alloc::vec::Vec;

/// What one key shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Tile {
    pub icon: Option<Icon>,
    /// The text under the icon, or the whole tile if there is no icon. Empty for none.
    pub label: String,
    /// What is happening with the thing the tile stands for.
    pub live: Live,
    /// Marks of state on the corners of the tile, at most one a corner.
    pub badges: Vec<Badge>,
    /// The widget the tile is, if it is one: its words say so, also when it shows nothing. The renderer draws it as
    /// any other tile.
    pub widget: Option<Widget>,
    /// The key binds a double press, so that a press on the device waits to see whether a second one follows
    /// (F-ACT-7). Not drawn: a client that shows the key elsewhere reads it to know whether a click may be the first of
    /// two.
    pub double_press: bool,
    /// The label names an item whose source asks that what plays be named where it is shown (the policy
    /// `metadata-required` of the item). A picture shown as given that is short of room takes the label's room down
    /// to one line and no further; the label of any other tile gives way entirely if the picture needs it.
    pub label_required: bool,
}

/// A tile whose content changes by itself (F-ACT-6). Others of F-ACT-6 (clock, timer, remaining limit, series
/// progress) and widgets of plugins come with their features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Widget {
    /// What the station's output plays of Jukelet's and its state, with the icon and the label of the placement
    /// whose press started it. Nothing when nothing plays.
    NowPlaying,
    /// The station's active profile, with its name and icon (F-PRF-7).
    ActiveProfile,
}

/// A small mark of state on a corner of a tile (F-TILE-3): one mechanism for every kind, which the core sets from
/// what it knows and, later, plugins set on the tiles of their widgets.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Badge {
    pub kind: BadgeKind,
    pub corner: Corner,
}

/// What a badge says. The kinds of F-TILE-3 are added with the features that know their state: limit, loading, new
/// and max.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BadgeKind {
    /// What the tile stands for cannot be had: its source does not have the item. A press on it is refused.
    Unavailable,
    /// What the tile stands for needs a connection that is away: the internet, or the service of its source (ADR 0018,
    /// NF-OFF-2). A press on it is refused at once; the badge goes when the connection is back.
    Offline,
    /// What the tile stands for is its source's, and the account the active profile listens with there is not signed
    /// in (F-SRC-9). A press on it is refused at once; the badge goes when the account is signed in again.
    AuthorisationNeeded,
    /// The profile that owns the session the tile shows (F-SES-6), by its name for words and by a mark to draw.
    Owner { name: String, mark: OwnerMark },
    /// The active profile finished the item (F-PRG-7).
    Finished,
    /// The active profile began the item and has not finished it (F-PRG-7).
    InProgress,
    /// How many entries of a series the active profile finished, of how many it has: "12/70" (F-PRG-7).
    Count { done: u32, total: u32 },
    /// The item is a favourite of the active profile (F-ACT-14, D67).
    Favourite,
    /// A volume key goes no higher: the volume is at the station's ceiling, which the active profile or a rule sets,
    /// or the volume a key sets is above it (F-RULE-5, ADR 0009). Drawn as the word "max".
    Max,
    /// A rule does not let the active profile have what the tile stands for: a node of a tree it may not explore
    /// (F-EXP-7, D124). A press on it is refused with the rule's name.
    Lock,
    /// As [`Lock`](Self::Lock), for a rule whose feedback is `limit`, as a limit that was reached: drawn as 🌙.
    Limit,
}

/// How an owner badge draws its profile: the profile's emoji, or, for a profile without one, the first letter of its
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OwnerMark {
    Emoji(String),
    Letter(char),
}

/// A corner of a tile that takes a badge. Only the top corners do: the label stands at the bottom of a tile with
/// a badge, and a badge there would cover it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
}

/// The live state of a tile: feedback for a press and the mark of what is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Live {
    /// Nothing to show.
    #[default]
    Idle,
    /// The item was asked for and the output has not made it audible yet, or the list of a key was asked for and is
    /// not shown yet (ADR 0038). The renderer draws the busy indicator of ADR 0022 for it. It ends when the output
    /// plays or pauses the item, or when the core gives the start up; for a list, when the list opens or the press is
    /// refused.
    Starting,
    Playing,
    Paused,
    /// The last press on this tile was refused: the item cannot be played now.
    Refused,
    /// The item was asked for and did not play: the core gave its start up. The mark goes after a few seconds, or with
    /// the next press or request. Drawn as a refused press is, with a sign of warning in its corner; its words differ.
    Failed,
    /// The key was pressed, and its action waits to see whether a second press follows within the window of a double
    /// press (D27, D58). Drawn dimmed, as a dimmed surface is, until the action's own look replaces it or the window
    /// passes without one, so that the press has its feedback at once.
    Pressed,
}

/// The picture on a tile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Icon {
    /// One emoji, which may be a sequence of several code points.
    Emoji(String),
    /// A picture that the host reads (ADR 0022: one image service resolves every image reference), and the emoji
    /// to show instead while the picture cannot be had: before it has been read, or when it cannot be read at
    /// all. Without such an emoji a placeholder stands in.
    ///
    /// A picture that is to be shown `as_given` is one whose source lets it be shown only as it is (the policy
    /// `artwork-as-given` of its item): whole, scaled and not cut, and with nothing drawn over it, so that the marks of
    /// the tile stand beside it.
    Picture {
        image: ImageRef,
        instead: Option<String>,
        as_given: bool,
    },
    /// One letter or digit drawn as large as an icon, in the font of labels: a character of a code that a person reads
    /// off the keys, one a key, such as the setup code of a node without users.
    Character(char),
}

/// Where a picture comes from. The core and the renderer carry the reference; the host reads what it names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImageRef {
    /// A picture file, by its path relative to the folder of the configuration, with `/` between folders.
    File(String),
    /// The picture an item's source has of it (NF-OFF-3): the host gets it from the source, or from its cache while
    /// the source cannot give it. Until it has it, the tile is drawn as if it had no icon.
    Artwork(ItemId),
}
