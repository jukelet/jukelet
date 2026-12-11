//! HTTP actions on a node (F-ACT-4, row C2 of 0.3, D45): a rule's `http.request` sends the configuration's request
//! with the secrets of the identity data, on a thread of its own, and the core hears what came of it; a request whose
//! secret is not set is not sent, and the log says so without the secret.

mod common;

use common::*;
use jukelet_api::rules::{LogEntry, RuleDid};
use jukelet_core::{Event, RequestOutcome};
use jukelet_host::caller::Caller;
use jukelet_host::identity::Identity;
use jukelet_host::node::Node;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// The household of the tests, where pressing the episode's key sends the request `lights-off` to `url`.
fn document(url: &str) -> String {
    let requests = format!(
        r#"http-requests:
  lights-off:
    method: POST
    url: {url}
    headers:
      Authorization: {{ secret: lights-token }}
      Content-Type: application/json
    body: '{{"entity_id": "light.kids_room"}}'
"#
    );
    let rules = r#"rules:
  lights-with-sam:
    scope: household
    when: { press: stories/sam }
    then:
      - do: http.request
        with: { request: lights-off }
"#;
    format!("{HOUSEHOLD}{requests}{rules}")
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("requests")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// What a server of the test was sent: the request line, the headers in lower case, and the body.
#[derive(Debug)]
struct Received {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// A server on this machine that answers one request with `status` and says what it was sent.
fn server(status: u16) -> (String, mpsc::Receiver<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/api/services/light/turn_off",
        listener.local_addr().unwrap()
    );
    let (sender, received) = mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut headers = Vec::new();
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
        }
        let length = (headers.iter())
            .find(|(name, _)| name == "content-length")
            .map_or(0, |(_, value)| value.parse().unwrap());
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {status} Done\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let _ = sender.send(Received {
            line: line.trim_end().to_owned(),
            headers,
            body: String::from_utf8(body).unwrap(),
        });
    });
    (url, received)
}

fn start(folder: &Path, url: &str, secret: Option<&str>) -> (Node, Simulators) {
    jukelet_host::http::reach_this_machine();
    let config = jukelet_host::config::parse(&document(url), "home.yaml").unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mut identity = Identity::open(folder).unwrap();
    if let Some(secret) = secret {
        identity.set_secret("lights-token", secret).unwrap();
    }
    node.use_identity(identity);
    (node, plugins)
}

fn press_sam(node: &mut Node, plugins: &Simulators) {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
}

fn done(events: &[Event]) -> Vec<RequestOutcome> {
    (events.iter())
        .filter_map(|event| match event {
            Event::HttpRequestDone { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_rule_sends_its_request_with_the_secret_and_hears_the_answer() {
    let folder = folder("sent");
    let (url, received) = server(204);
    let (mut node, plugins) = start(&folder, &url, Some("Bearer made-up-token"));
    node.take_events();
    press_sam(&mut node, &plugins);
    node.wait_for_requests(Duration::from_secs(10));
    let sent = received
        .recv_timeout(Duration::from_secs(10))
        .expect("the server was asked");
    assert_eq!(sent.line, "POST /api/services/light/turn_off HTTP/1.1");
    let header = |name: &str| {
        (sent.headers.iter())
            .find(|(written, _)| written == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(header("authorization"), Some("Bearer made-up-token"));
    assert_eq!(header("content-type"), Some("application/json"));
    assert_eq!(sent.body, r#"{"entity_id": "light.kids_room"}"#);
    assert_eq!(
        done(&node.take_events()),
        [RequestOutcome::Answered { status: 204 }]
    );
    let log = node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("'lights-off'") && line.contains("HTTP 204")),
        "{log:?}"
    );
}

#[test]
fn a_request_whose_secret_is_not_set_is_not_sent_and_says_so() {
    let folder = folder("unset");
    let (url, received) = server(204);
    let (mut node, plugins) = start(&folder, &url, None);
    node.take_events();
    press_sam(&mut node, &plugins);
    node.wait_for_requests(Duration::from_secs(10));
    let outcomes = done(&node.take_events());
    assert!(
        matches!(&outcomes[..], [RequestOutcome::Failed { reason }] if reason.contains("'lights-token' is not set")),
        "{outcomes:?}"
    );
    assert!(
        received.recv_timeout(Duration::from_millis(300)).is_err(),
        "nothing was sent"
    );
}

#[test]
fn a_server_that_cannot_be_reached_is_said_without_the_secret() {
    let folder = folder("unreached");
    // A port of this machine that nobody listens on: bound, then let go.
    let url = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/lights", listener.local_addr().unwrap())
    };
    let (mut node, plugins) = start(&folder, &url, Some("Bearer made-up-token"));
    node.take_events();
    press_sam(&mut node, &plugins);
    node.wait_for_requests(Duration::from_secs(15));
    let outcomes = done(&node.take_events());
    assert!(
        matches!(&outcomes[..], [RequestOutcome::Failed { .. }]),
        "{outcomes:?}"
    );
    for line in node.take_log() {
        assert!(!line.contains("made-up-token"), "{line}");
    }
    // The rule log keeps what came of it, without the secret too (F-RULE-6).
    let logged = node
        .rules_log(&Caller::local(), &jukelet_api::rules::Log::default())
        .unwrap();
    let done: Vec<_> = (logged.entries.iter())
        .filter(|entry| matches!(entry.what, RuleDid::RequestDone { .. }))
        .collect();
    assert!(
        matches!(
            &done[..],
            [LogEntry {
                what: RuleDid::RequestDone {
                    outcome: jukelet_api::rules::RequestOutcome::Failed { .. },
                    ..
                },
                ..
            }]
        ),
        "{done:?}"
    );
    let said = serde_json::to_string(&logged).unwrap();
    assert!(!said.contains("made-up-token"), "{said}");
}

/// A URL that is a secret is said by no part of it: the client may name it, its host or its path in a form of its own,
/// so what came of the request says only the kind of failure.
#[test]
fn a_url_that_is_a_secret_is_said_by_no_part_of_it() {
    let folder = folder("secret-url");
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let (mut node, plugins) = start(
        &folder,
        "{ secret: hook-url }",
        Some("Bearer made-up-token"),
    );
    let mut identity = Identity::open(&folder).unwrap();
    identity
        .set_secret(
            "hook-url",
            &format!("http://127.0.0.1:{port}/Made-Up/Path?key=1"),
        )
        .unwrap();
    node.use_identity(identity);
    node.take_events();
    press_sam(&mut node, &plugins);
    node.wait_for_requests(Duration::from_secs(15));
    let outcomes = done(&node.take_events());
    let [RequestOutcome::Failed { reason }] = &outcomes[..] else {
        panic!("{outcomes:?}");
    };
    // Sent, and refused by the port nobody listens on: not held back for want of the secret.
    assert!(!reason.contains("secret"), "{reason}");
    for part in [
        "127.0.0.1",
        &port.to_string(),
        "Made-Up",
        "made-up",
        "key=1",
    ] {
        assert!(!reason.contains(part), "{reason}");
    }
    let said = serde_json::to_string(
        &node
            .rules_log(&Caller::local(), &jukelet_api::rules::Log::default())
            .unwrap(),
    )
    .unwrap();
    for part in ["127.0.0.1", "Made-Up", "made-up", "made-up-token"] {
        assert!(!said.contains(part), "{said}");
    }
}
