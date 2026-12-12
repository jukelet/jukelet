//! The connectivity service through a node (ADR 0018, NF-OFF-2, NF-OFF-5): while the internet is away, the tiles of
//! items that need it are offline and a press on them is refused at once, while what is on the local network plays on;
//! an item whose source could not reach it is offline, not unavailable (D11); when the internet comes back the badges
//! go and the sources are asked again at once, without a restart.

mod common;

use common::*;
use jukelet_core::{Event, Refusal};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::connectivity::{Host, Probe, Reach};
use jukelet_host::node::Node;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the probe found, how often it was asked, and the hosts it was given.
type Probed = (Option<Reach>, usize, Vec<Host>);

/// A probe the test sets, which counts how often it was asked and keeps the hosts it was given.
#[derive(Clone, Default)]
struct Set(Arc<Mutex<Probed>>);

impl Set {
    fn set(&self, internet: bool) {
        self.0.lock().unwrap().0 = Some(Reach {
            local: true,
            internet,
        });
    }

    fn asked(&self) -> usize {
        self.0.lock().unwrap().1
    }

    fn hosts(&self) -> Vec<Host> {
        self.0.lock().unwrap().2.clone()
    }
}

impl Probe for Set {
    fn reach(&self) -> Option<Reach> {
        self.0.lock().unwrap().0
    }
    fn ask(&self) {
        self.0.lock().unwrap().1 += 1;
    }
    fn aim(&self, hosts: Vec<Host>) {
        self.0.lock().unwrap().2 = hosts;
    }
}

const TICK: Duration = Duration::from_millis(100);

fn refused_offline(events: &[Event]) -> bool {
    (events.iter()).any(|event| {
        matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Offline,
                ..
            }
        )
    })
}

#[test]
fn while_the_internet_is_away_its_tiles_are_offline_and_refused_at_once_and_come_back_with_it() {
    let mut home = household(HOUSEHOLD);
    let probe = Set::default();
    home.node.use_probe(Box::new(probe.clone()));
    // Only the station on the internet is a host to try: the file of Strażak Sam is on the local network, and the
    // album is a service's.
    assert_eq!(
        probe.hosts(),
        vec![Host {
            name: "stream.example".into(),
            port: 443
        }]
    );
    home.node.take_log();
    let matrix = home.node.compatibility(&Caller::local()).unwrap();

    probe.set(false);
    home.node.advance(TICK);
    assert_eq!(home.key(0, 1), offline("Radio", Live::Idle));
    // What the output plays of the source is said of their declarations, with or without the internet (F-OUT-5).
    assert_eq!(home.node.compatibility(&Caller::local()).unwrap(), matrix);
    // The album is a service's, which this output does not play in any case: not offline.
    assert_eq!(home.key(0, 2), unavailable("Kind of Blue", Live::Idle));
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    let said = home.node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("the internet cannot be reached")),
        "{said:?}"
    );

    // A press on the station is refused at once, not after its start times out; the file plays.
    let events = home.press(0, 1);
    assert!(refused_offline(&events), "{events:?}");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::PlayRequested { .. }))
    );
    assert_eq!(home.key(0, 1), offline("Radio", Live::Refused));
    let events = home.press(0, 0);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );

    probe.set(true);
    home.node.advance(TICK);
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    let said = home.node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("the internet is back")),
        "{said:?}"
    );
}

#[test]
fn an_item_whose_source_cannot_reach_it_is_offline_and_asked_for_at_once_when_the_internet_is_back()
{
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let surface = plugins.surface.borrow().clone().unwrap();
    let probe = Set::default();
    probe.set(false);
    node.use_probe(Box::new(probe.clone()));
    // The sources said they could not reach their service: the probe is asked to look soon.
    assert!(probe.asked() > 0);
    node.advance(TICK);
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        offline("Radio", Live::Idle),
        "offline, not unavailable (D11)"
    );

    // Back well before the source would be asked again by itself.
    plugins.offline.set(false);
    probe.set(true);
    node.advance(TICK);
    assert_eq!(
        surface.borrow().image("deck", 0, 1).cloned(),
        drawn(None, "Radio", Live::Idle)
    );
}

#[test]
fn a_node_without_a_probe_takes_the_internet_for_there() {
    let mut home = household(HOUSEHOLD);
    home.node.advance(TICK);
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    let said = home.node.take_log();
    assert!(
        !said.iter().any(|line| line.contains("internet")),
        "{said:?}"
    );
}

/// Without a network, a stream on the local network is offline too; that the internet is away is not said on top of
/// it, nor that it is back when the network returns (found by the review of A2).
#[test]
fn without_a_network_whatever_needs_one_is_offline_and_the_log_says_only_that() {
    let mut home = household(HOUSEHOLD);
    let probe = Set::default();
    home.node.use_probe(Box::new(probe.clone()));
    home.node.take_log();

    *probe.0.lock().unwrap() = (
        Some(Reach {
            local: false,
            internet: false,
        }),
        0,
        probe.hosts(),
    );
    home.node.advance(TICK);
    // Strażak Sam is a file on a server of the local network, `files`.
    let sam = drawn_tile(&Tile {
        icon: Some(Icon::Emoji("🚒".into())),
        label: "Wielki pożar".into(),
        badges: vec![Badge {
            kind: BadgeKind::Offline,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    });
    assert_eq!(home.key(0, 0), sam);
    assert_eq!(home.key(0, 1), offline("Radio", Live::Idle));
    assert_eq!(
        home.node.take_log(),
        ["the node has no network: only what is on this machine plays"]
    );

    probe.set(true);
    home.node.advance(TICK);
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(home.node.take_log(), ["the node has a network again"]);
}
