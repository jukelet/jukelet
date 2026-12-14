//! Exploring a tree through the API (`tree.list`; F-EXP-3, F-EXP-7): a node of a source's tree or of a tree of the
//! configuration, listed as a device lists it for a profile on a station, a page at a time, within the source's
//! requests a second and the rules that bind the profile there.

mod common;

use common::*;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::search::FoundItem;
use jukelet_api::tree::{ListTree, TreePage, TreeState};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use std::time::Duration;

/// The catalogue, whose tree has one root, the folder "Strażak Sam", and a tree of the household that lists it with
/// one of the catalogue's tracks of its own, which the home screen shows too, so that the node knows it.
const HOUSEHOLD: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, kid]
profiles:
  family: { name: Rodzina, home: stories }
  kid: { name: Dziecko, home: stories }
screens:
  stories:
    name: Stories
    placements:
      all: { order: 10, explore: catalogue }
      radio: { order: 20, item: { source: catalogue, path: trojka } }
trees:
  kids:
    roots:
      - key: stories
        name: Bajki
        items: [ { source: catalogue, path: trojka } ]
        from: [catalogue/sam]
        children:
          - { key: more, name: Więcej, from: [catalogue/sam] }
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(external: &str) -> ItemId {
    ItemId::derive(&"simulated-source".parse().unwrap(), external)
}

fn start(document: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    let config = parse(document, "home.yaml").expect("the document is valid");
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

fn list(tree: &str, node: Option<&str>) -> ListTree {
    ListTree {
        tree: key(tree),
        node: node.map(Into::into),
        station: None,
        profile: None,
        cursor: None,
        limit: None,
        via: None,
    }
}

fn by(profile: &str, query: ListTree) -> ListTree {
    ListTree {
        profile: Some(key(profile)),
        ..query
    }
}

/// What the node lists, which must be there at once.
fn listed(node: &mut Node, query: &ListTree) -> TreePage {
    let page = node
        .list_tree(&Caller::local(), query)
        .expect("the node is listed");
    assert_eq!(page.state, TreeState::Listed, "{query:?}");
    page
}

fn refused(node: &mut Node, query: &ListTree) -> Error {
    node.list_tree(&Caller::local(), query)
        .expect_err("the listing is refused")
}

fn nodes(page: &TreePage) -> Vec<(&str, &str)> {
    (page.nodes.iter())
        .map(|node| (node.key.as_str(), node.name.as_str()))
        .collect()
}

fn paths(page: &TreePage) -> Vec<&str> {
    page.items.iter().map(|item| item.path.as_str()).collect()
}

/// The top of a source's tree lists its roots, and a node its entries, each with what a client needs to show it and
/// to place it, as `source.search` describes what it finds.
#[test]
fn a_sources_tree_lists_its_roots_and_a_nodes_entries() {
    let (mut node, _plugins) = start(HOUSEHOLD);
    let top = listed(&mut node, &list("catalogue", None));
    assert_eq!(
        (top.station.to_string(), top.profile.to_string()),
        ("demo".to_owned(), "family".to_owned())
    );
    assert_eq!(nodes(&top), [("sam", "Strażak Sam")]);
    assert!(top.items.is_empty() && top.next.is_none() && !top.kept);
    assert!(top.accounts.is_empty(), "the catalogue has no accounts");

    let sam = listed(&mut node, &list("catalogue", Some("sam")));
    assert!(sam.nodes.is_empty());
    assert_eq!(
        sam.items,
        [FoundItem {
            item: id("sam/1"),
            source: key("catalogue"),
            path: "sam/1".into(),
            title: "Wielki pożar".into(),
            subtitle: None,
            item_type: Some("track".into()),
            opens: false,
            playable: true,
            picture: None,
            denied_by: None,
            badge: None,
        }]
    );
    assert_eq!(sam.next, None);
}

/// A node of a tree of the configuration lists its own child nodes, then its own items and the entries of the nodes
/// it lists `from`; one it does not have is refused.
#[test]
fn a_tree_of_the_configuration_lists_its_own_and_what_it_lists_from() {
    let (mut node, _plugins) = start(HOUSEHOLD);
    node.advance(Duration::from_millis(100));
    let top = listed(&mut node, &list("kids", None));
    assert_eq!(nodes(&top), [("stories", "Bajki")]);
    let stories = listed(&mut node, &list("kids", Some("stories")));
    assert_eq!(nodes(&stories), [("more", "Więcej")]);
    assert_eq!(paths(&stories), ["trojka", "sam/1"]);
    let error = refused(&mut node, &list("kids", Some("elsewhere")));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-node"))
    );
}

/// A page holds at most the limit, child nodes first, and the cursor goes on from there; with one request a second,
/// a page the tree has not listed yet is `pending` until the source may be asked again.
#[test]
fn a_node_is_listed_a_page_at_a_time_within_the_sources_requests() {
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(|| catalogue_with_many(150)));
    let page = |cursor: Option<&str>| ListTree {
        cursor: cursor.map(Into::into),
        limit: Some(40),
        ..list("catalogue", Some("many"))
    };
    // Its child nodes and its first entries are two requests: the second waits for the budget.
    let first = node.list_tree(&Caller::local(), &page(None)).unwrap();
    assert_eq!(first.state, TreeState::Pending);
    node.advance(Duration::from_secs(1));
    let first = listed(&mut node, &page(None));
    assert_eq!(first.items.len(), 40);
    assert_eq!(first.items[0].path, "many/1");
    assert_eq!(first.next.as_deref(), Some("40"));
    let second = listed(&mut node, &page(Some("40")));
    assert_eq!(second.items[0].path, "many/41");
    assert_eq!(second.next.as_deref(), Some("80"));
    // The tree listed 100 entries a page: the next page needs another request, which the budget has not.
    let third = node.list_tree(&Caller::local(), &page(Some("80"))).unwrap();
    assert_eq!(
        (third.state, third.items.len(), third.next),
        (TreeState::Pending, 0, None)
    );
    node.advance(Duration::from_secs(1));
    let third = listed(&mut node, &page(Some("80")));
    assert_eq!(
        (third.items[0].path.as_str(), third.items.len()),
        ("many/81", 40)
    );
    let last = listed(&mut node, &page(Some("120")));
    assert_eq!(
        (last.items.len(), last.items[29].path.as_str(), last.next),
        (30, "many/150", None)
    );
}

/// A tree that answers `timeout` is `pending`, and the same query sent again has the page.
#[test]
fn a_node_is_pending_while_its_tree_asks_its_service() {
    let (mut node, plugins) = start(HOUSEHOLD);
    plugins.waiting.set(2);
    for _ in 0..2 {
        let page = node
            .list_tree(&Caller::local(), &list("catalogue", Some("sam")))
            .unwrap();
        assert_eq!(page.state, TreeState::Pending);
        assert!(page.items.is_empty() && page.next.is_none());
    }
    assert_eq!(
        paths(&listed(&mut node, &list("catalogue", Some("sam")))),
        ["sam/1"]
    );
}

/// A tree that has not answered for ten seconds is given up: what came is listed, and with nothing it is refused.
#[test]
fn a_tree_that_does_not_answer_is_given_up() {
    let (mut node, plugins) = start(HOUSEHOLD);
    plugins.waiting.set(1000);
    let query = list("catalogue", Some("sam"));
    assert_eq!(
        node.list_tree(&Caller::local(), &query).unwrap().state,
        TreeState::Pending
    );
    node.advance(Duration::from_secs(11));
    let error = refused(&mut node, &query);
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("failed"))
    );
    assert!(error.message.contains("10 s"), "{}", error.message);
}

/// A rule `explore: deny` that binds the profile refuses what it keeps the profile from, naming the rule, and leaves
/// out the child nodes it keeps; for the top of a tree the profile may explore only branches of, those branches are
/// listed. Another profile is not bound.
#[test]
fn the_rules_of_exploration_bind_the_profile() {
    let with = |restriction: &str| {
        format!(
            "{HOUSEHOLD}rules:\n  kid-explores-less:\n    scope: {{ profile: kid }}\n    then:\n      - restrict: \
             {{ explore: deny, {restriction} }}\n"
        )
    };
    let (mut node, _plugins) = start(&with("nodes: [catalogue/sam]"));
    let error = refused(&mut node, &by("kid", list("catalogue", Some("sam"))));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Restriction, Some("explore-denied"))
    );
    assert!(
        error.message.contains("kid-explores-less"),
        "{}",
        error.message
    );
    assert!(
        listed(&mut node, &by("kid", list("catalogue", None)))
            .nodes
            .is_empty(),
        "the denied root is left out"
    );
    assert_eq!(
        nodes(&listed(&mut node, &list("catalogue", None))),
        [("sam", "Strażak Sam")]
    );
    // The household's node that lists only what is denied, with nothing of its own, is denied with it.
    let error = refused(&mut node, &by("kid", list("kids", Some("more"))));
    assert_eq!(error.reason.as_deref(), Some("explore-denied"));

    let (mut node, _plugins) = start(&with("nodes: [catalogue], except: [catalogue/sam]"));
    let top = listed(&mut node, &by("kid", list("catalogue", None)));
    assert_eq!(nodes(&top), [("sam", "sam")]);
    assert_eq!(
        paths(&listed(
            &mut node,
            &by("kid", list("catalogue", Some("sam")))
        )),
        ["sam/1"]
    );
}

/// What a rule keeps from playing is listed marked with the rule, and what `core.hidden` hides is left out, as on a
/// device.
#[test]
fn what_a_rule_keeps_is_marked_and_what_is_hidden_is_left_out() {
    let document = format!(
        "{HOUSEHOLD}rules:\n  kid-no-sam:\n    scope: {{ profile: kid }}\n    then:\n      - restrict: {{ play: \
         deny, items: [ {{ source: catalogue, path: sam }} ] }}\nitems:\n  {trojka}:\n    core.hidden: true\n",
        trojka = id("trojka"),
    );
    let (mut node, _plugins) = start(&document);
    let page = listed(&mut node, &by("kid", list("kids", Some("stories"))));
    assert_eq!(paths(&page), ["sam/1"], "the radio is hidden");
    assert_eq!(
        (
            page.items[0].denied_by.as_ref().map(ToString::to_string),
            page.items[0].badge.as_deref()
        ),
        (Some("kid-no-sam".to_owned()), Some("lock"))
    );
    let page = listed(&mut node, &list("kids", Some("stories")));
    assert_eq!(page.items[0].denied_by, None, "the family is not bound");
}

/// A tree, a node or a page that is not one is refused, and so is a source that has no tree.
#[test]
fn what_is_not_there_is_refused() {
    let (mut node, plugins) = start(HOUSEHOLD);
    let reason = |node: &mut Node, query: &ListTree| refused(node, query).reason;
    assert_eq!(
        reason(&mut node, &list("elsewhere", None)).as_deref(),
        Some("unknown-tree")
    );
    for query in [
        ListTree {
            limit: Some(0),
            ..list("catalogue", None)
        },
        ListTree {
            limit: Some(101),
            ..list("catalogue", None)
        },
        ListTree {
            cursor: Some("next".into()),
            ..list("catalogue", None)
        },
        list("catalogue", Some("")),
    ] {
        assert_eq!(
            reason(&mut node, &query).as_deref(),
            Some("malformed"),
            "{query:?}"
        );
    }
    assert_eq!(
        reason(&mut node, &by("nobody", list("catalogue", None))).as_deref(),
        Some("no-such-profile")
    );
    plugins.offline.set(true);
    let error = refused(&mut node, &list("catalogue", Some("sam")));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("failed"))
    );
}

/// A tree is asked with the account the profile hears the source with, which is named in the answer; one the node
/// knows is signed out is refused without asking.
#[test]
fn a_tree_is_asked_with_the_profiles_account() {
    let document = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { family: {}, kids: {} }
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, kid]
profiles:
  family: { name: Rodzina, home: music }
  kid: { name: Dziecko, home: music, behaviours: { core.account.streaming: kids } }
screens:
  music:
    name: Music
    placements:
      tune: { order: 10, item: { source: streaming, path: tune } }
"#;
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    let config = parse(document, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let family = listed(&mut node, &list("streaming", Some("library")));
    assert_eq!(
        family.accounts.get("streaming").map(String::as_str),
        Some("family")
    );
    assert!(paths(&family).contains(&"library/news"));
    assert!(!paths(&family).contains(&"library/lullaby"));
    let calls = plugins.calls.get();
    let error = refused(&mut node, &by("kid", list("streaming", Some("library"))));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("sign-in-needed"))
    );
    assert_eq!(plugins.calls.get(), calls, "the source was not asked");
}

/// A catalogue whose folders' keys say nothing of where they are: "tales" is inside "kids" only because the tree lists
/// it there.
fn unnested() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::Node as Entry;
    let track = |id: &str| Entry::track(id, id, stream(&format!("https://service.example/{id}")));
    jukelet_plugin_simulators::SimulatedSource::new(vec![
        Entry::folder(
            "kids",
            "Kids",
            vec![
                Entry::folder("tales", "Tales", vec![track("tale")]),
                Entry::folder(
                    "lots",
                    "Lots",
                    (1..=150).map(|n| track(&format!("lot-{n}"))).collect(),
                ),
            ],
        ),
        Entry::folder(
            "grown-ups",
            "Grown-ups",
            vec![Entry::folder("secret", "Secret", vec![track("whisper")])],
        ),
    ])
}

/// A profile limited to a branch of a source.
const KIDS_ONLY: &str = "rules:\n  kid-explores-kids:\n    scope: { profile: kid }\n    then:\n      - restrict: { explore: deny, nodes: \
     [catalogue], except: [catalogue/kids] }\n";

/// A node is inside the nodes it was opened through, whatever its key: one a profile may explore only through an
/// allowed branch is refused as from the library without a way, and listed through the way the answer that listed it
/// gave, once the node sees that way. A way the node does not see lets nobody in.
#[test]
fn a_node_opened_through_an_allowed_branch_is_allowed_through_it() {
    let (mut node, plugins) = start(&format!("{HOUSEHOLD}{KIDS_ONLY}"));
    plugins.changed.set(Some(unnested));
    let tales = by("kid", list("catalogue", Some("tales")));
    assert_eq!(
        refused(&mut node, &tales).reason.as_deref(),
        Some("explore-denied")
    );
    let top = listed(&mut node, &by("kid", list("catalogue", None)));
    assert_eq!(
        (nodes(&top), top.children_via.as_deref()),
        (vec![("kids", "kids")], None)
    );
    let kids = listed(&mut node, &by("kid", list("catalogue", Some("kids"))));
    assert_eq!(nodes(&kids), [("tales", "Tales"), ("lots", "Lots")]);
    assert_eq!(kids.children_via.as_deref(), Some(r#"["kids"]"#));
    let through = ListTree {
        via: kids.children_via.clone(),
        ..tales.clone()
    };
    let opened = listed(&mut node, &through);
    assert_eq!(paths(&opened), ["tale"]);
    assert_eq!(opened.children_via.as_deref(), Some(r#"["tales","kids"]"#));
    // Without the way, or through a node that does not list it, it is opened as from the library.
    for via in [None, Some(r#"["grown-ups"]"#), Some(r#"["nowhere"]"#)] {
        let query = ListTree {
            via: via.map(Into::into),
            ..tales.clone()
        };
        assert_eq!(
            refused(&mut node, &query).reason.as_deref(),
            Some("explore-denied"),
            "{via:?}"
        );
    }
    assert_eq!(
        refused(&mut node, &by("kid", list("catalogue", Some("grown-ups"))))
            .reason
            .as_deref(),
        Some("explore-denied")
    );
}

/// The node sees a way by listing the nodes on it when it holds nothing of them, `pending` meanwhile within the
/// source's requests; once seen, the node's next pages are listed through it.
#[test]
fn a_way_is_seen_by_listing_the_nodes_on_it() {
    let document = format!("{HOUSEHOLD}{KIDS_ONLY}").replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(unnested));
    let lots = |cursor: &str| {
        by(
            "kid",
            ListTree {
                cursor: Some(cursor.into()),
                limit: Some(40),
                via: Some(r#"["kids"]"#.into()),
                ..list("catalogue", Some("lots"))
            },
        )
    };
    // The node lists `kids` to see it lists `lots`, then `lots` itself: one request a second.
    let mut answer = node.list_tree(&Caller::local(), &lots("0")).unwrap();
    for _ in 0..4 {
        if answer.state == TreeState::Listed {
            break;
        }
        node.advance(Duration::from_secs(1));
        answer = node.list_tree(&Caller::local(), &lots("0")).unwrap();
    }
    assert_eq!(
        (answer.state, answer.items[0].path.as_str()),
        (TreeState::Listed, "lot-1")
    );
    let second = listed(&mut node, &lots("40"));
    assert_eq!(second.items[0].path, "lot-41");
}

/// Whether a node opens depends on the way the query names and on what the trees list, not on what anyone listed
/// before: a way through a node a rule denies refuses the node before and after that node was listed, and a node
/// asked for without a way opens as from the library each time.
#[test]
fn whether_a_node_opens_does_not_depend_on_what_was_listed_before() {
    let document = format!(
        "{HOUSEHOLD}rules:\n  kid-not-grown-ups:\n    scope: {{ profile: kid }}\n    then:\n      - restrict: \
         {{ explore: deny, nodes: [catalogue/grown-ups] }}\n"
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(unnested));
    let secret = |via: Option<&str>| {
        by(
            "kid",
            ListTree {
                via: via.map(Into::into),
                ..list("catalogue", Some("secret"))
            },
        )
    };
    let answers = |node: &mut Node| {
        [
            node.list_tree(&Caller::local(), &secret(Some(r#"["grown-ups"]"#)))
                .map_err(|error| error.reason),
            node.list_tree(&Caller::local(), &secret(None))
                .map_err(|error| error.reason),
        ]
        .map(|answer| answer.map(|page| paths(&page).join(",")))
    };
    let before = answers(&mut node);
    assert_eq!(
        before,
        [Err(Some("explore-denied".into())), Ok("whisper".into())]
    );
    // Another profile lists the denied branch: the answers stay as they were.
    let grown = listed(&mut node, &list("catalogue", Some("grown-ups")));
    assert_eq!(nodes(&grown), [("secret", "Secret")]);
    assert_eq!(answers(&mut node), before);
    node.advance(Duration::from_secs(6 * 60));
    assert_eq!(answers(&mut node), before);
}

/// What a tree listed is kept in the node's cache, as for a device: once a node with that cache is restarted with its
/// source out of reach, the node is listed as the cache kept it, and the answer says so.
#[test]
fn a_tree_out_of_reach_is_listed_as_the_cache_kept_it() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("tree-list")
        .join("kept");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let cached = |plugins: &Simulators| {
        let config = parse(HOUSEHOLD, "home.yaml").unwrap();
        let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
        let store = Box::new(jukelet_core::storage::MemoryStore::default());
        Node::start_cached(&folder, store, cache, &config, plugins, None).expect("the node starts")
    };
    let plugins = Simulators::default();
    let mut node = cached(&plugins);
    let fresh = listed(&mut node, &list("catalogue", Some("sam")));
    assert!(!fresh.kept);
    drop(node);

    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut node = cached(&plugins);
    let kept = listed(&mut node, &list("catalogue", Some("sam")));
    assert_eq!(paths(&kept), ["sam/1"]);
    assert!(kept.kept);
}

/// The ten seconds a tree is waited for count from when the page began to wait, not from when the listing began: a
/// later page that waits for the source's requests is `pending`, as the first was.
#[test]
fn a_later_page_that_waits_is_pending_however_old_the_listing() {
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(|| catalogue_with_many(250)));
    let page = |cursor: &str| ListTree {
        cursor: Some(cursor.into()),
        limit: Some(40),
        ..list("catalogue", Some("many"))
    };
    assert_eq!(
        node.list_tree(&Caller::local(), &page("0")).unwrap().state,
        TreeState::Pending
    );
    node.advance(Duration::from_secs(1));
    listed(&mut node, &page("0"));
    node.advance(Duration::from_secs(11));
    // The budget has a request: the second page of the tree comes at once, and spends it.
    assert_eq!(listed(&mut node, &page("80")).items[0].path, "many/81");
    // The third page of the tree waits for the budget, though the listing began twelve seconds ago.
    let waiting = node.list_tree(&Caller::local(), &page("200")).unwrap();
    assert_eq!(waiting.state, TreeState::Pending);
    node.advance(Duration::from_secs(1));
    let third = listed(&mut node, &page("200"));
    assert_eq!(
        (third.items[0].path.as_str(), third.next.as_deref()),
        ("many/201", Some("240"))
    );
}

/// A listing whose tree failed is not kept: the next query of the node asks the tree again, and what it did not list
/// before is listed.
#[test]
fn a_tree_that_failed_is_asked_again() {
    let (mut node, plugins) = start(HOUSEHOLD);
    plugins.changed.set(Some(|| catalogue_with_many(250)));
    let page = |cursor: &str| ListTree {
        cursor: Some(cursor.into()),
        limit: Some(40),
        ..list("catalogue", Some("many"))
    };
    assert_eq!(listed(&mut node, &page("0")).items[0].path, "many/1");
    plugins.entries_away.set(true);
    let failed = listed(&mut node, &page("120"));
    assert_eq!((failed.items.len(), failed.next), (0, None));
    plugins.entries_away.set(false);
    let again = listed(&mut node, &page("120"));
    assert_eq!(
        (again.items[0].path.as_str(), again.next.as_deref()),
        ("many/121", Some("160"))
    );
}

/// A wait the service asked for refuses only what its tree must be asked for: a node listed before is answered from
/// its listing, and once that is given up from the cache, which the answer says; a node not listed before is refused
/// as `rate-limited`.
#[test]
fn a_wait_the_service_asked_for_refuses_only_what_must_be_asked() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("tree-list")
        .join("limited");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let plugins = Simulators::default();
    let mut node = Node::start_cached(&folder, store, cache, &config, &plugins, None)
        .expect("the node starts");
    let sam = list("catalogue", Some("sam"));
    assert_eq!(paths(&listed(&mut node, &sam)), ["sam/1"]);
    plugins.throttle.wait(300);
    let error = refused(&mut node, &list("catalogue", None));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("rate-limited"))
    );
    assert!(error.message.contains("300 s"), "{}", error.message);
    let again = listed(&mut node, &sam);
    assert_eq!((paths(&again), again.kept), (vec!["sam/1"], false));
    node.advance(Duration::from_secs(61));
    let kept = listed(&mut node, &sam);
    assert_eq!((paths(&kept), kept.kept), (vec!["sam/1"], true));
}

/// A source whose plugin a change of the configuration made again is listed by the new plugin: what the old one
/// listed is not kept, as its cursors are the old plugin's.
#[test]
fn a_source_made_again_is_listed_by_its_new_plugin() {
    use jukelet_plugin_simulators::Node as Entry;
    let (mut node, plugins) = start(HOUSEHOLD);
    let sam = list("catalogue", Some("sam"));
    assert_eq!(paths(&listed(&mut node, &sam)), ["sam/1"]);
    plugins.changed.set(Some(|| {
        jukelet_plugin_simulators::SimulatedSource::new(vec![Entry::folder(
            "sam",
            "Sam",
            vec![Entry::track(
                "sam/2",
                "Another fire",
                stream("https://service.example/another-fire"),
            )],
        )])
    }));
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, settings: { many: 3 } }\n",
    );
    let config = parse(&document, "home.yaml").unwrap();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(paths(&listed(&mut node, &sam)), ["sam/2"]);
}

/// A node of a tree of the configuration lists its own child nodes and items also when nothing it lists `from`
/// answers, as a device shows them.
#[test]
fn a_node_of_the_configuration_shows_its_own_when_its_sources_fail() {
    let (mut node, plugins) = start(HOUSEHOLD);
    node.advance(Duration::from_millis(100));
    plugins.offline.set(true);
    let stories = listed(&mut node, &list("kids", Some("stories")));
    assert_eq!(nodes(&stories), [("more", "Więcej")]);
    assert_eq!(paths(&stories), ["trojka"]);
}

/// What `tree.list` lists is not kept beside what the surfaces listed: the node does not grow with what a client
/// explores, and what a screen listed for an account is not taken as listed for another.
#[test]
fn what_the_api_lists_is_not_kept_with_what_surfaces_list() {
    let (mut node, plugins) = start(HOUSEHOLD);
    plugins.changed.set(Some(|| catalogue_with_many(150)));
    let known = node.entries_known();
    let page = ListTree {
        limit: Some(100),
        ..list("catalogue", Some("many"))
    };
    let listed = listed(&mut node, &page);
    assert_eq!(listed.items.len(), 100);
    assert_eq!(listed.items[0].path, "many/1");
    assert_eq!(node.entries_known(), known);
}

/// While a tree answers, a page holds what it listed and not what the cache kept beyond it, so that the positions the
/// cursors count do not move when the tree's later pages come: the cache stands in only for a tree that does not
/// answer.
#[test]
fn a_page_holds_what_the_tree_listed_while_it_answers() {
    use jukelet_plugin_simulators::Node as Entry;
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("tree-list")
        .join("stable");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let config = parse(&document, "home.yaml").unwrap();
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let plugins = Simulators::default();
    plugins.changed.set(Some(|| catalogue_with_many(150)));
    let mut node = Node::start_cached(&folder, store, cache, &config, &plugins, None)
        .expect("the node starts");
    let page = ListTree {
        limit: Some(40),
        ..list("catalogue", Some("many"))
    };
    let _ = node.list_tree(&Caller::local(), &page);
    node.advance(Duration::from_secs(1));
    assert_eq!(listed(&mut node, &page).items[0].path, "many/1");
    // The first entry is gone from the tree; the cache still has it.
    node.advance(Duration::from_secs(6 * 60));
    plugins.changed.set(Some(|| {
        let track = |n: u64| {
            let id = format!("many/{n}");
            Entry::track(&id, &id, stream(&format!("https://service.example/{id}")))
        };
        jukelet_plugin_simulators::SimulatedSource::new(vec![Entry::folder(
            "many",
            "Many",
            (2..=150).map(track).collect(),
        )])
    }));
    let first = node.list_tree(&Caller::local(), &page).unwrap();
    assert_eq!((first.state, first.items.len()), (TreeState::Pending, 0));
    node.advance(Duration::from_secs(1));
    let first = listed(&mut node, &page);
    assert_eq!(
        (first.items[0].path.as_str(), first.kept),
        ("many/2", false)
    );
    assert_eq!(
        listed(
            &mut node,
            &ListTree {
                cursor: Some("40".into()),
                ..page
            }
        )
        .items[0]
            .path,
        "many/42"
    );
}

/// A listing that goes on as the source's requests allow is not given up after ten seconds: a client that asks
/// seldom gets a page that needs more requests than ten seconds give, `pending` until then.
#[test]
fn a_listing_that_goes_on_is_not_given_up() {
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(|| catalogue_with_many(300)));
    // Its child nodes and three pages of entries: four requests, one for each time the client asks.
    let page = ListTree {
        cursor: Some("200".into()),
        limit: Some(40),
        ..list("catalogue", Some("many"))
    };
    for _ in 0..3 {
        let answer = node.list_tree(&Caller::local(), &page).unwrap();
        assert_eq!((answer.state, answer.items.len()), (TreeState::Pending, 0));
        node.advance(Duration::from_secs(11));
    }
    let answer = listed(&mut node, &page);
    assert_eq!(
        (answer.items[0].path.as_str(), answer.next.as_deref()),
        ("many/201", Some("240"))
    );
}

/// A long way the node must list itself is seen however many listings the node keeps: each node of it seen to list
/// the next stays seen while the client asks again, one request a second, and the node is listed in the end.
#[test]
fn a_long_way_is_seen_in_the_end() {
    use jukelet_plugin_simulators::Node as Entry;
    let document = HOUSEHOLD.replace(
        "  catalogue: { plugin: simulated-source }\n",
        "  catalogue: { plugin: simulated-source, requests-per-second: 1 }\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.changed.set(Some(|| {
        let mut below = Entry::folder(
            "d12",
            "Deep",
            vec![Entry::track(
                "end",
                "End",
                stream("https://service.example/end"),
            )],
        );
        for depth in (1..=11).rev() {
            below = Entry::folder(&format!("d{depth}"), "Down", vec![below]);
        }
        jukelet_plugin_simulators::SimulatedSource::new(vec![below])
    }));
    let via: Vec<String> = (1..=11).rev().map(|depth| format!("d{depth}")).collect();
    let deep = ListTree {
        via: Some(serde_json::to_string(&via).unwrap()),
        ..list("catalogue", Some("d12"))
    };
    let mut answer = node.list_tree(&Caller::local(), &deep).unwrap();
    for _ in 0..40 {
        if answer.state == TreeState::Listed {
            break;
        }
        node.advance(Duration::from_secs(1));
        answer = node.list_tree(&Caller::local(), &deep).unwrap();
    }
    assert_eq!(
        (answer.state, paths(&answer)),
        (TreeState::Listed, vec!["end"])
    );
}
