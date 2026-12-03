//! A source of items: files, radio stations, a music service (`interface source`).
//!
//! Answers are stable: the same question gets the same answer, and an item is described the same way wherever
//! it appears. An identifier the source does not have is answered with [`Error::NotFound`]. An item is
//! `playable` exactly if `forms` returns at least one form, and an item without children has an empty first
//! page. The source suite of `jukelet-sdk` checks these rules.

use crate::tree_provider::TreeProvider;
use crate::types::{Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm};
use alloc::vec::Vec;

pub trait Source {
    /// The top of what the source offers.
    fn roots(&mut self) -> Result<Vec<Item>, Error>;
    fn get(&mut self, id: ExternalId) -> Result<Item, Error>;
    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error>;
    /// The forms the item can be played in, in the source's order of preference.
    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error>;
    /// The picture of an item whose artwork is [`Artwork::FromSource`](crate::types::Artwork::FromSource);
    /// [`Error::NotFound`] for any other.
    fn artwork(&mut self, id: ExternalId) -> Result<Picture, Error>;
    /// The category tree the source offers, if it offers one (ADR 0032); none by default. This is not a function of
    /// the WIT interface: a sandboxed source offers a tree by being built for the world `tree-source-plugin`.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        None
    }
}
