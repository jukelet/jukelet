//! A source of items: files, radio stations, a music service (`interface source`).

use crate::types::{Error, ExternalId, Item, ItemPage, Page, PlayableForm};
use alloc::vec::Vec;

pub trait Source {
    /// The top of what the source offers.
    fn roots(&mut self) -> Result<Vec<Item>, Error>;
    fn get(&mut self, id: ExternalId) -> Result<Item, Error>;
    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error>;
    /// The forms the item can be played in, in the source's order of preference.
    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error>;
}
