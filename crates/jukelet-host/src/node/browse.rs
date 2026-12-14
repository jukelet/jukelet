//! `tree.list`: a node of a tree as a client of the API explores it, listed by the code that lists it for a press on
//! a device ([`super::page`], the cache, the budget of each source), and shown as the core shows its screen to the
//! profile that explores.

use super::api::said_of;
use super::{Below, LISTING_WAIT, Listing, Node, PendingNode, Progress, page};
use crate::caller::Caller;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::search::FoundItem;
use jukelet_api::tree::{
    ListTree, TREE_LIMIT, TREE_PAGE, TreeNode as ListedNode, TreePage, TreeState,
};
use jukelet_core::TreeOpening;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::id::ItemId;
use jukelet_domain::tree::NodeAt;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How long a listing that no query used is kept, so that the next page or the same query sent again goes on from it.
const KEPT_UNUSED: Duration = Duration::from_secs(60);

/// How long a listing is used at most before a query lists the node again, so that a client that keeps asking sees
/// what changed.
const KEPT_AT_MOST: Duration = Duration::from_secs(5 * 60);

/// How many listings are kept at once, the least recently used given up first.
const LISTINGS_KEPT: usize = 8;

/// How many ways to a node are kept, the latest listed last, how many nodes long each is at most, and how many nodes
/// have them: past that, the ways are forgotten and nodes are taken as opened from the library until they are listed
/// again.
const ROUTES_A_NODE: usize = 4;
const ROUTE_AT_MOST: usize = 16;
const ROUTED_NODES: usize = 4096;

/// What a node shows of what its trees listed: its child nodes and entries, how many they are, and where each entry
/// listed is at its source (the source, the entry's path there and the address of its picture).
type Shown = (
    (
        Vec<jukelet_domain::tree::Node>,
        Vec<jukelet_domain::item::Item>,
    ),
    usize,
    BTreeMap<ItemId, (ConfigKey, String, Option<String>)>,
);

/// What the trees listed of a node that a client explores, and when.
pub(super) struct Browse {
    pending: PendingNode,
    /// When it was begun and last used, as the node's running time.
    began: Duration,
    used: Duration,
    /// Since when the listing has waited for the trees without any of them listing more, as the node's running time:
    /// a tree is given up after [`LISTING_WAIT`] of that, not of the listing, so that a listing that goes on as its
    /// sources' requests allow is never given up.
    waiting: Option<Duration>,
}

impl Node {
    /// `tree.list`: what a node of a tree holds for a profile as it acts on a station, a page at a time, as the
    /// device's screen of the node would list it to the profile; `pending` while its trees have not listed as far as
    /// the page.
    pub fn list_tree(&mut self, caller: &Caller, query: &ListTree) -> Result<TreePage, Error> {
        crate::permissions::check::<ListTree>(caller, None)?;
        let invalid = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        let unavailable = |reason: &str, message: String| Error {
            kind: ErrorKind::Unavailable,
            message,
            reason: Some(reason.into()),
        };
        let (station, profile) =
            self.acting(caller, query.station.as_ref(), query.profile.as_ref())?;
        let tree = &query.tree;
        let of_a_source = self.config.sources.contains_key(tree);
        if !of_a_source && !self.core.has_tree(tree) {
            return Err(invalid(
                "unknown-tree",
                format!("there is no source or tree '{tree}'"),
            ));
        }
        let limit = query.limit.unwrap_or(TREE_PAGE);
        if !(1..=TREE_LIMIT).contains(&limit) {
            return Err(invalid(
                "malformed",
                format!("a page holds from 1 to {TREE_LIMIT} nodes and entries, not {limit}"),
            ));
        }
        let offset = match &query.cursor {
            None => 0,
            Some(cursor) => cursor
                .parse::<usize>()
                .map_err(|_| invalid("malformed", format!("'{cursor}' is no cursor of a tree")))?,
        };
        if query.node.as_deref() == Some("") {
            return Err(invalid("malformed", "a node's key is not empty".into()));
        }
        let node = NodeAt {
            source: tree.clone(),
            node: query.node.clone(),
        };
        let what = match &node.node {
            Some(key) => format!("the node '{key}' of '{tree}'"),
            None => format!("the top of '{tree}'"),
        };
        let routes = self.tree_routes.get(&node).cloned().unwrap_or_default();
        let opening = (self.core.tree_opening(&station, &profile, &node, &routes))
            .expect("the core runs every station of the configuration");
        let from = match opening {
            TreeOpening::Refused(denial) => {
                return Err(Error {
                    kind: ErrorKind::Restriction,
                    message: format!(
                        "the rule '{}' does not let the profile '{profile}' explore {what} on the station \
                         '{station}'",
                        denial.rule
                    ),
                    reason: Some("explore-denied".into()),
                });
            }
            TreeOpening::Open { from } => from,
        };
        let nothing = BTreeMap::new();
        if !of_a_source
            && (self.core)
                .tree_branch(
                    &station,
                    &profile,
                    &node,
                    &[],
                    Vec::new(),
                    Vec::new(),
                    &nothing,
                )
                .is_none()
        {
            return Err(invalid(
                "no-such-node",
                format!(
                    "the tree '{tree}' has no node '{}'",
                    node.node.as_deref().unwrap_or("")
                ),
            ));
        }
        // Each source is asked for the account the profile hears it with there, as a search is.
        let mut accounts = BTreeMap::new();
        for asked in &from {
            let has_accounts = (self.config.sources.get(&asked.source))
                .is_some_and(|written| !written.accounts.is_empty());
            if has_accounts
                && let Some(account) = self.core.account_on(&asked.source, &station, &profile)
            {
                accounts.insert(asked.source.clone(), account.to_string());
            }
        }
        let signed_out = |node: &Node, source: &ConfigKey| {
            (accounts.get(source))
                .and_then(|account| {
                    let account: jukelet_domain::id::Slug = account.parse().ok()?;
                    node.accounts.get(source)?.get(&account).copied()
                })
                .is_some_and(|signed_in| !signed_in)
        };
        // A source's own tree is refused as a search of the source is when it cannot be asked.
        if of_a_source && !from.is_empty() {
            let whom = match accounts.get(tree) {
                Some(account) => format!("the account '{account}' of the source '{tree}'"),
                None => format!("the source '{tree}'"),
            };
            if signed_out(self, tree) {
                return Err(unavailable(
                    "sign-in-needed",
                    format!("{whom} is not signed in"),
                ));
            }
            let Some(instance) = self.sources.get_mut(tree) else {
                return Err(unavailable(
                    "unavailable",
                    format!("the source '{tree}' is not running"),
                ));
            };
            if jukelet_plugin_api::source::Source::tree(&mut instance.plugin).is_none() {
                return Err(unavailable(
                    "not-supported",
                    format!("the source '{tree}' has no tree to explore"),
                ));
            }
        }

        // The listing of the node kept from an earlier query, or a new one.
        let now = self.running;
        self.browsing.retain(|browse| {
            now.saturating_sub(browse.used) < KEPT_UNUSED
                && now.saturating_sub(browse.began) < KEPT_AT_MOST
        });
        let kept = (self.browsing.iter()).position(|browse| {
            browse.pending.node == node
                && browse.pending.from == from
                && browse.pending.accounts == accounts
        });
        let mut browse = match kept {
            Some(index) => self.browsing.remove(index),
            None => {
                let mut pending = PendingNode::new(node.clone(), from.clone(), accounts.clone());
                // An account the node knows is signed out is not asked, and what the cache kept of it is not shown.
                for (index, asked) in from.iter().enumerate() {
                    if signed_out(self, &asked.source) {
                        let progress = &mut pending.progress[index];
                        progress.unsigned = true;
                        progress.failed = Some("its account is not signed in".into());
                    }
                }
                Browse {
                    pending,
                    began: now,
                    used: now,
                    waiting: None,
                }
            }
        };
        browse.used = now;
        // Newest first, the order is known only once all is listed.
        let wanted = match self.core.lists_newest_first(&node) {
            true => usize::MAX,
            false => offset.saturating_add(limit as usize),
        };
        let mut waiting;
        let mut shown;
        loop {
            let grew;
            (grew, waiting) = self.list_pages(&mut browse.pending);
            if grew {
                browse.waiting = None;
            }
            shown = self.shown(&station, &profile, &node, &routes, &browse.pending);
            let complete = !browse.pending.progress.iter().any(Progress::more);
            if complete || waiting || !grew || shown.1 >= wanted {
                break;
            }
        }
        let complete = !browse.pending.progress.iter().any(Progress::more);
        if !complete && shown.1 < wanted {
            let since = *browse.waiting.get_or_insert(now);
            if now.saturating_sub(since) < LISTING_WAIT {
                debug_assert!(waiting);
                self.keep_browsing(browse);
                return Ok(TreePage {
                    state: TreeState::Pending,
                    tree: tree.clone(),
                    node: node.node.clone(),
                    station,
                    profile,
                    accounts: named(&accounts),
                    nodes: Vec::new(),
                    items: Vec::new(),
                    kept: false,
                    next: None,
                });
            }
            // What did not come in time is given up, and what came before it is shown.
            for (index, progress) in browse.pending.progress.iter_mut().enumerate() {
                if progress.more() {
                    let reason = format!("it did not answer within {} s", LISTING_WAIT.as_secs());
                    self.log.push(format!(
                        "the tree of source '{}' did not list {what} for the API: {reason}",
                        from[index].source
                    ));
                    progress.failed = Some(reason);
                }
            }
            shown = self.shown(&station, &profile, &node, &routes, &browse.pending);
        }
        browse.waiting = None;
        let parts = shown_parts(&browse.pending);
        if !from.is_empty() && parts.iter().all(|(part, _)| part.is_none()) && shown.1 == 0 {
            // Nothing listed, and nothing of its own to show: the listing is not kept, and the next query asks again.
            let unsigned = browse
                .pending
                .progress
                .iter()
                .any(|progress| progress.unsigned);
            let reasons: Vec<String> = (from.iter().zip(&browse.pending.progress))
                .filter_map(|(asked, progress)| {
                    Some(format!(
                        "source '{}': {}",
                        asked.source,
                        progress.failed.as_ref()?
                    ))
                })
                .collect();
            // A source that keeps a wait its service asked for refuses as a search of it is refused.
            let limited = (from.iter().zip(&browse.pending.progress))
                .filter(|(_, progress)| progress.failed.is_some())
                .find_map(|(asked, _)| {
                    let error = self.sources.get(&asked.source)?.plugin.waiting().err()?;
                    Some(format!(
                        "the source '{}' cannot list now: {}",
                        asked.source,
                        said_of(&error)
                    ))
                });
            if let (false, Some(message)) = (unsigned, limited) {
                return Err(unavailable("rate-limited", message));
            }
            return Err(match unsigned {
                true => unavailable(
                    "sign-in-needed",
                    format!(
                        "{what} needs an account to be signed in: {}",
                        reasons.join("; ")
                    ),
                ),
                false => unavailable(
                    "failed",
                    format!("{what} could not be listed: {}", reasons.join("; ")),
                ),
            });
        }
        let from_cache = parts.iter().any(|(_, kept)| *kept);
        let complete = !browse.pending.progress.iter().any(Progress::more);
        // A listing a tree failed or was given up in is not kept, so that the next query asks the tree again; one still
        // waiting for a tree is kept above, so that its wait is counted.
        if !(browse.pending.progress.iter()).any(|progress| progress.failed.is_some()) {
            self.keep_browsing(browse);
        }
        let ((nodes, entries), total, about) = shown;

        // Each child node shown is reached through this node, by each way this node is reached.
        let mut ways: Vec<Vec<NodeAt>> = match routes.is_empty() {
            true => vec![vec![node.clone()]],
            false => (routes.iter())
                .map(|route| {
                    let mut way = vec![node.clone()];
                    way.extend(route.iter().take(ROUTE_AT_MOST - 1).cloned());
                    way
                })
                .collect(),
        };
        ways.truncate(ROUTES_A_NODE);
        let children: std::collections::BTreeSet<NodeAt> = (nodes.iter())
            .map(|child| NodeAt {
                source: node.source.clone(),
                node: Some(child.key.clone()),
            })
            .collect();
        // Past the most nodes with ways, the ways to the nodes not shown now are forgotten, those to the nodes shown kept.
        let learnt = (children.iter())
            .filter(|at| !self.tree_routes.contains_key(at))
            .count();
        if self.tree_routes.len() + learnt > ROUTED_NODES {
            self.tree_routes.retain(|at, _| children.contains(at));
        }
        for at in children {
            // The ways it was just listed through are kept as the latest, giving up the oldest past the most kept.
            let known = self.tree_routes.entry(at).or_default();
            known.retain(|way| !ways.contains(way));
            known.extend(ways.iter().cloned());
            let over = known.len().saturating_sub(ROUTES_A_NODE);
            known.drain(..over);
        }

        let end = offset.saturating_add(limit as usize);
        let next = (end < total || !complete).then(|| end.to_string());
        let page_nodes: Vec<ListedNode> = (nodes.iter())
            .skip(offset)
            .take(limit as usize)
            .map(|child| ListedNode {
                key: child.key.clone(),
                name: child.name.clone(),
            })
            .collect();
        let skip = offset.saturating_sub(nodes.len());
        let take = (limit as usize) - page_nodes.len();
        let items = (entries.into_iter().skip(skip).take(take))
            .filter_map(|entry| {
                let id = entry.id;
                let listed = about.get(&id);
                let (source, path) = (listed
                    .map(|(source, path, _)| (source.clone(), path.clone())))
                .or_else(|| self.entries_at.get(&id).cloned())
                .or_else(|| self.placed_at(id))?;
                let denial = (self.core).found_denial(
                    &station,
                    &profile,
                    id,
                    entry.item_type,
                    &entry.ancestors,
                );
                Some(FoundItem {
                    item: id,
                    source,
                    path,
                    title: entry.title,
                    subtitle: None,
                    item_type: entry.item_type.map(|kind| kind.as_str().to_owned()),
                    opens: entry.has_children,
                    playable: !entry.forms.is_empty(),
                    picture: match listed {
                        Some((_, _, url)) => url.clone(),
                        None => self.artwork_urls.get(&id).cloned(),
                    },
                    badge: (denial.as_ref()).map(|denial| denial.feedback.badge.as_str().into()),
                    denied_by: denial.map(|denial| denial.rule),
                })
            })
            .collect();
        Ok(TreePage {
            state: TreeState::Listed,
            tree: tree.clone(),
            node: node.node.clone(),
            station,
            profile,
            accounts: named(&accounts),
            nodes: page_nodes,
            items,
            kept: from_cache,
            next,
        })
    }

    /// Asks each tree of `pending` that has more to list for its next page, within its source's budget, keeps what it
    /// listed in the node's cache, and reads what the cache kept of a node not listed whole, once. Whether a tree
    /// listed, and whether one waits: it answered `timeout`, or its source's requests are spent for now.
    fn list_pages(&mut self, pending: &mut PendingNode) -> (bool, bool) {
        let now = super::wall();
        let (mut grew, mut waiting) = (false, false);
        for index in 0..pending.from.len() {
            let asked = pending.from[index].clone();
            let account = pending.accounts.get(&asked.source).cloned();
            let progress = &mut pending.progress[index];
            if progress.more() {
                let mut said = Vec::new();
                let paged = match self.sources.get_mut(&asked.source) {
                    Some(instance) => page(
                        instance,
                        asked.node.as_deref(),
                        account.as_deref(),
                        progress,
                        &mut said,
                    ),
                    None => Err(Listing::Failed(format!(
                        "there is no source '{}' any more",
                        asked.source
                    ))),
                };
                (self.log).extend(
                    said.into_iter()
                        .map(|line| format!("source '{}', {line}", asked.source)),
                );
                match paged {
                    Ok(()) => {
                        grew = true;
                        self.keep_node(&asked, account.as_deref(), &pending.progress[index], now);
                    }
                    Err(Listing::Wait) => waiting = true,
                    Err(Listing::Failed(reason)) => {
                        self.log.push(format!(
                            "the tree of source '{}' did not list {} for the API: {reason}",
                            asked.source,
                            match &asked.node {
                                Some(key) => format!("the node '{key}'"),
                                None => "the roots".to_owned(),
                            }
                        ));
                        pending.progress[index].failed = Some(reason);
                    }
                }
            }
            // A node not listed whole is shown as the cache kept it, beyond what its tree listed, as on a device.
            let progress = &pending.progress[index];
            if !progress.whole() && !progress.unsigned && !pending.consulted[index] {
                pending.consulted[index] = true;
                pending.kept[index] = self.kept_node(&asked, account.as_deref(), now);
            }
        }
        (grew, waiting)
    }

    /// What `node` shows `profile` from what `pending` listed and the cache kept, as the core shows it, how many child
    /// nodes and entries that is, and where each entry listed is at its source with the address of its picture. What
    /// the API lists is not kept with what the surfaces listed: the node would grow with all a client explores, and
    /// an entry a screen listed for one account would be taken as listed for another.
    fn shown(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        node: &NodeAt,
        routes: &[Vec<NodeAt>],
        pending: &PendingNode,
    ) -> Shown {
        let (mut nodes, mut entries) = (Vec::new(), Vec::new());
        let (mut released, mut about) = (BTreeMap::new(), BTreeMap::new());
        let mut taken = BTreeSet::new();
        // Each entry once, at the first node that listed it, as the core shows it.
        for (asked, (part, _)) in pending.from.iter().zip(shown_parts(pending)) {
            let Some((below, listed)) = part else {
                continue;
            };
            nodes.extend(below);
            for entry in listed {
                if !taken.insert(entry.item.id) {
                    continue;
                }
                if let Some(when) = entry.released {
                    released.insert(entry.item.id, when);
                }
                about.insert(
                    entry.item.id,
                    (asked.source.clone(), entry.external, entry.artwork_url),
                );
                entries.push(entry.item);
            }
        }
        let shown = (self.core)
            .tree_branch(station, profile, node, routes, nodes, entries, &released)
            .unwrap_or_default();
        let total = shown.0.len() + shown.1.len();
        (shown, total, about)
    }

    /// Lets go of the listings kept for the API that `gone` says are stale: of a source whose plugin was made again,
    /// whose cursors are the old plugin's, or of an account that was signed out or in.
    pub(super) fn forget_browsing(&mut self, gone: impl Fn(&PendingNode) -> bool) {
        self.browsing.retain(|browse| !gone(&browse.pending));
    }

    /// Keeps a listing for the next query, the latest used last, giving up the least recently used past the most kept.
    fn keep_browsing(&mut self, browse: Browse) {
        self.browsing.push(browse);
        if self.browsing.len() > LISTINGS_KEPT {
            self.browsing.remove(0);
        }
    }
}

/// What is shown of each node `pending` lists `from`, and whether it is what the cache kept: what its tree listed,
/// while it answers; for a tree that failed or was given up, what it listed followed by what the cache kept beyond
/// it, or what the cache kept when it listed nothing. While a tree answers, the cache does not stand in for its pages
/// to come: the positions that a page's cursor counts would move when they come. What the cache kept of an account
/// that needs a sign-in is not shown.
fn shown_parts(pending: &PendingNode) -> Vec<(Option<Below>, bool)> {
    (pending.progress.iter().zip(&pending.kept))
        .map(|(progress, kept)| {
            let listed = (progress.nodes.clone(), progress.entries.clone());
            if progress.failed.is_none() {
                return (progress.answered.then_some(listed), false);
            }
            let Some((kept_nodes, kept_entries)) = kept.as_ref().filter(|_| !progress.unsigned)
            else {
                let empty = listed.0.is_empty() && listed.1.is_empty();
                return ((!empty).then_some(listed), false);
            };
            let (mut nodes, mut entries) = listed;
            let known: BTreeSet<String> = nodes.iter().map(|node| node.key.clone()).collect();
            let before = (nodes.len(), entries.len());
            nodes.extend(
                (kept_nodes.iter())
                    .filter(|node| !known.contains(&node.key))
                    .cloned(),
            );
            let known: BTreeSet<ItemId> = entries.iter().map(|entry| entry.item.id).collect();
            entries.extend(
                (kept_entries.iter())
                    .filter(|entry| !known.contains(&entry.item.id))
                    .cloned(),
            );
            let from_cache = (nodes.len(), entries.len()) != before;
            let empty = nodes.is_empty() && entries.is_empty();
            ((!empty).then_some((nodes, entries)), from_cache)
        })
        .collect()
}

/// The accounts each source was asked for, by the sources' keys as text.
fn named(accounts: &BTreeMap<ConfigKey, String>) -> BTreeMap<String, String> {
    (accounts.iter())
        .map(|(source, account)| (source.to_string(), account.clone()))
        .collect()
}
