//! The plugin as an integration: the contract suite, and what it keeps on the broker for a station and an output, of a
//! private profile too (S-08), over a connection that a test drives.

use jukelet_plugin_api::integration::Integration;
use jukelet_plugin_mqtt::{Event, Link, Mqtt, Refused, Said};
use jukelet_sdk::integration::{self, Asked, Harness};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// A connection to a made-up broker: what it keeps, by topic, and whether it is connected.
#[derive(Clone, Default)]
struct Wire(Rc<RefCell<Kept>>);

#[derive(Default)]
struct Kept {
    connected: bool,
    events: Vec<Event>,
    retained: BTreeMap<String, String>,
    /// Every payload published, retained or not.
    sent: Vec<String>,
}

impl Wire {
    fn connect(&self) {
        let mut kept = self.0.borrow_mut();
        kept.connected = true;
        kept.events.push(Event::Connected);
    }

    fn disconnect(&self) {
        self.0.borrow_mut().connected = false;
    }

    fn retained(&self, topic: &str) -> Option<serde_json::Value> {
        let kept = self.0.borrow();
        (kept.retained.get(topic)).map(|payload| serde_json::from_str(payload).unwrap())
    }

    fn sent(&self) -> Vec<String> {
        self.0.borrow().sent.clone()
    }
}

impl Link for Wire {
    fn publish(&self, _topic: &str, payload: &[u8]) -> Result<(), Refused> {
        let mut kept = self.0.borrow_mut();
        if !kept.connected {
            return Err(Refused::NotConnected);
        }
        kept.sent.push(String::from_utf8(payload.to_vec()).unwrap());
        Ok(())
    }

    fn publish_retained(&self, topic: &str, payload: &[u8]) -> Result<(), Refused> {
        let mut kept = self.0.borrow_mut();
        if !kept.connected {
            return Err(Refused::NotConnected);
        }
        if payload.len() > jukelet_plugin_mqtt::client::LARGEST {
            return Err(Refused::TooLarge);
        }
        let payload = String::from_utf8(payload.to_vec()).unwrap();
        kept.sent.push(payload.clone());
        match payload.is_empty() {
            true => kept.retained.remove(topic),
            false => kept.retained.insert(topic.into(), payload),
        };
        Ok(())
    }

    fn subscribe(&self, _filter: &str) -> Result<(), Refused> {
        Ok(())
    }

    fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.0.borrow_mut().events)
    }
}

struct Plugin {
    mqtt: Mqtt<Wire>,
    wire: Wire,
}

impl Plugin {
    fn new() -> Self {
        let wire = Wire::default();
        wire.connect();
        let mqtt = Mqtt::new(wire.clone(), "jukelet");
        Plugin { mqtt, wire }
    }

    /// Hands the plugin an event of the stream, and lets it publish what follows.
    fn changed(&mut self, event: serde_json::Value) {
        self.mqtt.changed(event.to_string());
        self.mqtt.poll();
    }
}

impl Harness for Plugin {
    fn integration(&mut self) -> &mut dyn Integration {
        &mut self.mqtt
    }

    /// The plugin asks the node nothing.
    fn asked(&mut self) -> Vec<Asked> {
        Vec::new()
    }

    fn settle(&mut self) {
        self.mqtt.poll();
    }
}

#[test]
fn the_plugin_keeps_the_contract_of_an_integration() {
    integration::check(&mut Plugin::new());
}

fn profile_changed(active: (&str, &str), selectable: &[(&str, &str)]) -> serde_json::Value {
    let named = |(key, name): (&str, &str)| serde_json::json!({ "key": key, "name": name });
    serde_json::json!({
        "event": "profile-changed",
        "profiles": {
            "station": "made-up-room",
            "active": named(active),
            "default": "family",
            "selectable": selectable.iter().copied().map(named).collect::<Vec<_>>(),
        },
    })
}

fn playback_changed(now: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "event": "playback-changed",
        "playing": { "output": "made-up/speaker", "now": now },
    })
}

/// S-08: while a private profile listens, the node hands an integration `private` in its place and in place of what
/// its session plays, and the plugin publishes that as it is handed: `private`, and never more.
#[test]
fn a_private_session_is_published_as_the_node_hands_it() {
    let mut plugin = Plugin::new();
    // As the node hands it to an integration: the profile, the title and the owner `private`, and an item that names
    // none.
    plugin.changed(profile_changed(
        ("private", "private"),
        &[("family", "Family")],
    ));
    plugin.changed(playback_changed(serde_json::json!({
        "item": "itm_00000000000000000000000000",
        "title": "private",
        "state": "playing",
        "owner": "private",
    })));
    assert_eq!(
        plugin.wire.retained("jukelet/station/made-up-room"),
        Some(serde_json::json!({
            "profile": { "key": "private", "name": "private" },
            "selectable": [{ "key": "family", "name": "Family" }],
        }))
    );
    assert_eq!(
        plugin.wire.retained("jukelet/output/made-up/speaker"),
        Some(serde_json::json!({
            "state": "playing",
            "title": "private",
            "item": "itm_00000000000000000000000000",
            "owner": "private",
        }))
    );
}

/// A profile that is not private is published with its name, and what plays for it with its title; what the plugin
/// does not publish, as the stream's address, is left out, and an output that plays nothing of the node's is idle.
#[test]
fn a_profile_that_is_not_private_is_published_with_what_plays() {
    let mut plugin = Plugin::new();
    plugin.changed(profile_changed(
        ("family", "Family"),
        &[("family", "Family"), ("guests", "Guests")],
    ));
    assert_eq!(
        plugin.wire.retained("jukelet/station/made-up-room"),
        Some(serde_json::json!({
            "profile": { "key": "family", "name": "Family" },
            "selectable": [{ "key": "family", "name": "Family" }, { "key": "guests", "name": "Guests" }],
        }))
    );
    plugin.changed(playback_changed(serde_json::json!({
        "item": "itm_0000000000000000000000000a",
        "title": "A made-up story",
        "state": "playing",
        "owner": "family",
        "stream": 1,
    })));
    assert_eq!(
        plugin.wire.retained("jukelet/output/made-up/speaker"),
        Some(serde_json::json!({
            "state": "playing",
            "title": "A made-up story",
            "item": "itm_0000000000000000000000000a",
            "owner": "family",
        }))
    );
    plugin.changed(playback_changed(serde_json::Value::Null));
    assert_eq!(
        plugin.wire.retained("jukelet/output/made-up/speaker"),
        Some(serde_json::json!({ "state": "idle" }))
    );
}

/// What is too large to send takes what the broker kept of the topic away, rather than leaving the state before it.
#[test]
fn what_is_too_large_to_send_takes_the_topic_away() {
    let mut plugin = Plugin::new();
    let playing = |title: &str| {
        playback_changed(serde_json::json!({
            "item": "itm_0000000000000000000000000a",
            "title": title,
            "state": "playing",
        }))
    };
    plugin.changed(playing("A made-up story"));
    assert!(
        plugin
            .wire
            .retained("jukelet/output/made-up/speaker")
            .is_some()
    );
    plugin.changed(playing(&"long ".repeat(60_000)));
    assert_eq!(plugin.wire.retained("jukelet/output/made-up/speaker"), None);
    // It is not tried again until it changes.
    let sent = plugin.wire.sent().len();
    plugin.changed(profile_changed(("family", "Family"), &[]));
    assert_eq!(plugin.wire.sent().len(), sent + 1);
}

/// A change that says the same as the last is not published again, and an event the plugin does not read changes
/// nothing.
#[test]
fn only_what_changes_is_published() {
    let mut plugin = Plugin::new();
    plugin.changed(profile_changed(
        ("family", "Family"),
        &[("family", "Family")],
    ));
    plugin.changed(profile_changed(
        ("family", "Family"),
        &[("family", "Family")],
    ));
    plugin.changed(serde_json::json!({ "event": "something-new", "what": 1 }));
    plugin.changed(serde_json::json!({ "event": "profile-changed", "profiles": "unreadable" }));
    assert_eq!(plugin.wire.sent().len(), 1, "{:?}", plugin.wire.sent());
}

/// What the broker is to keep is sent when the client is connected, and all of it again on every connection.
#[test]
fn the_state_is_sent_again_on_every_connection() {
    let mut plugin = Plugin::new();
    plugin.wire.disconnect();
    plugin.changed(profile_changed(("private", "private"), &[]));
    assert!(plugin.wire.sent().is_empty());

    plugin.wire.connect();
    plugin.mqtt.poll();
    let station = r#"{"profile":{"key":"private","name":"private"},"selectable":[]}"#;
    assert_eq!(plugin.wire.sent(), [station]);

    plugin.wire.disconnect();
    plugin.wire.0.borrow_mut().retained.clear();
    plugin.wire.connect();
    plugin.mqtt.poll();
    assert_eq!(
        plugin.wire.retained("jukelet/station/made-up-room"),
        Some(serde_json::from_str(station).unwrap())
    );
}

/// The log says that the connection was made, why it broke or could not be made, once for each reason, and that it was
/// made again; and a message too large to send.
#[test]
fn the_log_says_what_became_of_the_connection() {
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let said = {
        let lines = Rc::clone(&lines);
        move |line: &str| lines.borrow_mut().push(line.to_owned())
    };
    let wire = Wire::default();
    let mut link = Said::new(wire.clone(), "mqtt://broker.example:1883", said);
    let broke = |reason: &str| Event::Disconnected {
        reason: reason.into(),
        again_in: std::time::Duration::from_secs(2),
    };
    let not_authorised = "the broker refused the connection: not authorised";
    wire.0.borrow_mut().events = vec![broke(not_authorised), broke(not_authorised)];
    assert_eq!(link.events().len(), 2);
    wire.0.borrow_mut().events = vec![broke(not_authorised)];
    link.events();
    assert_eq!(
        lines.take(),
        [format!(
            "the MQTT broker mqtt://broker.example:1883: {not_authorised}; the client tries again in 2 s, and this \
             is not said again until the reason changes or a connection is made"
        )]
    );
    wire.connect();
    link.events();
    wire.0.borrow_mut().events = vec![broke("the broker closed the connection")];
    link.events();
    wire.connect();
    link.events();
    assert_eq!(
        lines.take(),
        [
            "connected to the MQTT broker mqtt://broker.example:1883".to_owned(),
            "the MQTT broker mqtt://broker.example:1883: the broker closed the connection; the client tries again in \
             2 s, and this is not said again until the reason changes or a connection is made"
                .to_owned(),
            "connected to the MQTT broker mqtt://broker.example:1883 again".to_owned(),
        ]
    );
    let large = vec![b'x'; jukelet_plugin_mqtt::client::LARGEST + 1];
    assert_eq!(
        link.publish_retained("jukelet/output/made-up/speaker", &large),
        Err(Refused::TooLarge)
    );
    let [line] = lines.take().try_into().unwrap();
    assert!(
        line.starts_with("the message for 'jukelet/output/made-up/speaker' on the MQTT broker"),
        "{line}"
    );
}
