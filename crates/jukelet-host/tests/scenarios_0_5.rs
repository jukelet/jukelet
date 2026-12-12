//! The scenarios of milestone 0.5 (`docs/scenarios.md`), each as far as the node has what it needs.

mod common;

use common::*;
use jukelet_api::history::{List, Listened, Recording};
use jukelet_api::station::SwitchProfile;
use jukelet_host::caller::Caller;
use jukelet_host::node::Node;

/// The living room of S-08: the household keeps history, and Dad's profile does not.
const LIVING_ROOM: &str = r#"
schema: 1
household: { history: true }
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
    selectable-profiles: [family, dad]
profiles:
  family: { name: Rodzina, home: home }
  dad: { name: Tata, home: home, history: false }
screens:
  home:
    name: Home
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

fn switch_to(node: &mut Node, profile: &str) {
    let switch = SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: profile.parse().unwrap(),
    };
    node.switch_profile(&Caller::local(), &switch).unwrap();
}

fn history(node: &mut Node, profile: &str) -> Listened {
    let query = List {
        profile: profile.parse().unwrap(),
        from: None,
        to: None,
        after: None,
    };
    node.history_list(&Caller::local(), &query).unwrap()
}

/// Presses the story and lets the speaker play it.
fn play_the_story(home: &mut Household) {
    home.press(0, 0);
    home.tick();
    home.tick();
}

/// S-08, the private profile: of it, the criterion of history. Dad's profile has history switched off, so nothing he
/// plays is in his history or in the family's, and his history says it is not recorded; what the family plays after
/// him is recorded as the family's.
#[test]
fn s_08_nothing_a_profile_without_history_plays_is_recorded() {
    let mut home = household(LIVING_ROOM);
    switch_to(&mut home.node, "dad");
    play_the_story(&mut home);
    assert!(
        home.output.borrow().current("tab").is_some(),
        "Dad's story plays"
    );
    let dad = history(&mut home.node, "dad");
    assert_eq!((dad.state, dad.plays.len()), (Recording::NotRecorded, 0));
    assert!(history(&mut home.node, "family").plays.is_empty());

    switch_to(&mut home.node, "family");
    play_the_story(&mut home);
    let family = history(&mut home.node, "family");
    assert_eq!((family.state, family.plays.len()), (Recording::Recorded, 1));
    assert!(history(&mut home.node, "dad").plays.is_empty());
}
