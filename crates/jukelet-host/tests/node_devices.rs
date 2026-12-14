//! The devices the node sees (`node.devices`; F-WEB-3): those of the configuration's instances, those a search finds
//! of a plugin the configuration has none of, and what a change of the configuration writes to use one.

mod common;

use common::*;
use jukelet_api::node::{
    DeviceInstance, DeviceKind, DevicePlugin, DeviceState, FoundBy, NewInstance, SeenDevice,
};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{Findable, Finding, FoundDevice, Node};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const HOUSEHOLD: &str = r#"
schema: 1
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
  stories: { name: Stories }
"#;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn start(document: &str, plugins: Simulators) -> (Node, Simulators) {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

fn plugin<'a>(plugins: &'a [DevicePlugin], name: &str) -> &'a DevicePlugin {
    (plugins.iter())
        .find(|plugin| plugin.plugin == name)
        .unwrap_or_else(|| panic!("the plugin '{name}' is listed"))
}

/// A search of the made-up plugin `found-output`, which finds the speakers of `plugins` once `released` is set, and
/// counts how often it ran.
struct Search {
    released: Arc<AtomicBool>,
    runs: Arc<AtomicUsize>,
}

fn searched(plugins: &Simulators) -> Search {
    let released = Arc::new(AtomicBool::new(true));
    let runs = Arc::new(AtomicUsize::new(0));
    let speakers = plugins.speakers.clone();
    let (waiting, counting) = (released.clone(), runs.clone());
    let search = move || {
        counting.fetch_add(1, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs(10);
        while !waiting.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let found = (speakers.lock().unwrap().iter())
            .map(|(id, name)| FoundDevice {
                id: id.clone(),
                name: name.clone(),
                model: Some("Made-up One".into()),
            })
            .collect();
        Ok(found)
    };
    plugins.findable.borrow_mut().push(Findable {
        kind: DeviceKind::Output,
        plugin: "found-output".parse().unwrap(),
        finding: Finding::Search(Arc::new(search)),
    });
    Search { released, runs }
}

/// Asks until no search runs, within five seconds.
fn settled(node: &mut Node) -> Vec<DevicePlugin> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let seen = node.devices(&Caller::local()).expect("the node answers");
        if seen.plugins.iter().all(|plugin| !plugin.searching) {
            return seen.plugins;
        }
        assert!(Instant::now() < until, "the search ends");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_devices_of_the_instances_are_listed_with_the_stations_that_use_them() {
    let (mut node, _) = start(HOUSEHOLD, Simulators::default());

    let seen = node.devices(&Caller::local()).unwrap().plugins;

    assert_eq!(
        seen,
        [
            DevicePlugin {
                kind: DeviceKind::Output,
                plugin: "simulated-output".into(),
                found_by: FoundBy::Instances,
                reason: None,
                searching: false,
                add: None,
                devices: vec![SeenDevice {
                    id: "tab".into(),
                    name: "Browser tab".into(),
                    model: None,
                    state: DeviceState::Available,
                    instance: Some(DeviceInstance {
                        name: "browser".into(),
                        station: None
                    }),
                    stations: vec![key("demo")],
                    output: Some(key("browser/tab")),
                }],
            },
            DevicePlugin {
                kind: DeviceKind::Surface,
                plugin: "virtual-surface".into(),
                found_by: FoundBy::Instances,
                reason: None,
                searching: false,
                add: None,
                devices: vec![SeenDevice {
                    id: "deck".into(),
                    name: "Virtual deck".into(),
                    model: None,
                    state: DeviceState::Available,
                    instance: Some(DeviceInstance {
                        name: "virtual-surface/0".into(),
                        station: Some(key("demo"))
                    }),
                    stations: vec![key("demo")],
                    output: None,
                }],
            },
        ]
    );
}

#[test]
fn a_device_a_station_plays_on_that_its_instance_does_not_report_is_unreachable() {
    let document = HOUSEHOLD.replace("output: browser/tab", "output: browser/kitchen");
    let (mut node, _) = start(&document, Simulators::default());

    let seen = node.devices(&Caller::local()).unwrap().plugins;

    let devices = &plugin(&seen, "simulated-output").devices;
    let states: Vec<(&str, DeviceState, &[ConfigKey])> = (devices.iter())
        .map(|device| (device.id.as_str(), device.state, device.stations.as_slice()))
        .collect();
    assert_eq!(
        states,
        [
            ("kitchen", DeviceState::Unreachable, &[key("demo")][..]),
            ("tab", DeviceState::Available, &[][..])
        ]
    );
    assert_eq!(
        devices[0].name, "kitchen",
        "an unseen device is called by its identifier"
    );
}

#[test]
fn a_plugin_without_an_instance_is_searched_and_says_what_to_write() {
    let plugins = Simulators::default();
    plugins.speakers.lock().unwrap().extend([
        ("kitchen".into(), "Kitchen".into()),
        ("pokoj-mii".into(), "Pokój Mii".into()),
    ]);
    let search = searched(&plugins);
    search.released.store(false, Ordering::SeqCst);
    let (mut node, plugins) = start(HOUSEHOLD, plugins);

    let first = node.devices(&Caller::local()).unwrap().plugins;
    let found = plugin(&first, "found-output");
    assert_eq!(
        (found.found_by, found.searching, found.devices.len()),
        (FoundBy::Search, true, 0),
        "the first call begins the search and lists nothing yet"
    );
    let again = node.devices(&Caller::local()).unwrap().plugins;
    assert!(plugin(&again, "found-output").searching);
    search.released.store(true, Ordering::SeqCst);
    let seen = settled(&mut node);

    let found = plugin(&seen, "found-output");
    assert_eq!(found.reason, None);
    assert_eq!(
        found.add,
        Some(NewInstance {
            key: Some(key("found-output")),
            instance: json!({ "plugin": "found-output" }),
        })
    );
    assert_eq!(
        found.devices,
        [
            SeenDevice {
                id: "kitchen".into(),
                name: "Kitchen".into(),
                model: Some("Made-up One".into()),
                state: DeviceState::Available,
                instance: None,
                stations: Vec::new(),
                output: Some(key("found-output/kitchen")),
            },
            SeenDevice {
                id: "pokoj-mii".into(),
                name: "Pokój Mii".into(),
                model: Some("Made-up One".into()),
                state: DeviceState::Available,
                instance: None,
                stations: Vec::new(),
                output: Some(key("found-output/pokoj-mii")),
            },
        ]
    );
    assert_eq!(
        search.runs.load(Ordering::SeqCst),
        1,
        "one search at a time"
    );

    // What the answer says to write is a configuration the node runs, with the device on the station.
    let written = HOUSEHOLD
        .replace(
            "  browser: { plugin: simulated-output }",
            "  browser: { plugin: simulated-output }\n  found-output: { plugin: found-output }",
        )
        .replace("output: browser/tab", "output: found-output/pokoj-mii");
    let config = parse(&written, "home.yaml").expect("the document is valid");
    node.apply(&config, &plugins)
        .expect("the configuration applies");
    let after = node.devices(&Caller::local()).unwrap().plugins;
    let found = plugin(&after, "found-output");
    assert_eq!((found.found_by, &found.add), (FoundBy::Instances, &None));
    let used: Vec<(&str, &[ConfigKey], Option<&str>)> = (found.devices.iter())
        .map(|device| {
            (
                device.id.as_str(),
                device.stations.as_slice(),
                device.model.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        used,
        [
            ("kitchen", &[][..], Some("Made-up One")),
            ("pokoj-mii", &[key("demo")][..], Some("Made-up One"))
        ],
        "the model the search said stays with the device"
    );
    assert_eq!(
        search.runs.load(Ordering::SeqCst),
        1,
        "a plugin with an instance is not searched"
    );
}

#[test]
fn a_search_is_made_again_only_a_minute_after_the_last() {
    let plugins = Simulators::default();
    let search = searched(&plugins);
    let (mut node, plugins) = start(HOUSEHOLD, plugins);
    settled(&mut node);
    plugins
        .speakers
        .lock()
        .unwrap()
        .push(("kitchen".into(), "Kitchen".into()));

    node.advance(Duration::from_secs(59));
    let seen = settled(&mut node);
    assert_eq!(plugin(&seen, "found-output").devices, []);
    assert_eq!(search.runs.load(Ordering::SeqCst), 1);

    node.advance(Duration::from_secs(1));
    let seen = settled(&mut node);
    assert_eq!(search.runs.load(Ordering::SeqCst), 2);
    let ids: Vec<&str> = (plugin(&seen, "found-output").devices.iter())
        .map(|device| device.id.as_str())
        .collect();
    assert_eq!(ids, ["kitchen"]);
}

#[test]
fn a_search_that_fails_or_cannot_name_a_device_says_so() {
    let plugins = Simulators::default();
    let failing = || Err("SSDP: the network is down".to_owned());
    let naming = || {
        Ok(vec![
            FoundDevice {
                id: "Not A Key".into(),
                name: "Odd".into(),
                model: None,
            },
            FoundDevice {
                id: "deck-1".into(),
                name: "Deck".into(),
                model: None,
            },
        ])
    };
    plugins.findable.borrow_mut().extend([
        Findable {
            kind: DeviceKind::Output,
            plugin: "away-output".parse().unwrap(),
            finding: Finding::Search(Arc::new(failing)),
        },
        Findable {
            kind: DeviceKind::Surface,
            plugin: "made-up-deck".parse().unwrap(),
            finding: Finding::Search(Arc::new(naming)),
        },
        Findable {
            kind: DeviceKind::Surface,
            plugin: "virtual-surface".parse().unwrap(),
            finding: Finding::Not("its device is made by its settings".into()),
        },
        Findable {
            kind: DeviceKind::Output,
            plugin: "made-by-settings".parse().unwrap(),
            finding: Finding::Not("its device is made by its settings".into()),
        },
    ]);
    let (mut node, _) = start(HOUSEHOLD, plugins);

    let seen = settled(&mut node);

    let order: Vec<(DeviceKind, &str)> = (seen.iter())
        .map(|plugin| (plugin.kind, plugin.plugin.as_str()))
        .collect();
    assert_eq!(
        order,
        [
            (DeviceKind::Output, "away-output"),
            (DeviceKind::Output, "made-by-settings"),
            (DeviceKind::Output, "simulated-output"),
            (DeviceKind::Surface, "made-up-deck"),
            (DeviceKind::Surface, "virtual-surface"),
        ]
    );
    let away = plugin(&seen, "away-output");
    assert_eq!(
        (away.found_by, away.reason.as_deref(), away.devices.len()),
        (FoundBy::Search, Some("SSDP: the network is down"), 0)
    );
    let settings = plugin(&seen, "made-by-settings");
    assert_eq!(
        (settings.found_by, settings.reason.as_deref()),
        (
            FoundBy::NotSearchable,
            Some("its device is made by its settings")
        )
    );
    assert_eq!(
        plugin(&seen, "virtual-surface").found_by,
        FoundBy::Instances,
        "a plugin with an instance lists its instances' devices"
    );
    let deck = plugin(&seen, "made-up-deck");
    assert_eq!(
        deck.add,
        Some(NewInstance {
            key: None,
            instance: json!({ "plugin": "made-up-deck" }),
        }),
        "a surface's instance is added to a station's surfaces"
    );
    let ids: Vec<(&str, Option<&ConfigKey>)> = (deck.devices.iter())
        .map(|device| (device.id.as_str(), device.output.as_ref()))
        .collect();
    assert_eq!(
        ids,
        [("deck-1", None)],
        "a device no instance could name is left out"
    );
}

#[test]
fn the_key_proposed_for_a_new_output_is_one_no_output_has() {
    let plugins = Simulators::default();
    let _search = searched(&plugins);
    let document = HOUSEHOLD
        .replace("  browser:", "  found-output:")
        .replace("browser/tab", "found-output/tab");
    let (mut node, _) = start(&document, plugins);

    let seen = settled(&mut node);

    let listed: Vec<(&str, FoundBy)> = (seen.iter())
        .map(|plugin| (plugin.plugin.as_str(), plugin.found_by))
        .collect();
    assert_eq!(
        listed,
        [
            ("found-output", FoundBy::Search),
            ("simulated-output", FoundBy::Instances),
            ("virtual-surface", FoundBy::Instances)
        ]
    );
    let key = (plugin(&seen, "found-output").add.as_ref()).and_then(|add| add.key.clone());
    assert_eq!(key, Some(self::key("found-output-2")));
}

#[test]
fn only_a_caller_who_administers_the_node_is_told() {
    let (mut node, _) = start(HOUSEHOLD, Simulators::default());
    let caller = Caller::integration(key("lights"));

    let refused = node.devices(&caller).unwrap_err();

    assert_eq!(refused.reason.as_deref(), Some("administration-needed"));
}

#[test]
fn a_search_that_does_not_end_is_given_up_after_half_a_minute() {
    let plugins = Simulators::default();
    let search = searched(&plugins);
    search.released.store(false, Ordering::SeqCst);
    let (mut node, _plugins) = start(HOUSEHOLD, plugins);
    assert!(
        plugin(
            &node.devices(&Caller::local()).unwrap().plugins,
            "found-output"
        )
        .searching
    );

    node.advance(Duration::from_secs(29));
    assert!(
        plugin(
            &node.devices(&Caller::local()).unwrap().plugins,
            "found-output"
        )
        .searching
    );
    node.advance(Duration::from_secs(1));
    let seen = node.devices(&Caller::local()).unwrap().plugins;

    let found = plugin(&seen, "found-output");
    assert_eq!(
        (found.searching, found.reason.as_deref()),
        (false, Some("the search did not end within 30 s"))
    );
    // The thread of the search counts its run once it starts, which may be after the node gave it up.
    let until = Instant::now() + Duration::from_secs(5);
    while search.runs.load(Ordering::SeqCst) == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    node.devices(&Caller::local()).unwrap();
    assert_eq!(
        search.runs.load(Ordering::SeqCst),
        1,
        "no second search runs beside it"
    );
    search.released.store(true, Ordering::SeqCst);
}

#[test]
fn a_plugin_that_cannot_be_searched_proposes_no_instance() {
    let plugins = Simulators::default();
    plugins.findable.borrow_mut().push(Findable {
        kind: DeviceKind::Output,
        plugin: "made-by-settings".parse().unwrap(),
        finding: Finding::Not("its device is made by its settings".into()),
    });
    let (mut node, _) = start(HOUSEHOLD, plugins);

    let seen = node.devices(&Caller::local()).unwrap().plugins;

    let settings = plugin(&seen, "made-by-settings");
    assert_eq!(
        (settings.found_by, &settings.add),
        (FoundBy::NotSearchable, &None),
        "an instance without its settings would be refused"
    );
}

#[test]
fn a_search_that_has_not_ended_is_not_made_again_and_its_late_answer_is_taken() {
    let plugins = Simulators::default();
    plugins
        .speakers
        .lock()
        .unwrap()
        .push(("kitchen".into(), "Kitchen".into()));
    let search = searched(&plugins);
    search.released.store(false, Ordering::SeqCst);
    let (mut node, _plugins) = start(HOUSEHOLD, plugins);
    node.devices(&Caller::local()).unwrap();
    node.advance(Duration::from_secs(30));
    node.devices(&Caller::local()).unwrap();

    node.advance(Duration::from_secs(60));
    node.devices(&Caller::local()).unwrap();
    let until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        search.runs.load(Ordering::SeqCst),
        1,
        "no search begins while one has not ended"
    );

    search.released.store(true, Ordering::SeqCst);
    let until = Instant::now() + Duration::from_secs(5);
    let found = loop {
        let seen = node.devices(&Caller::local()).unwrap().plugins;
        let found = plugin(&seen, "found-output").clone();
        if !found.devices.is_empty() || Instant::now() > until {
            break found;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let ids: Vec<&str> = (found.devices.iter())
        .map(|device| device.id.as_str())
        .collect();
    assert_eq!(
        (ids, found.reason.as_deref()),
        (vec!["kitchen"], None),
        "what the late search found is listed"
    );
}

#[test]
fn a_failed_search_keeps_what_the_last_found_and_says_why() {
    let plugins = Simulators::default();
    let failing = Arc::new(AtomicBool::new(false));
    let fails = failing.clone();
    let search = move || match fails.load(Ordering::SeqCst) {
        true => Err("SSDP: the network is down".to_owned()),
        false => Ok(vec![FoundDevice {
            id: "kitchen".into(),
            name: "Kitchen".into(),
            model: None,
        }]),
    };
    plugins.findable.borrow_mut().push(Findable {
        kind: DeviceKind::Output,
        plugin: "found-output".parse().unwrap(),
        finding: Finding::Search(Arc::new(search)),
    });
    let (mut node, _plugins) = start(HOUSEHOLD, plugins);
    settled(&mut node);
    failing.store(true, Ordering::SeqCst);

    node.advance(Duration::from_secs(60));
    let seen = settled(&mut node);

    let found = plugin(&seen, "found-output");
    let ids: Vec<&str> = (found.devices.iter())
        .map(|device| device.id.as_str())
        .collect();
    assert_eq!(
        (ids, found.reason.as_deref()),
        (vec!["kitchen"], Some("SSDP: the network is down"))
    );
}
