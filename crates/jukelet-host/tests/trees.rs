//! Exploring a source's tree on a node (D49, ADR 0032): a placement `explore` opens a screen of the tree's roots or of
//! a node, made of what the source's tree lists, and an entry plays from there.

mod common;

use common::*;
use jukelet_api::surface::{Live, Screen, Shown};
use jukelet_core::Event;
use jukelet_domain::screen::ScreenId;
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
        .screen(&Screen {
            surface: "deck".parse().unwrap(),
        })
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
    for _ in 0..3 {
        home.node.advance(Duration::from_millis(20));
        home.node.pump();
    }
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
    assert_eq!(home.node.take_log(), Vec::<String>::new());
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
    home.node.advance(Duration::from_millis(500));
    home.node.pump();
    assert_eq!(shown(&home).screen.to_string(), "@tree/catalogue/sam");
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
