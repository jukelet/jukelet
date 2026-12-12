//! A node from a configuration document to simulated devices: flow 1 of `docs/architecture/flows.md`, in one
//! process, with every layer real except the devices.

mod common;

use common::*;
use jukelet_core::{Event, Refusal, Transport};
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;

#[test]
fn a_started_node_shows_the_home_screen_on_the_surface() {
    let mut home = household(HOUSEHOLD);
    // A placement without a label is named after its item, as the source names it.
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    assert_eq!(home.key(0, 2), unavailable("Kind of Blue", Live::Idle));
    assert_eq!(home.key(1, 0), unavailable("Missing", Live::Idle));
    assert_eq!(
        home.key(1, 1),
        drawn(None, "", Live::Idle),
        "an empty key is drawn dark, not left as it was"
    );
    assert_eq!(
        home.surface.borrow().received("deck"),
        6,
        "one image per key"
    );

    // The source does not have the fourth item; the node starts anyway and says so.
    let log = home.node.take_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].contains("'deleted'") && log[0].contains("will not play"),
        "{log:?}"
    );
}

#[test]
fn a_press_plays_and_the_tile_follows_the_output() {
    let mut home = household(HOUSEHOLD);
    home.node.take_events();
    let output = "browser/tab".parse().unwrap();

    // Flow 1: the press is answered on the tile before the output has done anything.
    let events = home.press(0, 0);
    assert_eq!(
        events,
        [Event::PlayRequested {
            surface: Some(jukelet_core::SurfaceId(1)),
            output,
            item: item("sam/1")
        }]
    );
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Starting)
    );
    assert_eq!(
        home.key(0, 1),
        drawn(None, "Radio", Live::Idle),
        "the other tiles are as they were"
    );

    let states = |events: Vec<Event>| -> Vec<Transport> {
        events
            .into_iter()
            .map(|event| match event {
                Event::PlaybackChanged { state, .. } => state,
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    };
    assert_eq!(states(home.tick()), [Transport::Transitioning]);
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Starting)
    );
    assert_eq!(states(home.tick()), [Transport::Playing]);
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Playing)
    );

    // Another tile replaces it; the output ends the first item and the mark moves.
    home.press(0, 1);
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Starting));
    home.tick();
    home.tick();
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Playing));

    // The stream ends.
    home.output.borrow_mut().finish("tab").unwrap();
    home.node.pump();
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    assert_eq!(
        home.node.take_log(),
        ["source 'catalogue' does not offer 'deleted' (NotFound); its tiles will not play"]
    );
}

#[test]
fn what_cannot_play_is_refused_on_the_tile() {
    let mut home = household(HOUSEHOLD);
    home.node.take_events();

    // The album exists at a service only, and a browser tab has no client for it.
    let events = home.press(0, 2);
    assert!(
        matches!(
            &events[..],
            [Event::PlayRefused {
                reason: Refusal::NotPlayable(_),
                ..
            }]
        ),
        "{events:?}"
    );
    assert_eq!(home.key(0, 2), unavailable("Kind of Blue", Live::Refused));

    // The deleted file: the tile is there and says no.
    let events = home.press(1, 0);
    assert!(
        matches!(
            &events[..],
            [Event::PlayRefused {
                reason: Refusal::UnknownItem,
                ..
            }]
        ),
        "{events:?}"
    );
    assert_eq!(home.key(1, 0), unavailable("Missing", Live::Refused));
    assert_eq!(
        home.key(0, 2),
        unavailable("Kind of Blue", Live::Idle),
        "the earlier mark is gone"
    );
    assert!(
        !home.output.borrow_mut().tick(),
        "the output was never asked"
    );
}

#[test]
fn a_tile_is_rendered_once_and_sent_only_when_it_changes() {
    let mut home = household(HOUSEHOLD);
    assert_eq!(home.surface.borrow().received("deck"), 6);
    home.press(1, 2);
    assert_eq!(
        home.surface.borrow().received("deck"),
        6,
        "a press on an empty key changes nothing"
    );
    home.press(0, 0);
    assert_eq!(
        home.surface.borrow().received("deck"),
        7,
        "one changed tile sends one image (ADR 0022)"
    );
    home.tick();
    assert_eq!(
        home.surface.borrow().received("deck"),
        7,
        "transitioning looks like starting: nothing is sent"
    );
    home.tick();
    assert_eq!(
        home.surface.borrow().received("deck"),
        8,
        "playing changes the one tile again"
    );
}

#[test]
fn a_plugin_the_program_does_not_have_stops_the_start() {
    let document = HOUSEHOLD
        .replacen("plugin: simulated-source", "plugin: spotify", 1)
        .replacen("plugin: virtual-surface", "plugin: streamdeck", 1);
    let config = parse(&document, "home.yaml").unwrap();
    let Err(problems) = Node::start(&config, &Simulators::default(), None).map(|_| ()) else {
        panic!("the node must not start")
    };
    assert_eq!(
        problems,
        [
            "source 'catalogue': the plugin 'spotify' is not available: this program has no such source plugin",
            "surface 'demo': the plugin 'streamdeck' is not available: this program has no such surface plugin",
        ]
    );

    let bad_settings = HOUSEHOLD.replacen("rows: 2, ", "", 1);
    let config = parse(&bad_settings, "home.yaml").unwrap();
    let Err(problems) = Node::start(&config, &Simulators::default(), None).map(|_| ()) else {
        panic!("the node must not start")
    };
    assert_eq!(
        problems,
        ["surface 'demo': the plugin 'virtual-surface' is not available: 'rows' is missing"]
    );
}

#[test]
fn a_node_without_its_output_refuses_and_says_which() {
    // The station plays on a device the output plugin does not report.
    let document = HOUSEHOLD.replacen("output: browser/tab", "output: browser/kitchen", 1);
    let mut home = household(&document);
    home.node.take_events();
    let events = home.press(0, 0);
    let expected: jukelet_domain::id::ConfigKey = "browser/kitchen".parse().unwrap();
    assert!(
        matches!(&events[..], [Event::PlayRefused { reason: Refusal::OutputUnavailable { output }, .. }] if *output == expected),
        "{events:?}"
    );
}

/// A probe that counts how often it was asked, and finds the network as it was.
#[derive(Clone, Default)]
struct Asked(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl jukelet_host::connectivity::Probe for Asked {
    fn reach(&self) -> Option<jukelet_host::connectivity::Reach> {
        None
    }
    fn ask(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    fn aim(&self, _: Vec<jukelet_host::connectivity::Host>) {}
}

/// An output that answers a play `timeout` cannot take it now, as one that paces its own requests (contract 0.13,
/// `rate-limited`): the start fails as any refused start, and its tile says so, but the network is not looked at,
/// which a speaker out of reach makes the host do.
#[test]
fn an_output_that_cannot_take_a_play_now_is_no_sign_of_the_network() {
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let probe = Asked::default();
    node.use_probe(Box::new(probe.clone()));
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    node.take_events();
    node.take_log();
    let press = |node: &mut Node| {
        let asked = probe.0.load(std::sync::atomic::Ordering::SeqCst);
        surface.borrow_mut().press("deck", 0, 0).unwrap();
        node.pump();
        let events = node.take_events();
        let tile = surface.borrow().image("deck", 0, 0).cloned();
        (
            events,
            tile,
            probe.0.load(std::sync::atomic::Ordering::SeqCst) - asked,
        )
    };

    state.borrow_mut().busy = true;
    let (events, tile, probed) = press(&mut node);
    assert!(
        matches!(
            &events[..],
            [
                Event::PlayRequested { .. },
                Event::PlaybackChanged {
                    state: Transport::Stopped,
                    ..
                },
                Event::StartFailed { .. }
            ]
        ),
        "{events:?}"
    );
    assert_eq!(tile, drawn(Some("🚒"), "Wielki pożar", Live::Failed));
    assert_eq!(probed, 0, "the network is not looked at");
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("could not take the request now")
                && line.contains("no sign of the network")),
        "{log:?}"
    );

    // A speaker out of reach is a sign of the network.
    {
        let mut state = state.borrow_mut();
        state.busy = false;
        state.refuses = true;
    }
    let (_, _, probed) = press(&mut node);
    assert_eq!(probed, 1);
}

#[test]
fn an_output_that_refuses_or_goes_away_does_not_leave_a_tile_starting() {
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    node.take_events();
    node.take_log();
    let press = |node: &mut Node| {
        surface.borrow_mut().press("deck", 0, 0).unwrap();
        node.pump();
        (
            node.take_events(),
            surface.borrow().image("deck", 0, 0).cloned(),
        )
    };

    // The speaker cannot be reached: the request ends at once, and the tile says that it did not play (until the
    // review of B5 it went back to idle without a word), and the log says why, with the plugin's reason, once.
    state.borrow_mut().refuses = true;
    let (events, tile) = press(&mut node);
    assert!(
        matches!(
            &events[..],
            [
                Event::PlayRequested { .. },
                Event::PlaybackChanged {
                    state: Transport::Stopped,
                    ..
                },
                Event::StartFailed { .. }
            ]
        ),
        "{events:?}"
    );
    assert_eq!(tile, drawn(Some("🚒"), "Wielki pożar", Live::Failed));
    let log = node.take_log();
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(
        log[0].starts_with("'Wielki pożar' did not play: ")
            && log[0].contains("refused to play")
            && log[0].contains("no route to the speaker"),
        "{log:?}"
    );

    // The speaker is unplugged while it takes a request: the plugin says its devices changed.
    {
        let mut state = state.borrow_mut();
        state.refuses = false;
        state.unplugged = true;
        state.announce = true;
    }
    let (events, tile) = press(&mut node);
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();
    assert!(
        matches!(&events[..], [Event::PlayRequested { .. }, Event::OutputDetached { output: gone }] if *gone == output)
    );
    assert_eq!(
        tile,
        drawn(Some("🚒"), "Wielki pożar", Live::Idle),
        "nothing plays on a speaker that is gone"
    );

    // Without the speaker a press is refused with the reason.
    let (events, _) = press(&mut node);
    assert!(
        matches!(
            &events[..],
            [Event::PlayRefused {
                reason: Refusal::OutputUnavailable { .. },
                ..
            }]
        ),
        "{events:?}"
    );
}

/// S-26 with the simulators: the cable of the surface is pulled and plugged in again.
#[test]
fn an_unplugged_surface_comes_back_with_what_the_node_shows_now() {
    use jukelet_api::playback::{NowPlaying, State};

    let mut home = household(HOUSEHOLD);
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();
    let playing = |home: &Household| {
        let query = NowPlaying {
            output: output.clone(),
        };
        let now = home.node.now_playing(&Caller::local(), &query).unwrap().now;
        now.map(|now| (now.item, now.state))
    };
    home.press(0, 0);
    while playing(&home) != Some((item("sam/1"), State::Playing)) {
        home.tick();
    }
    let sent = home.surface.borrow().received("deck");
    home.node.take_events();

    // Pulled: the surface leaves the node, and what plays goes on.
    home.surface.borrow_mut().unplug("deck");
    home.node.pump();
    let surface = jukelet_core::SurfaceId(1);
    assert_eq!(
        home.node.take_events(),
        [Event::SurfaceDetached { surface }]
    );
    assert_eq!(home.node.overview(&Caller::local()).unwrap().surfaces, []);
    home.tick();
    assert_eq!(playing(&home), Some((item("sam/1"), State::Playing)));
    assert_eq!(home.key(0, 0), None, "an unplugged deck shows nothing");

    // Plugged in: the surface is back under its name, and every key is drawn anew, with what plays marked.
    // The core knows it by a new handle and by its name, under which it kept where the surface was.
    home.surface.borrow_mut().plug("deck");
    home.node.pump();
    assert!(
        matches!(home.node.take_events()[..], [Event::SurfaceAttached { surface: back }] if back != surface)
    );
    assert_eq!(
        home.node.overview(&Caller::local()).unwrap().surfaces,
        ["deck".parse().unwrap()]
    );
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Playing)
    );
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    assert_eq!(
        home.surface.borrow().received("deck"),
        sent + 6,
        "the whole screen, not only what changed since"
    );
    // And its keys work.
    home.press(0, 1);
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Starting));
}

/// F-CS-6 through a node: a surface that nobody presses dims, and the first press on it only wakes it.
#[test]
fn a_surface_left_alone_dims_and_a_press_wakes_it_without_playing() {
    use std::time::Duration;

    let dimming = HOUSEHOLD.replace(
        "    default-profile:",
        "    brightness: 60\n    dim: { after-inactivity: 2m, to: 5 }\n    default-profile:",
    );
    assert_ne!(dimming, HOUSEHOLD, "the household has a station to change");
    let mut home = household(&dimming);
    let brightness = |home: &Household| home.surface.borrow().brightness("deck");
    assert_eq!(brightness(&home), Some(60), "told when it attached");
    home.node.take_events();

    // Time in the small pieces a program hands it over in.
    for _ in 0..119 {
        home.node.advance(Duration::from_secs(1));
    }
    assert_eq!(brightness(&home), Some(60));
    for _ in 0..60 {
        home.node.advance(Duration::from_millis(20));
    }
    assert_eq!(brightness(&home), Some(5));
    let surface = jukelet_core::SurfaceId(1);
    assert_eq!(home.node.take_events(), [Event::SurfaceDimmed { surface }]);

    // The press wakes the deck. Nothing plays and no tile changes.
    let sent = home.surface.borrow().received("deck");
    assert_eq!(home.press(0, 0), [Event::SurfaceWoke { surface }]);
    assert_eq!(brightness(&home), Some(60));
    assert_eq!(home.surface.borrow().received("deck"), sent);
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );

    // The next press plays.
    assert!(matches!(
        home.press(0, 0)[..],
        [Event::PlayRequested { .. }]
    ));

    // A press through the API, by someone who sees the screen in a browser, wakes the deck and acts.
    for _ in 0..121 {
        home.node.advance(Duration::from_secs(1));
    }
    assert_eq!(brightness(&home), Some(5));
    home.node.take_events();
    let press = jukelet_api::surface::Press {
        surface: "deck".parse().unwrap(),
        key: 1,
        gesture: Default::default(),
    };
    home.node.press(&Caller::local(), &press).unwrap();
    assert_eq!(brightness(&home), Some(60));
    assert!(matches!(
        home.node.take_events()[..],
        [Event::SurfaceWoke { .. }, Event::PlayRequested { .. }]
    ));

    // A household that says nothing about brightness has its surfaces left alone.
    let mut plain = household(HOUSEHOLD);
    plain.node.advance(Duration::from_secs(100_000));
    assert_eq!(plain.surface.borrow().brightness("deck"), Some(100));
    assert_eq!(plain.node.take_log().len(), 1, "only the missing item");
}

/// The busy indicator through the node: an output that never makes the item audible does not leave the tile busy
/// for ever. The tile says that it did not play, the output is told to stop, the API says that nothing plays, and
/// the log says why.
#[test]
fn a_start_that_never_becomes_audible_is_given_up_and_reported() {
    use jukelet_api::playback::NowPlaying;
    use std::time::Duration;
    let mut home = household(HOUSEHOLD);
    home.node.take_log();
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();
    let busy = drawn(Some("🚒"), "Wielki pożar", Live::Starting);

    home.press(0, 0);
    assert_eq!(home.key(0, 0), busy);
    let received = home.surface.borrow().received("deck");
    // The output never reports: time goes by in the steps of the program's loop.
    let step = Duration::from_millis(20);
    let steps = jukelet_core::STARTING_TIMEOUT.as_millis() / step.as_millis();
    for _ in 1..steps {
        home.node.advance(step);
    }
    assert_eq!(home.key(0, 0), busy, "busy until the timeout");
    assert_eq!(
        home.surface.borrow().received("deck"),
        received,
        "waiting sends no image"
    );
    assert!(home.node.take_log().is_empty());

    home.node.advance(step);
    home.node.pump();
    assert_eq!(
        home.node.take_events(),
        [Event::StartTimedOut {
            output: output.clone(),
            item: item("sam/1")
        }]
    );
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Failed)
    );
    assert_eq!(home.surface.borrow().received("deck"), received + 1);
    let log = home.node.take_log();
    assert_eq!(
        log,
        [
            "the output 'browser/tab' did not make 'Wielki pożar' audible within 15 s; it was told to stop"
        ]
    );
    let now = home
        .node
        .now_playing(&Caller::local(), &NowPlaying { output })
        .unwrap();
    assert_eq!(now.now, None);
    let screen = home
        .node
        .screen(
            &Caller::local(),
            &jukelet_api::surface::Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(screen.keys[0].text, "Wielki pożar, did not play");
    // The simulated output was told to stop; nothing it has left to say changes the tile.
    assert!(!home.output.borrow_mut().tick());
    assert_eq!(home.tick(), Vec::new());
}

/// An output that transitions after it made the item audible is not starting again: the tile and the API say it
/// plays, and the node never stops it on its own however long it lasts (found by the review of B5).
#[test]
fn an_output_that_buffers_after_it_played_is_left_playing() {
    use jukelet_api::playback::{NowPlaying, State};
    use jukelet_plugin_api::output::Transport as Reported;
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();
    let now = |node: &Node| {
        let playing = node.now_playing(
            &Caller::local(),
            &NowPlaying {
                output: output.clone(),
            },
        );
        playing.unwrap().now.map(|now| now.state)
    };

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let play = state.borrow().played[0];
    state.borrow_mut().report(play, Reported::Playing);
    node.pump();
    assert_eq!(now(&node), Some(State::Playing));
    state.borrow_mut().report(play, Reported::Transitioning);
    node.pump();
    assert_eq!(now(&node), Some(State::Playing));
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Playing)
    );
    for _ in 0..1000 {
        node.advance(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        state.borrow().stops,
        0,
        "the node never stops it on its own"
    );
    assert_eq!(now(&node), Some(State::Playing));
}

/// A stop through the API while the item starts ends the start at once, without a mark and without a word in the
/// log; the output is told to stop once (found by the review of B5).
#[test]
fn a_stop_while_starting_ends_the_start_quietly() {
    use jukelet_api::playback::{NowPlaying, Stop};
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();
    node.take_log();

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    node.stop(
        &Caller::local(),
        &Stop {
            output: output.clone(),
        },
    )
    .unwrap();
    let playing = node
        .now_playing(&Caller::local(), &NowPlaying { output })
        .unwrap();
    assert_eq!(playing.now, None);
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    for _ in 0..1000 {
        node.advance(std::time::Duration::from_millis(20));
    }
    assert_eq!(state.borrow().stops, 1);
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// A start that the output stops before it was audible, as a speaker that refuses the stream it fetched does, did
/// not play: the tile and the API say so, and the log names the output and the item (found by the review of B5). A
/// start that another press replaces is no failure.
#[test]
fn a_start_that_the_output_stops_before_it_is_audible_did_not_play() {
    use jukelet_plugin_api::output::Transport as Reported;
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    node.take_log();
    let words = |node: &Node| {
        let shown = node
            .screen(
                &Caller::local(),
                &jukelet_api::surface::Screen {
                    surface: "deck".parse().unwrap(),
                },
            )
            .unwrap();
        shown.keys[0].text.clone()
    };

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let play = state.borrow().played[0];
    state.borrow_mut().report(play, Reported::Transitioning);
    state.borrow_mut().report(play, Reported::Stopped);
    node.pump();
    assert_eq!(words(&node), "Wielki pożar, did not play");
    assert_eq!(
        node.take_log(),
        ["the output 'browser/tab' stopped 'Wielki pożar' before it was audible; it did not play"]
    );

    // Replaced by another press, the first request's end is no failure of anything.
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    let first = state.borrow().played[1];
    state.borrow_mut().report(first, Reported::Stopped);
    node.pump();
    assert_eq!(words(&node), "Wielki pożar");
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// A real output may ignore the stop at the timeout and start late. The node tells it to stop again and says so,
/// the API keeps saying that nothing plays, and a stop through the API reaches it while it stays attached (found by
/// the review of B5).
#[test]
fn a_late_start_after_the_timeout_is_stopped_again_and_logged() {
    use jukelet_api::playback::{NowPlaying, Stop};
    use jukelet_plugin_api::output::Transport as Reported;
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    let output: jukelet_domain::id::ConfigKey = "browser/tab".parse().unwrap();

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let play = state.borrow().played[0];
    let step = std::time::Duration::from_millis(20);
    for _ in 0..(jukelet_core::STARTING_TIMEOUT.as_millis() / step.as_millis()) {
        node.advance(step);
    }
    node.pump();
    assert_eq!(state.borrow().stops, 1, "told to stop at the timeout");
    node.take_log();

    state.borrow_mut().report(play, Reported::Playing);
    node.pump();
    assert_eq!(state.borrow().stops, 2, "told again");
    assert_eq!(
        node.take_log(),
        [
            "the output 'browser/tab' plays 'Wielki pożar', which Jukelet had ended; it was told to stop again"
        ]
    );
    let playing = node
        .now_playing(
            &Caller::local(),
            &NowPlaying {
                output: output.clone(),
            },
        )
        .unwrap();
    assert_eq!(playing.now, None);
    assert_eq!(
        surface.borrow().image("deck", 0, 0).cloned(),
        drawn(Some("🚒"), "Wielki pożar", Live::Failed)
    );
    node.stop(&Caller::local(), &Stop { output }).unwrap();
    assert_eq!(state.borrow().stops, 3, "a stop through the API reaches it");

    // An output that keeps reporting is told to stop three times in all, said once that it is no longer told, and
    // then not logged again (found by the second round of the review of B5).
    for _ in 0..10 {
        state.borrow_mut().report(play, Reported::Playing);
        node.pump();
    }
    assert_eq!(state.borrow().stops, 3 + 2);
    let log = node.take_log();
    assert_eq!(log.len(), 3, "{log:#?}");
    assert!(log[2].contains("is no longer told to stop"), "{log:#?}");
}

/// A device that declares anew what it accepts while it plays stays attached and keeps what it plays, which a stop
/// still reaches (found by the reviews of C1 and C7); one that declares the same is left as it is.
#[test]
fn an_output_that_declares_anew_keeps_what_it_plays() {
    use jukelet_api::playback::Stop;
    use jukelet_plugin_api::output::Transport as Reported;
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let state = plugins.fickle.borrow().clone().unwrap();
    let surface = plugins.surface.borrow().clone().unwrap();
    node.pump();
    node.take_events();

    state.borrow_mut().declare(&[]);
    node.pump();
    assert_eq!(node.take_events(), [], "nothing changed");

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let play = state.borrow().played[0];
    state.borrow_mut().report(play, Reported::Playing);
    node.pump();
    node.take_events();

    state.borrow_mut().declare(&["aac", "mp3"]);
    node.pump();
    assert_eq!(node.take_events(), [], "it stays attached");
    node.stop(
        &Caller::local(),
        &Stop {
            output: "browser/tab".parse().unwrap(),
        },
    )
    .unwrap();
    assert_eq!(state.borrow().stops, 1, "the stop reaches it");
}
