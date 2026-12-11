//! A search of a source's catalogue through the API (`source.search`; F-SRC-1, F-SRC-5): for the account the profile
//! hears the source with, within the rules that bind it on the station, within the source's requests a second, and
//! with what the source answers while its service is slow, away or asks to wait.

mod common;

use common::*;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::rules::Explain;
use jukelet_api::search::{FoundItem, Search, SearchPage, SearchState};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::time::Duration;

/// A service with two accounts, whose default is `family`; `kid` hears it with `kids`. Beside it, a catalogue without
/// accounts, for rules that name another source.
const SERVICE: &str = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { family: {}, kids: {} }
    default-account: family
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
  family: { name: Rodzina, home: music }
  kid: { name: Dziecko, home: music, behaviours: { core.account.streaming: kids } }
screens:
  music:
    name: Music
    placements:
      tune: { order: 10, item: { source: streaming, path: tune } }
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(external: &str) -> ItemId {
    ItemId::derive(&"simulated-source".parse().unwrap(), external)
}

/// A node of `document` with both accounts of the service signed in.
fn start(document: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(document, "home.yaml").expect("the document is valid");
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

/// A search of the service for `query` by the station's active profile, `family`.
fn search(query: &str) -> Search {
    Search {
        source: key("streaming"),
        query: query.into(),
        types: None,
        station: None,
        profile: None,
        cursor: None,
        limit: None,
    }
}

fn by(profile: &str, query: &str) -> Search {
    Search {
        profile: Some(key(profile)),
        ..search(query)
    }
}

/// What the search found, which must be there at once.
fn found(node: &mut Node, query: &Search) -> SearchPage {
    let page = node
        .search(&Caller::local(), query)
        .expect("the search is answered");
    assert_eq!(page.state, SearchState::Found, "{query:?}");
    page
}

fn paths(page: &SearchPage) -> Vec<&str> {
    page.items.iter().map(|item| item.path.as_str()).collect()
}

fn refused(node: &mut Node, query: &Search) -> Error {
    node.search(&Caller::local(), query)
        .expect_err("the search is refused")
}

/// The source is asked for the account the profile hears it with, under the station's mode: `family` finds what the
/// family's library has and `kid` what the kids' has, each with its own account named in the answer.
#[test]
fn a_search_asks_with_the_account_the_profile_hears_the_source_with() {
    let (mut node, _plugins) = start(SERVICE);
    let family = found(&mut node, &search("Lullaby"));
    assert_eq!(
        (family.station.to_string(), family.profile.to_string()),
        ("demo".to_owned(), "family".to_owned())
    );
    assert_eq!(family.account.as_deref(), Some("family"));
    assert!(family.items.is_empty(), "only the kids have it");
    let kid = found(&mut node, &by("kid", "Lullaby"));
    assert_eq!(kid.account.as_deref(), Some("kids"));
    assert_eq!(paths(&kid), ["library/lullaby"]);
    assert_eq!(paths(&found(&mut node, &search("News"))), ["library/news"]);
    assert!(found(&mut node, &by("kid", "News")).items.is_empty());
}

/// A mode of the station that names another account for the profile is heeded, as a press there would be.
#[test]
fn a_search_asks_with_the_account_the_stations_mode_names() {
    let document = SERVICE.to_owned()
        + "modes:\n  bedtime:\n    name: Sen\n    behaviours: { core.account.streaming: kids }\n";
    let (mut node, _plugins) = start(&document);
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: key("demo"),
            mode: key("bedtime"),
            until: None,
            lasting: None,
        },
    )
    .unwrap();
    let page = found(&mut node, &search("Lullaby"));
    assert_eq!(page.account.as_deref(), Some("kids"));
    assert_eq!(paths(&page), ["library/lullaby"]);
}

/// A page holds at most the limit, the cursor the source gave goes on from there, and each item comes with what a
/// client needs to show it and to place it: its Jukelet identifier, its source and path, its type, whether it opens
/// and whether it plays. What was found is not kept: the node does not know an item that no surface shows.
#[test]
fn a_search_pages_through_what_it_finds_and_describes_each_item() {
    let (mut node, _plugins) = start(SERVICE);
    let first = found(
        &mut node,
        &Search {
            limit: Some(2),
            ..search("song")
        },
    );
    assert_eq!(
        paths(&first),
        ["songs", "songs/1"],
        "the folder of songs too"
    );
    assert_eq!(
        first.items[1],
        FoundItem {
            item: id("songs/1"),
            source: key("streaming"),
            path: "songs/1".into(),
            title: "First song".into(),
            subtitle: None,
            item_type: Some("track".into()),
            opens: false,
            playable: true,
            picture: None,
            denied_by: None,
            badge: None,
        }
    );
    let next = first.next.clone().expect("a page follows");
    let second = found(
        &mut node,
        &Search {
            limit: Some(2),
            cursor: Some(next),
            ..search("song")
        },
    );
    assert_eq!(paths(&second), ["songs/2", "songs/3"]);
    assert_eq!(second.next, None, "the last page");

    // Of a type: a folder opens and does not play.
    let folders = found(
        &mut node,
        &Search {
            types: Some("folder, album".into()),
            ..search("One")
        },
    );
    assert_eq!(paths(&folders), ["band/one"]);
    assert!(folders.items[0].opens && !folders.items[0].playable);
    let artists = found(
        &mut node,
        &Search {
            types: Some("artist".into()),
            ..search("Band")
        },
    );
    assert_eq!(paths(&artists), ["band"]);
    assert_eq!(artists.items[0].item_type.as_deref(), Some("artist"));

    // Nothing of it was kept.
    let explained = node.explain_rules(
        &Caller::local(),
        &Explain {
            station: None,
            profile: None,
            item: Some(id("songs/2")),
        },
    );
    assert_eq!(
        explained.map_err(|error| error.reason),
        Err(Some("no-such-item".into()))
    );
}

/// The address of a picture the source gives is in the answer, for a client to show; a picture the source hands
/// over itself is not.
#[test]
fn a_search_gives_the_address_of_a_picture_its_source_gives() {
    fn covered() -> SimulatedSource {
        SimulatedSource::new(vec![
            Entry::track("cover", "Covered", stream("https://service.example/cover"))
                .with_picture_at("https://images.example/cover.jpg"),
            Entry::folder("plain", "Covered too", Vec::new()),
        ])
    }
    let (mut node, plugins) = start(SERVICE);
    plugins.changed.set(Some(covered));
    let page = found(
        &mut node,
        &Search {
            source: key("catalogue"),
            ..search("Covered")
        },
    );
    assert_eq!(page.account, None, "the catalogue has no accounts");
    let pictures: Vec<Option<&str>> = (page.items.iter())
        .map(|item| item.picture.as_deref())
        .collect();
    assert_eq!(pictures, [Some("https://images.example/cover.jpg"), None]);
}

/// A source that asks its service answers `timeout` until the answer comes: the API says `pending`, and the same
/// query asked again has the page.
#[test]
fn a_search_is_pending_while_its_source_asks_its_service() {
    let (mut node, plugins) = start(SERVICE);
    plugins.waiting.set(2);
    for _ in 0..2 {
        let page = node.search(&Caller::local(), &search("song")).unwrap();
        assert_eq!(
            (page.state, page.items.len(), page.next),
            (SearchState::Pending, 0, None)
        );
        assert_eq!(page.account.as_deref(), Some("family"));
    }
    assert_eq!(paths(&found(&mut node, &search("song"))).len(), 4);
}

/// Each page of a search is a request of exploration, as a page of a tree: with one request a second, a second
/// search at once is `pending`, and a second later it is answered.
#[test]
fn a_search_is_counted_in_the_sources_requests_a_second() {
    let document = SERVICE.replace(
        "    default-account: family\n",
        "    default-account: family\n    requests-per-second: 1\n",
    );
    let (mut node, _plugins) = start(&document);
    found(&mut node, &search("song"));
    let again = node.search(&Caller::local(), &search("song")).unwrap();
    assert_eq!(again.state, SearchState::Pending);
    node.advance(Duration::from_secs(1));
    found(&mut node, &search("song"));
}

/// A rule `explore: deny` that binds the profile and selects any node of the source's own tree refuses its search,
/// naming the rule: one branch denied, or every branch but one. One that names another source's tree, or excepts
/// the whole of this one, does not; neither does a rule for another profile.
#[test]
fn a_rule_that_keeps_the_profile_from_exploring_the_source_refuses_its_search() {
    let with = |restriction: &str| {
        format!(
            "{SERVICE}rules:\n  kid-explores-less:\n    scope: {{ profile: kid }}\n    then:\n      - restrict: \
             {{ explore: deny, {restriction} }}\n"
        )
    };
    for restriction in [
        "nodes: [streaming/library]",
        "except: [streaming/songs]",
        "nodes: [streaming]",
    ] {
        let (mut node, _plugins) = start(&with(restriction));
        let error = refused(&mut node, &by("kid", "song"));
        assert_eq!(
            (error.kind, error.reason.as_deref()),
            (ErrorKind::Restriction, Some("explore-denied")),
            "{restriction}"
        );
        assert!(
            error.message.contains("kid-explores-less"),
            "{}",
            error.message
        );
        // The family is not bound by the kid's rule.
        found(&mut node, &search("song"));
    }
    for restriction in [
        "nodes: [catalogue]",
        "except: [streaming]",
        "nodes: [streaming/library], except: [streaming/library]",
    ] {
        let (mut node, _plugins) = start(&with(restriction));
        found(&mut node, &by("kid", "song"));
    }
}

/// What a rule keeps from the profile is found and marked with the rule and its badge, as its key would be on a
/// device: an item the rule names, what its source keeps inside it, and a type the rule names. Another profile
/// finds the same unmarked.
#[test]
fn what_a_rule_keeps_from_the_profile_is_found_marked() {
    let document = SERVICE.to_owned()
        + r#"rules:
  kid-no-band:
    scope: { profile: kid }
    then:
      - restrict: { play: deny, items: [ { source: streaming, path: band } ] }
"#;
    let (mut node, _plugins) = start(&document);
    let marks = |page: &SearchPage| -> Vec<(String, Option<String>, Option<String>)> {
        (page.items.iter())
            .map(|item| {
                (
                    item.path.clone(),
                    item.denied_by.as_ref().map(ToString::to_string),
                    item.badge.clone(),
                )
            })
            .collect()
    };
    let denied = |path: &str| {
        (
            path.to_owned(),
            Some("kid-no-band".to_owned()),
            Some("lock".to_owned()),
        )
    };
    assert_eq!(
        marks(&found(&mut node, &by("kid", "One"))),
        [
            denied("band/one"),
            denied("band/one/1"),
            denied("band/one/2")
        ]
    );
    assert_eq!(
        marks(&found(&mut node, &by("kid", "Band"))),
        [denied("band")]
    );
    assert_eq!(
        marks(&found(&mut node, &by("kid", "Tune"))),
        [("tune".to_owned(), None, None)]
    );
    assert!(
        (found(&mut node, &search("One")).items.iter()).all(|item| item.denied_by.is_none()),
        "the family is not bound"
    );

    let by_type = SERVICE.to_owned()
        + r#"rules:
  kid-no-tracks:
    scope: { profile: kid }
    then:
      - restrict: { play: deny, types: [track] }
        feedback: { badge: limit }
"#;
    let (mut node, _plugins) = start(&by_type);
    let page = found(&mut node, &by("kid", "One"));
    assert_eq!(
        marks(&page),
        [
            ("band/one".to_owned(), None, None),
            (
                "band/one/1".to_owned(),
                Some("kid-no-tracks".to_owned()),
                Some("limit".to_owned())
            ),
            (
                "band/one/2".to_owned(),
                Some("kid-no-tracks".to_owned()),
                Some("limit".to_owned())
            ),
        ]
    );
}

/// A search needs the account the profile hears the source with to be signed in: one the node knows is signed out
/// is refused without asking the source, and one the source says needs a sign-in before the node learnt it is
/// refused the same. The account of another profile is no matter.
#[test]
fn a_search_needs_the_profiles_account_signed_in() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let calls = plugins.calls.get();
    let error = refused(&mut node, &by("kid", "Lullaby"));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("sign-in-needed"))
    );
    assert!(error.message.contains("'kids'"), "{}", error.message);
    assert_eq!(plugins.calls.get(), calls, "the source was not asked");
    found(&mut node, &search("song"));

    // The family's account runs out before the node has asked the source about its accounts again.
    plugins.accounts.run_out("family");
    let error = refused(&mut node, &search("song"));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("sign-in-needed"))
    );
    assert!(error.message.contains("'family'"), "{}", error.message);
}

/// A wait the service asks for refuses a search with its seconds, and so does the wait the node keeps for the source
/// afterwards; once it is over, the source is asked again.
#[test]
fn a_wait_the_service_asked_for_refuses_a_search_until_it_is_over() {
    let (mut node, plugins) = start(SERVICE);
    plugins.throttle.wait(30);
    let error = refused(&mut node, &search("song"));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("rate-limited"))
    );
    assert!(error.message.contains("30 s"), "{}", error.message);
    plugins.throttle.wait(0);
    let error = refused(&mut node, &search("song"));
    assert_eq!(
        error.reason.as_deref(),
        Some("rate-limited"),
        "the node keeps the wait"
    );
    node.advance(Duration::from_secs(31));
    found(&mut node, &search("song"));
}

/// While a wait the service asked for lasts, a search is told so even when the budget is spent, rather than to ask
/// again; and it spends nothing of the budget, which the device's exploration needs once the wait is over.
#[test]
fn a_wait_is_said_before_the_budget_and_spends_none_of_it() {
    let document = SERVICE.replace(
        "    default-account: family\n",
        "    default-account: family\n    requests-per-second: 1\n",
    );
    let (mut node, plugins) = start(&document);
    plugins.throttle.wait(2);
    assert_eq!(
        refused(&mut node, &search("song")).reason.as_deref(),
        Some("rate-limited"),
        "the service was asked, and asks to wait"
    );
    plugins.throttle.wait(0);
    for _ in 0..3 {
        assert_eq!(
            refused(&mut node, &search("song")).reason.as_deref(),
            Some("rate-limited"),
            "the node keeps the wait, and says it though the budget is spent"
        );
    }
    // The wait is over, and the budget has had a second to fill: the first search is answered, as nothing was spent
    // of it during the wait.
    node.advance(Duration::from_secs(2));
    found(&mut node, &search("song"));
}

/// Words that are only spaces find nothing, and the source is not asked.
#[test]
fn an_empty_query_finds_nothing_without_asking_the_source() {
    let (mut node, plugins) = start(SERVICE);
    let calls = plugins.calls.get();
    for query in ["", "   "] {
        let page = found(&mut node, &search(query));
        assert!(page.items.is_empty() && page.next.is_none(), "{query:?}");
    }
    assert_eq!(plugins.calls.get(), calls);
}

/// What a source gives beyond what was asked, of another type or more than a page holds, is left out.
#[test]
fn what_a_source_gives_beyond_what_was_asked_is_left_out() {
    let (mut node, plugins) = start(SERVICE);
    plugins.loose.set(true);
    let page = found(
        &mut node,
        &Search {
            types: Some("track".into()),
            limit: Some(2),
            ..search("One")
        },
    );
    assert_eq!(paths(&page), ["band/one/1", "band/one/2"]);
    let page = found(
        &mut node,
        &Search {
            limit: Some(1),
            ..search("song")
        },
    );
    assert_eq!(paths(&page), ["songs"]);
}

/// A source out of reach, and one that does not search, are said so.
#[test]
fn a_source_out_of_reach_or_without_a_search_is_said_so() {
    let (mut node, plugins) = start(SERVICE);
    plugins.offline.set(true);
    let error = refused(&mut node, &search("song"));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("unreachable"))
    );
    plugins.offline.set(false);
    plugins.unsearched.set(true);
    let error = refused(&mut node, &search("song"));
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("not-supported"))
    );
}

/// What the node does not have, a type no source finds and a page of no items or of more than 50 are mistakes of
/// the query, refused before the source is asked.
#[test]
fn mistakes_of_a_search_are_refused_before_the_source_is_asked() {
    let (mut node, plugins) = start(SERVICE);
    let calls = plugins.calls.get();
    let mistakes = [
        (
            Search {
                source: key("elsewhere"),
                ..search("song")
            },
            "unknown-source",
        ),
        (
            Search {
                station: Some(key("attic")),
                ..search("song")
            },
            "no-such-station",
        ),
        (by("nobody", "song"), "no-such-profile"),
        (
            Search {
                types: Some("track,series".into()),
                ..search("song")
            },
            "malformed",
        ),
        (
            Search {
                types: Some("tracks".into()),
                ..search("song")
            },
            "malformed",
        ),
        (
            Search {
                limit: Some(0),
                ..search("song")
            },
            "malformed",
        ),
        (
            Search {
                limit: Some(51),
                ..search("song")
            },
            "malformed",
        ),
    ];
    for (query, reason) in mistakes {
        let error = refused(&mut node, &query);
        assert_eq!(
            (error.kind, error.reason.as_deref()),
            (ErrorKind::Validation, Some(reason)),
            "{query:?}"
        );
    }
    assert_eq!(plugins.calls.get(), calls, "the source was not asked");
    let fifty = found(
        &mut node,
        &Search {
            limit: Some(50),
            types: Some(" track , ".into()),
            ..search("song")
        },
    );
    assert_eq!(fifty.items.len(), 3);
    assert!(
        (fifty.items.iter()).all(|item| item.item_type.as_deref() == Some("track")),
        "{fifty:?}"
    );
}
