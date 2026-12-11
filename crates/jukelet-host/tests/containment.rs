//! A linked plugin that panics is contained (F-PLG-4, ADR 0004): the node goes on with the others, takes what the
//! instance had for gone, says so once and asks the instance nothing more.

mod common;

use common::*;
use jukelet_api::surface::{Gesture, Press, Screen};
use jukelet_core::{Event, Refusal};
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{ACCOUNTS_EVERY, Fuse, Node, Plugins, Settings};
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_simulators::{Fault, Faults, Faulty, Node as Entry, SimulatedSource};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Two sources, an output and two surfaces of one station: the deck, and the surface in the hall.
const HOUSE: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
  shelf: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output, settings: { name: browser } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72, id: hall } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, label: "Sam" }
      radio: { order: 20, item: { source: shelf, path: trojka }, label: "Radio" }
      album: { order: 30, item: { source: catalogue, path: album }, label: "Album" }
"#;

/// How long the sources let their items be kept: they are asked for them again after that, and a cache shows them
/// within it.
const KEPT_FOR: u32 = 90;

/// What every source of the household has, each item kept for [`KEPT_FOR`].
fn catalogue() -> SimulatedSource {
    let kept = |id: &str, title: &str| {
        let form = stream(&format!("https://stream.example/{id}.mp3"));
        Entry::track(id, title, form).kept_for(KEPT_FOR)
    };
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![kept("sam/1", "Wielki pożar"), kept("sam/2", "Na ratunek")],
        ),
        kept("trojka", "Trójka"),
        kept("album", "Kind of Blue"),
    ])
}

/// The plugins of the household, each instance wrapped so that the test makes its calls fail: the instance of a
/// source by its key, of an output by its setting `name`, and of a surface by the identifier of its device. The
/// outputs and the surfaces are those of the other tests, and so is a source with `settings: { service: true }`.
#[derive(Default)]
struct Faulted {
    plugins: Simulators,
    faults: RefCell<BTreeMap<String, Faults>>,
    /// The instances that panic as they are made, by the same names.
    breaking: RefCell<BTreeSet<String>>,
    /// The fuses the node made the outputs and the surfaces with, by the same names, for the calls a program makes
    /// of them itself.
    fuses: RefCell<BTreeMap<String, Fuse>>,
}

impl Faulted {
    /// The hand on the instances of this name, those made already and those still to be made.
    fn faults(&self, name: &str) -> Faults {
        (self.faults.borrow_mut().entry(name.to_owned()))
            .or_default()
            .clone()
    }

    fn made(&self, name: &str) -> Faults {
        if self.breaking.borrow().contains(name) {
            panic!("{name} made to panic while it is made");
        }
        self.faults(name)
    }

    /// A call that a program makes itself of the instance of this name, outside the node, as one that polls its
    /// devices: through the fuse the node made the instance with, failing as the test armed it.
    fn poll(&self, name: &str) -> Option<()> {
        let fuse = self.fuses.borrow()[name].clone();
        let faults = self.faults(name);
        fuse.call("poll", || faults.strike("poll"))
    }
}

fn named<'a>(settings: &'a Settings, setting: &str, otherwise: &'a str) -> &'a str {
    (settings.get(setting).and_then(|value| value.as_str())).unwrap_or(otherwise)
}

impl Plugins for Faulted {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        unreachable!("the node makes a source with `source_of`")
    }

    fn source_of(
        &self,
        key: &ConfigKey,
        instance: &jukelet_host::config::SourceInstance,
        requests: &jukelet_host::http::Requests,
    ) -> Result<Box<dyn Source>, String> {
        let faults = self.made(&key.to_string());
        let source = match instance.settings.get("service") {
            Some(_) => self.plugins.source_of(key, instance, requests)?,
            None => Box::new(catalogue()),
        };
        Ok(Box::new(Faulty::new(source, faults)))
    }

    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        let faults = self.made(named(settings, "name", "output"));
        let output = self.plugins.output(plugin, settings, host)?;
        Ok(Box::new(Faulty::new(output, faults)))
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        let faults = self.made(named(settings, "id", "deck"));
        let surface = self.plugins.surface(plugin, settings, host)?;
        Ok(Box::new(Faulty::new(surface, faults)))
    }

    fn fused_output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Output>, String> {
        let name = named(settings, "name", "output").to_owned();
        self.fuses.borrow_mut().insert(name, fuse.clone());
        self.output(plugin, settings, host)
    }

    fn fused_surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Surface>, String> {
        let name = named(settings, "id", "deck").to_owned();
        self.fuses.borrow_mut().insert(name, fuse.clone());
        self.surface(plugin, settings, host)
    }
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn start(plugins: &Faulted) -> Node {
    let config = parse(HOUSE, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, plugins, None).expect("the node starts");
    node.take_events();
    node
}

/// A node that keeps what the sources said in a cache in `folder`.
fn start_cached(folder: &Path, plugins: &Faulted) -> Node {
    let config = parse(HOUSE, "home.yaml").expect("the document is valid");
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).expect("the cache opens");
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let mut node =
        Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts");
    node.take_events();
    node
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("containment")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn press(node: &mut Node, surface: &str, key_at: u32) -> Vec<Event> {
    let press = Press {
        surface: key(surface),
        key: key_at,
        gesture: Gesture::Press,
    };
    node.press(&Caller::local(), &press)
        .expect("the surface takes the press");
    node.take_events()
}

/// The words of a key of a surface, as a client reads them.
fn text(node: &Node, surface: &str, at: usize) -> String {
    let shown = node.screen(
        &Caller::local(),
        &Screen {
            surface: key(surface),
        },
    );
    shown.expect("the surface shows its screen").keys[at]
        .text
        .clone()
}

fn said(log: &[String], line: &str) -> usize {
    log.iter().filter(|said| said.as_str() == line).count()
}

/// What a call of an instance that failed is answered, which no line of the log repeats.
const FAILED: &str = "the plugin failed and is asked nothing until it is made anew";

/// The lines of the log that repeat that an instance failed, after the line that said it.
fn repeated(log: &[String]) -> Vec<&String> {
    log.iter().filter(|line| line.contains(FAILED)).collect()
}

const OUTPUT_FAILED: &str = "output 'browser' (plugin 'simulated-output') panicked in output.play: made to panic in \
                             output.play. It is asked nothing more until the node starts again or the configuration \
                             changes it: its devices count as gone, and what they were playing may go on, as nothing \
                             stops it until the output is made anew";

#[test]
fn a_surface_that_panics_is_let_go_and_the_other_surface_still_answers() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.take_log();
    let deck = plugins.faults("deck");
    deck.arm("surface.set-key-image", Fault::Panic);

    // The press plays the item: its key shows that it starts, on both surfaces, and the deck panics as it is sent it.
    let events = press(&mut node, "hall", 0);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    assert!(
        (events.iter()).any(|event| matches!(event, Event::SurfaceDetached { .. })),
        "{events:?}"
    );
    let log = node.take_log();
    let line = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') panicked in \
                surface.set-key-image: made to panic in surface.set-key-image. It is asked nothing more until \
                the node starts again or the configuration changes it: its devices count as gone";
    assert_eq!(said(&log, line), 1, "{log:#?}");
    // Its failure is said once, not for each key it was to be sent.
    assert!(
        !log.iter().any(|said| said.contains("refused the image")),
        "{log:#?}"
    );
    assert!(deck.dropped(), "the instance that panicked is dropped");
    let calls = deck.calls().len();

    // The deck is gone from what the node has; the hall answers and takes presses as before.
    assert_eq!(node.overview(&Caller::local()).surfaces, [key("hall")]);
    assert!(
        node.screen(
            &Caller::local(),
            &Screen {
                surface: key("deck")
            }
        )
        .is_err()
    );
    assert_eq!(text(&node, "hall", 1), "Radio");
    let events = press(&mut node, "hall", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    node.advance(Duration::from_secs(1));
    node.pump();
    assert_eq!(deck.calls().len(), calls, "the deck is asked nothing more");
    assert_eq!(said(&node.take_log(), line), 0);
}

#[test]
fn a_surface_that_failed_is_made_anew_when_the_configuration_changes_it() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    plugins
        .faults("deck")
        .arm("surface.set-key-image", Fault::Panic);
    press(&mut node, "hall", 0);
    assert_eq!(node.overview(&Caller::local()).surfaces, [key("hall")]);

    let changed = HOUSE.replacen(
        "settings: { rows: 2, columns: 3, size: 72 } }",
        "settings: { rows: 2, columns: 3, size: 64 } }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(
        node.overview(&Caller::local()).surfaces,
        [key("deck"), key("hall")]
    );
    assert_eq!(text(&node, "deck", 1), "Radio");
}

#[test]
fn an_output_that_panics_detaches_and_presses_on_it_are_refused() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.take_log();
    let browser = plugins.faults("browser");
    browser.arm("output.play", Fault::Panic);

    let events = press(&mut node, "deck", 0);
    assert!(
        events.contains(&Event::OutputDetached {
            output: key("browser/tab")
        }),
        "{events:?}"
    );
    // Said once: the play it refused is not said again as a refusal.
    assert_eq!(node.take_log(), [OUTPUT_FAILED]);
    assert!(browser.dropped(), "the instance that panicked is dropped");
    assert!(node.overview(&Caller::local()).outputs.is_empty());

    // A press that would play on it is refused as one on an output that is gone; the surfaces go on answering.
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                item: refused,
                reason: Refusal::OutputUnavailable { output },
                ..
            } if *refused == item("trojka") && *output == key("browser/tab")
        )),
        "{events:?}"
    );
    assert_eq!(text(&node, "hall", 1), "Radio");
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// What a device of an output that failed was playing is not stopped, as nothing is left to stop it: the node takes
/// the device for gone, and the log says that it may still play.
#[test]
fn an_output_that_fails_while_it_plays_is_said_to_leave_its_device_playing() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    assert_eq!(text(&node, "deck", 1), "Radio, starting");
    node.take_log();
    plugins.faults("browser").arm("output.play", Fault::Panic);

    let events = press(&mut node, "deck", 0);
    assert!(
        events.contains(&Event::OutputDetached {
            output: key("browser/tab")
        }),
        "{events:?}"
    );
    assert_eq!(node.take_log(), [OUTPUT_FAILED]);
    // The node shows nothing playing, while the device goes on with the radio.
    assert_eq!(text(&node, "deck", 1), "Radio");
    let device = plugins
        .plugins
        .output
        .borrow()
        .clone()
        .expect("the output was made");
    let playing = device
        .borrow()
        .taken("tab")
        .map(|request| request.title.clone());
    assert_eq!(playing.as_deref(), Some("Trójka"));
}

/// An instance that fails in a call as the configuration lets it go is said, though the node does not have it after.
#[test]
fn an_output_that_fails_as_the_configuration_lets_it_go_is_said() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    press(&mut node, "deck", 1);
    node.take_log();
    plugins.faults("browser").arm("output.stop", Fault::Panic);

    let changed = HOUSE.replacen(
        "settings: { name: browser }",
        "settings: { name: browser, again: true }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    let log = node.take_log();
    let line = "output 'browser' (plugin 'simulated-output') panicked in output.stop: made to panic in output.stop; \
                the configuration let it go";
    assert_eq!(said(&log, line), 1, "{log:#?}");
    assert_eq!(repeated(&log), Vec::<&String>::new());
}

/// A call that a program makes of an instance itself, outside the node, as it polls the devices of its plugins, is
/// contained as the node's calls are: the instance is dropped at the node's next step, and the other surface answers.
#[test]
fn a_panic_in_a_call_of_the_program_is_contained_as_one_of_the_node() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.take_log();
    let hall = plugins.faults("hall");
    hall.arm("poll", Fault::Panic);

    assert_eq!(plugins.poll("deck"), Some(()));
    assert_eq!(plugins.poll("hall"), None);
    node.pump();
    let line = "surface 'virtual-surface/1' of station 'demo' (plugin 'virtual-surface') panicked in poll: made to \
                panic in poll. It is asked nothing more until the node starts again or the configuration changes \
                it: its devices count as gone";
    assert_eq!(node.take_log(), [line]);
    assert!(hall.dropped(), "the instance that panicked is dropped");
    assert_eq!(node.overview(&Caller::local()).surfaces, [key("deck")]);
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    // Neither the program nor the node calls it again.
    let calls = hall.calls().len();
    assert_eq!(plugins.poll("hall"), None);
    assert_eq!(hall.calls().len(), calls);
}

const SOURCE_FAILED: &str = "source 'catalogue' (plugin 'simulated-source') panicked in source.get: made to panic \
                             in source.get. It is asked nothing more until the node starts again or the \
                             configuration changes it, and its items are unavailable meanwhile";

#[test]
fn a_source_that_panics_leaves_its_items_unavailable_and_the_other_source_answers() {
    let folder = folder("source");
    let plugins = Faulted::default();
    let mut node = start_cached(&folder, &plugins);
    assert_eq!(text(&node, "deck", 0), "Sam");
    node.take_log();
    let catalogue = plugins.faults("catalogue");
    catalogue.arm("source.get", Fault::Panic);

    // The items are asked for again once what the sources said of them is over, and the catalogue panics.
    node.advance(Duration::from_secs(u64::from(KEPT_FOR) + 1));
    node.pump();
    let log = node.take_log();
    assert_eq!(said(&log, SOURCE_FAILED), 1, "{log:#?}");
    assert_eq!(repeated(&log), Vec::<&String>::new());
    assert!(catalogue.dropped(), "the instance that panicked is dropped");
    // Its items are unavailable, on every surface, also the one it was asked for as it panicked; the other source's
    // are as they were.
    for surface in ["deck", "hall"] {
        assert_eq!(text(&node, surface, 0), "Sam, unavailable");
        assert_eq!(text(&node, surface, 2), "Album, unavailable");
        assert_eq!(text(&node, surface, 1), "Radio");
    }
    let events = press(&mut node, "deck", 0);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::UnknownItem,
                ..
            }
        )),
        "{events:?}"
    );
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );

    // Asked again as time goes by, the source is not called, and the log does not say it again.
    let calls = catalogue.calls().len();
    for _ in 0..3 {
        node.advance(Duration::from_secs(120));
        node.pump();
    }
    assert_eq!(catalogue.calls().len(), calls);
    let log = node.take_log();
    assert_eq!(said(&log, SOURCE_FAILED), 0);
    assert_eq!(repeated(&log), Vec::<&String>::new());
    assert_eq!(text(&node, "deck", 0), "Sam, unavailable");

    // A change of the configuration that leaves the source as it was leaves its items unavailable: what the cache
    // kept of them is not shown, though it is still within the time they may be kept.
    let changed = HOUSE.replacen("name: Rodzina", "name: Dom", 1);
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(text(&node, "deck", 0), "Sam, unavailable");
    assert_eq!(text(&node, "deck", 1), "Radio");
}

#[test]
fn a_source_that_panics_as_the_node_starts_is_said_and_the_node_runs() {
    let plugins = Faulted::default();
    let catalogue = plugins.faults("catalogue");
    catalogue.arm("source.get", Fault::Panic);
    let mut node = start(&plugins);
    let log = node.take_log();
    assert_eq!(said(&log, SOURCE_FAILED), 1, "{log:#?}");
    assert_eq!(text(&node, "deck", 0), "Sam, unavailable");
    assert_eq!(text(&node, "deck", 1), "Radio");
}

/// The household with a key that explores the catalogue's tree: the fourth of the deck.
fn with_tree() -> String {
    HOUSE.replacen(
        "      album:",
        "      all: { order: 40, explore: catalogue, label: Everything }\n      album:",
        1,
    )
}

fn start_with(document: &str, plugins: &Faulted) -> Node {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, plugins, None).expect("the node starts");
    node.take_events();
    node
}

/// The words of the keys of a surface that show something.
fn texts(node: &Node, surface: &str) -> Vec<String> {
    let shown = node.screen(
        &Caller::local(),
        &Screen {
            surface: key(surface),
        },
    );
    (shown
        .expect("the surface shows its screen")
        .keys
        .into_iter())
    .map(|key| key.text)
    .filter(|text| !text.is_empty())
    .collect()
}

/// The calls of a source's tree are contained as its own: the accessor of the tree, and a call of the tree.
#[test]
fn a_source_that_panics_in_a_call_of_its_tree_is_contained() {
    for call in ["source.tree", "tree-provider.roots"] {
        let plugins = Faulted::default();
        let mut node = start_with(&with_tree(), &plugins);
        node.take_log();
        let catalogue = plugins.faults("catalogue");
        catalogue.arm(call, Fault::Panic);

        press(&mut node, "deck", 3);
        node.pump();
        let log = node.take_log();
        let line = format!(
            "source 'catalogue' (plugin 'simulated-source') panicked in {call}: made to panic in {call}. It is \
             asked nothing more until the node starts again or the configuration changes it, and its items are \
             unavailable meanwhile"
        );
        assert_eq!(said(&log, &line), 1, "{call}: {log:#?}");
        assert_eq!(repeated(&log), Vec::<&String>::new(), "{call}");
        assert!(
            catalogue.dropped(),
            "{call}: the instance that panicked is dropped"
        );
        assert_eq!(text(&node, "hall", 0), "Sam, unavailable", "{call}");
        assert_eq!(text(&node, "hall", 1), "Radio", "{call}");

        // Pressed again, the tree is not asked.
        let calls = catalogue.calls().len();
        press(&mut node, "hall", 3);
        node.pump();
        assert_eq!(catalogue.calls().len(), calls, "{call}");
        assert_eq!(repeated(&node.take_log()), Vec::<&String>::new(), "{call}");
    }
}

/// The entries of a source's lists that the node shows, here a node of its tree, keep their tiles once it failed:
/// they play from the forms their list gave, without the source.
#[test]
fn a_listed_entry_of_a_source_that_failed_plays_from_what_its_list_gave() {
    let plugins = Faulted::default();
    let mut node = start_with(&with_tree(), &plugins);
    press(&mut node, "deck", 3);
    node.pump();
    // The node "Strażak Sam" is the second key, after "back".
    press(&mut node, "deck", 1);
    node.pump();
    assert_eq!(texts(&node, "deck"), ["↩", "Wielki pożar", "Na ratunek"]);
    node.take_log();
    let catalogue = plugins.faults("catalogue");
    catalogue.arm("source.get", Fault::Panic);

    // The items in sight on the hall are asked for again once what was said of them is over.
    node.advance(Duration::from_secs(u64::from(KEPT_FOR) + 1));
    node.pump();
    assert_eq!(said(&node.take_log(), SOURCE_FAILED), 1);
    // A placed item that no list shows is unavailable; "Sam" is an entry of the list too.
    assert_eq!(text(&node, "hall", 2), "Album, unavailable");
    assert_eq!(texts(&node, "deck"), ["↩", "Wielki pożar", "Na ratunek"]);
    let calls = catalogue.calls().len();
    let events = press(&mut node, "deck", 2);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    let device = plugins
        .plugins
        .output
        .borrow()
        .clone()
        .expect("the output was made");
    let playing = device
        .borrow()
        .taken("tab")
        .map(|request| request.title.clone());
    assert_eq!(playing.as_deref(), Some("Na ratunek"));
    assert_eq!(catalogue.calls().len(), calls, "the source is not asked");
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// A source with accounts that failed is not said again as one that did not say which of them are signed in, as
/// the node asks it each time.
#[test]
fn a_source_with_accounts_that_failed_is_said_once() {
    let document = HOUSE.replacen(
        "  shelf: { plugin: simulated-source }",
        "  shelf: { plugin: simulated-source }\n  streaming:\n    plugin: simulated-source\n    \
         settings: { service: true }\n    accounts: { home: {} }",
        1,
    );
    let plugins = Faulted::default();
    let streaming = plugins.faults("streaming");
    let mut node = start_with(&document, &plugins);
    node.take_log();
    streaming.arm("source.accounts", Fault::Panic);

    for _ in 0..4 {
        node.advance(ACCOUNTS_EVERY);
        node.pump();
    }
    let line = "source 'streaming' (plugin 'simulated-source') panicked in source.accounts: made to panic in \
                source.accounts. It is asked nothing more until the node starts again or the configuration \
                changes it, and its items are unavailable meanwhile";
    assert_eq!(node.take_log(), [line]);
    assert!(streaming.dropped());
}

#[test]
fn a_plugin_that_panics_while_it_is_made_is_a_reason_the_node_does_not_start() {
    let plugins = Faulted::default();
    plugins.breaking.borrow_mut().insert("browser".into());
    let config = parse(HOUSE, "home.yaml").expect("the document is valid");
    let problems = Node::start(&config, &plugins, None)
        .err()
        .expect("the node does not start");
    assert_eq!(
        problems,
        [
            "output 'browser': the plugin 'simulated-output' is not available: it panicked while it was made: \
             browser made to panic while it is made"
        ]
    );
}

/// The node's thread goes on after a plugin panicked in it: the API answers what is asked of the other surface.
#[test]
fn the_api_still_answers_after_a_plugin_panicked() {
    let deck = Faults::new();
    let handed = deck.clone();
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let config = parse(HOUSE, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Faulted::default();
        plugins.faults.borrow_mut().insert("deck".into(), handed);
        let node = Node::start(&config, &plugins, None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    deck.arm("surface.set-key-image", Fault::Panic);

    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "hall", "key": 0 }),
    );
    assert_eq!((pressed.status, pressed.json()), (200, Value::Null));
    assert!(deck.dropped(), "the instance that panicked is dropped");
    let hall = get(at, "/api/v1/queries/surface.screen?surface=hall");
    assert_eq!(hall.status, 200);
    assert_eq!(hall.json()["keys"][1]["label"], "Radio");
    let overview = get(at, "/api/v1/queries/node.overview").json();
    assert_eq!(overview["surfaces"], json!(["hall"]));
}
