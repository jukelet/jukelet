//! Entering a container on a node (F-BEH-2): the node asks the item's source for its entries, shows them on a list of
//! their own, plays an entry from there, and names the list after the container in the API.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_domain::screen::ScreenId;
use jukelet_host::caller::Caller;
use std::time::Duration;

/// A home screen with the folder "Strażak Sam" of the simulated catalogue, which holds one track.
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
      sam: { order: 10, item: { source: catalogue, path: sam } }
"#;

#[test]
fn a_folder_is_listed_from_its_source_and_its_entry_plays() {
    let mut home = household(DOCUMENT);
    home.press(0, 0);
    let shown = (home.node)
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen");
    assert_eq!(shown.screen, ScreenId::Children(item("sam")));
    assert_eq!(shown.name, "Strażak Sam");
    let labels: Vec<&str> = (shown.keys.iter())
        .map(|key| key.label.as_str())
        .filter(|label| !label.is_empty())
        .collect();
    assert_eq!(labels, ["Wielki pożar"]);
    // The entry is the second key, after "back".
    let events = home.press(0, 1);
    assert!(
        matches!(&events[..], [Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
    assert!(home.output.borrow().taken("tab").is_some());
}

fn shown(home: &Household) -> jukelet_api::surface::Shown {
    (home.node)
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .expect("the deck shows a screen")
}

#[test]
fn a_source_that_answers_later_is_asked_again_until_it_lists() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(3);
    home.press(0, 0);
    assert_eq!(
        shown(&home).screen,
        ScreenId::Library("stories".parse().unwrap())
    );
    for _ in 0..3 {
        home.node.advance(Duration::from_millis(20));
        home.node.pump();
    }
    assert_eq!(shown(&home).screen, ScreenId::Children(item("sam")));
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

#[test]
fn a_source_that_never_lists_marks_the_key_and_says_why() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(u32::MAX);
    home.press(0, 0);
    home.node
        .advance(jukelet_host::node::LISTING_WAIT + Duration::from_millis(20));
    home.node.pump();
    let shown = shown(&home);
    assert_eq!(shown.screen, ScreenId::Library("stories".parse().unwrap()));
    assert_eq!(shown.keys[0].live, jukelet_api::surface::Live::Refused);
    assert_eq!(
        home.node.take_log(),
        [
            "source 'catalogue' did not list the entries of 'Strażak Sam': it did not answer within 10 s"
        ]
    );
}

#[test]
fn a_list_given_up_by_another_press_is_not_asked_for_again() {
    let mut home = household(DOCUMENT);
    home.plugins.waiting.set(u32::MAX);
    home.press(0, 0);
    // An empty key: a press that changes nothing, but leaves the folder unopened.
    home.press(1, 2);
    home.plugins.waiting.set(1);
    home.node
        .advance(jukelet_host::node::LISTING_WAIT + Duration::from_millis(20));
    home.node.pump();
    assert_eq!(
        home.plugins.waiting.get(),
        1,
        "the source was not asked again"
    );
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}
