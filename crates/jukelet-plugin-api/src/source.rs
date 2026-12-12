//! A source of items: files, radio stations, a music service (`interface source`).
//!
//! Answers are stable: the same question gets the same answer, and an item is described the same way wherever
//! it appears. An identifier the source does not have is answered with [`Error::NotFound`]. An item is
//! `playable` exactly if `forms` returns at least one form, and an item without children has an empty first
//! page. The source suite of `jukelet-sdk` checks these rules.
//!
//! A source whose service asks for a sign-in has accounts (F-SRC-10), and every call that may ask the service names
//! the account it is made for (contract 0.11): the one the household's configuration gives whoever listens or looks.
//! What there is depends on the account: `roots`, `children` and the tree list what the account has, and an item the
//! account cannot read is [`Error::NotFound`] for it. What an item is does not: an account that can read it is told
//! the same as every other, so that the host may keep one description of it. A call for an account that is not signed
//! in, or that the source does not have, is answered with [`Error::AuthorisationNeeded`]. The account is none when
//! the configuration gives the source no accounts: a source without accounts ignores it, and one that needs an
//! account answers as it sees fit for nobody in particular.
//!
//! A sign-in is begun and finished through the source (contract 0.10): `begin_auth` gives the address a person opens
//! in a browser and says what they bring back from there, and `continue_auth` takes what they brought. The source
//! keeps what the service gives; the host keeps none of it. The host gives the sign-in its state (contract 0.18),
//! which the service sends back with its answer: the host finds the sign-in an answer is for by it, and a page that
//! the answer was handed on to, as the WebUI's, gives the host the answer's fields alone. [`crate::sign_in`] says
//! what a state may be.
//!
//! A source may search its catalogue (contract 0.13), as its service searches, and may mark an item as a favourite at
//! an account, as a listener's "like" or "save" is there. The host asks a source to mark one only when the
//! household's configuration gives the source the permission `favourites`: a source without it changes nothing on an
//! account.

use crate::tree_provider::TreeProvider;
use crate::types::{
    AccountId, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm,
};
use alloc::string::String;
use alloc::vec::Vec;

/// An account as the source knows it (contract 0.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub account: AccountId,
    /// Whether the account is signed in. One that is not is shown as "authorisation needed" (F-SRC-9): the tiles of
    /// the source's items get the badge for the profiles that listen with it, and a press on one plays nothing,
    /// until the source says that it is signed in again.
    pub authorised: bool,
    /// When the sign-in runs out, in seconds since 1970 in UTC, if the source knows (contract 0.10): the host tells
    /// the household beforehand. A sign-in may end sooner, and is then not `authorised`.
    pub expires_at: Option<u64>,
    /// Why the source cannot say when the sign-in runs out, though it does run out, in words for the household
    /// (contract 0.10): the host says that the day is not known, where it would say nothing of a sign-in that never
    /// runs out. Given without `expires_at` only.
    pub expires_unknown: Option<String>,
    /// Why the sign-in would not outlive the node, in words for the household, if it would not (contract 0.10): the
    /// source could not keep what the service gave it.
    pub not_kept: Option<String>,
}

/// A sign-in that was begun (contract 0.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthBegun {
    /// The address a person opens in a browser to sign in at the service, absolute and `https`.
    pub open: String,
    /// What the person brings back from there for `continue_auth`.
    pub bring_back: BringBack,
}

/// What a person brings back from the service's pages to finish a sign-in (contract 0.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BringBack {
    /// The address the browser was sent to in the end, copied whole from its address bar. The page there need not
    /// open: the address is what counts.
    RedirectedAddress,
}

/// A sign-in that was finished: the account is signed in (contract 0.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// What the service calls who signed in, if it said, so that a person sees whether it is the account they meant.
    pub who: Option<String>,
}

/// Why a sign-in was not finished (contract 0.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// No sign-in was begun for the account, or the one begun is over: it is begun again.
    NotBegun,
    /// What was brought back is not what the sign-in waits for, with the reason in words: the sign-in still waits.
    NotTheAnswer(String),
    /// The service refuses the sign-in or the account, in words: it was not agreed to, the answer was used before or
    /// is too old, or the account may not use the household's app.
    Refused(String),
    /// Anything else, as for any call. `timeout` says that the source is still asking its service: the host asks
    /// again with the same input.
    Failed(Error),
}

pub trait Source {
    /// The top of what the source offers.
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Item>, Error>;
    fn get(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Item, Error>;
    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error>;
    /// The forms the item can be played in, in the source's order of preference.
    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, Error>;
    /// The picture of an item whose artwork is [`Artwork::FromSource`](crate::types::Artwork::FromSource);
    /// [`Error::NotFound`] for any other.
    fn artwork(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Picture, Error>;
    /// What the source's catalogue has for `query`, words as a person types them, in the source's order (contract
    /// 0.13): an item found is described as `get` describes it. `kinds` are the kinds of items to find, every kind when
    /// it is empty: an item of another kind is not found, nor one whose kind the source does not say unless `kinds` is
    /// empty. A page holds at most `limit` items and may hold fewer though more follow, as a service that gives a few
    /// results a request does; an empty page is the last, and a cursor is the source's own, as for `children`. A query
    /// that is empty or only spaces finds nothing. A source that does not search answers `not-supported`, as this
    /// does.
    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        let _ = (query, kinds, page, account);
        Err(Error::NotSupported)
    }
    /// Marks the item as a favourite of the account at the source's service, or takes the mark away (contract 0.13):
    /// what the service's own apps show as liked or saved. Asking for what is so already changes nothing and
    /// succeeds. The host calls it only for a source that the household gives the permission `favourites`. A source
    /// that marks nothing answers `not-supported`, as this does, and so does one for an item that cannot be marked
    /// there; an item the account cannot read is `not-found`. A source that asks its service answers `timeout` until
    /// the service has answered, and the host calls again with the same.
    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), Error> {
        let _ = (id, favourite, account);
        Err(Error::NotSupported)
    }
    /// The accounts the source knows, each once, and whether each is signed in (contract 0.9): answered from what
    /// the plugin knows, without asking its service, as the host asks often. A source without accounts answers an
    /// empty list, as this does. An account of the configuration that the source does not name is taken for one
    /// that is not signed in.
    fn accounts(&mut self) -> Result<Vec<AccountState>, Error> {
        Ok(Vec::new())
    }
    /// The address the source's service sends a browser back to once a person agreed to a sign-in (contract 0.18),
    /// as the household registers it with its app at the service (OAuth's redirect URI), so that the household is
    /// shown the address to register and, where it is not the project's relay page, is asked for the address the
    /// browser ended at. Answered from what the plugin knows, without asking its service; none for a source without
    /// sign-ins, as this answers.
    fn redirect_address(&mut self) -> Result<Option<String>, Error> {
        Ok(None)
    }
    /// Begins a sign-in of the account (contract 0.10), in place of one begun before for it: what is brought back
    /// for the earlier one signs nobody in from now on, even if the source was asking its service about it. A
    /// source without sign-ins answers `not-supported`, as this does; an account the source does not have is
    /// `not-found`. The service is not asked. `state` is the host's (contract 0.18), as
    /// [`crate::sign_in::valid_state`] says it may be: the address carries it as it is where the service gives it
    /// back with its answer (OAuth's `state`), and the source takes an answer with nothing else.
    fn begin_auth(&mut self, account: AccountId, state: String) -> Result<AuthBegun, Error> {
        let _ = (account, state);
        Err(Error::NotSupported)
    }
    /// Finishes the sign-in begun for the account with what the person brought back (contract 0.10): what
    /// [`AuthBegun::bring_back`] names, or, as a page that the answer was handed on to gives it, the fields the
    /// service answered with alone, as a query from its `?` (contract 0.18). Either is the answer only with the state
    /// the sign-in was begun with, compared in a time that does not depend on where the two differ; a code without it
    /// is not. A source that
    /// asks its service for this does not make the host wait: it answers `failed(timeout)` until the service has
    /// answered, and the host calls again with the same input. Once the sign-in has signed the account in, that is
    /// the answer to every further call for the account, whatever its input, while the account stays signed in and
    /// until a sign-in is begun for it again:
    /// an answer that was lost on its way is asked for again, and is not a failure.
    fn continue_auth(&mut self, account: AccountId, input: String) -> Result<SignedIn, AuthError> {
        let _ = (account, input);
        Err(AuthError::Failed(Error::NotSupported))
    }
    /// Signs the account out on the node (contract 0.10): the source forgets what it keeps of the sign-in, and a
    /// sign-in under way for the account is over. An account that is not signed in is no failure. A source without
    /// sign-ins answers `not-supported`, as this does; an account the source does not have is `not-found`. The
    /// service is not asked: what the person agreed to there stays until they take it back there. If the source
    /// cannot forget what it keeps, that is the error, and the account is signed out all the same.
    fn end_auth(&mut self, account: AccountId) -> Result<(), Error> {
        let _ = account;
        Err(Error::NotSupported)
    }
    /// The category tree the source offers, if it offers one (ADR 0032); none by default. This is not a function of
    /// the WIT interface: a sandboxed source offers a tree by being built for the world `tree-source-plugin`.
    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        None
    }
}
