//! Exploring a tree (F-EXP-3, F-EXP-7, ADR 0016, ADR 0032): what a node of a source's tree, or of a tree of the
//! configuration, holds for a profile as it acts on a station, as a press that opens the node on a device would show
//! it. The panel and MCP are its clients: they explore what a device explores, to place what they find.

use crate::search::FoundItem;
use crate::{ByToken, Kind, Operation, Permission};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `tree.list`: what a node of a tree holds, a page at a time, for a profile as it acts on a station: its child nodes
/// first, then its entries, as the device's screen of the node lists them. The tree is a source's, or one of the
/// configuration's `trees`; without `node`, its top, whose child nodes are the tree's roots. The profile is chosen as
/// for `source.search`: one the station offers, or the private profile active there (F-PRF-3). Each source is asked
/// with the account `core.account.<source>` names for the profile under the station's active mode.
///
/// What a device leaves out, the answer leaves out: child nodes that a rule `explore: deny` keeps from the profile,
/// and entries that `core.hidden` hides for it; the top of a tree the profile may explore only branches of lists
/// those branches. What a rule keeps from playing is listed, marked with the rule, as `source.search` marks it. A node
/// of a tree of the configuration lists its own child nodes and items, then the entries of the nodes of sources'
/// trees it lists `from`.
///
/// A node is inside the nodes it was opened through, as on a device, where a rule `explore: deny` names a node whose
/// key does not say what is below it: `via` names them, as the answer that listed the node gave it in `children-via`.
/// The node takes that way once it has seen each node of it list the next, from what it holds of their listings or by
/// listing them, `pending` meanwhile; a way it cannot see is taken only to refuse, and the node is otherwise opened as
/// from the library. Without `via`, the node is opened as from the library, as a key a household placed on a screen
/// opens it. Whether a node opens depends on the way named and on what the trees list, not on what was listed
/// before.
///
/// A source's tree is asked as the device asks it, within the source's requests a second (`requests-per-second`), and
/// the node keeps what was listed for a minute, so that each page and each query sent again goes on from there. While
/// a tree has not listed as far as the page asked for, the answer is `pending` and the same query is sent again a
/// moment later; a tree that has not answered after ten seconds is given up, and the page holds what came. Where a
/// tree has not answered or is out of reach, what the node's cache kept of the node is listed in its place, and
/// `kept` says so.
///
/// Refused with `validation` for a tree, a station, a profile or a node of a tree of the configuration that the node
/// does not have (`unknown-tree`, `no-such-station`, `no-such-profile`, `no-such-node`; a private profile the caller
/// may not see counts as one the node does not have), and for a `limit` of 0 or more than 100, a cursor that is not
/// one, or a `via` that is not a list of at most 16 keys or that is given for the top of a tree (`malformed`); with `permission` when no profile is named and the station's active one is a private profile the
/// caller may not see (`private-profile`); with `restriction` when a rule `explore: deny` that binds the profile there
/// keeps it from the node (`explore-denied`, naming the rule); and with `unavailable` when the source is not running
/// (`unavailable`), has no tree (`not-supported`), needs the account to be signed in (`sign-in-needed`), is held back
/// for a wait its service asked for (`rate-limited`, with the seconds in the message), or lists nothing otherwise
/// (`failed`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ListTree {
    /// The source whose tree is explored, or a tree of the configuration.
    #[schemars(with = "String")]
    pub tree: ConfigKey,
    /// The key of the node in the tree; without it, the top of the tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The station whose rules and mode bind the exploration; without it, the node's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    /// The profile that explores, one that can be chosen on the station; without it, the station's active profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// Where to go on, as [`TreePage::next`] said; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// How many child nodes and entries a page holds at most together, from 1 to 100; 50 without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The way the node was opened through: the `children-via` of the answer that listed it, a JSON list of the keys
    /// of the nodes above it, the nearest first, at most 16, each of which lists the one before it and the first the
    /// node. Without it, the node is opened as from the library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

impl Operation for ListTree {
    const NAME: &'static str = "tree.list";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = TreePage;
}

/// The most child nodes and entries a page of a tree holds.
pub const TREE_LIMIT: u32 = 100;

/// The most nodes a way to a node of a tree names.
pub const TREE_VIA: usize = 16;

/// How many child nodes and entries a page of a tree holds when the query does not say.
pub const TREE_PAGE: u32 = 50;

/// A page of what a node of a tree holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TreePage {
    pub state: TreeState,
    #[schemars(with = "String")]
    pub tree: ConfigKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// The account each source was asked for, by the source's key; only sources with accounts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, String>,
    /// The child nodes on the page, in the tree's order; each opens as `node` of the same tree, and a placement
    /// opens it with `explore: <tree>/<key>`. Nothing while `pending`.
    pub nodes: Vec<TreeNode>,
    /// The entries on the page, after the child nodes, in the tree's order. Nothing while `pending`.
    pub items: Vec<FoundItem>,
    /// Whether some of what the node holds is listed as the node's cache kept it, for a tree that has not answered or
    /// is out of reach.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub kept: bool,
    /// The cursor of the next page; nothing after the last, and while `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// The `via` that opens each child node on the page through this node: this node followed by the way it was
    /// opened through. Nothing for the top of a tree, whose child nodes need no way, and while `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children_via: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TreeState {
    /// The trees are asked, or their sources' requests are spent for now: the same query is sent again.
    Pending,
    /// The page is there.
    Listed,
}

/// A child node of a node of a tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct TreeNode {
    /// Its key in the tree.
    pub key: String,
    /// Its name, as a device labels it.
    pub name: String,
}
