//! A node from a configuration document to simulated devices: flow 1 of `docs/architecture/flows.md`, in one
//! process, with every layer real except the devices.

use jukelet_core::{Event, Refusal, Transport};
use jukelet_domain::id::{ItemId, Slug};
use jukelet_domain::tile::{Icon, Live, Tile};
use jukelet_host::config::parse;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as Speaker, Output, PlayRequest};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, Image, KeyGrid, Surface};
use jukelet_plugin_api::types::{Error, HttpStream, PlayableForm, ServiceUri};
use jukelet_plugin_simulators::{Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface};
use jukelet_render::{FontSet, Profile, Theme, render};
use std::cell::RefCell;
use std::rc::Rc;

const HOUSEHOLD: &str = r#"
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
    name: Bajki
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: "Radio" }
      album: { order: 30, item: { source: catalogue, path: album } }
      gone: { order: 40, item: { source: catalogue, path: deleted }, label: "Zaginiona" }
"#;

fn stream(url: &str) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream { url: url.into() })
}

fn catalogue() -> SimulatedSource {
    let spotify = PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: "spotify:album:1".into(),
    });
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![Entry::track(
                "sam/1",
                "Wielki pożar",
                stream("http://files/sam-1.mp3"),
            )],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track("album", "Kind of Blue", spotify),
    ])
}

/// A plugin that the test keeps a hand on after the node has taken it.
struct Shared<T>(Rc<RefCell<T>>);

impl Output for Shared<SimulatedOutput> {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        self.0.borrow_mut().devices()
    }
    fn play(&mut self, device: String, request: PlayRequest) -> Result<(), Error> {
        self.0.borrow_mut().play(device, request)
    }
    fn stop(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().stop(device)
    }
}

impl Surface for Shared<VirtualSurface> {
    fn devices(&mut self) -> Result<Vec<Deck>, Error> {
        self.0.borrow_mut().devices()
    }
    fn set_key_image(
        &mut self,
        device: String,
        row: u8,
        column: u8,
        image: Image,
    ) -> Result<(), Error> {
        self.0
            .borrow_mut()
            .set_key_image(device, row, column, image)
    }
    fn clear(&mut self, device: String) -> Result<(), Error> {
        self.0.borrow_mut().clear(device)
    }
}

/// An output whose device can refuse to play and can go away, as a speaker that is unplugged does.
struct Fickle {
    state: Rc<RefCell<FickleState>>,
    host: Box<dyn HostEvents>,
}

#[derive(Default)]
struct FickleState {
    refuses: bool,
    unplugged: bool,
    /// Set by the test to make the plugin tell the host that its devices changed.
    announce: bool,
}

impl Output for Fickle {
    fn devices(&mut self) -> Result<Vec<Speaker>, Error> {
        let accepts = AcceptedForms {
            http_schemes: vec!["http".into(), "https".into()],
            ..AcceptedForms::default()
        };
        let device = Speaker {
            id: "tab".into(),
            name: "Fickle".into(),
            accepts,
        };
        Ok(if self.state.borrow().unplugged {
            vec![]
        } else {
            vec![device]
        })
    }
    fn play(&mut self, _: String, _: PlayRequest) -> Result<(), Error> {
        if std::mem::take(&mut self.state.borrow_mut().announce) {
            self.host.devices_changed();
        }
        if self.state.borrow().refuses {
            Err(Error::Unreachable("no route to the speaker".into()))
        } else {
            Ok(())
        }
    }
    fn stop(&mut self, _: String) -> Result<(), Error> {
        Ok(())
    }
}

/// The plugins this "program" was built with: the three simulators. It remembers the instances it made.
#[derive(Default)]
struct Simulators {
    fickle: RefCell<Option<Rc<RefCell<FickleState>>>>,
    output: RefCell<Option<Rc<RefCell<SimulatedOutput>>>>,
    surface: RefCell<Option<Rc<RefCell<VirtualSurface>>>>,
}

impl Plugins for Simulators {
    fn source(&self, plugin: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "simulated-source" => Ok(Box::new(catalogue())),
            _ => Err("this program has no such source plugin".into()),
        }
    }

    fn output(
        &self,
        plugin: &Slug,
        _: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        if plugin.as_str() == "fickle-output" {
            let state = Rc::<RefCell<FickleState>>::default();
            *self.fickle.borrow_mut() = Some(state.clone());
            return Ok(Box::new(Fickle { state, host }));
        }
        if plugin.as_str() != "simulated-output" {
            return Err("this program has no such output plugin".into());
        }
        // A browser tab: it fetches anything over HTTP and has no client of any service.
        let accepts = AcceptedForms {
            http_schemes: vec!["http".into(), "https".into()],
            ..AcceptedForms::default()
        };
        let device = Speaker {
            id: "tab".into(),
            name: "Browser tab".into(),
            accepts,
        };
        let output = Rc::new(RefCell::new(SimulatedOutput::new(vec![device], host)));
        *self.output.borrow_mut() = Some(output.clone());
        Ok(Box::new(Shared(output)))
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        if plugin.as_str() != "virtual-surface" {
            return Err("this program has no such surface plugin".into());
        }
        let number = |name: &str| {
            settings
                .get(name)
                .and_then(|value| value.as_u64())
                .ok_or(format!("'{name}' is missing"))
        };
        let keys = KeyGrid {
            rows: number("rows")? as u8,
            columns: number("columns")? as u8,
            image_width: number("size")? as u16,
            image_height: number("size")? as u16,
        };
        let device = Deck {
            id: "deck".into(),
            name: "Virtual deck".into(),
            keys,
        };
        let surface = Rc::new(RefCell::new(VirtualSurface::new(vec![device], host)));
        *self.surface.borrow_mut() = Some(surface.clone());
        Ok(Box::new(Shared(surface)))
    }
}

/// A started node with its simulated devices.
struct Household {
    node: Node,
    output: Rc<RefCell<SimulatedOutput>>,
    surface: Rc<RefCell<VirtualSurface>>,
}

fn household(document: &str) -> Household {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    let node = Node::start(&config, &plugins).expect("the node starts");
    let output = plugins
        .output
        .borrow()
        .clone()
        .expect("the output was created");
    let surface = plugins
        .surface
        .borrow()
        .clone()
        .expect("the surface was created");
    Household {
        node,
        output,
        surface,
    }
}

impl Household {
    /// What a key of the deck shows.
    fn key(&self, row: u8, column: u8) -> Option<Image> {
        self.surface.borrow().image("deck", row, column).cloned()
    }

    fn press(&mut self, row: u8, column: u8) -> Vec<Event> {
        self.surface
            .borrow_mut()
            .press("deck", row, column)
            .unwrap();
        self.node.pump();
        self.node.take_events()
    }

    /// Lets the simulated output take one step.
    fn tick(&mut self) -> Vec<Event> {
        self.output.borrow_mut().tick();
        self.node.pump();
        self.node.take_events()
    }
}

/// The image the renderer makes of a tile at the deck's size: what the surface must have received.
fn drawn(icon: Option<&str>, label: &str, live: Live) -> Option<Image> {
    let tile = Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
    };
    let image = render(
        &tile,
        &Profile { size: 72 },
        &Theme::default(),
        &FontSet::bundled(),
    )
    .unwrap();
    Some(Image {
        width: 72,
        height: 72,
        rgb: image.as_rgb().to_vec(),
    })
}

fn item(external: &str) -> ItemId {
    ItemId::derive(&"simulated-source".parse().unwrap(), external)
}

#[test]
fn a_started_node_shows_the_home_screen_on_the_surface() {
    let mut home = household(HOUSEHOLD);
    // A placement without a label is named after its item, as the source names it.
    assert_eq!(
        home.key(0, 0),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    assert_eq!(home.key(0, 2), drawn(None, "Kind of Blue", Live::Idle));
    assert_eq!(home.key(1, 0), drawn(None, "Zaginiona", Live::Idle));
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
            surface: jukelet_core::SurfaceId(1),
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
    assert_eq!(home.key(0, 2), drawn(None, "Kind of Blue", Live::Refused));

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
    assert_eq!(home.key(1, 0), drawn(None, "Zaginiona", Live::Refused));
    assert_eq!(
        home.key(0, 2),
        drawn(None, "Kind of Blue", Live::Idle),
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
        12,
        "one changed tile sends the page again, for now"
    );
    home.tick();
    assert_eq!(
        home.surface.borrow().received("deck"),
        12,
        "transitioning looks like starting: nothing is sent"
    );
}

#[test]
fn a_plugin_the_program_does_not_have_stops_the_start() {
    let document = HOUSEHOLD
        .replacen("plugin: simulated-source", "plugin: spotify", 1)
        .replacen("plugin: virtual-surface", "plugin: streamdeck", 1);
    let config = parse(&document, "home.yaml").unwrap();
    let Err(problems) = Node::start(&config, &Simulators::default()).map(|_| ()) else {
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
    let Err(problems) = Node::start(&config, &Simulators::default()).map(|_| ()) else {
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

#[test]
fn an_output_that_refuses_or_goes_away_does_not_leave_a_tile_starting() {
    let config = parse(
        &HOUSEHOLD.replacen("plugin: simulated-output", "plugin: fickle-output", 1),
        "home.yaml",
    )
    .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins).unwrap();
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

    // The speaker cannot be reached: the request ends at once and the tile goes back.
    state.borrow_mut().refuses = true;
    let (events, tile) = press(&mut node);
    assert!(matches!(
        &events[..],
        [
            Event::PlayRequested { .. },
            Event::PlaybackChanged {
                state: Transport::Stopped,
                ..
            }
        ]
    ));
    assert_eq!(tile, drawn(Some("🚒"), "Wielki pożar", Live::Idle));
    let log = node.take_log();
    assert!(
        log[0].contains("refused to play") && log[0].contains("no route to the speaker"),
        "{log:?}"
    );

    // The speaker is unplugged while it takes a request: the plugin says its devices changed.
    *state.borrow_mut() = FickleState {
        refuses: false,
        unplugged: true,
        announce: true,
    };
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
