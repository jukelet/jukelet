//! Entering a container on a node (F-BEH-2): the node asks the item's source for its entries, shows them on a list of
//! their own, plays an entry from there, and names the list after the container in the API.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_domain::screen::ScreenId;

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
        .screen(&Screen {
            surface: "deck".parse().unwrap(),
        })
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
