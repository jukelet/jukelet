//! A source of items: files, radio stations, a music service (`interface source`).
//!
//! Answers are stable: the same question gets the same answer, and an item is described the same way wherever
//! it appears. An identifier the source does not have is answered with [`Error::NotFound`]. An item is
//! `playable` exactly if `forms` returns at least one form, and an item without children has an empty first
//! page. The source suite of `jukelet-sdk` checks these rules.
//!
//! A source whose service asks for a sign-in has accounts (F-SRC-10). What its items are does not depend on the
//! account so far: the calls name none, and one that no signed-in account can answer is answered with
//! [`Error::AuthorisationNeeded`].

use crate::tree_provider::TreeProvider;
use crate::types::{AccountId, Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm};
use alloc::vec::Vec;

/// An account as the source knows it (contract 0.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub account: AccountId,
    /// Whether the account is signed in. One that is not is shown as "authorisation needed" (F-SRC-9): the tiles of
    /// the source's items get the badge for the profiles that listen with it, and a press on one plays nothing,
    /// until the source says that it is signed in again.
    pub authorised: bool,
}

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
    /// The accounts the source knows, each once, and whether each is signed in (contract 0.9): answered from what
    /// the plugin knows, without asking its service, as the host asks often. A source without accounts answers an
    /// empty list, as this does. An account of the configuration that the source does not name is taken for one
    /// that is not signed in.
    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        Ok(Vec::new())
    }
    /// The category tree the source offers, if it offers one (ADR 0032); none by default. This is not a function of
    /// the WIT interface: a sandboxed source offers a tree by being built for the world `tree-source-plugin`.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        None
    }
}
