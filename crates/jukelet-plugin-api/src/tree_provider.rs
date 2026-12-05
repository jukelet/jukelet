//! A category tree of a source's items (`interface tree-provider`, ADR 0016, ADR 0032), which exploration screens
//! are made from.
//!
//! A node has child nodes and entries, each paged on its own; the roots are the nodes at the top. A node's key is
//! stable across calls, whatever the source's own identifiers, so that what refers to it keeps referring to it. A key
//! the provider does not have is answered with [`Error::NotFound`]. An entry is an item of the source, described as
//! [`Source::get`](crate::source::Source::get) describes it, so that the source's `forms` and `children` take its
//! identifier. A linked source offers its tree through [`Source::tree`](crate::source::Source::tree).
//!
//! Every call names the account it is made for, as the calls of a source do (contract 0.11): the tree of a source
//! with accounts is the tree of that account, with the nodes and the entries it has.

use crate::types::{AccountId, Artwork, Error, ItemPage, Page};
use alloc::string::String;
use alloc::vec::Vec;

/// Whether a node holds further nodes or entries of its own; a hint for how to show it. Either kind may have both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Category,
    Listing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub key: String,
    /// The node's name in the household's language or in its source's: the form with a message key comes with the
    /// message catalogue (ADR 0024).
    pub name: String,
    /// The node's picture, if it has one. The host fetches one at an address; it does not ask for one that is
    /// [`Artwork::FromSource`], which a node cannot hand over yet.
    pub icon: Option<Artwork>,
    pub kind: NodeKind,
    /// Whether what is below the node is explicit, if the provider knows (F-EXP-7).
    pub explicit: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodePage {
    pub nodes: Vec<Node>,
    /// The cursor of the next page; none if this was the last. A page holds at most `limit` nodes, and an empty page
    /// is the last.
    pub next: Option<String>,
}

pub trait TreeProvider {
    /// The nodes at the top of the tree.
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Node>, Error>;
    /// The nodes directly below a node, in the provider's order.
    fn child_nodes(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<NodePage, Error>;
    /// The entries of a node, in the provider's order.
    fn entries(
        &mut self,
        key: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error>;
    /// The entries of a node with a word of their name starting with `prefix`, ignoring case;
    /// [`Error::NotSupported`] when the provider cannot search, and the core then filters the entries it has. The host
    /// asks for one letter at a time, a letter and each of its variants (`L`, then `Ł`); a provider finds a word that
    /// starts with a letter whose canonical decomposition starts with `prefix` too (`Émile` for `E`), as the core does
    /// where it filters, and the core searches what was listed besides.
    fn entries_by_prefix(
        &mut self,
        key: String,
        prefix: String,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error>;
}
