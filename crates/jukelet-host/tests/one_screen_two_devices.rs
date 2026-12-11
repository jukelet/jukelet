//! S-18, from the configuration document to two simulated decks: the "Stories" screen with 34 entries is attached
//! to Mia's and Leo's profiles, each on a station of its own. Mia's XL of 32 keys uses the screen's variant for it
//! and pages with the slots of the household's template; Leo's Mini of 6 keys, simulated (D31 of the plan of 0.2),
//! falls back to the automatic layout and has more pages. Neither loses an entry, a story added once shows on both
//! without a restart, and the API names both profiles as the screen's users (F-SCR-1 to F-SCR-4, F-CFG-1).

mod common;

use common::*;
use jukelet_api::screen::Users;
use jukelet_api::surface::{Press, Screen};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The household of S-18 with `stories` stories.
fn household_with(stories: usize) -> String {
    let mut document = String::from(
        r#"schema: 1
outputs:
  mia-room: { plugin: simulated-output }
  leo-room: { plugin: simulated-output }
household: { layout-template: navigation }
templates:
  navigation:
    slots:
      back: { anchor: bottom-left, action: nav.back }
      earlier: { anchor: "row -1, column -2", action: nav.previous-page }
      later: { anchor: bottom-right, action: nav.next-page }
stations:
  leo-room:
    surfaces: [{ plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72, id: mini } }]
    output: leo-room/speaker
    default-profile: leo
  mia-room:
    surfaces: [{ plugin: virtual-surface, settings: { rows: 4, columns: 8, size: 72, id: xl } }]
    output: mia-room/speaker
    default-profile: mia
    selectable-profiles: [mia, dad]
profiles:
  mia: { name: Mia, home: start, screens: [start, stories] }
  leo: { name: Leo, home: start, screens: [start, stories] }
  dad: { name: Tata, home: start, screens: [start] }
screens:
  start:
    name: Start
    placements:
      to-stories: { order: 0, screen: stories, label: Bajki }
  stories:
    name: Bajki
    layout:
      mode: fixed
      variants:
        8x4: { story-34: [1, 1] }
    placements:
"#,
    );
    for n in 1..=stories {
        document.push_str(&format!(
            "      story-{n}: {{ order: {n}, label: Story {n} }}\n"
        ));
    }
    document
}

/// The keys a deck shows in words, and its page and pages, as the API says them.
fn shown(node: &Node, surface: &str) -> (Vec<String>, u32, u32) {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key(surface),
            },
        )
        .unwrap();
    let keys = shown.keys.into_iter().map(|key| key.text).collect();
    (keys, shown.page, shown.pages)
}

fn press(node: &mut Node, surface: &str, index: usize) {
    let press = Press {
        surface: key(surface),
        key: index as u32,
        gesture: Default::default(),
    };
    node.press(&Caller::local(), &press).unwrap();
    node.pump();
}

/// Opens the stories from the start and walks every page, returning the stories seen, each as often as it was.
fn every_story(node: &mut Node, surface: &str) -> (Vec<Vec<String>>, Vec<String>) {
    press(node, surface, 0);
    let mut pages = Vec::new();
    loop {
        let (keys, page, count) = shown(node, surface);
        pages.push(keys.clone());
        if page + 1 == count {
            break;
        }
        // The template's key to the next page is at the bottom right.
        let next = keys.len() - 1;
        assert_eq!(keys[next], "➡");
        press(node, surface, next);
    }
    let mut stories: Vec<String> = (pages.iter().flatten())
        .filter(|key| key.starts_with("Story "))
        .cloned()
        .collect();
    stories.sort_by_key(|story| story[6..].parse::<usize>().unwrap());
    (pages, stories)
}

fn all_stories(stories: usize) -> Vec<String> {
    (1..=stories).map(|n| format!("Story {n}")).collect()
}

/// Back to the start from the stories, with the template's key at the bottom left.
fn back(node: &mut Node, surface: &str, columns: usize) {
    let (keys, _, _) = shown(node, surface);
    let back = keys.len() - columns;
    assert_eq!(keys[back], "↩");
    press(node, surface, back);
}

#[test]
fn s_18_one_screen_two_devices() {
    let plugins = Simulators::default();
    let config = parse(&household_with(34), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");

    // The XL is laid out as its variant says: the newest story top left, the others flowing around it and the
    // template's slots, on two pages.
    let (xl, stories) = every_story(&mut node, "xl");
    assert_eq!(stories, all_stories(34), "every story once on the XL");
    assert_eq!(xl.len(), 2);
    assert_eq!(xl[0][0], "Story 34");
    assert_eq!(xl[0][1], "Story 1");
    assert_eq!((xl[0][24].as_str(), xl[0][30].as_str()), ("↩", ""));

    // The Mini has no variant: the automatic layout, three stories a page beside the slots, on twelve pages.
    let (mini, stories) = every_story(&mut node, "mini");
    assert_eq!(stories, all_stories(34), "every story once on the Mini");
    assert_eq!(mini.len(), 12);
    assert_eq!(mini[0], ["Story 1", "Story 2", "Story 3", "↩", "", "➡"]);

    // The API names both profiles as the screen's users; Dad, who does not have it, is not one.
    let users = node
        .screen_users(
            &Caller::local(),
            &Users {
                screen: key("stories"),
            },
        )
        .unwrap();
    assert_eq!(users.profiles, [key("leo"), key("mia")]);

    // A user adds a story once: both decks show it, without a restart, and neither loses one.
    back(&mut node, "xl", 8);
    back(&mut node, "mini", 3);
    let added = parse(&household_with(35), "home.yaml").unwrap();
    assert_eq!(node.apply(&added, &plugins), Ok(true));
    let (xl, stories) = every_story(&mut node, "xl");
    assert_eq!(stories, all_stories(35));
    assert_eq!(xl[0][0], "Story 34", "the variant still holds its place");
    let (_, stories) = every_story(&mut node, "mini");
    assert_eq!(stories, all_stories(35));
    let users = node
        .screen_users(
            &Caller::local(),
            &Users {
                screen: key("stories"),
            },
        )
        .unwrap();
    assert_eq!(
        users.profiles,
        [key("leo"), key("mia")],
        "after the change too"
    );
}
