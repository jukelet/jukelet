//! The node and the accounts of its sources (F-SRC-9, F-SRC-10): what it asks of them, and what it does when a
//! service answers that it needs a sign-in.

mod common;

use common::*;
use jukelet_api::rules::{Log, Outcome, RefusedBecause, RuleDid};
use jukelet_api::surface::Screen;
use jukelet_core::Event;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{ACCOUNTS_EVERY, DESCRIBE_AGAIN, DESCRIBE_EVERY, Node};
use jukelet_host::storage::SqliteStore;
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
      songs: { order: 30, item: { source: streaming, path: songs }, label: "Songs" }
"#;

/// A moment: long enough for the node to take a tick, far short of any of its intervals.
const MOMENT: Duration = Duration::from_millis(1);

fn said(node: &Node, column: usize) -> String {
    let surface = "deck".parse().unwrap();
    node.screen(&Caller::local(), &Screen { surface })
        .unwrap()
        .keys[column]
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
    node.overview(&Caller::local()).unwrap().sources[0].accounts[0].signed_in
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
        log.contains("'tune': it needs a sign-in; the source is asked again every 30 s"),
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

/// A press on an item the node could not describe yet, whose source then says that it needs a sign-in, is refused for
/// that sign-in, naming the account the listener hears the source with, as for an item the node knows (D231), also
/// before the node learnt that the account is not signed in any more.
#[test]
fn a_press_on_an_item_not_described_that_needs_a_sign_in_names_the_account() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    plugins.throttle.wait(40);
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_events();
    plugins.throttle.wait(0);
    plugins.accounts.run_out("home");
    let events = press(&mut node, &plugins, 1);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: jukelet_core::Refusal::AuthorisationNeeded { source, account },
                ..
            } if source.to_string() == "streaming"
                && account.as_ref().map(|account| account.as_str()) == Some("home")
        )),
        "{events:?}"
    );
}

/// The key of next pressed by another profile than the one whose session plays, at an entry the node could not
/// describe yet whose source needs a sign-in, names the account of the session's owner, for whom the queue plays its
/// entries, as it would for an entry the node knows.
#[test]
fn next_by_another_profile_at_an_entry_not_described_names_the_owners_account() {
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
    behaviours: { core.next: group }
    placements:
      next: { order: 0, action: playback.next }
      first: { order: 1, item: { source: streaming, path: songs/1 } }
      second: { order: 2, item: { source: streaming, path: songs/2 } }
      tune: { order: 3, item: { source: streaming, path: tune } }
      third: { order: 4, item: { source: streaming, path: songs/3 } }
"#;
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    // Nothing is described at the start, and nothing in the background while the service's wait lasts.
    plugins.throttle.wait(40);
    let mut node = Node::start(&parse(document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.take_events();
    plugins.throttle.wait(0);
    // The family's session plays the second song; the kid takes the station, and presses next.
    assert!(played(&press(&mut node, &plugins, 2)));
    plugins.accounts.run_out("family");
    let switch = jukelet_api::station::SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: "kid".parse().unwrap(),
    };
    node.switch_profile(&Caller::local(), &switch).unwrap();
    node.take_events();
    let events = press(&mut node, &plugins, 0);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: jukelet_core::Refusal::AuthorisationNeeded { source, account },
                ..
            } if source.to_string() == "streaming"
                && account.as_ref().map(|account| account.as_str()) == Some("family")
        )),
        "{events:?}"
    );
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
    // The service would answer for the account it has. The household's is not signed in, and the node asks for no
    // other (contract 0.11): the tile has no title of the service's until someone signs in.
    assert_eq!(said(&node, 0), "authorisation needed");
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
    assert!(node.overview(&Caller::local()).unwrap().sources.is_empty());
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
    // The item is asked for again, for the household's account, which is not signed in.
    assert_eq!(said(&node, 0), "authorisation needed");
}

/// A change of the configuration that names a further account, which is signed in, describes the items with what the
/// source says of its accounts now, not with what it said of those the configuration had before: the account that
/// is signed in stands in at once for the household's, which is not.
#[test]
fn a_change_of_the_configuration_describes_with_the_accounts_it_names() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("guests");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(said(&node, 0), "authorisation needed");

    let more = SERVICE.replace(
        "    accounts: { home: {} }\n",
        "    accounts: { home: {}, guests: {} }\n    default-account: home\n",
    );
    assert_ne!(more, SERVICE);
    assert_eq!(
        node.apply(&parse(&more, "home.yaml").unwrap(), &plugins),
        Ok(true)
    );
    assert_eq!(said(&node, 0), "Tune, authorisation needed");
}

/// Whatever the source is asked, an answer that it needs a sign-in has its accounts asked for at the next tick, as
/// the contract says: here a folder that a press opens, long before the sources are next asked by the clock.
#[test]
fn a_listing_that_needs_a_sign_in_has_the_accounts_asked_for_at_once() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_log();

    plugins.accounts.run_out("home");
    node.advance(MOMENT);
    assert!(signed_in(&node), "nothing asked the source yet");
    press(&mut node, &plugins, 2);
    node.advance(MOMENT);
    assert!(!signed_in(&node));
    let log = node.take_log().join("\n");
    assert!(
        log.contains("the account 'home' of the source 'streaming' is not signed in"),
        "{log}"
    );
    let surface = "deck".parse().unwrap();
    let shown = node.screen(&Caller::local(), &Screen { surface }).unwrap();
    assert!(
        (shown.keys.iter()).all(|key| key.text.is_empty()
            || !key.text.contains("ong")
            || key.text.ends_with("authorisation needed")),
        "{:?}",
        shown.keys.iter().map(|key| &key.text).collect::<Vec<_>>()
    );
}

/// Accounts written for a source that knows none of them wait for a sign-in that cannot come: the log says so once,
/// with what to correct, and the API marks the account as one the source does not know.
#[test]
fn accounts_that_the_source_does_not_know_are_said_once_and_marked() {
    let plugins = Simulators::default();
    let written = SERVICE.replace("    settings: { service: true }\n", "");
    let written = written.replace("path: tune", "path: trojka");
    let written = written.replace("path: songs/1", "path: sam/1");
    let written = written.replace("path: songs }", "path: sam }");
    let config = parse(&written, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let said_so = |log: &[String]| {
        (log.iter())
            .filter(|line| {
                line.starts_with(
                    "the source 'streaming' does not know these accounts of the configuration: home; it names: \
                     none.",
                )
            })
            .count()
    };
    let log = node.take_log();
    assert_eq!(said_so(&log), 1, "{log:?}");
    assert!(
        !log.iter().any(|line| line.contains("is not signed in")),
        "no sign-in ran out: {log:?}"
    );
    let account = &node.overview(&Caller::local()).unwrap().sources[0].accounts[0];
    assert!(!account.known && !account.signed_in);
    assert_eq!(said(&node, 1), "Song, authorisation needed");
    node.advance(ACCOUNTS_EVERY);
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(node.take_log(), [] as [&str; 0], "said once");

    // An account the source knows, signed in or not, is marked as known.
    let plugins = Simulators::default();
    plugins.accounts.run_out("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    assert!(node.overview(&Caller::local()).unwrap().sources[0].accounts[0].known);
}

/// A source that the configuration gives no accounts and whose service asks for a sign-in all the same: all its tiles
/// say so, the API names the source, and it is asked again with one call a round, however many items wait, until it
/// answers.
#[test]
fn a_source_without_accounts_that_needs_a_sign_in_says_so_on_its_tiles_until_it_answers() {
    let plugins = Simulators::default();
    plugins.accounts.run_out("guests");
    let without = SERVICE.replace("    accounts: { home: {} }\n", "");
    let config = parse(&without, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "the source 'streaming' answers that it needs a sign-in, and no account of it in the configuration \
             is signed out: all its tiles say so until it answers again"
        ),
        "{log}"
    );
    assert_eq!(said(&node, 1), "Song, authorisation needed");
    let song = press(&mut node, &plugins, 1);
    assert!(!played(&song), "{song:?}");
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.sources.len(), 1);
    assert!(overview.sources[0].refuses && overview.sources[0].accounts.is_empty());
    // The key says that the press was refused; the log is not written for every press of a listener.
    assert_eq!(node.take_log(), [] as [&str; 0]);

    // Three items wait. Each time the node asks for items, those out of reach or those whose turn it is to be asked
    // again, the source is asked for one of them, not for each.
    node.advance(DESCRIBE_AGAIN);
    let before = plugins.asked.get();
    node.advance(DESCRIBE_AGAIN);
    let asked = plugins.asked.get() - before;
    assert!((1..3).contains(&asked), "asked {asked} times");
    assert_eq!(node.take_log(), [] as [&str; 0], "nothing is said again");

    // Someone signs in: the next round describes the items, and the tiles play.
    plugins.accounts.sign_in("guests");
    node.advance(DESCRIBE_AGAIN);
    node.advance(MOMENT);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "the source 'streaming' answers again without asking for a sign-in: its tiles play again"
        ),
        "{log}"
    );
    assert!(node.overview(&Caller::local()).unwrap().sources.is_empty());
    assert_eq!(said(&node, 0), "Tune");
    assert!(played(&press(&mut node, &plugins, 0)));
}

/// A source that says its account is signed in while its service refuses is not believed: its tiles wait too.
#[test]
fn a_source_that_refuses_while_its_accounts_are_signed_in_says_so_on_its_tiles() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(said(&node, 1), "Song");
    // The plugin cannot say its accounts any more, so they count as signed in, and its service refuses.
    plugins.accounts.fail_to_say(true);
    plugins.accounts.run_out("home");
    // One refused call says nothing of the source; once every item of the screen was asked for again in its turn and
    // refused, none answered, the source as a whole asks for a sign-in.
    press(&mut node, &plugins, 2);
    node.advance(MOMENT);
    assert!(!node.overview(&Caller::local()).unwrap().sources[0].refuses);
    node.advance(DESCRIBE_EVERY);
    node.advance(MOMENT);
    assert!(signed_in(&node), "as the source last said");
    assert!(node.overview(&Caller::local()).unwrap().sources[0].refuses);
    assert_eq!(said(&node, 1), "Song, authorisation needed");
}

/// A source that fails to say its accounts keeps what it last said, and the log says so once for each reason.
#[test]
fn a_source_that_does_not_say_its_accounts_keeps_what_it_last_said() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_log();

    plugins.accounts.fail_to_say(true);
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        node.take_log(),
        [
            "source 'streaming' did not say which of its accounts are signed in (Other(\"the accounts cannot be \
             read\")); they count as it last said"
        ]
    );
    assert!(signed_in(&node));
    assert_eq!(said(&node, 0), "Tune");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(node.take_log(), [] as [&str; 0], "said once");

    // It says them again: what changed meanwhile is learnt.
    plugins.accounts.run_out("home");
    plugins.accounts.fail_to_say(false);
    node.advance(ACCOUNTS_EVERY);
    assert!(!signed_in(&node));
}

/// A rule's action that plays an item whose account is not signed in is refused as a press is: the rule log keeps the
/// reason, the API gives it, and the node's log names the account.
#[test]
fn a_rule_s_action_refused_for_want_of_a_sign_in_is_in_the_rule_log() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let written = format!(
        "{}{}",
        SERVICE
            .replace(
                "sources:\n",
                "sources:\n  catalogue: { plugin: simulated-source }\n"
            )
            .replace(
                "    placements:\n",
                "    placements:\n      radio: { order: 5, item: { source: catalogue, path: trojka } }\n"
            ),
        r#"rules:
  tune-after-radio:
    scope: household
    when: { press: music/radio }
    then:
      - do: play
        with: { item: { source: streaming, path: tune } }
"#
    );
    let config = parse(&written, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    plugins.accounts.run_out("home");
    node.advance(ACCOUNTS_EVERY);
    node.take_log();

    let pressed = press(&mut node, &plugins, 0);
    assert!(
        pressed.iter().any(|event| matches!(
            event,
            Event::PlayRefused {
                surface: None,
                reason: jukelet_core::Refusal::AuthorisationNeeded { .. },
                ..
            }
        )),
        "{pressed:?}"
    );
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "a rule's action did not play 'Tune': the account 'home' of the source 'streaming' is not signed in"
        ),
        "{log}"
    );
    let logged = node.rules_log(&Caller::local(), &Log::default()).unwrap();
    assert!(
        logged.entries.iter().any(|entry| matches!(
            &entry.what,
            RuleDid::Acted {
                action,
                outcome: Outcome::Refused { reason: RefusedBecause::AuthorisationNeeded, rule: None },
                ..
            } if action == "play"
        )),
        "{:?}",
        logged.entries
    );
}

/// The restart case: a series of the service was listed and kept while its account was signed in. The node starts
/// again with the account signed out, so its source lists nothing in this run, and the series still has its kept
/// list to play from. The entry waits for the sign-in all the same, and plays once it is made.
#[test]
fn after_a_restart_a_series_kept_from_a_service_waits_for_its_sign_in() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("accounts-restart");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let written = format!(
        "{}{}",
        // No key names an entry of the series: the screen's own items the host knows in any run.
        SERVICE
            .replace(
                "    placements:\n",
                "    placements:\n      next: { order: 5, series: songs }\n"
            )
            .replace("path: songs/1", "path: tune"),
        "series:\n  songs:\n    name: Songs\n    recipe: { from: { source: streaming, path: songs } }\n"
    );
    let config = parse(&written, "home.yaml").unwrap();
    let start = |plugins: &Simulators| {
        let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
        Node::start_keeping(&folder, store, &config, plugins, None).expect("the node starts")
    };

    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let mut first = start(&plugins);
    first.advance(Duration::from_millis(100));
    let listed = first.take_events();
    assert!(
        (listed.iter()).any(|event| matches!(event, Event::SeriesRefreshed { entries: 3, .. })),
        "{listed:?}"
    );
    first.shut_down();
    drop(first);

    let plugins = Simulators::default();
    plugins.accounts.run_out("home");
    let mut node = start(&plugins);
    node.advance(Duration::from_millis(100));
    node.take_events();
    let pressed = press(&mut node, &plugins, 0);
    assert!(!played(&pressed), "{pressed:?}");
    assert!(
        pressed.iter().any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: jukelet_core::Refusal::AuthorisationNeeded { account: Some(account), .. },
                ..
            } if account.as_str() == "home"
        )),
        "{pressed:?}"
    );

    plugins.accounts.sign_in("home");
    node.advance(ACCOUNTS_EVERY);
    assert!(played(&press(&mut node, &plugins, 0)));
}

/// The household of the review's case: two accounts, and on the screen an item that only `kids` can read before
/// others of the same source.
const TWO_ACCOUNTS: &str = r#"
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
profiles:
  family: { name: Rodzina, home: music }
screens:
  music:
    name: Music
    placements:
      rhyme: { order: 10, item: { source: streaming, path: rhyme }, label: "Rhyme" }
      tune: { order: 20, item: { source: streaming, path: tune } }
      song: { order: 30, item: { source: streaming, path: songs/1 } }
"#;

/// The household of [`TWO_ACCOUNTS`], which hears the item that only `kids` has with that account, whoever listens.
fn two_accounts() -> String {
    let rhyme = jukelet_domain::id::ItemId::derive(&"simulated-source".parse().unwrap(), "rhyme");
    format!("{TWO_ACCOUNTS}items:\n  {rhyme}: {{ core.account.streaming: kids }}\n")
}

/// An item that the source refuses for itself does not keep the items after it from being asked for: with `family`
/// signed in and `kids` not, a node that starts without a cache describes the family's tiles at once, round after
/// round, and the item of `kids` alone waits. The family's account stands in for the one that is not signed in, and
/// does not have the item: that is no reason to call it unavailable.
#[test]
fn an_item_refused_for_itself_does_not_starve_the_items_after_it() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    let config = parse(&two_accounts(), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(said(&node, 0), "Rhyme, authorisation needed");
    assert_eq!(said(&node, 1), "Tune");
    assert_eq!(said(&node, 2), "First song");
    assert!(!node.overview(&Caller::local()).unwrap().sources[0].refuses);
    for _ in 0..3 {
        node.advance(DESCRIBE_AGAIN);
    }
    assert_eq!(said(&node, 1), "Tune");
    assert!(played(&press(&mut node, &plugins, 1)));
    assert!(!node.overview(&Caller::local()).unwrap().sources[0].refuses);

    // The account that can read it signs in: it is described and plays.
    plugins.accounts.sign_in("kids");
    node.advance(ACCOUNTS_EVERY);
    node.advance(DESCRIBE_AGAIN);
    node.advance(MOMENT);
    assert_eq!(said(&node, 0), "Rhyme");
}

/// Items that refuse on their own, of a source that has no account signed out, wait alone: the source is not taken
/// to ask for a sign-in as a whole, its other tiles keep playing, and the log says nothing over and over while the
/// refused items are asked for again and again.
#[test]
fn items_refused_for_themselves_do_not_put_their_source_out() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    // The household's configuration names no account at all, so no account explains the refusals.
    let written = TWO_ACCOUNTS
        .replace("    accounts: { family: {}, kids: {} }\n", "")
        .replace("    default-account: family\n", "")
        .replace(
            "path: songs/1 }",
            "path: verse }, label: \"Verse\" }\n      first: { order: 40, item: { source: streaming, path: songs/1 }",
        );
    let config = parse(&written, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.advance(MOMENT);
    let log = node.take_log().join("\n");
    assert!(!log.contains("answers that it needs a sign-in"), "{log}");
    assert_eq!(said(&node, 0), "Rhyme, authorisation needed");
    assert_eq!(said(&node, 2), "Verse, authorisation needed");
    assert_eq!(said(&node, 1), "Tune");
    let overview = node.overview(&Caller::local()).unwrap();
    assert!(overview.sources.iter().all(|source| !source.refuses));

    // Round after round only the two refused items are asked for, and both refuse: still theirs alone.
    for _ in 0..4 {
        node.advance(DESCRIBE_AGAIN);
        node.advance(MOMENT);
        assert_eq!(said(&node, 1), "Tune");
        assert_eq!(said(&node, 3), "First song");
    }
    assert_eq!(node.take_log(), [] as [&str; 0]);
    assert!(played(&press(&mut node, &plugins, 1)));
}

/// A queue that ends because its next entry waits for a sign-in says so in the log, as no key can; a press that is
/// refused for the same reason writes nothing there.
#[test]
fn a_queue_that_ends_for_want_of_a_sign_in_is_in_the_log_and_a_press_is_not() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(SERVICE, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    // The first song of the folder plays, with the second after it.
    press(&mut node, &plugins, 2);
    let surface = "deck".parse().unwrap();
    let shown = node.screen(&Caller::local(), &Screen { surface }).unwrap();
    let first = (shown.keys.iter())
        .position(|key| key.text.starts_with("First song"))
        .expect("the folder lists its songs");
    assert!(played(&press(&mut node, &plugins, first as u8)));
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    plugins.accounts.run_out("home");
    node.advance(ACCOUNTS_EVERY);
    node.take_log();
    node.take_events();

    output
        .borrow_mut()
        .report_position("tab", 59_000, Some(60_000));
    node.pump();
    output.borrow_mut().finish("tab").unwrap();
    node.pump();
    let events = node.take_events();
    assert!(!played(&events), "{events:?}");
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "ended before 'Second song': the account 'home' of the source 'streaming' is not signed in"
        ),
        "{log}"
    );

    let pressed = press(&mut node, &plugins, 0);
    assert!(!played(&pressed), "{pressed:?}");
    assert_eq!(node.take_log(), [] as [&str; 0]);
}

/// [`SERVICE`] whose source may change favourites at its accounts, and whose profile wants its favourites there.
fn favourites_at_the_account(permission: bool, wish: bool) -> String {
    let mut document = SERVICE.to_owned();
    if permission {
        document = document.replace(
            "    accounts: { home: {} }\n",
            "    accounts: { home: {} }\n    permissions: [favourites]\n",
        );
    }
    if wish {
        document = document.replace(
            "  family: { name: Rodzina, home: music }\n",
            "  family:\n    name: Rodzina\n    home: music\n    behaviours: { core.favourite.to-account: true }\n",
        );
    }
    document
}

fn mark(node: &mut Node, external: &str, favourite: bool) {
    node.set_favourite(
        &Caller::local(),
        &jukelet_api::favourite::SetFavourite {
            profile: "family".parse().unwrap(),
            item: item(external),
            favourite,
        },
    )
    .expect("the favourite is set");
}

/// A favourite that a profile marks is marked at the account it hears the item with, where the source may change
/// favourites and the profile wants it (row C2 of plan 0.4); a source that answers `timeout` is asked again.
#[test]
fn a_favourite_is_marked_at_the_account_where_the_source_may_and_the_profile_wants_it() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.take_log();
    mark(&mut node, "songs/1", true);
    assert_eq!(plugins.favourites.of(Some("home")), ["songs/1"]);
    let log = node.take_log().join("\n");
    assert!(
        log.contains("'songs/1' marked as a favourite at the account 'home' of 'family'"),
        "{log}"
    );

    // A source whose answer has not come is asked again as time goes by.
    plugins.favourites.answer_after(2);
    mark(&mut node, "songs/1", false);
    assert_eq!(plugins.favourites.of(Some("home")), ["songs/1"], "not yet");
    node.advance(MOMENT);
    node.advance(MOMENT);
    assert!(plugins.favourites.of(Some("home")).is_empty());

    // An account that is out is said in the log; the favourite stays the node's.
    plugins.accounts.run_out("home");
    mark(&mut node, "tune", true);
    assert!(plugins.favourites.of(Some("home")).is_empty());
    let log = node.take_log().join("\n");
    assert!(
        log.contains("'tune' was not marked as a favourite at the account 'home' of 'family'"),
        "{log}"
    );
    let favourites = node
        .favourites(
            &Caller::local(),
            &jukelet_api::favourite::Favourites {
                profile: "family".parse().unwrap(),
            },
        )
        .unwrap()
        .favourites;
    assert_eq!(favourites.len(), 1);
}

/// Without the permission `favourites` the source is asked to change nothing at an account, and without the profile's
/// wish nothing is asked either: a favourite is the node's own.
#[test]
fn a_favourite_stays_on_the_node_without_the_permission_or_the_profiles_wish() {
    for (permission, wish) in [(false, true), (true, false), (false, false)] {
        let plugins = Simulators::default();
        plugins.accounts.sign_in("home");
        let document = favourites_at_the_account(permission, wish);
        let mut node =
            Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
        node.take_log();
        mark(&mut node, "songs/1", true);
        assert!(plugins.favourites.of(Some("home")).is_empty());
        assert_eq!(plugins.favourites.asked(), 0, "{permission} {wish}");
        let log = node.take_log().join("\n");
        assert_eq!(
            log.contains("has not the permission 'favourites'"),
            wish && !permission,
            "{log}"
        );
    }
}

/// [`TWO_ACCOUNTS`] whose source may change favourites, whose profile wants its favourites at its account, and with a
/// mode `guests` that sets `values` (as the household's behaviours are written).
fn favourites_under_a_mode(values: &str) -> String {
    TWO_ACCOUNTS
        .replace(
            "    default-account: family\n",
            "    default-account: family\n    permissions: [favourites]\n",
        )
        .replace(
            "  family: { name: Rodzina, home: music }\n",
            "  family:\n    name: Rodzina\n    home: music\n    behaviours: { core.favourite.to-account: true }\n",
        )
        + &format!("modes:\n  guests:\n    name: Goście\n    behaviours: {{ {values} }}\n")
}

fn under_mode(values: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(&favourites_under_a_mode(values), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: "demo".parse().unwrap(),
            mode: "guests".parse().unwrap(),
            until: None,
            lasting: None,
        },
    )
    .expect("the mode starts");
    node.take_log();
    (node, plugins)
}

/// The station's mode counts for a favourite's mark as for everything else: a mode that does not want marks at the
/// account keeps them on the node, and one that names another account has them marked there.
#[test]
fn a_favourite_is_marked_at_the_account_as_the_stations_mode_says() {
    let (mut node, plugins) = under_mode("core.favourite.to-account: false");
    mark(&mut node, "songs/1", true);
    assert_eq!(plugins.favourites.asked(), 0, "the mode wants no marks");

    let (mut node, plugins) = under_mode("core.account.streaming: kids");
    mark(&mut node, "songs/1", true);
    assert_eq!(plugins.favourites.of(Some("kids")), ["songs/1"]);
    assert!(plugins.favourites.of(Some("family")).is_empty());
    let log = node.take_log().join("\n");
    assert!(log.contains("at the account 'kids' of 'family'"), "{log}");
}

/// A source that asks the marks of an account to wait is not asked for them again before the wait is over, and a
/// mark kept meanwhile is sent then, an un-mark as a mark.
#[test]
fn a_mark_waits_as_long_as_the_source_asks() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.take_log();
    plugins.throttle.wait(3);
    mark(&mut node, "songs/1", true);
    let asked = plugins.favourites.asked();
    node.advance(Duration::from_secs(2));
    assert_eq!(
        plugins.favourites.asked(),
        asked,
        "not asked within the wait"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(1));
    node.advance(MOMENT);
    assert_eq!(plugins.favourites.of(Some("home")), ["songs/1"]);

    // An un-mark that meets a wait longer than a press is waited for is kept, and reaches the account after it.
    plugins.throttle.wait(30);
    node.take_log();
    mark(&mut node, "songs/1", false);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "asks the marks of the account 'home' to wait 30 s: 'songs/1' is kept to be taken away from the \
             favourites there for 'family' then"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(30));
    node.advance(MOMENT);
    assert!(plugins.favourites.of(Some("home")).is_empty());
    let log = node.take_log().join("\n");
    assert!(
        log.contains("'songs/1' taken away from the favourites at the account 'home' of 'family'"),
        "{log}"
    );
}

/// The latest wish for an item is always sent: a like written, an un-mark refused while the account's sign-in had run
/// out, then a mark and an un-mark kept while the source asks marks to wait. The account ends without the like, as
/// the last press said.
#[test]
fn the_latest_wish_kept_for_an_item_is_sent() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    mark(&mut node, "songs/1", true);
    assert_eq!(plugins.favourites.of(Some("home")), ["songs/1"]);
    plugins.accounts.run_out("home");
    mark(&mut node, "songs/1", false);
    plugins.accounts.sign_in("home");
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    mark(&mut node, "songs/1", false);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' is kept to be taken away from the favourites at the account 'home' for 'family', in \
             place of being marked as a favourite there"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(30));
    node.advance(MOMENT);
    assert!(
        plugins.favourites.of(Some("home")).is_empty(),
        "{:?}",
        node.take_log()
    );
}

/// A mark that waits longer than the node keeps it is given up, and the log says where the favourite stays: on the
/// node for a mark, at the account for an un-mark.
#[test]
fn a_mark_kept_too_long_is_given_up_and_the_log_says_where_the_favourite_stays() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    mark(&mut node, "tune", true);
    plugins.throttle.wait(60);
    mark(&mut node, "songs/1", true);
    mark(&mut node, "tune", false);
    node.take_log();
    for _ in 0..6 {
        node.advance(Duration::from_secs(60));
    }
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'home' of 'family' within 5 min, as the \
             source asked the marks of the account to wait; it stays a favourite on the node only"
        ),
        "{log}"
    );
    assert!(
        log.contains(
            "'tune' was not taken away from the favourites at the account 'home' of 'family' within 5 min, as \
             the source asked the marks of the account to wait; the node took it away, and it stays a favourite \
             at the account"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(60));
    assert_eq!(
        plugins.favourites.of(Some("home")),
        ["tune"],
        "nothing more is sent"
    );
}

/// A mark that the source asks to wait holds back marks only: the rest of the source answers as before, a folder
/// opens and an item plays.
#[test]
fn a_mark_asked_to_wait_does_not_hold_the_source_back() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.advance(MOMENT);
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    plugins.throttle.wait(0);
    let before = said(&node, 0);
    press(&mut node, &plugins, 2);
    node.advance(MOMENT);
    assert_ne!(said(&node, 0), before, "the folder opened");
    assert_eq!(said(&node, 2), "Second song");
    let events = press(&mut node, &plugins, 2);
    assert!(played(&events), "{events:?}");
    node.advance(MOMENT);
    assert!(
        plugins.favourites.of(Some("home")).is_empty(),
        "the mark still waits"
    );
}

/// The account of a mark that waits is signed out: the mark is not sent.
#[test]
fn a_mark_kept_for_an_account_that_signs_out_is_given_up() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    node.sign_out(
        &Caller::local(),
        &jukelet_api::account::SignOut {
            source: "streaming".parse().unwrap(),
            account: "home".into(),
        },
    )
    .expect("signed out");
    let log = node.take_log().join("\n");
    assert!(
        log.contains("the account was signed out; it stays a favourite on the node only"),
        "{log}"
    );
    plugins.throttle.wait(0);
    let asked = plugins.favourites.asked();
    node.advance(Duration::from_secs(31));
    assert_eq!(plugins.favourites.asked(), asked);
}

/// A mark is asked as a press to play is: while the service asked the node to leave it alone after a call that no
/// press to play needed, the mark is asked all the same, and the source keeps to its own ceilings.
#[test]
fn a_mark_is_asked_while_the_service_asked_to_wait_for_what_no_press_needed() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.advance(MOMENT);
    // The list of a folder pressed to open it is no press to play, and the service asks the node to wait.
    plugins.throttle.wait(30);
    let asked = plugins.throttle.asked();
    press(&mut node, &plugins, 2);
    assert!(plugins.throttle.asked() > asked, "the folder was listed");
    plugins.throttle.wait(0);
    node.take_log();
    mark(&mut node, "songs/1", true);
    assert_eq!(
        plugins.favourites.of(Some("home")),
        ["songs/1"],
        "{:?}",
        node.take_log()
    );
}

/// [`favourites_under_a_mode`] with a second station, `zolder`, where the profile is active too.
fn two_stations(values: &str) -> (Node, Simulators) {
    let document = favourites_under_a_mode(values)
        .replace(
            "  browser: { plugin: simulated-output }\n",
            "  browser: { plugin: simulated-output }\n  attic: { plugin: simulated-output }\n",
        )
        .replace(
            "profiles:\n",
            "  zolder:\n    surfaces:\n      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72, \
             id: second } }\n    output: attic/tab\n    default-profile: family\nprofiles:\n",
        );
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(&document, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: "zolder".parse().unwrap(),
            mode: "guests".parse().unwrap(),
            until: None,
            lasting: None,
        },
    )
    .expect("the mode starts");
    node.take_log();
    (node, plugins)
}

/// A favourite set through the API is written to the account only if no station where the profile is active says
/// no, and nowhere if those stations name different accounts.
#[test]
fn a_favourite_set_through_the_api_heeds_every_station_where_the_profile_is_active() {
    let (mut node, plugins) = two_stations("core.favourite.to-account: false");
    mark(&mut node, "songs/1", true);
    assert_eq!(
        plugins.favourites.asked(),
        0,
        "the mode on the second station wants no marks"
    );

    let (mut node, plugins) = two_stations("core.account.streaming: kids");
    mark(&mut node, "songs/1", true);
    assert_eq!(plugins.favourites.asked(), 0);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "the modes of the stations where 'family' is active name different accounts ('family', 'kids'): \
             'songs/1' was not marked as a favourite at any of them, only on the node"
        ),
        "{log}"
    );
}

/// A mark kept for an account is not sent to whoever signs in for the account next: neither after a sign-in through
/// the API, nor after a sign-in that had run out is found made again.
#[test]
fn a_mark_kept_for_an_account_is_not_sent_after_a_new_sign_in() {
    let sign_in = |node: &mut Node| {
        let begun = node
            .begin_sign_in(
                &Caller::local(),
                &jukelet_api::account::BeginSignIn {
                    source: "streaming".parse().unwrap(),
                    account: "home".into(),
                    origin: None,
                },
            )
            .expect("begun");
        node.finish_sign_in(
            &Caller::local(),
            &jukelet_api::account::FinishSignIn {
                source: "streaming".parse().unwrap(),
                account: "home".into(),
                answer: jukelet_plugin_simulators::Accounts::answer(&begun.open),
            },
        )
        .expect("signed in");
    };
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.throttle.wait(60);
    mark(&mut node, "songs/1", true);
    node.take_log();
    sign_in(&mut node);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'home' of 'family': the account was signed \
             in anew, maybe by someone else; it stays a favourite on the node only"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(61));
    assert!(plugins.favourites.of(Some("home")).is_empty());

    // The sign-in runs out, and is found made again.
    plugins.throttle.wait(60);
    mark(&mut node, "tune", true);
    plugins.accounts.run_out("home");
    node.advance(ACCOUNTS_EVERY);
    plugins.accounts.sign_in("home");
    node.take_log();
    node.advance(ACCOUNTS_EVERY);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'tune' was not marked as a favourite at the account 'home' of 'family': the account was signed in \
             again, maybe by someone else; it stays a favourite on the node only"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(61));
    assert!(plugins.favourites.of(Some("home")).is_empty());
}

/// What lets a mark be written is read again before a kept mark is sent: a reload that withdraws the source's
/// permission, or turns the profile's wish off, stops it, and the log says so.
#[test]
fn a_kept_mark_is_not_sent_once_the_permission_or_the_wish_is_gone() {
    for (permission, wish, why) in [
        (
            false,
            true,
            "its source has not the permission 'favourites' any more",
        ),
        (
            true,
            false,
            "'core.favourite.to-account' does not say so any more",
        ),
    ] {
        let plugins = Simulators::default();
        plugins.accounts.sign_in("home");
        let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
        let mut node = Node::start(&config, &plugins, None).unwrap();
        plugins.throttle.wait(30);
        mark(&mut node, "songs/1", true);
        let changed = parse(&favourites_at_the_account(permission, wish), "home.yaml").unwrap();
        node.apply(&changed, &plugins).expect("reloaded");
        plugins.throttle.wait(0);
        node.take_log();
        node.advance(Duration::from_secs(31));
        assert!(plugins.favourites.of(Some("home")).is_empty(), "{why}");
        let log = node.take_log().join("\n");
        assert!(
            log.contains(&format!(
                "'songs/1' was not marked as a favourite at the account 'home' of 'family': {why}; it stays a \
                 favourite on the node only"
            )),
            "{log}"
        );
    }
}

/// A mode started on the station after a mark was kept, one that wants no marks at the account, stops the mark not
/// yet written.
#[test]
fn a_mode_started_while_a_mark_waits_stops_it() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let document = favourites_under_a_mode("core.favourite.to-account: false");
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: "demo".parse().unwrap(),
            mode: "guests".parse().unwrap(),
            until: None,
            lasting: None,
        },
    )
    .expect("the mode starts");
    plugins.throttle.wait(0);
    node.take_log();
    node.advance(Duration::from_secs(31));
    assert!(plugins.favourites.of(Some("family")).is_empty());
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'family' of 'family': the mode 'guests' of \
             a station where 'family' is active now wants no marks at the account; it stays a favourite on the \
             node only"
        ),
        "{log}"
    );
}

/// A kept mark is written only to the account the profile hears the item with when it is sent: not after a mode
/// that names another account starts, nor after a reload that gives the profile another account or takes the
/// account away from the source. The source is not asked then.
#[test]
fn a_kept_mark_is_written_only_to_the_account_the_profile_hears_the_item_with_at_the_send() {
    let wish = "    behaviours: { core.favourite.to-account: true }\n";
    let kids =
        "    behaviours: { core.favourite.to-account: true, core.account.streaming: kids }\n";
    type Change = Box<dyn Fn(&mut Node, &Simulators, &str)>;
    let cases: [(&str, Change, &str); 3] = [
        (
            wish,
            Box::new(|node, _, _| {
                node.start_mode(
                    &Caller::local(),
                    &jukelet_api::station::StartMode {
                        station: "demo".parse().unwrap(),
                        mode: "guests".parse().unwrap(),
                        until: None,
                        lasting: None,
                    },
                )
                .expect("the mode starts");
            }),
            "'songs/1' was not marked as a favourite at the account 'family' of 'family': 'family' hears it with \
             the account 'kids' now; it stays a favourite on the node only",
        ),
        (
            wish,
            Box::new(|node, plugins, document| {
                let changed = document.replace(
                    "    behaviours: { core.favourite.to-account: true }\n",
                    "    behaviours: { core.favourite.to-account: true, core.account.streaming: kids }\n",
                );
                (node.apply(&parse(&changed, "home.yaml").unwrap(), plugins)).expect("reloaded");
            }),
            "'songs/1' was not marked as a favourite at the account 'family' of 'family': 'family' hears it with \
             the account 'kids' now; it stays a favourite on the node only",
        ),
        (
            kids,
            Box::new(|node, plugins, document| {
                let changed = (document.replace(
                    "    behaviours: { core.favourite.to-account: true, core.account.streaming: kids }\n",
                    "    behaviours: { core.favourite.to-account: true }\n",
                ))
                .replace("accounts: { family: {}, kids: {} }", "accounts: { family: {} }");
                // Without the mode, which names the account too.
                let changed = &changed[..changed.find("modes:\n").unwrap()];
                (node.apply(&parse(changed, "home.yaml").unwrap(), plugins)).expect("reloaded");
            }),
            "'songs/1' was not marked as a favourite at the account 'kids' of 'family': the account is no longer \
             in the configuration; it stays a favourite on the node only",
        ),
    ];
    for (behaviours, change, line) in cases {
        let document =
            favourites_under_a_mode("core.account.streaming: kids").replace(wish, behaviours);
        let plugins = Simulators::default();
        plugins.accounts.sign_in("family");
        plugins.accounts.sign_in("kids");
        let mut node =
            Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
        plugins.throttle.wait(30);
        mark(&mut node, "songs/1", true);
        let asked = plugins.favourites.asked();
        change(&mut node, &plugins, &document);
        plugins.throttle.wait(0);
        node.take_log();
        node.advance(Duration::from_secs(31));
        assert_eq!(plugins.favourites.asked(), asked, "{line}");
        assert!(plugins.favourites.of(Some("family")).is_empty());
        assert!(plugins.favourites.of(Some("kids")).is_empty());
        let log = node.take_log().join("\n");
        assert!(log.contains(line), "{log}");
    }
}

/// A mark the source was asked for, and answered that its answer is on its way, may still be made after the node
/// gives it up: the log says so whatever it is given up for, and says once that it is kept.
#[test]
fn a_mark_given_up_after_the_source_was_asked_may_still_be_made() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.favourites.answer_after(1000);
    node.take_log();
    mark(&mut node, "songs/1", true);
    node.advance(MOMENT);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "source 'streaming' has not answered yet: 'songs/1' is kept to be marked as a favourite at the \
             account 'home' for 'family', and asked again"
        ),
        "{log}"
    );
    let changed = parse(&favourites_at_the_account(false, true), "home.yaml").unwrap();
    node.apply(&changed, &plugins).expect("reloaded");
    node.advance(MOMENT);
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "its source has not the permission 'favourites' any more; it stays a favourite on the node only, \
             unless the source still makes the change it was asked for before"
        ),
        "{log}"
    );
}

/// The marks kept to send are given up when the node stops, and the log says where each favourite stays.
#[test]
fn a_kept_mark_is_given_up_when_the_node_stops() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    node.take_log();
    node.shut_down();
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'home' of 'family': the node stopped; it \
             stays a favourite on the node only"
        ),
        "{log}"
    );
}

/// No more than 50 marks are kept: one more gives up the oldest, which the log says, and the others are sent once
/// the wait is over.
#[test]
fn no_more_than_fifty_marks_are_kept() {
    let document = favourites_at_the_account(true, true)
        .replace(
            "settings: { service: true }",
            "settings: { service: true, many: 51 }",
        )
        .replace("path: songs }", "path: many }");
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.advance(MOMENT);
    press(&mut node, &plugins, 2);
    node.advance(MOMENT);
    plugins.throttle.wait(30);
    for n in 1..=jukelet_host::node::MARKS_KEPT + 1 {
        mark(&mut node, &format!("many/{n}"), true);
    }
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'many/1' was not marked as a favourite at the account 'home' of 'family': more than 50 marks \
             waited; it stays a favourite on the node only"
        ),
        "{log}"
    );
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(31));
    let marked = plugins.favourites.of(Some("home"));
    assert_eq!(marked.len(), jukelet_host::node::MARKS_KEPT);
    assert!(!marked.contains(&"many/1".to_owned()), "{marked:?}");
}

/// Kept marks of one age are sent in the order of their presses, whatever their items are.
#[test]
fn kept_marks_of_one_age_are_sent_in_the_order_of_their_presses() {
    let document = favourites_at_the_account(true, true)
        .replace(
            "settings: { service: true }",
            "settings: { service: true, many: 3 }",
        )
        .replace("path: songs }", "path: many }");
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.advance(MOMENT);
    press(&mut node, &plugins, 2);
    node.advance(MOMENT);
    plugins.throttle.wait(30);
    let pressed = ["many/3", "many/1", "many/2"];
    for external in pressed {
        mark(&mut node, external, true);
    }
    plugins.throttle.wait(0);
    node.take_log();
    node.advance(Duration::from_secs(31));
    let sent: Vec<_> = (node.take_log().into_iter())
        .filter_map(|line| {
            let line = line
                .strip_prefix("source 'streaming': ")
                .unwrap_or(&line)
                .to_owned();
            pressed.into_iter().find(|external| {
                line.contains(&format!(
                    "'{external}' marked as a favourite at the account 'home'"
                ))
            })
        })
        .collect();
    assert_eq!(sent, pressed);
}

/// A kept mark is given up when the press's own modes name another account by the send, even if the profile
/// hears the item with the same account under the modes of now: the mode it was pressed under stopped, and a
/// reload made that mode name another account.
#[test]
fn a_kept_mark_is_given_up_when_the_modes_it_was_pressed_under_name_another_account() {
    let document = favourites_under_a_mode("core.favourite.to-account: true");
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: "demo".parse().unwrap(),
            mode: "guests".parse().unwrap(),
            until: None,
            lasting: None,
        },
    )
    .expect("the mode starts");
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    let asked = plugins.favourites.asked();
    node.stop_mode(
        &Caller::local(),
        &jukelet_api::station::StopMode {
            station: "demo".parse().unwrap(),
        },
    )
    .expect("the mode stops");
    // The mode, not the profile, names the account 'kids' after the reload.
    let (profiles, modes) = document.split_at(document.find("modes:\n").unwrap());
    let changed = format!(
        "{profiles}{}",
        modes.replace(
            "core.favourite.to-account: true",
            "core.favourite.to-account: true, core.account.streaming: kids"
        )
    );
    node.apply(&parse(&changed, "home.yaml").unwrap(), &plugins)
        .expect("reloaded");
    plugins.throttle.wait(0);
    node.take_log();
    node.advance(Duration::from_secs(31));
    assert_eq!(plugins.favourites.asked(), asked);
    assert!(plugins.favourites.of(Some("family")).is_empty());
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'family' of 'family': 'family' hears it with \
             the account 'kids' under the modes it was changed under now; it stays a favourite on the node only"
        ),
        "{log}"
    );
}

/// A later wish that takes the place of a kept one is as old as the press that made it: it is not given up for
/// the age of the one it replaced.
#[test]
fn a_wish_that_replaces_a_kept_one_starts_its_age_again() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.throttle.wait(60);
    mark(&mut node, "songs/1", true);
    for _ in 0..4 {
        node.advance(Duration::from_secs(60));
    }
    mark(&mut node, "songs/1", false);
    mark(&mut node, "songs/1", true);
    node.take_log();
    node.advance(Duration::from_secs(60));
    node.advance(Duration::from_secs(60));
    let log = node.take_log().join("\n");
    assert!(!log.contains("was not marked"), "{log}");
    plugins.throttle.wait(0);
    node.advance(Duration::from_secs(61));
    assert_eq!(plugins.favourites.of(Some("home")), ["songs/1"]);
}

/// A kept mark whose source a reload took away is given up for that, and the log says so.
#[test]
fn a_kept_mark_whose_source_is_gone_is_given_up_for_that() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("home");
    let config = parse(&favourites_at_the_account(true, true), "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    plugins.throttle.wait(30);
    mark(&mut node, "songs/1", true);
    let document = r#"
schema: 1
sources:
  files: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family:
    name: Rodzina
    home: music
    behaviours: { core.favourite.to-account: true }
screens:
  music:
    name: Music
    placements:
      gap: { order: 10, label: "-" }
"#;
    node.apply(&parse(document, "home.yaml").unwrap(), &plugins)
        .expect("reloaded");
    plugins.throttle.wait(0);
    node.take_log();
    node.advance(Duration::from_secs(31));
    let log = node.take_log().join("\n");
    assert!(
        log.contains(
            "'songs/1' was not marked as a favourite at the account 'home' of 'family': its source is no longer \
             in the configuration; it stays a favourite on the node only"
        ),
        "{log}"
    );
}

/// A request names the account the profile hears the item with (contract 0.14): the source's default, or what the
/// station's mode or the item says, and none for a source without accounts.
#[test]
fn a_request_names_the_account_the_profile_hears_the_item_with() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let document = two_accounts()
        + "modes:\n  guests:\n    name: Goście\n    behaviours: { core.account.streaming: kids }\n";
    let mut node = Node::start(&parse(&document, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.advance(MOMENT);
    let output = plugins.output.borrow().clone().unwrap();
    let account = |node: &mut Node, column: u8| {
        let events = press(node, &plugins, column);
        assert!(played(&events), "{column}: {events:?}");
        (output.borrow().taken("tab").cloned()).and_then(|request| request.account)
    };
    assert_eq!(
        account(&mut node, 1).as_deref(),
        Some("family"),
        "the default"
    );
    assert_eq!(account(&mut node, 0).as_deref(), Some("kids"), "the item's");
    node.start_mode(
        &Caller::local(),
        &jukelet_api::station::StartMode {
            station: "demo".parse().unwrap(),
            mode: "guests".parse().unwrap(),
            until: None,
            lasting: None,
        },
    )
    .expect("the mode starts");
    assert_eq!(account(&mut node, 1).as_deref(), Some("kids"), "the mode's");

    // A source without accounts names none.
    let plugins = Simulators::default();
    let mut node = Node::start(&parse(HOUSEHOLD, "home.yaml").unwrap(), &plugins, None).unwrap();
    node.advance(MOMENT);
    let output = plugins.output.borrow().clone().unwrap();
    assert!(played(&press(&mut node, &plugins, 0)));
    let request = output.borrow().taken("tab").cloned().expect("a request");
    assert_eq!(request.account, None);
}
