//! The API over real sockets: HTTP requests and a WebSocket against a server on the loopback interface, with
//! the simulators behind the node (ADR 0007).

mod common;

use common::*;
use jukelet_host::node::Node;
use jukelet_host::server::Server;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// A server whose node runs the household on the simulators; the simulated output takes a step on every tick.
fn serve() -> Server {
    Server::start("127.0.0.1:0".parse().unwrap(), || {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        let node = Node::start(&config, &plugins)?;
        let output = plugins
            .output
            .borrow()
            .clone()
            .expect("the output was created");
        Ok((
            node,
            Box::new(move || {
                output.borrow_mut().tick();
            }) as Box<dyn FnMut()>,
        ))
    })
    .expect("the server starts")
}

struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {:?}", String::from_utf8_lossy(&self.body)))
    }
}

/// One HTTP request on its own connection. `headers` are added to `Host`, unless they name a host themselves.
fn request(address: SocketAddr, method: &str, path: &str, headers: &[&str], body: &str) -> Reply {
    let mut stream = TcpStream::connect(address).expect("the server accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut text = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !headers
        .iter()
        .any(|header| header.to_lowercase().starts_with("host:"))
    {
        text.push_str(&format!("Host: {address}\r\n"));
    }
    for header in headers {
        text.push_str(&format!("{header}\r\n"));
    }
    stream
        .write_all(format!("{text}\r\n{body}").as_bytes())
        .unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let split = answer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a head and a body");
    let head = String::from_utf8_lossy(&answer[..split]).to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .expect("a status");
    Reply {
        status,
        head,
        body: answer[split + 4..].to_vec(),
    }
}

fn get(address: SocketAddr, path: &str) -> Reply {
    request(address, "GET", path, &[], "")
}

fn post(address: SocketAddr, path: &str, body: Value) -> Reply {
    request(
        address,
        "POST",
        path,
        &["Content-Type: application/json"],
        &body.to_string(),
    )
}

/// Asks again until the answer satisfies `done`, for things that happen as the simulated output ticks.
fn eventually(mut ask: impl FnMut() -> Value, done: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let answer = ask();
        if done(&answer) {
            return answer;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "still {answer} after five seconds"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_client_reads_the_screen_presses_a_key_and_hears_it_play() {
    let server = serve();
    let at = server.address();

    let screen = get(at, "/api/v1/queries/surface.screen?surface=deck");
    assert_eq!(screen.status, 200);
    assert!(screen.head.contains("content-type: application/json"));
    let screen = screen.json();
    assert_eq!(
        (&screen["rows"], &screen["columns"], &screen["pages"]),
        (&json!(2), &json!(3), &json!(1))
    );
    assert_eq!(screen["keys"][1]["label"], "Radio");
    assert_eq!(screen["keys"][1]["live"], "idle");

    let silent = get(
        at,
        "/api/v1/queries/playback.now-playing?output=browser/tab",
    )
    .json();
    assert_eq!(silent, json!({ "output": "browser/tab", "now": null }));

    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 1 }),
    );
    assert_eq!((pressed.status, pressed.json()), (200, Value::Null));

    // The simulated output starts the stream as time passes.
    let playing = eventually(
        || {
            get(
                at,
                "/api/v1/queries/playback.now-playing?output=browser/tab",
            )
            .json()
        },
        |playing| playing["now"]["state"] == "playing",
    );
    assert_eq!(playing["now"]["title"], "Trójka");
    let screen = get(at, "/api/v1/queries/surface.screen?surface=deck").json();
    assert_eq!(screen["keys"][1]["text"], "Radio, playing");
    server.stop();
}

#[test]
fn a_tile_is_served_as_an_image_that_never_changes() {
    let server = serve();
    let at = server.address();
    let screen = get(at, "/api/v1/queries/surface.screen?surface=deck").json();
    let hash = screen["keys"][0]["tile"].as_str().unwrap();

    let image = get(at, &format!("/api/v1/tiles/{hash}"));
    assert_eq!(image.status, 200);
    assert!(
        image.head.contains("content-type: image/png"),
        "{}",
        image.head
    );
    assert!(
        image
            .head
            .contains("cache-control: public, max-age=31536000, immutable"),
        "{}",
        image.head
    );
    assert_eq!(&image.body[..8], b"\x89PNG\r\n\x1a\n");

    let missing = get(at, "/api/v1/tiles/00000000000000000000000000000000");
    assert_eq!(
        (missing.status, missing.json()["reason"].as_str()),
        (400, Some("no-such-tile"))
    );
}

#[test]
fn mistakes_are_answered_with_a_typed_error() {
    let server = serve();
    let at = server.address();
    let failure = |reply: Reply| {
        (
            reply.status,
            reply.json()["kind"].to_string(),
            reply.json()["reason"].to_string(),
        )
    };
    let expect = |reply: Reply, status: u16, kind: &str, reason: &str| {
        assert_eq!(
            failure(reply),
            (status, format!("\"{kind}\""), format!("\"{reason}\""))
        );
    };

    expect(
        get(at, "/api/v1/queries/weather.today"),
        400,
        "validation",
        "no-such-operation",
    );
    expect(
        post(at, "/api/v1/commands/surface.explode", json!({})),
        400,
        "validation",
        "no-such-operation",
    );
    expect(
        get(at, "/api/v1/queries/surface.screen"),
        400,
        "validation",
        "malformed",
    );
    expect(
        get(
            at,
            "/api/v1/queries/surface.screen?surface=deck&colour=blue",
        ),
        400,
        "validation",
        "malformed",
    );
    expect(
        get(at, "/api/v1/queries/surface.screen?surface=Not%20A%20Key"),
        400,
        "validation",
        "malformed",
    );
    expect(
        get(at, "/api/v1/queries/surface.screen?surface=kitchen"),
        503,
        "unavailable",
        "no-such-surface",
    );
    expect(
        get(
            at,
            "/api/v1/queries/playback.now-playing?output=browser/kitchen",
        ),
        503,
        "unavailable",
        "no-such-output",
    );
    expect(
        post(
            at,
            "/api/v1/commands/surface.press",
            json!({ "surface": "deck", "key": 99 }),
        ),
        400,
        "validation",
        "no-such-key",
    );
    expect(
        post(
            at,
            "/api/v1/commands/surface.press",
            json!({ "surface": "deck" }),
        ),
        400,
        "validation",
        "malformed",
    );
    expect(
        request(
            at,
            "POST",
            "/api/v1/commands/surface.press",
            &[],
            "{ not json",
        ),
        400,
        "validation",
        "malformed",
    );
    expect(
        get(at, "/api/v2/queries/surface.screen?surface=deck"),
        400,
        "validation",
        "no-such-path",
    );
    expect(get(at, "/"), 400, "validation", "no-such-path");

    // A query does not change anything and a command is not a link: the methods are not interchangeable.
    assert_eq!(get(at, "/api/v1/commands/surface.press").status, 405);
    assert_eq!(
        post(at, "/api/v1/queries/surface.screen?surface=deck", json!({})).status,
        405
    );
}

#[test]
fn requests_that_another_site_makes_a_browser_send_are_refused() {
    let server = serve();
    let at = server.address();
    let port = at.port();
    let screen = "/api/v1/queries/surface.screen?surface=deck";
    let press = "/api/v1/commands/surface.press";
    let body = json!({ "surface": "deck", "key": 1 }).to_string();
    let refused = |reply: Reply| {
        assert_eq!(
            (reply.status, reply.json()["reason"].as_str()),
            (403, Some("foreign-origin"))
        );
    };

    // A page of another site addresses this machine: the browser names the site.
    refused(request(
        at,
        "POST",
        press,
        &["Origin: http://evil.example"],
        &body,
    ));
    refused(request(
        at,
        "GET",
        screen,
        &["Origin: https://evil.example"],
        "",
    ));
    refused(request(at, "GET", screen, &["Origin: null"], ""));
    // Another site's name resolves to this machine (DNS rebinding): the browser asks for that name.
    refused(request(at, "GET", screen, &["Host: evil.example"], ""));
    refused(request(
        at,
        "GET",
        screen,
        &[&format!("Host: evil.example:{port}")],
        "",
    ));
    refused(request(
        at,
        "GET",
        screen,
        &[&format!("Host: 127.0.0.1:{}", port.wrapping_add(1))],
        "",
    ));
    // The stream is guarded the same way, before it becomes a WebSocket.
    let upgrade = [
        "Origin: http://evil.example",
        "Connection: Upgrade",
        "Upgrade: websocket",
        "Sec-WebSocket-Version: 13",
        "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
    ];
    refused(request(at, "GET", "/api/v1/stream", &upgrade, ""));

    // Nothing of that pressed the key.
    let playing = get(
        at,
        "/api/v1/queries/playback.now-playing?output=browser/tab",
    )
    .json();
    assert_eq!(playing["now"], Value::Null);

    // This machine's own names and its own pages are served.
    for name in ["127.0.0.1", "localhost"] {
        let host = format!("Host: {name}:{port}");
        assert_eq!(request(at, "GET", screen, &[&host], "").status, 200);
        assert_eq!(
            request(
                at,
                "GET",
                screen,
                &[&host, &format!("Origin: http://{name}:{port}")],
                ""
            )
            .status,
            200
        );
    }
}

type Socket = tungstenite::WebSocket<TcpStream>;

fn open_stream(address: SocketAddr) -> Socket {
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (socket, _) = tungstenite::client(format!("ws://{address}/api/v1/stream"), stream)
        .expect("the stream opens");
    socket
}

fn say(socket: &mut Socket, message: &str) {
    socket
        .send(tungstenite::Message::Text(message.into()))
        .unwrap();
}

/// The next JSON message of the stream.
fn next(socket: &mut Socket) -> Value {
    loop {
        if let tungstenite::Message::Text(text) = socket.read().expect("a message arrives") {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

#[test]
fn the_stream_gives_the_state_and_then_every_change() {
    let server = serve();
    let at = server.address();
    let mut socket = open_stream(at);

    // Not JSON, not a subscription: the client is told, and the stream stays open.
    say(&mut socket, "subscribe to everything");
    assert_eq!(next(&mut socket)["kind"], "validation");

    let subscription = json!({ "topics": [
        { "topic": "surface", "surface": "deck" },
        { "topic": "playback", "output": "browser/tab" },
        { "topic": "surface", "surface": "kitchen" },
    ]});
    say(&mut socket, &subscription.to_string());

    // The current state of what exists, in the order asked; the unknown surface has no state.
    let screen = next(&mut socket);
    assert_eq!(screen["event"]["event"], "surface-changed");
    assert_eq!(screen["event"]["surface"], "deck");
    assert_eq!(screen["event"]["screen"]["keys"][1]["live"], "idle");
    let playback = next(&mut socket);
    assert_eq!(playback["event"]["event"], "playback-changed");
    assert_eq!(playback["event"]["playing"]["now"], Value::Null);
    assert_eq!(
        screen["position"], playback["position"],
        "a snapshot is the state at one position"
    );

    // A press, made by another client, arrives as changes with growing positions.
    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 1 }),
    );
    assert_eq!(pressed.status, 200);
    let mut position = playback["position"].as_u64().unwrap();
    let mut seen: Vec<String> = Vec::new();
    while !seen.iter().any(|change| change == "playing") {
        let message = next(&mut socket);
        let at = message["position"].as_u64().unwrap();
        assert!(at > position, "positions grow: {at} after {position}");
        position = at;
        let event = &message["event"];
        match event["event"].as_str().unwrap() {
            "playback-changed" => {
                seen.push(event["playing"]["now"]["state"].as_str().unwrap().into())
            }
            "surface-changed" => {
                seen.push(format!(
                    "tile {}",
                    event["screen"]["keys"][1]["live"].as_str().unwrap()
                ));
            }
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!(
        seen,
        ["starting", "tile starting", "playing"],
        "each change once, in order"
    );
}

#[test]
fn a_client_gets_only_what_it_subscribed_to() {
    let server = serve();
    let at = server.address();
    let mut socket = open_stream(at);
    say(
        &mut socket,
        &json!({ "topics": [{ "topic": "playback", "output": "browser/tab" }] }).to_string(),
    );

    post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 1 }),
    );
    let mut events = Vec::new();
    while events.len() < 3 {
        events.push(
            next(&mut socket)["event"]["event"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    assert_eq!(
        events, ["playback-changed"; 3],
        "the snapshot, starting and playing; no screens"
    );
}

#[test]
fn the_server_listens_on_this_machine_only_and_stops_when_asked() {
    let refused = Server::start("0.0.0.0:0".parse().unwrap(), || {
        unreachable!("the node is not started")
    });
    let Err(problems) = refused.map(|_| ()) else {
        panic!("a public address must be refused")
    };
    assert!(
        problems[0].contains("not a loopback address"),
        "{problems:?}"
    );

    let failed = Server::start("127.0.0.1:0".parse().unwrap(), || {
        Err(vec!["no such plugin".into()])
    });
    assert_eq!(
        failed.map(|_| ()).unwrap_err(),
        ["no such plugin"],
        "a node that cannot start is reported"
    );

    let server = serve();
    let at = server.address();
    assert_eq!(
        get(at, "/api/v1/queries/surface.screen?surface=deck").status,
        200
    );
    server.stop();
    assert!(
        TcpStream::connect(at).is_err(),
        "nothing listens after the stop"
    );
}
