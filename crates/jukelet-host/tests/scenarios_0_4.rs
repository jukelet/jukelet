//! The scenarios of milestone 0.4 as tests of a node with the simulators of demo mode: a virtual Stream Deck, a
//! simulated speaker and the simulated source, once as the household's files and radio and once as a streaming
//! service with accounts. Each test is named after its scenario.

mod common;

use common::*;
use jukelet_api::rules::{CounterCount, Explain};
use jukelet_api::station::SwitchProfile;
use jukelet_api::surface::Screen;
use jukelet_core::{Event, Refusal};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::node::{ACCOUNTS_EVERY, Node, READ_CLOCK_EVERY};
use jukelet_plugin_api::surface::Image;
use serde_json::json;

/// The household of S-19: Strażak Sam from the files, limited to two stories a day for the family, the radio, and a
/// streaming service with two accounts. The family listens to the service with the account `family`, Mia with
/// `kids`.
const STREAMING: &str = r#"
schema: 1
household: { timezone: Europe/Warsaw }
sources:
  catalogue: { plugin: simulated-source }
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts:
      family: { label: "The family's plan" }
      kids: {}
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, mia]
profiles:
  family: { name: Rodzina, home: stories }
  mia:
    name: Mia
    home: stories
    behaviours: { core.account.streaming: kids }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: "Radio" }
      song: { order: 30, item: { source: streaming, path: songs/1 } }
      tune: { order: 40, item: { source: streaming, path: tune } }
      songs: { order: 50, item: { source: streaming, path: songs } }
rules:
  stories-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with:
      limit: 2
      grace: 0s
      items: [ { source: catalogue, path: sam }, { source: streaming, path: songs/1 } ]
"#;

/// A clock that stands at 2026-12-03 12:00 UTC, synchronised, so that the limit counts its day.
struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: 1_796_299_200_000,
            synchronised: true,
        }
    }
}

const SAM: (u8, u8) = (0, 0);
const RADIO: (u8, u8) = (0, 1);
const SONG: (u8, u8) = (0, 2);
const TUNE: (u8, u8) = (1, 0);
const SONGS: (u8, u8) = (1, 1);

/// Presses a key and lets the output start what it was asked for; what the node said.
fn press(node: &mut Node, plugins: &Simulators, (row, column): (u8, u8)) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

fn key(plugins: &Simulators, (row, column): (u8, u8)) -> Option<Image> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow().image("deck", row, column).cloned()
}

/// A key in words, as the API gives it to assistive technology.
fn said(node: &Node, (row, column): (u8, u8)) -> String {
    let shown = node
        .screen(&Screen {
            surface: "deck".parse().unwrap(),
        })
        .unwrap();
    shown.keys[usize::from(row) * 3 + usize::from(column)]
        .text
        .clone()
}

/// The image of a tile whose account is not signed in: with the badge "authorisation needed".
fn needs_sign_in(icon: Option<&str>, label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
        badges: vec![Badge {
            kind: BadgeKind::AuthorisationNeeded,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

fn played(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
}

/// Whether a press was refused because `account` of the streaming service is not signed in.
fn refused_for(events: &[Event], account: &str) -> bool {
    (events.iter()).any(|event| match event {
        Event::PlayRefused {
            reason:
                Refusal::AuthorisationNeeded {
                    source,
                    account: named,
                },
            ..
        } => {
            source.to_string() == "streaming"
                && named
                    .as_ref()
                    .is_some_and(|named| named.as_str() == account)
        }
        _ => false,
    })
}

fn stories_today(node: &Node) -> u32 {
    let explain = Explain {
        station: None,
        profile: None,
        item: None,
    };
    let counters: Vec<CounterCount> = node.explain_rules(&explain).unwrap().counters;
    (counters.iter())
        .find(|count| count.rule.to_string() == "stories-a-day")
        .expect("the limit's counter is explained")
        .count
}

fn switch_to(node: &mut Node, profile: &str) {
    node.switch_profile(&SwitchProfile {
        station: "demo".parse().unwrap(),
        profile: profile.parse().unwrap(),
    })
    .unwrap();
}

/// The accounts of the streaming service as `node.overview` gives them: each with whether it is signed in.
fn accounts(node: &Node) -> serde_json::Value {
    serde_json::to_value(node.overview()).unwrap()["sources"].clone()
}

/// S-19, "Authorisation expired": the sign-in of the family's account of the streaming service has run out. The
/// service's tiles show the badge "authorisation needed", and a press on one gives feedback and plays nothing; the
/// files, the radio and the limit work as before; the API names the account that waits for its sign-in; and once it is
/// signed in again the tiles recover without a restart. A profile that listens with another account, still signed
/// in, is not touched. The notice with its action "sign in again", which D91 of `plan-0.4.md` reads as the CLI's and
/// the API's, comes with the sign-in itself (row B2 of that plan).
#[test]
fn s_19_authorisation_expired() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    node.take_log();

    // Signed in, the service plays as anything does, and the API says so.
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
    let account = |account: &str, label: &str, default: bool, signed_in: bool| {
        json!({
            "account": account, "label": label, "default": default, "signed-in": signed_in, "known": true,
        })
    };
    let streaming = |family: bool, kids: bool| {
        json!([{
            "source": "streaming",
            "accounts": [
                account("family", "The family's plan", true, family),
                account("kids", "kids", false, kids),
            ],
            "refuses": false,
        }])
    };
    assert_eq!(accounts(&node), streaming(true, true));

    // The family's sign-in runs out: the node learns it when it next asks its sources, and says it once.
    plugins.accounts.run_out("family");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        node.take_log(),
        [
            "the account 'family' of the source 'streaming' is not signed in: its tiles say so, and play again \
             once it is"
        ]
    );
    assert_eq!(accounts(&node), streaming(false, true));

    // The service's tiles show the badge; the others are as they were.
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Idle)
    );
    assert_eq!(
        key(&plugins, SONGS),
        needs_sign_in(None, "Songs", Live::Idle)
    );
    assert_eq!(said(&node, SONG), "First song, authorisation needed");
    assert_eq!(
        key(&plugins, SAM),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(key(&plugins, RADIO), drawn(None, "Radio", Live::Idle));

    // A press on one gives its feedback at once and plays nothing.
    let song = press(&mut node, &plugins, SONG);
    assert!(refused_for(&song, "family") && !played(&song), "{song:?}");
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Refused)
    );
    assert_eq!(
        said(&node, SONG),
        "First song, cannot be played, authorisation needed"
    );

    // The limit counts the service's song with the stories, and the press that played nothing did not count.
    assert_eq!(stories_today(&node), 0);

    // Files, radio, rules and limits work as before: two stories are heard and counted, the third is the limit's to
    // refuse, and the radio plays.
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 2);
    let third = press(&mut node, &plugins, SAM);
    assert!(
        (third.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Restricted { .. },
                ..
            }
        )) && !played(&third),
        "{third:?}"
    );
    assert!(played(&press(&mut node, &plugins, RADIO)));

    // What the service lists meanwhile says the same from its first image on: the entries are the family's to hear
    // with the account that is not signed in.
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, (0, 1)), "First song, authorisation needed");
    assert_eq!(said(&node, (0, 2)), "Second song, authorisation needed");
    let second = press(&mut node, &plugins, (0, 2));
    assert!(
        refused_for(&second, "family") && !played(&second),
        "{second:?}"
    );

    // Mia listens with the account `kids`, which is signed in: her tiles have no badge, and play.
    switch_to(&mut node, "mia");
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
    switch_to(&mut node, "family");
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Idle)
    );
    node.take_log();

    // The family signs in again: the tiles recover without a restart, and play.
    plugins.accounts.sign_in("family");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        node.take_log(),
        ["the account 'family' of the source 'streaming' is signed in again: its tiles play again"]
    );
    assert_eq!(accounts(&node), streaming(true, true));
    assert_eq!(key(&plugins, SONGS), drawn(None, "Songs", Live::Idle));
    assert!(!said(&node, SONG).contains("authorisation needed"));
    // The song is under the day's limit, which the stories used up: it is the limit's to refuse now, and the count is
    // what the stories made it.
    let song = press(&mut node, &plugins, SONG);
    assert!(
        (song.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Restricted { .. },
                ..
            }
        )) && !played(&song),
        "{song:?}"
    );
    assert_eq!(stories_today(&node), 2);
    // What the limit does not hold plays.
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, (0, 2)), "Second song");
    assert!(played(&press(&mut node, &plugins, (0, 2))));
}
