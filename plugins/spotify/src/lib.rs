//! The Spotify source: so far the sign-in of an account and the client of the service's Web API (row B2 of the plan
//! of milestone 0.4; F-SRC-9, R-01). The library, search and playback come with later rows, and until then the
//! source offers no items.
//!
//! Every household registers an app of its own with the service, in development mode, and signs its accounts in to
//! that app (`docs/risks.md`, R-01). This crate makes no connection of its own (A-6): the host gives it a function
//! that sends a request with the node's client ([`http::Exchange`]), the time ([`client::Clock`]), random bytes for
//! a sign-in, and a place to keep tokens ([`tokens::TokenStore`]).
//!
//! - [`pkce`]: the proof key of a sign-in.
//! - [`sign_in`]: the app, the address a listener opens, and the code in what the listener brings back.
//! - [`tokens`]: the tokens of an account, the day its sign-in ends, and the port they are kept behind.
//! - [`limits`]: the wait the service asked for, which the accounts of one app share.
//! - [`client`]: the client of one account, which renews its tokens and reads the service's refusals.

pub mod client;
pub mod http;
pub mod limits;
pub mod pkce;
pub mod sign_in;
pub mod tokens;

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Error, ExternalId, Item, ItemPage, Page, Picture, PlayableForm};

/// The source. It has no items yet: the library comes with row C1.
#[derive(Debug, Default)]
pub struct Spotify;

impl Source for Spotify {
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        Ok(Vec::new())
    }

    fn get(&mut self, _id: ExternalId) -> Result<Item, Error> {
        Err(Error::NotFound)
    }

    fn children(&mut self, _id: ExternalId, _page: Page) -> Result<ItemPage, Error> {
        Err(Error::NotFound)
    }

    fn forms(&mut self, _id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        Err(Error::NotFound)
    }

    fn artwork(&mut self, _id: ExternalId) -> Result<Picture, Error> {
        Err(Error::NotFound)
    }
}
