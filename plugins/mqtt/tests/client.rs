//! The client against a made-up broker on the loopback.

mod broker;

use broker::{Broker, Seen, Will};
use jukelet_plugin_mqtt::client::{KEPT_EVENTS, LARGEST, READ, WAITING};
use jukelet_plugin_mqtt::{
    Broker as Address, Client, Event, Link, Password, Refused, Settings, Timing,
};
use rumqttc::ConnectReturnCode;
use std::time::{Duration, Instant};

/// Short pauses, so that the tests of connecting again take little time.
const QUICK: Timing = Timing {
    keep_alive: Duration::from_secs(30),
    first_retry: Duration::from_millis(40),
    longest_retry: Duration::from_millis(160),
};

fn settings(broker: &Broker) -> Settings {
    Settings::new(Address::parse(&broker.address()).unwrap())
}

fn start(settings: &Settings) -> Client {
    Client::start_with(settings, QUICK).unwrap()
}

/// Takes what the client says until an event passes the test, and gives all it said; fails after five seconds.
fn until(client: &mut Client, test: impl Fn(&Event) -> bool) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut said = Vec::new();
    loop {
        for event in client.events() {
            let found = test(&event);
            said.push(event);
            if found {
                return said;
            }
        }
        assert!(Instant::now() < deadline, "the client said only {said:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn connected(event: &Event) -> bool {
    *event == Event::Connected
}

fn disconnected(event: &Event) -> bool {
    matches!(event, Event::Disconnected { .. })
}

fn published(seen: &Seen, wanted: &str, payload: &[u8]) -> bool {
    matches!(seen, Seen::Published { topic, payload: sent, .. } if topic == wanted && sent == payload)
}

fn count(seen: &[Seen], test: impl Fn(&Seen) -> bool) -> usize {
    seen.iter().filter(|seen| test(seen)).count()
}

#[test]
fn connects_with_its_identifier_credentials_and_last_will() {
    let broker = Broker::start();
    let mut settings = settings(&broker);
    settings.user = Some("jukelet".into());
    settings.password = Some(Password::new("made-up-password"));
    settings.base = "home/jukelet".into();
    let mut client = start(&settings);
    until(&mut client, connected);
    assert!(client.connected());
    let seen = broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "home/jukelet/status", b"online"))
    });
    assert_eq!(
        seen[0],
        Seen::Connected {
            client: "home/jukelet".into(),
            user: Some("jukelet".into()),
            password: Some("made-up-password".into()),
            will: Some(Will {
                topic: "home/jukelet/status".into(),
                payload: b"offline".to_vec(),
                retain: true,
                qos: 1,
            }),
            keep_alive: 30,
            clean: true,
        }
    );
    assert_eq!(
        broker.retained("home/jukelet/status").as_deref(),
        Some(&b"online"[..])
    );
}

#[test]
fn connects_without_credentials_to_a_broker_that_lets_anyone_in() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    let seen = broker.seen();
    assert!(
        matches!(&seen[0], Seen::Connected { client, user: None, password: None, .. } if client == "jukelet")
    );
}

#[test]
fn publishes_retained_and_plain_messages() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    client
        .publish_retained("jukelet/output/den/state", b"playing")
        .unwrap();
    client.publish("jukelet/event", b"pressed").unwrap();
    let seen = broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "jukelet/event", b"pressed"))
    });
    let sent: Vec<(&str, bool, u8)> = (seen.iter())
        .filter_map(|seen| match seen {
            Seen::Published {
                topic, retain, qos, ..
            } => Some((topic.as_str(), *retain, *qos)),
            _ => None,
        })
        .collect();
    // At most once, QoS 0.
    assert_eq!(
        sent,
        [
            ("jukelet/status", true, 0),
            ("jukelet/output/den/state", true, 0),
            ("jukelet/event", false, 0)
        ]
    );
    assert_eq!(
        broker.retained("jukelet/output/den/state").as_deref(),
        Some(&b"playing"[..])
    );
    assert_eq!(broker.retained("jukelet/event"), None);
    // An empty retained message takes the kept one away.
    client
        .publish_retained("jukelet/output/den/state", b"")
        .unwrap();
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "jukelet/output/den/state", b""))
    });
    assert_eq!(broker.retained("jukelet/output/den/state"), None);
}

#[test]
fn refuses_what_it_cannot_publish_or_subscribe_to() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    assert!(matches!(
        client.publish("jukelet/+/state", b"x"),
        Err(Refused::Topic(_))
    ));
    assert!(matches!(
        client.publish_retained("", b"x"),
        Err(Refused::Topic(_))
    ));
    assert!(matches!(
        client.subscribe("jukelet/#/set"),
        Err(Refused::Topic(_))
    ));
    let large = vec![b'x'; LARGEST];
    assert_eq!(
        client.publish("jukelet/large", &large),
        Err(Refused::TooLarge)
    );
    // The connection is still there.
    client.publish("jukelet/after", b"x").unwrap();
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "jukelet/after", b"x"))
    });
    assert!(
        !broker
            .seen()
            .iter()
            .any(|seen| matches!(seen, Seen::Lost { .. }))
    );
}

#[test]
fn receives_the_messages_of_its_subscriptions() {
    let broker = Broker::start();
    broker.publish("jukelet/command/kept", b"before", true);
    let settings = settings(&broker);
    let mut client = start(&settings);
    // Subscribed to before the connection: made when it comes.
    client.subscribe("jukelet/command/#").unwrap();
    let said = until(&mut client, |event| matches!(event, Event::Message { .. }));
    assert_eq!(
        said,
        [
            Event::Connected,
            Event::Message {
                topic: "jukelet/command/kept".into(),
                payload: b"before".to_vec(),
                retained: true,
            },
        ]
    );
    broker.publish("jukelet/other", b"not for the node", false);
    broker.publish("jukelet/command/stop", b"now", false);
    let said = until(&mut client, |event| matches!(event, Event::Message { .. }));
    assert_eq!(
        said,
        [Event::Message {
            topic: "jukelet/command/stop".into(),
            payload: b"now".to_vec(),
            retained: false,
        }]
    );
    // A filter subscribed to twice is one subscription.
    client.subscribe("jukelet/command/#").unwrap();
    client.subscribe("jukelet/status/+").unwrap();
    let seen = broker.wait_for(|seen| {
        seen.iter().any(
            |seen| matches!(seen, Seen::Subscribed { filter, .. } if filter == "jukelet/status/+"),
        )
    });
    let subscribed = |seen: &Seen| matches!(seen, Seen::Subscribed { filter, .. } if filter == "jukelet/command/#");
    assert_eq!(count(&seen, subscribed), 1);
}

#[test]
fn connects_again_after_the_broker_drops_it_and_subscribes_again() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    client.subscribe("jukelet/command/#").unwrap();
    let subscribed = |seen: &Seen| matches!(seen, Seen::Subscribed { filter, .. } if filter == "jukelet/command/#");
    broker.wait_for(|seen| count(seen, subscribed) == 1);
    broker.cut();
    let said = until(&mut client, connected);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        matches!(&said[0], Event::Disconnected { again_in, .. } if *again_in == QUICK.first_retry),
        "{said:?}"
    );
    let online = |seen: &Seen| published(seen, "jukelet/status", b"online");
    broker.wait_for(|seen| count(seen, subscribed) == 2 && count(seen, online) == 2);
    broker.publish("jukelet/command/stop", b"now", false);
    let said = until(&mut client, |event| matches!(event, Event::Message { .. }));
    assert!(matches!(&said[..], [Event::Message { topic, .. }] if topic == "jukelet/command/stop"));
}

#[test]
fn tries_again_after_pauses_that_double_up_to_the_longest() {
    let broker = Broker::start();
    broker.refuse(Some(ConnectReturnCode::BadUserNamePassword));
    let mut settings = settings(&broker);
    settings.user = Some("jukelet".into());
    settings.password = Some(Password::new("made-up-wrong"));
    let mut client = start(&settings);
    let mut pauses = Vec::new();
    while pauses.len() < 4 {
        for event in until(&mut client, disconnected) {
            let Event::Disconnected { reason, again_in } = event else {
                panic!("{event:?}");
            };
            assert_eq!(
                reason,
                "the broker refused the node: the user or the password is wrong"
            );
            pauses.push(again_in);
        }
    }
    let millis = |ms| Duration::from_millis(ms);
    assert_eq!(
        pauses[..4],
        [millis(40), millis(80), millis(160), millis(160)]
    );
    // Each attempt came after the pause the one before it announced.
    broker.wait_for(|seen| count(seen, |seen| matches!(seen, Seen::Refused { .. })) >= 4);
    let attempts = broker.attempts();
    for (pair, pause) in attempts.windows(2).zip(&pauses) {
        assert!(
            pair[1] - pair[0] >= *pause,
            "{:?} after a pause of {pause:?}",
            pair[1] - pair[0]
        );
    }
    // Nothing is kept while the client is not connected; a subscription waits for the connection.
    assert_eq!(
        client.publish("jukelet/event", b"x"),
        Err(Refused::NotConnected)
    );
    assert_eq!(client.subscribe("jukelet/command/#"), Ok(()));
    broker.refuse(None);
    until(&mut client, connected);
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| matches!(seen, Seen::Subscribed { .. }))
    });
    assert!(!(broker.seen().iter()).any(|seen| published(seen, "jukelet/event", b"x")));
}

#[test]
fn the_pauses_start_again_after_a_connection_that_lasted() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    std::thread::sleep(QUICK.longest_retry + Duration::from_millis(40));
    broker.cut();
    let said = until(&mut client, connected);
    assert!(
        matches!(&said[0], Event::Disconnected { again_in, .. } if *again_in == QUICK.first_retry)
    );
    // A connection that broke at once does not start the pauses again.
    broker.cut();
    let said = until(&mut client, connected);
    assert!(
        matches!(&said[0], Event::Disconnected { again_in, .. } if *again_in == 2 * QUICK.first_retry),
        "{said:?}"
    );
}

#[test]
fn says_offline_and_disconnects_when_dropped() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "jukelet/status", b"online"))
    });
    drop(client);
    let seen = broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| matches!(seen, Seen::Disconnected { .. }))
    });
    assert!(
        seen.iter()
            .any(|seen| published(seen, "jukelet/status", b"offline"))
    );
    assert!(!seen.iter().any(|seen| matches!(seen, Seen::Lost { .. })));
    assert_eq!(
        broker.retained("jukelet/status").as_deref(),
        Some(&b"offline"[..])
    );
}

#[test]
fn a_client_dropped_while_it_waits_to_connect_again_ends_at_once() {
    let broker = Broker::start();
    broker.refuse(Some(ConnectReturnCode::NotAuthorized));
    let settings = settings(&broker);
    let mut client = Client::start_with(
        &settings,
        Timing {
            first_retry: Duration::from_secs(30),
            longest_retry: Duration::from_secs(60),
            ..QUICK
        },
    )
    .unwrap();
    let said = until(&mut client, disconnected);
    assert!(
        matches!(&said[..], [Event::Disconnected { reason, .. }] if reason.ends_with("it may not connect"))
    );
    let dropped = Instant::now();
    drop(client);
    assert!(
        dropped.elapsed() < Duration::from_secs(1),
        "{:?}",
        dropped.elapsed()
    );
}

#[test]
fn says_when_the_connection_to_the_broker_fails() {
    // Something on the loopback that takes a connection and closes it at once, kept for the whole test so that no
    // broker of another test takes its port.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });
    let settings = Settings::new(Address::parse(&format!("mqtt://127.0.0.1:{port}")).unwrap());
    let mut client = start(&settings);
    let said = until(&mut client, disconnected);
    assert!(
        matches!(&said[..], [Event::Disconnected { reason, .. }] if reason.starts_with("the connection to the broker failed")),
        "{said:?}"
    );
    assert!(!client.connected());
}

#[test]
fn says_offline_and_disconnects_when_dropped_while_it_sends() {
    // Dropped while its thread still sends what it was given: the thread sees events of the connection while the
    // client ends, and must part cleanly all the same.
    for _ in 0..100 {
        let broker = Broker::start();
        let mut client = start(&settings(&broker));
        until(&mut client, connected);
        // Nearly as many as the client keeps, so that its thread is still sending when the client ends, and room is
        // left for `offline` and the disconnection. (With none left, the client closes the connection, and the broker
        // says `offline` with the will.)
        for number in 0..WAITING - 16 {
            client
                .publish("jukelet/event", number.to_string().as_bytes())
                .unwrap();
        }
        drop(client);
        let seen = broker.wait_for(|seen| {
            seen.iter()
                .any(|seen| matches!(seen, Seen::Disconnected { .. } | Seen::Lost { .. }))
        });
        assert!(!seen.iter().any(|seen| matches!(seen, Seen::Lost { .. })));
        assert!(
            seen.iter()
                .any(|seen| published(seen, "jukelet/status", b"offline"))
        );
    }
}

#[test]
fn a_client_dropped_while_it_connects_ends_at_once() {
    // A broker that takes the connection and never answers: the attempt lasts until rumqttc gives up on it.
    let broker = Broker::start();
    broker.mute(true);
    let client = start(&settings(&broker));
    std::thread::sleep(Duration::from_millis(50));
    let dropped = Instant::now();
    drop(client);
    assert!(
        dropped.elapsed() < Duration::from_millis(500),
        "{:?}",
        dropped.elapsed()
    );
}

#[test]
fn a_subscription_it_could_not_take_is_asked_for_again() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    until(&mut client, connected);
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| published(seen, "jukelet/status", b"online"))
    });
    // A broker that reads nothing more: what the client sends fills the connection, then the client's own channel.
    broker.stall(true);
    let large = vec![b'x'; 64 * 1024];
    // Until the connection is full, the client's thread goes on taking requests out of the channel, which is full only
    // for a moment: a subscription asked for just after a message was refused may still be taken. Each attempt asks for
    // a filter of its own, so that the one refused was not taken before.
    let deadline = Instant::now() + Duration::from_secs(10);
    let refused = (0..).find_map(|attempt| {
        assert!(
            Instant::now() < deadline,
            "the client took every subscription"
        );
        let full =
            (0..10_000).find(|_| client.publish("jukelet/large", &large) == Err(Refused::Full));
        assert!(full.is_some(), "the client took every message");
        let filter = format!("jukelet/command/{attempt}/#");
        (client.subscribe(&filter) == Err(Refused::Full)).then_some(filter)
    });
    let refused = refused.expect("a subscription was refused");
    broker.stall(false);
    // Taken again once there is room.
    let deadline = Instant::now() + Duration::from_secs(5);
    while client.subscribe(&refused) == Err(Refused::Full) {
        assert!(Instant::now() < deadline, "the client stayed full");
        std::thread::sleep(Duration::from_millis(5));
    }
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| matches!(seen, Seen::Subscribed { filter, .. } if *filter == refused))
    });
}

#[test]
fn keeps_what_waits_within_bounds_and_says_what_it_dropped() {
    let broker = Broker::start();
    let mut client = start(&settings(&broker));
    client.subscribe("jukelet/command/#").unwrap();
    until(&mut client, connected);
    broker.wait_for(|seen| {
        seen.iter()
            .any(|seen| matches!(seen, Seen::Subscribed { .. }))
    });
    // More than are kept, while the node does not ask.
    let sent = KEPT_EVENTS + 100;
    for number in 0..sent {
        broker.publish("jukelet/command/n", number.to_string().as_bytes(), false);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while client.waiting() < sent {
        assert!(Instant::now() < deadline, "{} came", client.waiting());
        std::thread::sleep(Duration::from_millis(5));
    }
    let last = (sent - 1).to_string();
    let said = until(
        &mut client,
        |event| matches!(event, Event::Message { payload, .. } if *payload == last.as_bytes()),
    );
    let dropped: usize = (said.iter())
        .map(|event| match event {
            Event::Overflow { dropped } => *dropped,
            _ => 0,
        })
        .sum();
    let messages = (said.iter())
        .filter(|event| matches!(event, Event::Message { .. }))
        .count();
    assert!(dropped > 0, "nothing was dropped");
    assert_eq!(messages + dropped, sent);
    assert!(matches!(said[0], Event::Overflow { .. }), "{:?}", said[0]);
}

#[test]
fn passes_over_a_message_too_large_and_stays_connected() {
    let broker = Broker::start();
    broker.publish("jukelet/command/big", &vec![b'x'; 300 * 1024], true);
    let mut client = start(&settings(&broker));
    client.subscribe("jukelet/command/#").unwrap();
    let said = until(&mut client, |event| matches!(event, Event::TooLarge { .. }));
    assert_eq!(
        said,
        [
            Event::Connected,
            Event::TooLarge {
                topic: "jukelet/command/big".into(),
                bytes: 300 * 1024,
            },
        ]
    );
    broker.publish("jukelet/command/stop", b"now", false);
    let said = until(&mut client, |event| matches!(event, Event::Message { .. }));
    assert!(matches!(&said[..], [Event::Message { topic, .. }] if topic == "jukelet/command/stop"));
    assert_eq!(broker.attempts().len(), 1);
}

#[test]
fn a_message_it_cannot_read_ends_the_connection_and_the_pauses_still_grow() {
    // Kept by the broker and sent on every subscription, so every connection breaks right after the broker took it.
    let broker = Broker::start();
    broker.publish("jukelet/command/huge", &vec![b'x'; READ + 1], true);
    let mut client = start(&settings(&broker));
    client.subscribe("jukelet/command/#").unwrap();
    let mut pauses = Vec::new();
    while pauses.len() < 3 {
        for event in until(&mut client, disconnected) {
            if let Event::Disconnected { again_in, .. } = event {
                pauses.push(again_in);
            }
        }
    }
    let millis = |ms| Duration::from_millis(ms);
    assert_eq!(pauses[..3], [millis(40), millis(80), millis(160)]);
}
