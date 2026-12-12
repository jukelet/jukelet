//! Searching a source's catalogue (F-SRC-1, F-SRC-5): what a source's service finds for words a person typed, for a
//! profile as it acts on a station, with the account it hears the source with and within its rules. The panel and MCP
//! are its clients; the letter search of a device does not use it, and searches within what a node of a tree lists.

use crate::{ByToken, Kind, Operation, Permission};
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `source.search`: what the catalogue of a source has for words a person typed, a page at a time, for a profile as
/// it acts on a station. The profile is one the station offers, or the private profile active there (F-PRF-3). The
/// source is asked with the account `core.account.<source>` names for the profile under the station's active mode, a
/// value set only for an item or an item type not counting; what it finds comes in its order, and the rules that bind
/// the profile there are heeded.
///
/// Words that are empty or only spaces find nothing, and the source is not asked. What a source gives beyond what
/// was asked, an item of another type or more than `limit`, is left out.
///
/// A source that asks its service answers `pending` first: the same query is sent again, a moment later, until the
/// answer is another; the source's requests a second (`requests-per-second`) count each page, as they count a page
/// of a tree, and a query asked while none is left is `pending` too. What is found is not kept by the node: an item
/// found is not known to the node until a surface shows it, so it is placed through `config.change` by its `source`
/// and `path`.
///
/// Refused with `validation` for a source, a station or a profile the node does not have (`unknown-source`,
/// `no-such-station`, `no-such-profile`; a private profile the caller may not see counts as one the node does not
/// have), for a word of `types` that is no item type and for a `limit` of 0 or more than 50 (`malformed`); with
/// `permission` when no profile is named and the station's active one is a private profile the caller may not see
/// (`private-profile`, without naming it); with `restriction` when a rule `explore: deny` that binds the profile there
/// selects any node of the source's own tree, since a search finds what every branch holds (`explore-denied`, naming
/// the rule); and with `unavailable` when the source is not running (`unavailable`), does not search (`not-supported`),
/// needs the account to be signed in (`sign-in-needed`), cannot reach its service (`unreachable`), is held back for a
/// wait its service asked for (`rate-limited`, with the seconds in the message), or fails otherwise (`failed`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Search {
    #[schemars(with = "String")]
    pub source: ConfigKey,
    /// Words as a person types them.
    pub query: String,
    /// The types of items to find, as the configuration writes them, separated by commas: `artist,album`. Without
    /// it, every type the source finds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<String>,
    /// The station whose rules and mode bind the search; without it, the node's first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub station: Option<ConfigKey>,
    /// The profile that searches, one that can be chosen on the station; without it, the station's active profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub profile: Option<ConfigKey>,
    /// Where to go on, as [`SearchPage::next`] said; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// How many items a page holds at most, from 1 to 50; 20 without it. A page may hold fewer though more follow,
    /// as a service that gives a few results a request does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl Operation for Search {
    const NAME: &'static str = "source.search";
    const KIND: Kind = Kind::Query;
    const PERMISSION: Permission = Permission::SignedIn;
    const BY_TOKEN: ByToken = ByToken::Allowed;
    type Output = SearchPage;
}

/// The most items a page of a search holds.
pub const SEARCH_LIMIT: u32 = 50;

/// How many items a page of a search holds when the query does not say.
pub const SEARCH_PAGE: u32 = 20;

/// What a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SearchPage {
    pub state: SearchState,
    #[schemars(with = "String")]
    pub source: ConfigKey,
    #[schemars(with = "String")]
    pub station: ConfigKey,
    #[schemars(with = "String")]
    pub profile: ConfigKey,
    /// The account the source was asked for, its key in the configuration; nothing for a source without accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// What the page found, in the source's order; nothing while `pending`.
    pub items: Vec<FoundItem>,
    /// The cursor of the next page; nothing after the last, and while `pending`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SearchState {
    /// The source is asking its service, or the source's requests are spent for now: the same query is sent again.
    Pending,
    /// The page is there.
    Found,
}

/// An item a search found, as its source describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct FoundItem {
    /// Its Jukelet identifier, the one it has wherever it is placed or listed.
    #[schemars(with = "String")]
    pub item: ItemId,
    /// The source and the source's own identifier of it: what a placement names it with, `item: { source, path }`.
    #[schemars(with = "String")]
    pub source: ConfigKey,
    pub path: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// Its type as the configuration writes it, `album`; nothing when its source does not say.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    /// Whether it has entries, which a press on it opens or plays.
    pub opens: bool,
    /// Whether its source has it in a form to play; whether the station's output plays that form is another matter.
    pub playable: bool,
    /// The address of its picture, where its source gives one; nothing for a picture the source hands over itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The rule that keeps it from the profile there (`play: deny`, or `unlock` for an entry of a series), as a press
    /// on it would be refused; nothing when no rule does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub denied_by: Option<ConfigKey>,
    /// The badge of that rule's feedback, which a device shows on the item's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}
