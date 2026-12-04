//! The node and the accounts of its sources (F-SRC-9, F-SRC-10): what it asks of them, and what it does when a
//! service answers that it needs a sign-in.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_host::config::parse;
use jukelet_host::node::{ACCOUNTS_EVERY, Node};
use std::time::Duration;

/// A service with one account, which is then the account of everyone, and two of its items.
const SERVICE: &str = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { home: {} }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: music }
screens:
  music:
    name: Music
    placements:
      tune: { order: 10, item: { source: streaming, path: tune } }
      song: { order: 20, item: { source: streaming, path: songs/1 }, label: "Song" }
"#;

fn said(node: &Node, column: usize) -> String {
    let surface = "deck".parse().unwrap();
    node.screen(&Screen { surface }).unwrap().keys[column]
        .text
        .clone()
}

fn press(node: &mut Node, plugins: &Simulators, column: u8) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, column).unwrap();
    node.pump();
    node.take_events()
}

fn played(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
}

fn signed_in(node: &Node) -> bool {
    node.overview().sources[0].accounts[0].signed_in
}

/// A node that starts while the only account of a service is not signed in cannot have its items described. Their
/// tiles say what they need from the first image on, with the labels the configuration gives; once the account is
/// signed in, the items are asked for at once and the tiles are whole, without a restart.
#[test]
fn a_node_that_starts_without_the_sign_in_recovers_when_it_is_made() {
    let plugins = Simulators::default();
    plugins.accounts.run_out("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");

    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'tune': it needs a sign-in; it is asked again when an account of it is signed in"
        ),
        "{log}"
    );
    assert!(
        log.contains("the account 'home' of the source 'streaming' is not signed in"),
        "{log}"
    );
    assert!(!signed_in(&node));
    assert_eq!(said(&node, 1), "Song, authorisation needed");
    let song = press(&mut node, &plugins, 1);
    assert!(!played(&song), "{song:?}");
    assert_eq!(
        said(&node, 1),
        "Song, cannot be played, authorisation needed"
    );

    plugins.accounts.sign_in("home");
    node.advance(ACCOUNTS_EVERY);
    assert!(signed_in(&node));
    assert_eq!(said(&node, 0), "Tune");
    assert!(played(&press(&mut node, &plugins, 0)));
    assert!(played(&press(&mut node, &plugins, 1)));
}

/// A sign-in that runs out is learnt at the next asking, [`ACCOUNTS_EVERY`] apart, and not before.
#[test]
fn the_sources_are_asked_for_their_accounts_at_intervals() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert!(signed_in(&node));

    plugins.accounts.run_out("home");
    node.advance(ACCOUNTS_EVERY - Duration::from_millis(1));
    assert!(signed_in(&node), "not asked yet");
    node.advance(Duration::from_millis(1));
    assert!(!signed_in(&node));
    assert_eq!(said(&node, 0), "Tune, authorisation needed");
}

/// An account of the configuration that the source does not name is not signed in: nobody has signed in with it.
#[test]
fn an_account_the_source_does_not_name_is_not_signed_in() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("another");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert!(!signed_in(&node));
    // The service answers, as one of its accounts is signed in; the household's is not.
    assert_eq!(said(&node, 0), "Tune, authorisation needed");
    let tune = press(&mut node, &plugins, 0);
    assert!(!played(&tune), "{tune:?}");
}

/// A source that the configuration gives no accounts is not asked for any, whatever it would say: its tiles wait for
/// no sign-in, and the API lists no accounts for it.
#[test]
fn a_source_without_accounts_in_the_configuration_has_none() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    plugins.accounts.run_out("guests");
    let without = SERVICE.replace("    accounts: { home: {} }\n", "");
    let config = parse(&without, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert!(node.overview().sources.is_empty());
    assert_eq!(said(&node, 0), "Tune");
    assert!(played(&press(&mut node, &plugins, 0)));
}

/// A change of the configuration that gives a source its accounts takes effect at once, without a restart.
#[test]
fn accounts_that_a_change_of_the_configuration_adds_are_asked_for_at_once() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("guests");
    let without = SERVICE.replace("    accounts: { home: {} }\n", "");
    let config = parse(&without, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(said(&node, 0), "Tune");

    let with = parse(SERVICE, "home.yaml").unwrap();
    assert_eq!(node.apply(&with, &plugins), Ok(true));
    assert!(!signed_in(&node));
    assert_eq!(said(&node, 0), "Tune, authorisation needed");
}
