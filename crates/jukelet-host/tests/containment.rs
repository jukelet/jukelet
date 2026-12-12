//! A linked plugin that panics is contained (F-PLG-4, ADR 0004): the node goes on with the others, takes what the
//! instance had for gone, says so once and asks the instance nothing more. It makes the instance anew after a wait
//! that grows as it keeps failing, and gives it up when it fails too often. An instance on a thread of its own that does
//! not answer a call within its deadline fails the same way (ADR 0042).

mod common;

use common::*;
use jukelet_api::account::SignOut;
use jukelet_api::audit::{Audited, Log, Who};
use jukelet_api::node::{FailedInstance, InstanceKind, RestartPlugin};
use jukelet_api::surface::{Gesture, Press, Screen};
use jukelet_core::storage::{
    Entry as StoreEntry, MemoryStore, Purge, Record, Store, StoreError, Write,
};
use jukelet_core::{Event, Refusal};
use jukelet_domain::id::{ConfigKey, Slug};
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{
    ACCOUNTS_EVERY, Apart, Fuse, KeptSignIn, KeptSignIns, Node, Plugins, Settings,
};
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{AcceptedForms, Device as Speaker, Output};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::{Device as Deck, KeyGrid, Surface};
use jukelet_plugin_simulators::{
    Fault, Faults, Faulty, Node as Entry, SimulatedOutput, SimulatedSource, VirtualSurface,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
    /// The instances that the program cannot make now, and says why, by the same names.
    refusing: RefCell<BTreeSet<String>>,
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

    fn made(&self, name: &str) -> Result<Faults, String> {
        if self.breaking.borrow().contains(name) {
            panic!("{name} made to panic while it is made");
        }
        if self.refusing.borrow().contains(name) {
            return Err(format!("{name} cannot be made now"));
        }
        Ok(self.faults(name))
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
        let faults = self.made(&key.to_string())?;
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
        let faults = self.made(named(settings, "name", "output"))?;
        let output = self.plugins.output(plugin, settings, host)?;
        Ok(Box::new(Faulty::new(output, faults)))
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        let faults = self.made(named(settings, "id", "deck"))?;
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
                             output.play. It is made anew in 1 s; until then its devices count as gone, and what \
                             Jukelet played on them, which may play on, is stopped when the output made anew finds \
                             them";

/// How many times the instances of this name were asked to stop what a device plays.
fn stops(faults: &Faults) -> usize {
    (faults.calls().iter())
        .filter(|call| *call == "output.stop")
        .count()
}

/// Lets `time` pass, and has the node make anew what failed and is due, as the program that runs it does.
fn wait(node: &mut Node, plugins: &dyn Plugins, time: Duration) {
    node.advance(time);
    node.make_anew(plugins);
    node.pump();
}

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
                surface.set-key-image: made to panic in surface.set-key-image. It is made anew in 1 s; until then \
                its devices count as gone";
    assert_eq!(said(&log, line), 1, "{log:#?}");
    // Its failure is said once, not for each key it was to be sent.
    assert!(
        !log.iter().any(|said| said.contains("refused the image")),
        "{log:#?}"
    );
    assert!(deck.dropped(), "the instance that panicked is dropped");
    let calls = deck.calls().len();

    // The deck is gone from what the node has; the hall answers and takes presses as before.
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("hall")]
    );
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

    // Made anew once its wait is over, the deck shows the screen again and takes presses.
    node.make_anew(&plugins);
    node.pump();
    let made =
        "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') was made anew";
    assert_eq!(node.take_log(), [made]);
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("deck"), key("hall")]
    );
    assert_eq!(text(&node, "deck", 1), "Radio, starting");
    let events = press(&mut node, "deck", 0);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
}

#[test]
fn a_surface_that_failed_is_made_anew_when_the_configuration_changes_it() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    plugins
        .faults("deck")
        .arm("surface.set-key-image", Fault::Panic);
    press(&mut node, "hall", 0);
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("hall")]
    );

    let changed = HOUSE.replacen(
        "settings: { rows: 2, columns: 3, size: 72 } }",
        "settings: { rows: 2, columns: 3, size: 64 } }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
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
    assert!(node.overview(&Caller::local()).unwrap().outputs.is_empty());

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

/// What a device of an output that failed was playing is not stopped as it fails, as nothing is left to stop it: the
/// node takes the device for gone while a stream plays on. The output made anew stops it when it finds the device.
#[test]
fn an_output_that_fails_while_it_plays_is_made_anew_and_stops_its_device() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    assert_eq!(text(&node, "deck", 1), "Radio, starting");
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
    assert_eq!(
        node.overview(&Caller::local()).unwrap().failed,
        [FailedInstance {
            kind: InstanceKind::Output,
            name: "browser".into(),
            station: None,
            plugin: "simulated-output".into(),
            failure: "panicked in output.play: made to panic in output.play".into(),
            failures: 1,
            again_in_s: Some(1),
        }]
    );
    let stopped = stops(&browser);

    // Not before its wait is over.
    wait(&mut node, &plugins, Duration::from_millis(999));
    assert!(node.overview(&Caller::local()).unwrap().outputs.is_empty());
    assert_eq!(node.take_log(), Vec::<String>::new());

    wait(&mut node, &plugins, Duration::from_millis(1));
    assert_eq!(
        node.take_log(),
        [
            "output 'browser' (plugin 'simulated-output') was made anew",
            "output 'browser': stopped what the device 'tab' was left playing when the output failed",
        ]
    );
    assert_eq!(stops(&browser), stopped + 1);
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.outputs, [key("browser/tab")]);
    assert_eq!(overview.failed, []);

    // The device plays what is pressed, and is not stopped again.
    let events = press(&mut node, "deck", 1);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    wait(&mut node, &plugins, Duration::from_secs(1));
    assert_eq!(stops(&browser), stopped + 1);
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// An instance that keeps failing waits twice as long each time, from a second, and is given up at its fifth failure
/// within ten minutes: it is made anew only when the configuration changes it, and then waits a second again.
#[test]
fn an_instance_that_keeps_failing_waits_longer_each_time_and_is_given_up() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    plugins.faults("browser").arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    assert_eq!(node.take_log(), [OUTPUT_FAILED]);
    plugins.breaking.borrow_mut().insert("browser".into());

    let made_again = "output 'browser' (plugin 'simulated-output') panicked while it was made: browser made to \
                      panic while it is made.";
    for (waited, next) in [(1, 2), (2, 4), (4, 8)] {
        wait(
            &mut node,
            &plugins,
            Duration::from_millis(waited * 1000 - 1),
        );
        assert_eq!(node.take_log(), Vec::<String>::new(), "after {waited} s");
        wait(&mut node, &plugins, Duration::from_millis(1));
        let line = format!(
            "{made_again} It is made anew in {next} s; until then its devices count as gone, and what Jukelet \
             played on them, which may play on, is stopped when the output made anew finds them"
        );
        assert_eq!(node.take_log(), [line]);
    }
    wait(&mut node, &plugins, Duration::from_secs(8));
    let given_up = format!(
        "{made_again} It failed 5 times within 10 minutes and is not made anew until the node starts again or the \
         configuration changes it: its devices count as gone, and what Jukelet played on them may play on, as \
         nothing is left to stop it"
    );
    assert_eq!(node.take_log(), [given_up]);
    let failed = FailedInstance {
        kind: InstanceKind::Output,
        name: "browser".into(),
        station: None,
        plugin: "simulated-output".into(),
        failure: "panicked while it was made: browser made to panic while it is made".into(),
        failures: 5,
        again_in_s: None,
    };
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, [failed]);

    // Given up, it is not made anew as time goes by, also once it would be made.
    plugins.breaking.borrow_mut().clear();
    wait(&mut node, &plugins, Duration::from_secs(15 * 60));
    assert_eq!(node.take_log(), Vec::<String>::new());
    assert!(node.overview(&Caller::local()).unwrap().outputs.is_empty());

    // A change of the configuration makes it anew, and its failures count from none.
    let changed = HOUSE.replacen(
        "settings: { name: browser }",
        "settings: { name: browser, again: true }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.outputs, [key("browser/tab")]);
    assert_eq!(overview.failed, []);
    plugins.faults("browser").arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    let log = node.take_log();
    assert!(
        (log.iter())
            .any(|line| line.contains("panicked in output.play")
                && line.contains("made anew in 1 s")),
        "{log:#?}"
    );
}

/// Asks the node, as `plugin.restart` does, to make anew the instance of this kind and name, of `station` for a
/// surface.
fn restart(
    node: &mut Node,
    kind: InstanceKind,
    name: &str,
    station: Option<&str>,
) -> Result<(), jukelet_api::error::Error> {
    let restart = RestartPlugin {
        kind,
        name: name.into(),
        station: station.map(key),
    };
    node.restart_plugin(&Caller::local(), &restart)
}

/// An instance given up is made anew at the node's next step when someone asks for it, and its failures count from
/// none, as after a change of its settings: one more failure makes it wait a second, not give it up again.
#[test]
fn an_instance_given_up_is_made_anew_when_asked() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    plugins.faults("browser").arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    plugins.breaking.borrow_mut().insert("browser".into());
    for waited in [1, 2, 4, 8] {
        wait(&mut node, &plugins, Duration::from_secs(waited));
    }
    let failure = "panicked while it was made: browser made to panic while it is made";
    let failed = |failures, again_in_s| FailedInstance {
        kind: InstanceKind::Output,
        name: "browser".into(),
        station: None,
        plugin: "simulated-output".into(),
        failure: failure.into(),
        failures,
        again_in_s,
    };
    assert_eq!(
        node.overview(&Caller::local()).unwrap().failed,
        [failed(5, None)]
    );
    plugins.breaking.borrow_mut().clear();
    node.take_log();

    assert_eq!(
        restart(&mut node, InstanceKind::Output, "browser", None),
        Ok(())
    );
    assert_eq!(
        node.take_log(),
        ["output 'browser' is made anew, as asked through the API"]
    );
    let trail = node
        .audit_log(&Caller::local(), &Log::default())
        .expect("whoever uses this machine reads the trail");
    let written: Vec<(Who, Audited)> = (trail.entries.into_iter())
        .map(|entry| (entry.who, entry.what))
        .collect();
    assert_eq!(
        written,
        [(
            Who::Local,
            Audited::PluginRestarted {
                instance: InstanceKind::Output,
                name: "browser".into(),
                station: None,
            }
        )]
    );
    // Until the node's next step it says what happened to it last, and that it is made anew now.
    assert_eq!(
        node.overview(&Caller::local()).unwrap().failed,
        [failed(0, Some(0))]
    );

    wait(&mut node, &plugins, Duration::ZERO);
    assert_eq!(
        node.take_log(),
        ["output 'browser' (plugin 'simulated-output') was made anew"]
    );
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.failed, []);
    assert_eq!(overview.outputs, [key("browser/tab")]);
    plugins.faults("browser").arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    let log = node.take_log();
    assert!(
        (log.iter())
            .any(|line| line.contains("panicked in output.play")
                && line.contains("made anew in 1 s")),
        "{log:#?}"
    );
}

/// An instance that waits to be made anew is made at the node's next step when someone asks for it, without waiting
/// out the rest; a surface is named with its station.
#[test]
fn an_instance_that_waits_is_made_anew_without_its_wait_when_asked() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    plugins
        .faults("deck")
        .arm("surface.set-key-image", Fault::Panic);
    press(&mut node, "hall", 0);
    plugins.breaking.borrow_mut().insert("deck".into());
    wait(&mut node, &plugins, Duration::from_secs(1));
    plugins.breaking.borrow_mut().clear();
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert_eq!(
        (failed.iter())
            .map(|failed| (failed.name.as_str(), failed.again_in_s))
            .collect::<Vec<_>>(),
        [("virtual-surface/0", Some(2))]
    );
    node.take_log();

    // Without its station, or with another, a surface is not one that failed.
    for station in [None, Some("kitchen")] {
        let refused = restart(
            &mut node,
            InstanceKind::Surface,
            "virtual-surface/0",
            station,
        );
        assert_eq!(refused.unwrap_err().reason.as_deref(), Some("not-failed"));
    }
    assert_eq!(
        restart(
            &mut node,
            InstanceKind::Surface,
            "virtual-surface/0",
            Some("demo")
        ),
        Ok(())
    );
    wait(&mut node, &plugins, Duration::ZERO);
    assert_eq!(
        node.take_log(),
        [
            "surface 'virtual-surface/0' of station 'demo' is made anew, as asked through the API",
            "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') was made anew",
        ]
    );
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, []);
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("deck"), key("hall")]
    );
}

/// A store that refuses to append to the audit trail, and keeps everything else.
#[derive(Default)]
struct NoTrail(MemoryStore);

impl Store for NoTrail {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.0.scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<StoreEntry>, StoreError> {
        self.0.read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.0.last(journal)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.0.purge()
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        let audited =
            |write: &Write| matches!(write, Write::Append { journal, .. } if journal == "audit");
        if batch.iter().any(audited) {
            return Err(StoreError::Failed("the made-up disk is full".into()));
        }
        self.0.apply(batch)
    }
}

/// A restart the audit trail cannot record is not made: the instance waits as before, and the answer says why.
#[test]
fn a_restart_the_trail_cannot_record_is_not_made() {
    let plugins = Faulted::default();
    let config = parse(HOUSE, "home.yaml").expect("the document is valid");
    let folder = folder("restart-untraced");
    let mut node = Node::start_keeping(
        &folder,
        Box::new(NoTrail::default()),
        &config,
        &plugins,
        None,
    )
    .expect("the node starts");
    node.take_events();
    plugins.faults("browser").arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    let before = node.overview(&Caller::local()).unwrap().failed;
    assert_eq!(before.len(), 1);
    node.take_log();

    let refused = restart(&mut node, InstanceKind::Output, "browser", None).unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (
            jukelet_api::error::ErrorKind::Unavailable,
            Some("not-audited")
        )
    );
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, before);
    let log = node.take_log();
    assert!(
        !log.iter()
            .any(|line| line.contains("as asked through the API")),
        "{log:#?}"
    );
}

/// An instance that runs, or that the configuration does not have, is not made anew: the answer says it does not fail
/// now, which a page that showed it a moment ago meets when it came back by itself.
#[test]
fn an_instance_that_does_not_fail_now_is_not_made_anew() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.take_log();
    for (kind, name) in [
        (InstanceKind::Source, "catalogue"),
        (InstanceKind::Source, "nowhere"),
        (InstanceKind::Output, "browser"),
    ] {
        let refused = restart(&mut node, kind, name, None).unwrap_err();
        assert_eq!(refused.kind, jukelet_api::error::ErrorKind::Conflict);
        assert_eq!(refused.reason.as_deref(), Some("not-failed"));
        assert!(
            refused
                .message
                .contains(&format!("'{name}' does not fail now")),
            "{}",
            refused.message
        );
    }
    assert_eq!(node.take_log(), Vec::<String>::new());
}

/// The household's change of the output's settings, which makes it anew.
fn browser_changed() -> jukelet_host::config::Config {
    let changed = HOUSE.replacen(
        "settings: { name: browser }",
        "settings: { name: browser, again: true }",
        1,
    );
    parse(&changed, "home.yaml").expect("the document is valid")
}

const STOPPED_LEFT: &str =
    "output 'browser': stopped what the device 'tab' was left playing when the output failed";

/// What an output that failed left playing is stopped by one made anew only within ten minutes of its last failure: a
/// device found later may play what someone started since, which is not Jukelet's to stop. Here the program does not
/// make instances anew as time goes by, and a change of the configuration does.
#[test]
fn what_an_output_left_playing_is_not_stopped_ten_minutes_after_it_failed() {
    for (waited, stopped) in [
        (Duration::from_millis(10 * 60 * 1000 - 1), 1),
        (Duration::from_secs(10 * 60), 0),
    ] {
        let plugins = Faulted::default();
        let mut node = start(&plugins);
        press(&mut node, "deck", 1);
        let browser = plugins.faults("browser");
        browser.arm("output.play", Fault::Panic);
        press(&mut node, "deck", 0);
        assert_eq!(node.take_log(), [OUTPUT_FAILED]);
        let before = stops(&browser);

        node.advance(waited);
        node.pump();
        node.take_log();
        assert_eq!(node.apply(&browser_changed(), &plugins), Ok(true));
        assert_eq!(
            node.overview(&Caller::local()).unwrap().outputs,
            [key("browser/tab")]
        );
        let log = node.take_log();
        assert_eq!(
            said(&log, STOPPED_LEFT),
            stopped,
            "after {waited:?}: {log:#?}"
        );
        assert_eq!(stops(&browser), before + stopped, "after {waited:?}");
    }
}

/// An output that is given up forgets what its devices were left playing, whether it panicked while it was made anew
/// or the program could not make it: whenever a change of the configuration brings it back, what they play then is not
/// known to be Jukelet's, and is not stopped.
#[test]
fn an_output_given_up_does_not_stop_its_devices_when_the_configuration_brings_it_back() {
    for refused in [false, true] {
        let plugins = Faulted::default();
        let mut node = start(&plugins);
        press(&mut node, "deck", 1);
        let browser = plugins.faults("browser");
        browser.arm("output.play", Fault::Panic);
        press(&mut node, "deck", 0);
        let failing = match refused {
            false => &plugins.breaking,
            true => &plugins.refusing,
        };
        failing.borrow_mut().insert("browser".into());
        for waited in [1, 2, 4, 8] {
            wait(&mut node, &plugins, Duration::from_secs(waited));
        }
        let log = node.take_log();
        assert!(
            (log.last()).is_some_and(|line| line.contains("It failed 5 times within 10 minutes")
                && line.ends_with("may play on, as nothing is left to stop it")),
            "{log:#?}"
        );
        let before = stops(&browser);

        // A minute later, well within ten minutes of its last failure, the household brings it back.
        failing.borrow_mut().clear();
        wait(&mut node, &plugins, Duration::from_secs(60));
        assert_eq!(node.apply(&browser_changed(), &plugins), Ok(true));
        assert_eq!(
            node.overview(&Caller::local()).unwrap().outputs,
            [key("browser/tab")]
        );
        let log = node.take_log();
        assert_eq!(said(&log, STOPPED_LEFT), 0, "refused: {refused}, {log:#?}");
        assert_eq!(stops(&browser), before, "refused: {refused}");
    }
}

/// A node that shuts down makes no instance anew, though the program that runs it lets time pass once more.
#[test]
fn a_node_that_shuts_down_makes_no_instance_anew() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    press(&mut node, "deck", 1);
    let browser = plugins.faults("browser");
    browser.arm("output.play", Fault::Panic);
    press(&mut node, "deck", 0);
    assert_eq!(node.take_log(), [OUTPUT_FAILED]);
    let before = stops(&browser);

    node.shut_down();
    wait(&mut node, &plugins, Duration::from_secs(1));
    let log = node.take_log();
    assert!(
        !(log.iter()).any(|line| line.contains("was made anew")),
        "{log:#?}"
    );
    assert!(node.overview(&Caller::local()).unwrap().outputs.is_empty());
    assert_eq!(stops(&browser), before);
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
                panic in poll. It is made anew in 1 s; until then its devices count as gone";
    assert_eq!(node.take_log(), [line]);
    assert!(hall.dropped(), "the instance that panicked is dropped");
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("deck")]
    );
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
                             in source.get. It is made anew in 1 s, and its items are unavailable meanwhile";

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

/// A source made anew is asked for its items again, which are available once more.
#[test]
fn a_source_made_anew_has_its_items_available_again() {
    let folder = folder("source-made-anew");
    let plugins = Faulted::default();
    let mut node = start_cached(&folder, &plugins);
    node.take_log();
    plugins.faults("catalogue").arm("source.get", Fault::Panic);
    node.advance(Duration::from_secs(u64::from(KEPT_FOR) + 1));
    node.pump();
    assert_eq!(said(&node.take_log(), SOURCE_FAILED), 1);
    assert_eq!(text(&node, "deck", 0), "Sam, unavailable");
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert_eq!(
        (failed.iter())
            .map(|failed| (failed.kind, failed.name.as_str(), failed.again_in_s))
            .collect::<Vec<_>>(),
        [(InstanceKind::Source, "catalogue", Some(1))]
    );

    wait(&mut node, &plugins, Duration::from_secs(1));
    let log = node.take_log();
    let made = "source 'catalogue' (plugin 'simulated-source') was made anew";
    assert_eq!(said(&log, made), 1, "{log:#?}");
    assert_eq!(repeated(&log), Vec::<&String>::new());
    for surface in ["deck", "hall"] {
        assert_eq!(text(&node, surface, 0), "Sam");
        assert_eq!(text(&node, surface, 2), "Album");
    }
    assert_eq!(node.overview(&Caller::local()).unwrap().failed, []);
    let events = press(&mut node, "deck", 0);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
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
             made anew in 1 s, and its items are unavailable meanwhile"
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
                source.accounts. It is made anew in 1 s, and its items are unavailable meanwhile";
    assert_eq!(node.take_log(), [line]);
    assert!(streaming.dropped());
}

/// A plugin that panics while it is made fails as one that panics in a call, as the start and as a change of the
/// configuration make it: the node runs without it and makes it anew after a second. A reason that the program gives
/// why it has none is a mistake of the configuration, which still stops the start.
#[test]
fn a_plugin_that_panics_while_it_is_made_fails_and_the_node_runs_without_it() {
    let plugins = Faulted::default();
    plugins.breaking.borrow_mut().insert("deck".into());
    let mut node = start(&plugins);
    node.pump();
    let line = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') panicked while it was made: \
                deck made to panic while it is made. It is made anew in 1 s; until then its devices count as gone";
    let log = node.take_log();
    assert_eq!(said(&log, line), 1, "{log:#?}");
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("hall")]
    );
    assert_eq!(text(&node, "hall", 1), "Radio");

    plugins.breaking.borrow_mut().clear();
    wait(&mut node, &plugins, Duration::from_secs(1));
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("deck"), key("hall")]
    );
    assert_eq!(text(&node, "deck", 1), "Radio");

    // A change that makes the output anew, whose plugin panics as it is made, is made all the same.
    plugins.breaking.borrow_mut().insert("browser".into());
    let changed = HOUSE.replacen(
        "settings: { name: browser }",
        "settings: { name: browser, again: true }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    node.take_log();
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    node.pump();
    let line = "output 'browser' (plugin 'simulated-output') panicked while it was made: browser made to panic \
                while it is made. It is made anew in 1 s; until then its devices count as gone";
    let log = node.take_log();
    assert_eq!(said(&log, line), 1, "{log:#?}");
    assert!(node.overview(&Caller::local()).unwrap().outputs.is_empty());

    // A plugin the program does not have stops the start.
    plugins.breaking.borrow_mut().clear();
    let unknown = HOUSE.replacen("plugin: simulated-output", "plugin: no-such-output", 1);
    let config = parse(&unknown, "home.yaml").expect("the document is valid");
    let problems = Node::start(&config, &plugins, None)
        .err()
        .expect("the node does not start");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("output 'browser': the plugin 'no-such-output' is not available"),
        "{problems:?}"
    );
}

/// An instance that panics as the configuration lets it go is said, though it is gone either way.
#[test]
fn an_instance_that_panics_as_it_is_let_go_is_said() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.take_log();
    let browser = plugins.faults("browser");
    browser.arm("drop", Fault::Panic);

    let changed = HOUSE.replacen(
        "settings: { name: browser }",
        "settings: { name: browser, again: true }",
        1,
    );
    let config = parse(&changed, "home.yaml").expect("the document is valid");
    assert_eq!(node.apply(&config, &plugins), Ok(true));
    let log = node.take_log();
    let line = "output 'browser' (plugin 'simulated-output') panicked as the configuration let it go: made to \
                panic in drop";
    assert_eq!(said(&log, line), 1, "{log:#?}");
    assert_eq!(
        node.overview(&Caller::local()).unwrap().outputs,
        [key("browser/tab")]
    );
}

/// What the program keeps of sign-ins, which may ask its plugins, panics.
struct Broken;

impl KeptSignIns for Broken {
    fn kept(&self) -> Result<Vec<KeptSignIn>, String> {
        panic!("the store is broken")
    }

    fn forget(&self, _: &str, _: &str) -> Result<bool, String> {
        panic!("the store is broken")
    }
}

/// The node reads what the program keeps of sign-ins behind the boundary: a panic there is a reason it cannot be
/// read or changed now, as any other.
#[test]
fn what_the_program_keeps_of_sign_ins_is_read_behind_the_boundary() {
    let plugins = Faulted::default();
    let mut node = start(&plugins);
    node.use_kept_sign_ins(Box::new(Broken));
    node.take_log();

    node.advance(ACCOUNTS_EVERY);
    node.pump();
    let line = "what is kept of sign-ins cannot be read, so the notices do not list a kept sign-in that nothing \
                uses: it panicked: the store is broken";
    assert_eq!(node.take_log(), [line]);
    // The notices are still answered, without what is kept of sign-ins.
    assert_eq!(node.account_notices(&Caller::local()).unwrap().notices, []);
    let out = SignOut {
        source: key("gone"),
        account: "home".into(),
    };
    assert!(node.sign_out(&Caller::local(), &out).is_err());
    let log = node.take_log();
    assert!(
        (log.iter()).any(|line| line.contains("it panicked: the store is broken")),
        "{log:#?}"
    );
    assert_eq!(text(&node, "hall", 1), "Radio");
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

/// What the watchdog said, of every server of this program's tests: it is one for the whole program.
static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn note(line: &str) {
    SAID.lock().unwrap().push(line.to_owned());
}

/// What the watchdog said of the call that `named` names.
fn said_of(named: &str) -> Vec<String> {
    (SAID.lock().unwrap().iter())
        .filter(|line| line.contains(named))
        .cloned()
        .collect()
}

/// The seconds that a line of the watchdog says it waited, and those after which it says the call returned.
fn seconds_in(line: &str) -> (Option<u64>, Option<u64>) {
    let waited = (line.strip_prefix("the node has waited "))
        .and_then(|rest| rest.split_once(" s "))
        .and_then(|(seconds, _)| seconds.parse().ok());
    let returned = (line.strip_suffix(" s, and the node goes on"))
        .and_then(|rest| rest.rsplit_once("it returned after about "))
        .and_then(|(_, seconds)| seconds.parse().ok());
    (waited, returned)
}

/// A plugin call that holds the node's thread is named: the API answers within its patience which call the node waits
/// for, the log says it once the call has held the node for a second and once more when it returns, and the node goes
/// on after it.
#[test]
fn a_plugin_call_that_holds_the_node_is_named_and_the_api_still_answers() {
    jukelet_host::watch::say_with(note);
    // A station of its own, so that only this server's calls are named with it.
    let house = HOUSE.replacen("\n  demo:\n", "\n  watched:\n", 1);
    let deck = Faults::new();
    let handed = deck.clone();
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let config = parse(&house, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Faulted::default();
        plugins.faults.borrow_mut().insert("deck".into(), handed);
        let node = Node::start(&config, &plugins, None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    let held = Duration::from_secs(6);
    deck.arm("surface.set-key-image", Fault::Stall(held));

    // The press on the hall shows on the deck too, whose call holds the node longer than a request waits. The answer
    // that the node did not answer in time comes while the call holds it: once the call returns, the node answers.
    let began = std::time::Instant::now();
    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "hall", "key": 0 }),
    );
    assert_eq!(pressed.status, 503);
    let error = pressed.json();
    assert_eq!(error["reason"], "node-unavailable");
    let named = "for surface 'virtual-surface/0' of station 'watched' (plugin 'virtual-surface') in surface.set-key-image";
    let message = error["message"].as_str().unwrap_or_default();
    assert!(
        message.starts_with("the node did not answer in time: the node has waited ")
            && message.ends_with(named),
        "{message}"
    );

    // Once the call returns, the node answers again.
    while began.elapsed() < held {
        std::thread::sleep(Duration::from_millis(50));
    }
    let overview = get(at, "/api/v1/queries/node.overview");
    assert_eq!(overview.status, 200);

    // The watchdog looks now and then, and later still under load: the seconds it says are at least these.
    let holding = |said: &[String]| -> Vec<u64> {
        (said.iter())
            .filter(|line| line.contains(": until it returns, the node takes no press"))
            .filter_map(|line| seconds_in(line).0)
            .collect()
    };
    let returned = |said: &[String]| -> Vec<u64> {
        (said.iter())
            .filter_map(|line| seconds_in(line).1)
            .collect()
    };
    let said_all = |said: &[String]| {
        returned(said).iter().any(|seconds| *seconds >= 6)
            && holding(said).len() == returned(said).len()
    };
    while !said_all(&said_of(named)) && began.elapsed() < held + Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let said = said_of(named);
    assert!(
        !holding(&said).is_empty() && holding(&said).iter().all(|seconds| *seconds >= 1),
        "{said:#?}"
    );
    assert!(
        returned(&said).iter().any(|seconds| *seconds >= 6),
        "{said:#?}"
    );
    // Each call that held the node is said once, and once more as it returns.
    assert_eq!(holding(&said).len(), returned(&said).len(), "{said:#?}");
    assert_eq!(said.len(), 2 * holding(&said).len(), "{said:#?}");
}

/// The deadline of the instances that [`Distant`] makes on threads of their own.
const QUICK: Duration = Duration::from_millis(250);

/// The plugins of the household as [`Faulted`] has them, but each instance made on a thread of its own and called with
/// a deadline of [`QUICK`], as a program that runs a node makes them (ADR 0042).
#[derive(Default)]
struct Distant {
    faults: RefCell<BTreeMap<String, Faults>>,
}

impl Distant {
    /// The hand on the instances of this name, those made already and those still to be made.
    fn faults(&self, name: &str) -> Faults {
        (self.faults.borrow_mut().entry(name.to_owned()))
            .or_default()
            .clone()
    }
}

impl Plugins for Distant {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        unreachable!("the node makes a source with `fused_source`")
    }

    fn fused_source(
        &self,
        key: &ConfigKey,
        _: &jukelet_host::config::SourceInstance,
        _: &jukelet_host::http::Requests,
        fuse: &Fuse,
    ) -> Result<Box<dyn Source>, String> {
        let faults = self.faults(&key.to_string());
        let make = move || {
            let source = Faulty::new(Box::new(catalogue()) as Box<dyn Source>, faults);
            Ok(Box::new(source) as Box<dyn Source>)
        };
        Ok(Box::new(Apart::make_within(fuse, QUICK, make)?))
    }

    fn output(
        &self,
        _: &Slug,
        _: &Settings,
        _: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        unreachable!("the node makes an output with `fused_output`")
    }

    fn surface(
        &self,
        _: &Slug,
        _: &Settings,
        _: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        unreachable!("the node makes a surface with `fused_surface`")
    }

    /// The browser's tab, as the other tests have it.
    fn fused_output(
        &self,
        _: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Output>, String> {
        let faults = self.faults(named(settings, "name", "output"));
        let tab = Speaker {
            id: "tab".into(),
            name: "Browser tab".into(),
            accepts: AcceptedForms {
                http_schemes: vec!["http".into(), "https".into()],
                ..AcceptedForms::default()
            },
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        let make = move || {
            let output = SimulatedOutput::new(vec![tab], host);
            Ok(
                Box::new(Faulty::new(Box::new(output) as Box<dyn Output>, faults))
                    as Box<dyn Output>,
            )
        };
        Ok(Box::new(Apart::make_within(fuse, QUICK, make)?))
    }

    /// A deck of two rows of three keys, named by its setting `id`.
    fn fused_surface(
        &self,
        _: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
        fuse: &Fuse,
    ) -> Result<Box<dyn Surface>, String> {
        let id = named(settings, "id", "deck").to_owned();
        let faults = self.faults(&id);
        let keys = KeyGrid {
            rows: 2,
            columns: 3,
            image_width: 72,
            image_height: 72,
        };
        let device = Deck {
            id,
            name: "Virtual deck".into(),
            keys,
        };
        let make = move || {
            let surface = VirtualSurface::new(vec![device], host);
            Ok(
                Box::new(Faulty::new(Box::new(surface) as Box<dyn Surface>, faults))
                    as Box<dyn Surface>,
            )
        };
        Ok(Box::new(Apart::make_within(fuse, QUICK, make)?))
    }
}

fn start_distant(plugins: &Distant) -> Node {
    let config = parse(HOUSE, "home.yaml").expect("the document is valid");
    let mut node = Node::start(&config, plugins, None).expect("the node starts");
    node.take_events();
    node.take_log();
    node
}

/// Waits until `done`, for at most a few seconds.
fn until(done: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while !done() && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    done()
}

const DECK_UNANSWERED: &str = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') did not \
                               answer within 250 ms in surface.set-key-image. It is made anew in 1 s; until then its \
                               devices count as gone";

/// A surface on a thread of its own that does not answer holds the node for one deadline: it is then set aside as one
/// that panicked is, the other surface takes presses at once, and it is made anew after its wait. What it answers
/// later is dropped, and its thread lets it go once its call returns.
#[test]
fn a_surface_that_hangs_holds_the_node_for_one_deadline_and_is_set_aside() {
    let plugins = Distant::default();
    let mut node = start_distant(&plugins);
    let deck = plugins.faults("deck");
    let stall = QUICK * 4;
    deck.arm("surface.set-key-image", Fault::Stall(stall));

    // The press plays the item: its key shows that it starts, on both surfaces, and the deck does not answer.
    let began = Instant::now();
    let events = press(&mut node, "hall", 0);
    let held = began.elapsed();
    assert!(held >= QUICK && held < stall, "{held:?}");
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
    assert!(
        (events.iter()).any(|event| matches!(event, Event::SurfaceDetached { .. })),
        "{events:?}"
    );
    let log = node.take_log();
    assert_eq!(said(&log, DECK_UNANSWERED), 1, "{log:#?}");
    assert_eq!(repeated(&log), Vec::<&String>::new());
    let overview = node.overview(&Caller::local()).unwrap();
    assert_eq!(overview.surfaces, [key("hall")]);
    assert_eq!(
        overview.failed,
        [FailedInstance {
            kind: InstanceKind::Surface,
            name: "virtual-surface/0".into(),
            station: Some(key("demo")),
            plugin: "virtual-surface".into(),
            failure: "did not answer within 250 ms in surface.set-key-image".into(),
            failures: 1,
            again_in_s: Some(1),
        }]
    );

    // The hall answers at once.
    let began = Instant::now();
    let events = press(&mut node, "hall", 1);
    assert!(began.elapsed() < QUICK, "{:?}", began.elapsed());
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );

    // The call returns late: its answer is dropped, and the thread lets the instance go. The node hears nothing of it.
    let calls = deck.calls();
    assert!(until(|| deck.dropped()), "the abandoned instance is let go");
    assert_eq!(deck.calls(), [calls, vec!["drop".to_owned()]].concat());
    node.pump();
    assert_eq!(node.take_log(), Vec::<String>::new());

    // Made anew once its wait is over, the deck shows the screen again and takes presses.
    wait(&mut node, &plugins, Duration::from_secs(1));
    let made =
        "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') was made anew";
    assert_eq!(node.take_log(), [made]);
    assert_eq!(
        node.overview(&Caller::local()).unwrap().surfaces,
        [key("deck"), key("hall")]
    );
    let events = press(&mut node, "deck", 0);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. })),
        "{events:?}"
    );
}

/// An output on a thread of its own that does not answer a play is set aside as one that panicked in it: its device
/// detaches, the press is refused, and the output made anew stops what the device may play on.
#[test]
fn an_output_that_hangs_in_a_play_is_set_aside() {
    let plugins = Distant::default();
    let mut node = start_distant(&plugins);
    let browser = plugins.faults("browser");
    browser.arm("output.play", Fault::Stall(QUICK * 4));

    let began = Instant::now();
    press(&mut node, "hall", 0);
    assert!(began.elapsed() < QUICK * 4, "{:?}", began.elapsed());
    let line = "output 'browser' (plugin 'simulated-output') did not answer within 250 ms in output.play. It is made \
                anew in 1 s; until then its devices count as gone, and what Jukelet played on them, which may play \
                on, is stopped when the output made anew finds them";
    let log = node.take_log();
    assert_eq!(said(&log, line), 1, "{log:#?}");
    assert_eq!(node.overview(&Caller::local()).unwrap().outputs, []);

    wait(&mut node, &plugins, Duration::from_secs(1));
    let log = node.take_log();
    let stopped =
        "output 'browser': stopped what the device 'tab' was left playing when the output failed";
    assert_eq!(said(&log, stopped), 1, "{log:#?}");
    assert_eq!(stops(&browser), 1);
}

/// An instance that keeps not answering waits longer each time and is given up at its fifth failure within ten
/// minutes, as one that keeps panicking is.
#[test]
fn a_surface_that_keeps_hanging_is_given_up() {
    let plugins = Distant::default();
    let mut node = start_distant(&plugins);
    let deck = plugins.faults("deck");
    deck.arm("surface.set-key-image", Fault::Stall(QUICK * 2));
    press(&mut node, "hall", 0);
    assert_eq!(said(&node.take_log(), DECK_UNANSWERED), 1);
    // Each instance made anew is handed the screen, and does not answer it either.
    for (failures, waited) in [(2, 1), (3, 2), (4, 4), (5, 8)] {
        deck.arm("surface.set-key-image", Fault::Stall(QUICK * 2));
        wait(&mut node, &plugins, Duration::from_secs(waited));
        let failed = node.overview(&Caller::local()).unwrap().failed;
        assert_eq!(failed.len(), 1, "{failed:#?}");
        assert_eq!(failed[0].failures, failures);
    }
    let log = node.take_log();
    let given_up = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') did not answer within \
                    250 ms in surface.set-key-image. It failed 5 times within 10 minutes and is not made anew until \
                    the node starts again or the configuration changes it: its devices count as gone";
    assert_eq!(said(&log, given_up), 1, "{log:#?}");
    let failed = node.overview(&Caller::local()).unwrap().failed;
    assert_eq!(failed[0].again_in_s, None);
    wait(&mut node, &plugins, Duration::from_secs(60));
    assert_eq!(node.take_log(), Vec::<String>::new(), "it is not made anew");
}

/// A panic on an instance's thread is contained as one on the node's thread.
#[test]
fn a_surface_on_its_thread_that_panics_is_set_aside_as_before() {
    let plugins = Distant::default();
    let mut node = start_distant(&plugins);
    let deck = plugins.faults("deck");
    deck.arm("surface.set-key-image", Fault::Panic);
    press(&mut node, "hall", 0);
    let line = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') panicked in \
                surface.set-key-image: made to panic in surface.set-key-image. It is made anew in 1 s; until then \
                its devices count as gone";
    assert_eq!(said(&node.take_log(), line), 1);
    assert!(
        deck.dropped(),
        "the instance that panicked is dropped on its thread before the node goes on"
    );
    assert_eq!(text(&node, "hall", 1), "Radio");
}

/// A surface that failed on its thread and panics there as it is let go is said to have, after its failure.
#[test]
fn a_surface_that_panics_as_it_is_let_go_after_it_failed_is_said_to() {
    let plugins = Distant::default();
    let mut node = start_distant(&plugins);
    let deck = plugins.faults("deck");
    deck.arm("surface.set-key-image", Fault::Panic);
    deck.arm("drop", Fault::Panic);
    press(&mut node, "hall", 0);
    let failed = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') panicked in \
                  surface.set-key-image: made to panic in surface.set-key-image. It is made anew in 1 s; until \
                  then its devices count as gone";
    let dropped = "surface 'virtual-surface/0' of station 'demo' (plugin 'virtual-surface') panicked as it was let \
                   go after it failed: made to panic in drop";
    let log = node.take_log();
    let at = |line: &str| log.iter().position(|said| said == line);
    assert!(at(failed).is_some() && at(failed) < at(dropped), "{log:#?}");
    assert_eq!(said(&log, dropped), 1);
}

/// Through the server: a press that meets a surface which does not answer is answered once the node has set the
/// surface aside, within the time a request waits, and the API goes on answering.
#[test]
fn the_api_answers_once_a_surface_that_hangs_is_set_aside() {
    let deck = Faults::new();
    let handed = deck.clone();
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let config = parse(HOUSE, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Distant::default();
        plugins.faults.borrow_mut().insert("deck".into(), handed);
        let node = Node::start(&config, &plugins, None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    deck.arm(
        "surface.set-key-image",
        Fault::Stall(Duration::from_secs(30)),
    );

    let began = Instant::now();
    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "hall", "key": 0 }),
    );
    assert_eq!((pressed.status, pressed.json()), (200, Value::Null));
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    let hall = get(at, "/api/v1/queries/surface.screen?surface=hall");
    assert_eq!(hall.status, 200);
    assert_eq!(hall.json()["keys"][1]["label"], "Radio");
    let overview = get(at, "/api/v1/queries/node.overview").json();
    assert_eq!(overview["surfaces"], json!(["hall"]));
    assert_eq!(
        overview["failed"][0]["failure"],
        "did not answer within 250 ms in surface.set-key-image"
    );
}
