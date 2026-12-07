//! Types shared by the interfaces (`interface types`).

use alloc::string::String;
use alloc::vec::Vec;

/// Identifier at the provider, opaque to the core.
pub type ExternalId = String;

/// An account at a source's service, by the key the household's configuration gives it (F-SRC-10): a lower-case
/// word, as `kids` (contract 0.9).
pub type AccountId = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub external: ExternalId,
    pub title: String,
    /// A second line, such as the artist of a track or the city of a radio station.
    pub subtitle: Option<String>,
    /// How long the item plays; none for a live stream and when the source does not know.
    pub duration_ms: Option<u64>,
    /// The item's picture, if it has one.
    pub artwork: Option<Artwork>,
    /// Whether the item itself can be played, as opposed to only opened.
    pub playable: bool,
    pub has_children: bool,
    /// What kind of thing the item is, if the source knows; behaviours are set by it (ADR 0010).
    pub kind: Option<ItemKind>,
    /// Where the item stands in its album, as its tags say: a series orders by it (F-PRG-8).
    pub number: Option<ItemNumber>,
    /// When the item was released, in seconds since 1970 in UTC, as an episode's feed says: a series orders by it
    /// (F-PRG-8).
    pub released: Option<i64>,
    /// What the source asks of how the item is played and shown (contract 0.7, 0.11).
    pub policy: ContentPolicy,
    /// How long the host may keep what the source said of the item, and its picture, where they outlive the program,
    /// in seconds (contract 0.11): none for as long as the host keeps anything, and zero for not at all. A service
    /// whose terms allow temporary caching only says how long that is. The host may keep it for less.
    pub cache_for: Option<u32>,
    /// The containers the source keeps the item in, the nearest first, as the folders above a file are: the same
    /// wherever the item is listed, and empty for an item that is in none, as a radio station that many categories
    /// list is (contract 0.8).
    pub ancestors: Vec<ExternalId>,
}

/// What a source asks of how its content is played and shown, as its service's terms require (ADR 0021, Q-01). A
/// source that asks for nothing leaves every one false, as the default does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ContentPolicy {
    /// No other sound may be heard over the content, as the Spotify Developer Policy asks: an announcement over it
    /// ends it, plays alone, and plays it again from where it was, never mixed with it or over it lowered.
    pub no_overlap: bool,
    /// The content may not be used as an alarm: nothing plays it by itself at a set time (contract 0.11).
    pub no_alarm: bool,
    /// What plays must be named where it is shown, with what the source says of it: its title and whose it is
    /// (contract 0.11).
    pub metadata_required: bool,
    /// The item's picture is shown as the source gives it: whole, not cut to a shape and with nothing drawn over it,
    /// so that marks of state go beside it (contract 0.11).
    pub artwork_as_given: bool,
}

/// The disc and the track of an item in its album. An item without a disc is on the first: one whose album has a
/// single disc rarely says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemNumber {
    pub disc: Option<u32>,
    pub track: u32,
}

/// The kinds of items a source offers (`docs/domain-model.md`, section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Artist,
    Album,
    Track,
    Playlist,
    Podcast,
    Episode,
    Station,
    File,
    Folder,
}

/// Where the picture of an item is (F-TILE-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Artwork {
    /// At an absolute URL with the scheme `http` or `https`, which the host fetches itself.
    Url(String),
    /// Handed over by the source when the host asks with
    /// [`Source::artwork`](crate::source::Source::artwork), as a picture embedded in a file is.
    FromSource,
}

/// A picture's bytes as a file holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The type of the bytes: `image/png` or `image/jpeg`.
    pub media_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Where to continue, as returned in [`ItemPage::next`]; none for the first page.
    pub cursor: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPage {
    pub items: Vec<Item>,
    /// The cursor of the next page; none if this was the last.
    pub next: Option<String>,
}

/// One way a source can hand an item to an output (ADR 0015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayableForm {
    ServiceUri(ServiceUri),
    HttpStream(HttpStream),
    LocalFile(LocalFile),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceUri {
    pub service: String,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpStream {
    /// An absolute URL with the scheme `http` or `https`.
    pub url: String,
    pub encoding: Encoding,
    /// Whether the stream is live, as a radio station is: it has no end and no length, and cannot be wound.
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    /// A path on the node.
    pub path: String,
    pub encoding: Encoding,
}

/// How the sound of a stream or a file is stored, in the words of `docs/plugin-api.md`, section 14: the
/// container, such as `mp4` or `hls`, and the codec, such as `aac`. None where the source does not know. A word
/// is ASCII letters in lower case, digits and hyphens, and does not start with a hyphen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Encoding {
    pub container: Option<String>,
    pub codec: Option<String>,
}

/// Why a call failed. Errors are values of one type, so that the core can turn them into feedback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Shown as "offline"; retried when connectivity returns.
    Unreachable(String),
    /// The call needs an account that is not signed in. Shown as "authorisation needed" (F-SRC-9); the host asks
    /// [`Source::accounts`](crate::source::Source::accounts) at once for which.
    AuthorisationNeeded,
    /// The service asks to wait this many seconds, as with HTTP 429 or a spent quota; the host holds the source back
    /// for that long. Not for a count of the plugin's own: a plugin that paces itself answers [`Error::Timeout`] and
    /// asks when its count has room.
    RateLimited(u32),
    NotFound,
    NotSupported,
    /// The reason, as a message key.
    NotPlayable(String),
    InvalidConfiguration(String),
    DeviceGone,
    Timeout,
    Other(String),
}
