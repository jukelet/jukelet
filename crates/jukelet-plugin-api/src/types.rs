//! Types shared by the interfaces (`interface types`).

use alloc::string::String;
use alloc::vec::Vec;

/// Identifier at the provider, opaque to the core.
pub type ExternalId = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub external: ExternalId,
    pub title: String,
    /// Whether the item itself can be played, as opposed to only opened.
    pub playable: bool,
    pub has_children: bool,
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFile {
    /// A path on the node.
    pub path: String,
}

/// Why a call failed. Errors are values of one type, so that the core can turn them into feedback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Shown as "offline"; retried when connectivity returns.
    Unreachable(String),
    /// Shown as "authorisation needed" (F-SRC-9).
    AuthorisationNeeded,
    /// Retry after this many seconds.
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
