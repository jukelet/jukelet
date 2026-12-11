//! Exploring a source's tree on a node (D49, ADR 0032): a placement `explore` opens a screen of the tree's roots or of
//! a node, made of what the source's tree lists, and an entry plays from there.

mod common;

use common::*;
use jukelet_api::surface::{Live, Screen, Shown};
use jukelet_core::Event;
use jukelet_domain::screen::ScreenId;
use jukelet_host::caller::Caller;
use std::time::Duration;

/// A home screen with a way into the tree of the simulated catalogue, whose only node is the folder "Strażak Sam".
const DOCUMENT: &str = r#"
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
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      all: { order: 10, explore: catalogue, label: Everything }
      sam: { order: 20, explore: catalogue/sam }
"#;

fn shown(home: &Household) -> Shown {
    (home.node)
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen")
}

fn labels(shown: &Shown) -> Vec<&str> {
    (shown.keys.iter())
        .map(|key| key.label.as_str())
        .filter(|label| !label.is_empty())
        .collect()
}

#[test]
fn the_roots_of_a_tree_open_a_node_whose_entry_plays() {
    let mut home = household(DOCUMENT);
    assert_eq!(labels(&shown(&home)), ["Everything", "sam"]);
    home.press(0, 0);
    let roots = shown(&home);
    assert_eq!(roots.screen.to_string(), "@tree/catalogue");
    assert_eq!(roots.name, "Everything", "named as the key that opened it");
    assert_eq!(labels(&roots), ["Strażak Sam"]);
    // The node is the second key, after "back".
    home.press(0, 1);
    let sam = shown(&home);
    assert_eq!(sam.screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(sam.name, "Strażak Sam");
    assert_eq!(labels(&sam), ["Wielki pożar"]);
    let events = home.press(0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
    assert!(home.output.borrow().taken("tab").is_some());
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn a_tree_that_answers_later_is_asked_again_until_it_lists() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(3);
    home.press(0, 1);
    assert_eq!(
        shown(&home).screen,
        ScreenId::Library("stories".parse().unwrap())
    );
    // The tree did not answer at once: the key is busy from the press on, before the node's next tick (ADR 0038).
    assert_eq!(shown(&home).keys[1].live, Live::Starting);
    for _ in 0..3 {
        home.node.advance(Duration::from_millis(20));
        home.node.pump();
    }
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// A list there at once opens without the busy mark: the surface is handed the new screen's keys and nothing before
/// them, so that a press on a folder costs no picture more than the screen (ADR 0038, NF-PERF-1).
#[test]
fn a_tree_that_lists_at_once_opens_without_the_busy_mark() {
    let mut home = household(DOCUMENT);
    let before = home.surface.borrow().received("deck");
    home.press(0, 1);
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
    // The two keys the node's screen changes, "back" and the story, each handed once.
    assert_eq!(home.surface.borrow().received("deck") - before, 2);
}

#[test]
fn a_tree_out_of_reach_marks_the_key_and_says_why() {
    let mut home = household(DOCUMENT);
    home.plugins.offline.set(true);
    home.press(0, 1);
    let shown = shown(&home);
    assert_eq!(shown.screen, ScreenId::Library("stories".parse().unwrap()));
    assert_eq!(shown.keys[1].live, Live::Refused);
    assert_eq!(
        home.node.take_log(),
        [
            "the tree of source 'catalogue' did not list the node 'sam': Unreachable(\"the catalogue does not answer\")"
        ]
    );
}

/// A list that does not come within the time a listing is waited for: the busy key gives way to the refusal's mark.
#[test]
fn a_busy_key_whose_list_does_not_come_is_marked_refused() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(u32::MAX);
    home.press(0, 1);
    assert_eq!(shown(&home).keys[1].live, Live::Starting);
    home.node
        .advance(jukelet_host::node::LISTING_WAIT + Duration::from_millis(20));
    home.node.pump();
    assert_eq!(shown(&home).keys[1].live, Live::Refused);
}

#[test]
fn a_tree_given_up_by_another_press_is_not_asked_for_again() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(u32::MAX);
    home.press(0, 1);
    // An empty key: a press that changes nothing, but leaves the node unopened.
    home.press(1, 2);
    home.plugins.waiting.set(1);
    home.node
        .advance(jukelet_host::node::LISTING_WAIT + Duration::from_millis(20));
    home.node.pump();
    assert_eq!(
        home.plugins.waiting.get(),
        1,
        "the tree was not asked again"
    );
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn exploration_asks_a_source_no_more_often_than_its_requests_a_second() {
    let document = DOCUMENT.replace(
        "catalogue: { plugin: simulated-source }",
        "catalogue: { plugin: simulated-source, requests-per-second: 2 }",
    );
    let mut home = household(&document);
    // The node's child nodes and its entries take the two requests of the second.
    home.press(0, 1);
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
    // Playing is not exploration: it does not wait for the source's budget.
    let events = home.press(0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { .. }]),
        "{events:?}"
    );
    home.press(0, 0);
    home.press(0, 1);
    assert_eq!(
        shown(&home).screen,
        ScreenId::Library("stories".parse().unwrap()),
        "the node waits for the source's budget"
    );
    // Half a second gives a request: the child nodes are asked, and the entries wait for the next.
    home.node.advance(Duration::from_millis(500));
    home.node.pump();
    assert_eq!(shown(&home).screen.to_string(), "stories");
    home.node.advance(Duration::from_millis(500));
    home.node.pump();
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(labels(&shown(&home)), ["Wielki pożar"]);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn a_change_of_the_requests_a_second_alone_keeps_the_source_it_had() {
    let mut home = household(DOCUMENT);
    let created = home.plugins.sources.get();
    let document = DOCUMENT.replace(
        "catalogue: { plugin: simulated-source }",
        "catalogue: { plugin: simulated-source, requests-per-second: 1 }",
    );
    let config =
        jukelet_host::config::parse(&document, "home.yaml").expect("the document is valid");
    assert_eq!(home.node.apply(&config, &home.plugins), Ok(true));
    assert_eq!(
        home.plugins.sources.get(),
        created,
        "the plugin was not made again"
    );
    home.press(0, 1);
    home.press(0, 0);
    home.press(0, 1);
    assert_eq!(
        shown(&home).screen,
        ScreenId::Library("stories".parse().unwrap()),
        "the new rate counts at once"
    );
}

fn cache_folder(test: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("tree-cache")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The catalogue with a second story in the folder "Strażak Sam".
fn grown() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    SimulatedSource::new(vec![Entry::folder(
        "sam",
        "Strażak Sam",
        vec![
            Entry::track("sam/1", "Wielki pożar", stream("http://files/sam-1.mp3")),
            Entry::track("sam/2", "Kot na drzewie", stream("http://files/sam-2.mp3")),
        ],
    )])
}

#[test]
fn a_node_listed_once_is_shown_as_the_cache_kept_it_while_its_source_is_out_of_reach() {
    let folder = cache_folder("out-of-reach");
    let mut first = household_in(DOCUMENT, &folder, Simulators::default());
    first.press(0, 1);
    assert_eq!(labels(&shown(&first)), ["Wielki pożar"]);
    drop(first);
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.node.take_log();
    home.press(0, 1);
    let sam = shown(&home);
    assert_eq!(sam.screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(labels(&sam), ["Wielki pożar"]);
    assert_eq!(
        home.node.take_log(),
        [
            "the tree of source 'catalogue' did not list the node 'sam': Unreachable(\"the catalogue does not answer\"); \
             it is shown as the cache kept it"
        ]
    );
    // What the cache kept plays as what the source listed would.
    let events = home.press(0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
}

#[test]
fn a_node_is_shown_at_once_as_the_cache_kept_it_and_again_as_its_source_answers() {
    let folder = cache_folder("at-once");
    let mut first = household_in(DOCUMENT, &folder, Simulators::default());
    first.press(0, 1);
    drop(first);
    let mut home = household_in(DOCUMENT, &folder, Simulators::default());
    home.plugins.waiting.set(2);
    home.plugins.changed.set(Some(grown));
    home.press(0, 1);
    let sam = shown(&home);
    assert_eq!(
        sam.screen.to_string(),
        "@tree/catalogue/sam",
        "shown at once"
    );
    assert_eq!(labels(&sam), ["Wielki pożar"]);
    for _ in 0..2 {
        home.node.advance(Duration::from_millis(20));
        home.node.pump();
    }
    assert_eq!(labels(&shown(&home)), ["Wielki pożar", "Kot na drzewie"]);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
    // The cache now holds what the source answered.
    drop(home);
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.press(0, 1);
    assert_eq!(labels(&shown(&home)), ["Wielki pożar", "Kot na drzewie"]);
}

#[test]
fn a_node_never_listed_is_refused_while_its_source_is_out_of_reach_even_with_a_cache() {
    let folder = cache_folder("never-listed");
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.press(0, 1);
    let shown = shown(&home);
    assert_eq!(shown.screen, ScreenId::Library("stories".parse().unwrap()));
    assert_eq!(shown.keys[1].live, Live::Refused);
}

/// The folder "Strażak Sam" with 250 stories.
fn long() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    let stories = (1..=250)
        .map(|n| {
            Entry::track(
                &format!("sam/{n}"),
                &format!("Story {n}"),
                stream("http://files/sam.mp3"),
            )
        })
        .collect();
    SimulatedSource::new(vec![Entry::folder("sam", "Strażak Sam", stories)])
}

#[test]
fn a_long_node_opens_with_its_first_page_and_the_next_comes_before_the_surface_reaches_it() {
    let mut home = household(DOCUMENT);
    home.plugins.changed.set(Some(long));
    home.press(0, 1);
    let sam = shown(&home);
    // The key that searches the node by letters comes after "back" (D122).
    assert_eq!(labels(&sam), ["Story 1", "Story 2"]);
    let first = sam.pages;
    // A page of the source, 100 entries, at two to four a page of the deck.
    assert_eq!(first, 26);
    // The key "➡" pages on; one page short of the end, the source's next page is asked.
    while shown(&home).page + 3 < first {
        home.press(1, 2);
        assert_eq!(shown(&home).pages, first, "nothing more is asked before");
    }
    home.press(1, 2);
    let near = shown(&home);
    assert_eq!(near.page, first - 2);
    assert!(
        near.pages > first + 20,
        "the second page of the source is there before the deck reaches it"
    );
    while shown(&home).page + 1 < shown(&home).pages {
        home.press(1, 2);
    }
    let last = shown(&home);
    assert_eq!(labels(&last).last(), Some(&"Story 250"));
    // Each page of the source was asked once: the child nodes, and three pages of entries.
    assert_eq!(home.plugins.paged.get(), 4);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn entries_that_do_not_come_after_child_nodes_that_did_are_shown_as_the_cache_kept_them() {
    let folder = cache_folder("entries-away");
    let mut first = household_in(DOCUMENT, &folder, Simulators::default());
    first.press(0, 1);
    drop(first);
    // The child nodes are listed at once, as a radio directory's categories are, and the entries do not come.
    let plugins = Simulators::default();
    plugins.entries_away.set(true);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.node.take_log();
    home.press(0, 1);
    let sam = shown(&home);
    assert_eq!(sam.screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(labels(&sam), ["Wielki pożar"], "the screen is not emptied");
    assert_eq!(
        home.node.take_log(),
        [
            "the tree of source 'catalogue' did not list the node 'sam': Unreachable(\"the entries do not come\"); \
             what it did not list is shown as the cache kept it"
        ]
    );
    drop(home);
    // What failed did not take the place of what the cache held.
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.press(0, 1);
    assert_eq!(labels(&shown(&home)), ["Wielki pożar"]);
}

#[test]
fn a_container_that_plays_does_not_wait_for_the_budget_of_exploration() {
    let document = DOCUMENT
        .replace(
            "catalogue: { plugin: simulated-source }",
            "catalogue: { plugin: simulated-source, requests-per-second: 1 }",
        )
        .replace(
            "      sam: { order: 20, explore: catalogue/sam }\n",
            "      sam: { order: 20, explore: catalogue/sam }\n      \
             folder: { order: 30, item: { source: catalogue, path: sam } }\nbehaviours:\n  folder:\n    \
             core.on-enter: play\n",
        );
    let mut home = household(&document);
    // The node takes the one request of the second, and waits for the next.
    home.press(0, 1);
    assert_eq!(shown(&home).screen.to_string(), "stories");
    let events = home.press(0, 2);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
}

/// The folder "Strażak Sam" with a season in it and a story, and, grown, a second story.
fn seasons() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    SimulatedSource::new(vec![Entry::folder(
        "sam",
        "Strażak Sam",
        vec![
            Entry::folder(
                "sam/s1",
                "Sezon 1",
                vec![Entry::track(
                    "sam/s1/1",
                    "Wielki pożar",
                    stream("http://files/s1-1.mp3"),
                )],
            ),
            Entry::track("sam/2", "Kot na drzewie", stream("http://files/sam-2.mp3")),
        ],
    )])
}

fn seasons_grown() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    SimulatedSource::new(vec![Entry::folder(
        "sam",
        "Strażak Sam",
        vec![
            Entry::folder(
                "sam/s1",
                "Sezon 1",
                vec![Entry::track(
                    "sam/s1/1",
                    "Wielki pożar",
                    stream("http://files/s1-1.mp3"),
                )],
            ),
            Entry::track("sam/2", "Kot na drzewie", stream("http://files/sam-2.mp3")),
            Entry::track("sam/3", "Most", stream("http://files/sam-3.mp3")),
        ],
    )])
}

#[test]
fn a_node_shown_as_kept_is_renewed_although_a_child_node_was_opened_meanwhile() {
    let folder = cache_folder("renewed-behind");
    let first = Simulators::default();
    first.changed.set(Some(seasons));
    let mut first = household_in(DOCUMENT, &folder, first);
    first.press(0, 1);
    assert_eq!(labels(&shown(&first)), ["Sezon 1", "Kot na drzewie"]);
    drop(first);
    let plugins = Simulators::default();
    plugins.changed.set(Some(seasons_grown));
    plugins.waiting.set(2);
    let mut home = household_in(DOCUMENT, &folder, plugins);
    home.press(0, 1);
    assert_eq!(
        labels(&shown(&home)),
        ["Sezon 1", "Kot na drzewie"],
        "as the cache kept it"
    );
    // The season is opened before the source answered for the node above it.
    home.press(0, 1);
    for _ in 0..3 {
        home.node.advance(Duration::from_millis(20));
        home.node.pump();
    }
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam/s1");
    home.press(0, 0);
    assert_eq!(labels(&shown(&home)), ["Sezon 1", "Kot na drzewie", "Most"]);
}

/// The folder "Strażak Sam" with `count` stories named by numbers, and among them, at `at`, three named by words.
fn named_among(count: usize, at: usize) -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    let names = ["Lis i kot", "Łoś", "Wielki pożar"];
    let stories = (1..=count)
        .map(|n| {
            let name = match n.checked_sub(at) {
                Some(index) if index < names.len() => names[index].to_owned(),
                _ => format!("{n}"),
            };
            Entry::track(&format!("sam/{n}"), &name, stream("http://files/sam.mp3"))
        })
        .collect();
    SimulatedSource::new(vec![Entry::folder("sam", "Strażak Sam", stories)])
}

fn twenty() -> jukelet_plugin_simulators::SimulatedSource {
    named_among(20, 5)
}

fn beyond_what_is_listed() -> jukelet_plugin_simulators::SimulatedSource {
    named_among(520, 510)
}

#[test]
fn a_node_is_searched_by_the_letters_of_what_its_tree_lists_and_what_is_found_plays() {
    let document = DOCUMENT.replace("profiles:\n", "household: { language: pl }\nprofiles:\n");
    let mut home = household(&document);
    home.plugins.changed.set(Some(twenty));
    home.press(0, 1);
    // "Back", the key that searches, then the stories.
    home.press(0, 1);
    let letters = shown(&home);
    assert_eq!(letters.screen.to_string(), "@letters//catalogue/sam");
    // Every story is listed: only the letters that start a word are there. With "Ł" they take more than six keys, and
    // the base letters do not: "L" finds "Łoś" too.
    assert_eq!(labels(&letters), ["I", "K", "L", "P", "W"]);
    home.press(1, 0);
    let found = shown(&home);
    assert_eq!(found.screen.to_string(), "@found/L/catalogue/sam");
    assert_eq!(labels(&found), ["Lis i kot", "Łoś"]);
    let events = home.press(0, 2);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/5")),
        "{events:?}"
    );
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn a_node_longer_than_what_is_listed_asks_its_tree_what_it_finds_for_the_first_letter() {
    let mut home = household(DOCUMENT);
    home.plugins.changed.set(Some(beyond_what_is_listed));
    home.press(0, 1);
    home.press(0, 1);
    // The first 500 stories are listed, not all: every letter is there, in groups on five keys (D121).
    let letters = shown(&home);
    assert_eq!(
        labels(&letters),
        ["ABCDEF", "GHIJK", "LMNOP", "QRSTU", "VWXYZ"]
    );
    log_is(
        &mut home,
        &["source 'catalogue', node 'sam': only its first 500 entries are listed"],
    );
    home.press(1, 0);
    assert_eq!(
        shown(&home).screen.to_string(),
        "@letters/:LMNOP/catalogue/sam"
    );
    assert_eq!(labels(&shown(&home)), ["L", "M", "N", "O", "P"]);
    // "L" asks the tree for the words that start with it: what it finds is beyond what was listed.
    let paged = home.plugins.paged.get();
    home.press(0, 1);
    assert_eq!(
        home.plugins.paged.get(),
        paged + 1,
        "one page of what 'L' finds"
    );
    let found = shown(&home);
    assert_eq!(found.screen.to_string(), "@found/L/catalogue/sam");
    assert_eq!(labels(&found), ["Lis i kot"]);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// The folder "Strażak Sam" with 700 stories named by numbers but for 150 called "Lis", from the 511th.
fn many_found_beyond_what_is_listed() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    let stories = (1..=700)
        .map(|n| {
            let name = match n {
                511..=660 => format!("Lis {n}"),
                _ => format!("{n}"),
            };
            Entry::track(&format!("sam/{n}"), &name, stream("http://files/sam.mp3"))
        })
        .collect();
    SimulatedSource::new(vec![Entry::folder("sam", "Strażak Sam", stories)])
}

#[test]
fn a_tree_that_waits_with_a_further_page_of_what_a_letter_finds_is_asked_for_that_page() {
    let mut home = household(DOCUMENT);
    home.plugins
        .changed
        .set(Some(many_found_beyond_what_is_listed));
    home.press(0, 1);
    home.press(0, 1);
    home.press(1, 0);
    log_is(
        &mut home,
        &["source 'catalogue', node 'sam': only its first 500 entries are listed"],
    );
    // The tree answers the first page of what "L" finds, and `timeout` to the second, twice.
    home.plugins.searching.set(2);
    let paged = home.plugins.paged.get();
    home.press(0, 1);
    assert_eq!(
        shown(&home).screen.to_string(),
        "@letters/:LMNOP/catalogue/sam"
    );
    // Within the source's budget of 10 requests a second, which listing the node spent.
    for _ in 0..10 {
        home.node.advance(Duration::from_millis(200));
        home.node.pump();
    }
    // Four pages: the first, the second twice in vain, and the second; the first was not asked again.
    assert_eq!(home.plugins.paged.get(), paged + 4);
    assert_eq!(shown(&home).screen.to_string(), "@found/L/catalogue/sam");
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn what_a_letter_finds_before_its_tree_stops_answering_is_shown_and_said() {
    let mut home = household(DOCUMENT);
    home.plugins
        .changed
        .set(Some(many_found_beyond_what_is_listed));
    home.press(0, 1);
    home.press(0, 1);
    home.press(1, 0);
    home.node.take_log();
    home.plugins.searching.set(u32::MAX);
    home.press(0, 1);
    for _ in 0..11 {
        home.node.advance(Duration::from_secs(1));
        home.node.pump();
    }
    log_is(
        &mut home,
        &[
            "the tree of source 'catalogue' did not search the node 'sam' for 'L' within 10 s; what it found so far is \
           shown, and what was listed",
        ],
    );
    let found = shown(&home);
    assert_eq!(found.screen.to_string(), "@found/L/catalogue/sam");
    assert_eq!(labels(&found)[..2], ["Lis 511", "Lis 512"]);
}

#[test]
fn a_letter_on_a_long_node_whose_tree_does_not_search_narrows_what_was_listed() {
    let mut home = household(DOCUMENT);
    home.plugins.changed.set(Some(|| named_among(520, 5)));
    home.plugins.unsearched.set(true);
    home.press(0, 1);
    home.press(0, 1);
    home.press(1, 0);
    home.node.take_log();
    // One question, which the tree answers that it does not search; the node is not listed again.
    let paged = home.plugins.paged.get();
    home.press(0, 1);
    assert_eq!(home.plugins.paged.get(), paged + 1);
    let found = shown(&home);
    assert_eq!(found.screen.to_string(), "@found/L/catalogue/sam");
    // English letters: "L" does not find "Łoś".
    assert_eq!(labels(&found), ["Lis i kot"]);
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn a_node_cut_short_within_the_last_page_it_lists_is_not_taken_as_whole() {
    let mut home = household(DOCUMENT);
    home.plugins.changed.set(Some(beyond_what_is_listed));
    // Pages of 99: the sixth brings the node to 520, of which 5 are past the 500 it lists.
    home.plugins.short.set(true);
    home.press(0, 1);
    home.press(0, 1);
    log_is(
        &mut home,
        &["source 'catalogue', node 'sam': only its first 500 entries are listed"],
    );
    // Every letter, as for a node that is not whole, although the tree said no more after that page.
    assert_eq!(
        labels(&shown(&home)),
        ["ABCDEF", "GHIJK", "LMNOP", "QRSTU", "VWXYZ"]
    );
}

/// Says that the node logged exactly these lines since it was last asked.
fn log_is(home: &mut Household, lines: &[&str]) {
    assert_eq!(
        home.node.take_log(),
        lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_profile_whose_language_has_no_alphabet_searches_with_the_latin_letters_and_it_is_said() {
    let document = DOCUMENT.replace("profiles:\n", "household: { language: tlh }\nprofiles:\n");
    let mut home = household(&document);
    log_is(
        &mut home,
        &[
            "profile 'family': there is no alphabet of the language 'tlh'; it searches by letters with those of 'en'",
        ],
    );
    home.plugins.changed.set(Some(twenty));
    home.press(0, 1);
    home.press(0, 1);
    assert_eq!(labels(&shown(&home)), ["I", "K", "L", "P", "W"]);
    // "Ł" is no Latin letter, and does not decompose: "L" does not find "Łoś".
    home.press(1, 0);
    assert_eq!(labels(&shown(&home)), ["Lis i kot"]);
}

#[test]
fn a_node_a_rule_denies_keeps_its_key_with_a_lock_and_a_press_is_refused_with_the_rule() {
    let document = DOCUMENT.to_owned()
        + r#"
rules:
  no-sam:
    scope: household
    then:
      - restrict: { explore: deny, nodes: [catalogue/sam] }
"#;
    let mut home = household(&document);
    let start = shown(&home);
    assert_eq!(labels(&start), ["Everything", "sam"]);
    assert!(start.keys[1].text.contains("locked"), "{:?}", start.keys[1]);
    assert!(!start.keys[0].text.contains("locked"));
    home.node.take_log();
    let events = home.press(0, 1);
    assert!(
        (events.iter()).any(
            |event| matches!(event, Event::ExploreRefused { rule, .. } if rule.to_string() == "no-sam")
        ),
        "{events:?}"
    );
    let refused = shown(&home);
    assert_eq!(refused.screen.to_string(), "stories");
    assert_eq!(refused.keys[1].live, Live::Refused);
    assert_eq!(
        home.node.take_log(),
        [
            "the rule 'no-sam' does not let 'catalogue/sam' be explored now; the key was refused (lock)"
        ]
    );
    // The top of the tree opens, without the denied node.
    home.press(0, 0);
    assert_eq!(labels(&shown(&home)), Vec::<&str>::new());
}
