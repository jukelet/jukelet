//! The API over real sockets: HTTP requests and a WebSocket against a server on the loopback interface, with
//! the simulators behind the node (ADR 0007).

mod common;

use common::*;
use jukelet_host::caller::Caller;
use jukelet_host::node::Node;
use jukelet_host::server::{Pages, Server, Tick};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// A server whose node runs the household on the simulators; the simulated output takes a step on every tick.
fn serve() -> Server {
    Server::start("127.0.0.1:0".parse().unwrap(), |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        let node = Node::start(&config, &plugins, None)?;
        let output = plugins
            .output
            .borrow()
            .clone()
            .expect("the output was created");
        Ok((
            node,
            Box::new(move |_: &mut Node| {
                output.borrow_mut().tick();
            }) as Tick,
        ))
    })
    .expect("the server starts")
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
    // Only a caller sees a tile: the browser keeps it, and no shared cache.
    assert!(
        image
            .head
            .contains("cache-control: private, max-age=31536000, immutable"),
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
        404,
        "validation",
        "no-such-path",
    );
    expect(get(at, "/nothing-here"), 404, "validation", "no-such-path");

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
    // A local name at another port: only `localhost` and loopback addresses, which no other site's page can make a
    // browser send, may come with any port, as through a tunnel.
    refused(request(
        at,
        "GET",
        screen,
        &[&format!("Host: jukelet.lan:{}", port.wrapping_add(1))],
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

#[test]
fn requests_that_a_proxy_passed_on_are_refused() {
    let server = serve();
    let at = server.address();
    let press = "/api/v1/commands/surface.press";
    let body = json!({ "surface": "deck", "key": 1 }).to_string();
    // A proxy on this machine connects from a loopback address, with this server's name, and says whom it passes the
    // request on for (ADR 0023).
    for header in [
        "X-Forwarded-For: 192.168.1.20",
        "Forwarded: for=192.168.1.20;host=jukelet.example",
        "X-Real-IP: 192.168.1.20",
    ] {
        let reply = request(at, "POST", press, &[header], &body);
        assert_eq!(
            (reply.status, reply.json()["reason"].as_str()),
            (403, Some("forwarded")),
            "{header}"
        );
    }
    let playing = get(
        at,
        "/api/v1/queries/playback.now-playing?output=browser/tab",
    )
    .json();
    assert_eq!(
        playing["now"],
        Value::Null,
        "nothing of that pressed the key"
    );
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
        ["tile starting", "starting", "tile playing", "playing"],
        "each change once, in order"
    );

    // Stopping, by any client, arrives the same way, and the output is silent again.
    let stopped = post(
        at,
        "/api/v1/commands/playback.stop",
        json!({ "output": "browser/tab" }),
    );
    assert_eq!((stopped.status, stopped.json()), (200, Value::Null));
    let mut ended = Vec::new();
    while ended.len() < 2 {
        let message = next(&mut socket);
        let event = &message["event"];
        ended.push(match event["event"].as_str().unwrap() {
            "playback-changed" => format!("now {}", event["playing"]["now"]),
            _ => format!(
                "tile {}",
                event["screen"]["keys"][1]["live"].as_str().unwrap()
            ),
        });
    }
    ended.sort();
    assert_eq!(ended, ["now null", "tile idle"]);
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
    // The snapshot first: a press the stream sees before it takes the subscription is in the snapshot, not after it.
    let mut events = vec![
        next(&mut socket)["event"]["event"]
            .as_str()
            .unwrap()
            .to_owned(),
    ];

    post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 1 }),
    );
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
fn the_server_listens_on_every_interface_when_asked_and_stops_when_asked() {
    // `[::]` takes both families where the machine has IPv6, and IPv4 where it has not.
    let every = Server::start("[::]:0".parse().unwrap(), |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let node = Node::start(&config, &Simulators::default(), None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let port = every.address().port();
    assert!(every.address().ip().is_unspecified(), "{}", every.address());
    let v4 = SocketAddr::from(([127, 0, 0, 1], port));
    assert_eq!(get(v4, "/api/v1/queries/node.overview").status, 200);
    if every.address().is_ipv6() {
        let v6 = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port));
        assert_eq!(get(v6, "/api/v1/queries/node.overview").status, 200);
    }
    every.stop();

    let failed = Server::start("127.0.0.1:0".parse().unwrap(), |_media| {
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

/// A folder as the WebUI's build writes it, with a file that must stay private next to it.
fn pages(test: &str) -> std::path::PathBuf {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("pages")
        .join(test);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("dist/assets")).unwrap();
    std::fs::write(
        folder.join("dist/index.html"),
        "<!doctype html><title>Jukelet</title>",
    )
    .unwrap();
    std::fs::write(
        folder.join("dist/assets/index-B9HDbf03.js"),
        "console.log('jukelet')",
    )
    .unwrap();
    std::fs::write(folder.join("dist/assets/index-BNUw.css"), "body{}").unwrap();
    std::fs::write(folder.join("dist/.env"), "SECRET=1").unwrap();
    std::fs::write(folder.join("private.txt"), "not a page").unwrap();
    folder.join("dist")
}

#[test]
fn the_node_serves_the_pages_of_the_webui() {
    let folder = pages("served");
    let server = Server::start_with_pages(
        "127.0.0.1:0".parse().unwrap(),
        Pages::Folder(folder),
        |_| {
            let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
                .expect("the household is valid");
            let node = Node::start(&config, &Simulators::default(), None)?;
            Ok((node, Box::new(|_: &mut Node| {}) as Tick))
        },
    )
    .expect("the server starts");
    let at = server.address();

    // The page is asked for again every time; what the build named after its content is kept for ever.
    for path in ["/", "/index.html"] {
        let page = get(at, path);
        assert_eq!(page.status, 200, "{path}");
        assert!(
            page.head.contains("content-type: text/html; charset=utf-8"),
            "{}",
            page.head
        );
        assert!(
            page.head.contains("cache-control: no-cache"),
            "{}",
            page.head
        );
        assert_eq!(page.body, b"<!doctype html><title>Jukelet</title>");
        // The browser is told what the page may do: its own files, this node, and sound from a stream.
        let policy = format!(
            "content-security-policy: default-src 'self'; script-src 'self'; style-src 'self'; \
             img-src 'self' data:; media-src 'self' http: https:; connect-src 'self' ws://{at}; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        assert!(page.head.contains(&policy), "{}", page.head);
    }
    let script = get(at, "/assets/index-B9HDbf03.js");
    assert_eq!(
        (script.status, script.body.as_slice()),
        (200, &b"console.log('jukelet')"[..])
    );
    assert!(
        script.head.contains("content-type: text/javascript"),
        "{}",
        script.head
    );
    assert!(
        !script.head.contains("content-security-policy"),
        "the policy belongs to pages"
    );
    assert!(
        script
            .head
            .contains("cache-control: public, max-age=31536000, immutable"),
        "{}",
        script.head
    );
    assert!(
        get(at, "/assets/index-BNUw.css")
            .head
            .contains("content-type: text/css")
    );

    // The page that finishes a sign-in is the WebUI's page, its answer in the query; it names no address to anyone.
    let finish = get(at, "/accounts/finish?code=made-up-code&state=made-up-state");
    assert_eq!(finish.status, 200);
    assert_eq!(finish.body, b"<!doctype html><title>Jukelet</title>");
    assert!(
        finish
            .head
            .contains("content-security-policy: default-src 'self'"),
        "{}",
        finish.head
    );
    assert!(
        finish.head.contains("referrer-policy: no-referrer"),
        "{}",
        finish.head
    );
    assert!(!get(at, "/").head.contains("referrer-policy"));

    // Nothing outside the folder, nothing hidden, nothing that is not there; no other address of the WebUI is its
    // page.
    for path in [
        "/accounts",
        "/accounts/finish/",
        "/accounts/other",
        "/people",
        "/.env",
        "/../private.txt",
        "/assets/../../private.txt",
        "/%2e%2e/private.txt",
        "/assets/",
        "/assets",
        "/missing.js",
        "//index.html",
    ] {
        let reply = get(at, path);
        assert_eq!(
            (reply.status, reply.json()["reason"].as_str()),
            (404, Some("no-such-path")),
            "{path}"
        );
    }

    // The pages are behind the same guard as the API, and the API is still there.
    assert_eq!(
        request(at, "GET", "/", &["Host: evil.example"], "").status,
        403
    );
    assert_eq!(
        get(at, "/api/v1/queries/surface.screen?surface=deck").status,
        200
    );
}

#[test]
fn a_node_without_its_pages_says_how_to_build_them() {
    let server = serve();
    let page = get(server.address(), "/");
    assert_eq!(page.status, 200);
    assert!(
        page.head.contains("content-type: text/html"),
        "{}",
        page.head
    );
    let text = String::from_utf8(page.body).unwrap();
    assert!(
        text.contains("npm ci &amp;&amp; npm run build") && text.contains("/api/v1"),
        "{text}"
    );
    assert!(
        page.head
            .contains("content-security-policy: default-src 'none'"),
        "{}",
        page.head
    );
    assert_eq!(get(server.address(), "/assets/index.js").status, 404);
}

#[test]
fn a_client_reads_and_switches_the_profile_of_a_station() {
    let server = serve();
    let at = server.address();
    let profile = get(at, "/api/v1/queries/station.profile?station=demo");
    assert_eq!(
        (profile.status, profile.json()["active"]["key"].as_str()),
        (200, Some("family"))
    );
    let same = post(
        at,
        "/api/v1/commands/station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );
    assert_eq!((same.status, same.json()), (200, Value::Null));
    let other = post(
        at,
        "/api/v1/commands/station.switch-profile",
        json!({ "station": "demo", "profile": "mia" }),
    );
    assert_eq!(
        (other.status, other.json()["reason"].as_str()),
        (400, Some("not-selectable"))
    );
}

/// A search of a source over HTTP: the query's fields are parameters of the address, the types a list separated
/// by commas, and a mistake is answered as any other.
#[test]
fn a_client_searches_a_source() {
    let server = serve();
    let at = server.address();
    let found = get(
        at,
        "/api/v1/queries/source.search?source=catalogue&query=wielki%20po&types=track,folder&limit=5",
    );
    assert_eq!(found.status, 200);
    let page = found.json();
    assert_eq!(
        (&page["state"], &page["station"], &page["profile"]),
        (&json!("found"), &json!("demo"), &json!("family"))
    );
    assert!(
        page.get("account").is_none(),
        "the catalogue has no accounts"
    );
    let item = &page["items"][0];
    assert_eq!(
        (
            &item["path"],
            &item["title"],
            &item["type"],
            &item["playable"]
        ),
        (
            &json!("sam/1"),
            &json!("Wielki pożar"),
            &json!("track"),
            &json!(true)
        )
    );
    assert_eq!(page["items"].as_array().map(Vec::len), Some(1));
    let wrong = get(
        at,
        "/api/v1/queries/source.search?source=catalogue&query=x&types=series",
    );
    assert_eq!(
        (wrong.status, wrong.json()["reason"].as_str()),
        (400, Some("malformed"))
    );
}

/// The devices the node sees, over HTTP.
#[test]
fn a_client_asks_which_devices_the_node_sees() {
    let server = serve();
    let at = server.address();
    let seen = get(at, "/api/v1/queries/node.devices");
    assert_eq!(seen.status, 200);
    let seen = seen.json();
    let plugins: Vec<(&Value, &Value)> = (seen["plugins"].as_array().unwrap().iter())
        .map(|plugin| (&plugin["kind"], &plugin["plugin"]))
        .collect();
    assert_eq!(
        plugins,
        [
            (&json!("output"), &json!("simulated-output")),
            (&json!("surface"), &json!("virtual-surface"))
        ]
    );
    assert_eq!(seen["plugins"][0]["found-by"], json!("instances"));
    assert_eq!(
        seen["plugins"][0]["devices"][0]["output"],
        json!("browser/tab")
    );
}

/// A node of a tree over HTTP: the query's fields are parameters of the address, and a mistake is answered as any
/// other.
#[test]
fn a_client_lists_a_node_of_a_tree() {
    let server = serve();
    let at = server.address();
    let listed = get(
        at,
        "/api/v1/queries/tree.list?tree=catalogue&node=sam&limit=5",
    );
    assert_eq!(listed.status, 200);
    let page = listed.json();
    assert_eq!(
        (
            &page["state"],
            &page["tree"],
            &page["node"],
            &page["profile"]
        ),
        (
            &json!("listed"),
            &json!("catalogue"),
            &json!("sam"),
            &json!("family")
        )
    );
    assert_eq!(
        (&page["items"][0]["path"], &page["items"][0]["title"]),
        (&json!("sam/1"), &json!("Wielki pożar"))
    );
    let wrong = get(at, "/api/v1/queries/tree.list?tree=catalogue&cursor=x");
    assert_eq!(
        (wrong.status, wrong.json()["reason"].as_str()),
        (400, Some("malformed"))
    );
}

/// The matrix of sources and outputs over HTTP (F-OUT-5): what a running node answers for the household of these
/// tests is the file that the command line's test prints from, so the two are tested against each other.
/// `config.schema` answers the schema of the configuration as this node reads it, whole or one section; a section a
/// configuration does not have is refused with those it has.
#[test]
fn a_client_reads_the_schema_of_the_configuration() {
    use jukelet_host::config::schema;
    let server = serve();
    let at = server.address();
    let whole = get(at, "/api/v1/queries/config.schema");
    assert_eq!(whole.status, 200);
    let mut whole = whole.json();
    let version = whole.as_object_mut().unwrap().remove(schema::VERSION);
    assert_eq!(version, Some(json!(env!("CARGO_PKG_VERSION"))));
    assert_eq!(&whole, schema::whole());
    let rules = get(at, "/api/v1/queries/config.schema?section=rules");
    assert_eq!(rules.status, 200);
    assert_eq!(rules.json(), schema::answer(Some("rules")).unwrap());
    let refused = get(at, "/api/v1/queries/config.schema?section=cards");
    assert_eq!(refused.status, 400);
    let refused = refused.json();
    assert_eq!(refused["kind"], "validation", "{refused}");
    assert_eq!(refused["reason"], "no-such-section", "{refused}");
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("'cards'"), "{message}");
    for section in schema::sections() {
        assert!(message.contains(section), "{message}");
    }
}

#[test]
fn a_client_reads_the_compatibility_matrix() {
    let server = serve();
    let at = server.address();
    let matrix = get(at, "/api/v1/queries/node.compatibility");
    assert_eq!(matrix.status, 200);
    let written: Value = serde_json::from_str(include_str!("fixtures/compatibility.json"))
        .expect("the fixture is JSON");
    assert_eq!(matrix.json(), written);
    assert_eq!(
        get(at, "/api/v1/queries/node.compatibility?output=browser/tab").status,
        400,
        "it takes no parameters"
    );
    assert_eq!(
        post(at, "/api/v1/queries/node.compatibility", json!({})).status,
        405,
        "a query is read, not sent"
    );
}

#[test]
fn a_client_learns_what_the_node_has_and_where_a_stream_is() {
    let server = serve();
    let at = server.address();
    let overview = get(at, "/api/v1/queries/node.overview");
    assert_eq!(overview.status, 200);
    assert_eq!(
        overview.json(),
        json!({
            "surfaces": ["deck"], "stations": ["demo"], "outputs": ["browser/tab"],
            "default-output": "browser/tab", "keeps-changes": false,
            "station-details": [{ "station": "demo", "output": "browser/tab", "surfaces": ["deck"] }],
            "sources": [],
            "requests": [{ "source": "catalogue", "requests": 0 }],
            "failed": [],
        })
    );
    assert_eq!(
        get(at, "/api/v1/queries/node.overview?verbose=1").status,
        400,
        "it takes no parameters"
    );

    // What plays carries the address the output was handed, for an output that is a browser.
    post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 1 }),
    );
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
    assert_eq!(
        playing["now"]["stream"],
        "https://stream.example/trojka.aac"
    );

    let unknown = post(
        at,
        "/api/v1/commands/playback.stop",
        json!({ "output": "browser/kitchen" }),
    );
    assert_eq!(
        (unknown.status, unknown.json()["reason"].as_str()),
        (503, Some("no-such-output"))
    );
}

#[test]
fn the_server_serves_the_sign_in_of_an_account_and_the_notices() {
    let server = serve();
    let at = server.address();
    let notices = get(at, "/api/v1/queries/account.notices");
    assert_eq!(
        (notices.status, notices.json()),
        (200, json!({ "notices": [] }))
    );
    let begin = post(
        at,
        "/api/v1/commands/account.sign-in.begin",
        json!({ "source": "nowhere", "account": "family" }),
    );
    assert_eq!(
        (begin.status, begin.json()["reason"].as_str()),
        (400, Some("unknown-source"))
    );
    // A source without accounts has none to sign in.
    let finish = post(
        at,
        "/api/v1/commands/account.sign-in.finish",
        json!({ "source": "catalogue", "account": "family", "answer": "made-up-answer" }),
    );
    assert_eq!(
        (finish.status, finish.json()["reason"].as_str()),
        (400, Some("unknown-account"))
    );
    let out = post(
        at,
        "/api/v1/commands/account.sign-out",
        json!({ "source": "catalogue", "account": "family" }),
    );
    assert_eq!(
        (out.status, out.json()["reason"].as_str()),
        (400, Some("unknown-account"))
    );
    // A body that cannot be read is not said back: it may hold what a person brought from a sign-in.
    let malformed = post(
        at,
        "/api/v1/commands/account.sign-in.finish",
        json!({ "source": "catalogue", "answer": "made-up-answer", "more": 1 }),
    );
    assert_eq!(malformed.status, 400);
    assert!(!String::from_utf8_lossy(&malformed.body).contains("made-up"));
}

#[test]
fn the_first_administrator_is_set_up_and_users_are_managed_over_http() {
    // A node without users says its setup code on its console, which a program prints for whoever started it.
    let (said, console) = std::sync::mpsc::channel();
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(jukelet_host::users::Users::in_memory());
        Ok((
            node,
            Box::new(move |node: &mut Node| {
                for line in node.take_console() {
                    let _ = said.send(line);
                }
            }) as Tick,
        ))
    })
    .expect("the server starts");
    let at = server.address();
    let line = console.recv_timeout(Duration::from_secs(5)).unwrap();
    let code = line
        .rsplit(' ')
        .next()
        .and_then(|code| code.strip_suffix('.'))
        .unwrap()
        .to_owned();

    let status = get(at, "/api/v1/queries/setup.status");
    assert_eq!(
        (status.status, status.json()),
        (200, json!({ "needed": true }))
    );
    let shown = post(at, "/api/v1/commands/setup.show-code", json!({}));
    assert_eq!((shown.status, shown.json()), (200, Value::Null));
    let screen = get(at, "/api/v1/queries/surface.screen?surface=deck").json();
    assert_eq!(screen["keys"][1]["text"], code[..4]);

    // A body that cannot be read is refused without what it holds; a wrong code is refused as one.
    let malformed = post(
        at,
        "/api/v1/commands/setup.finish",
        json!({ "code": code, "name": "ada", "password": "made-up password", "more": 1 }),
    );
    assert_eq!(malformed.status, 400);
    let body = String::from_utf8_lossy(&malformed.body);
    assert!(!body.contains("made-up") && !body.contains(&code), "{body}");
    let wrong = post(
        at,
        "/api/v1/commands/setup.finish",
        json!({ "code": "0000-0000", "name": "ada", "password": "made-up password" }),
    );
    assert_eq!(
        (wrong.status, wrong.json()["reason"].clone()),
        (403, json!("setup-code-wrong"))
    );

    let finished = post(
        at,
        "/api/v1/commands/setup.finish",
        json!({ "code": code, "name": "ada", "password": "made-up password" }),
    );
    assert_eq!(
        (finished.status, finished.json()),
        (
            200,
            json!({ "name": "ada", "role": "administrator", "own-profiles": [], "permitted-profiles": [] })
        )
    );
    let again = post(at, "/api/v1/commands/setup.show-code", json!({}));
    assert_eq!(
        (again.status, again.json()["reason"].clone()),
        (409, json!("setup-done"))
    );

    let made = post(
        at,
        "/api/v1/commands/user.create",
        json!({ "name": "bob", "role": "member", "password": "another made-up one" }),
    );
    assert_eq!(
        (made.status, made.json()["role"].clone()),
        (200, json!("member"))
    );
    let refused = post(
        at,
        "/api/v1/commands/user.create",
        json!({ "name": "carol", "role": "king", "password": "made-up password" }),
    );
    assert_eq!(refused.status, 400);
    assert!(!String::from_utf8_lossy(&refused.body).contains("made-up"));
    for (command, body) in [
        (
            "user.set-role",
            json!({ "name": "bob", "role": "administrator" }),
        ),
        (
            "user.set-password",
            json!({ "name": "bob", "password": "a new made-up one" }),
        ),
        ("user.remove", json!({ "name": "ada" })),
    ] {
        let done = post(at, &format!("/api/v1/commands/{command}"), body);
        assert_eq!((done.status, done.json()), (200, Value::Null), "{command}");
    }
    let last = post(at, "/api/v1/commands/user.remove", json!({ "name": "bob" }));
    assert_eq!(
        (last.status, last.json()["reason"].clone()),
        (409, json!("last-administrator"))
    );
    let users = get(at, "/api/v1/queries/user.list");
    assert_eq!(
        (users.status, users.json()),
        (
            200,
            json!({ "users": [{ "name": "bob", "role": "administrator", "own-profiles": [], "permitted-profiles": [] }] })
        )
    );
}

#[test]
fn the_server_serves_every_operation_of_the_api() {
    // The list in `jukelet-api` is what the published documents are generated from. An operation that is in the
    // list and not served, or served under the other method, would make the documents promise what the node
    // does not do.
    let server = serve();
    let at = server.address();
    for (name, kind) in jukelet_api::document::names() {
        let (command, query) = (
            format!("/api/v1/commands/{name}"),
            format!("/api/v1/queries/{name}"),
        );
        let (served, other) = match kind {
            jukelet_api::Kind::Command => (post(at, &command, json!({})), get(at, &query)),
            jukelet_api::Kind::Query => (get(at, &query), post(at, &command, json!({}))),
        };
        // Without its fields an operation answers "malformed", or succeeds if it has none; it is never unknown.
        let reason = served.json()["reason"].as_str().map(str::to_owned);
        assert_ne!(
            reason.as_deref(),
            Some("no-such-operation"),
            "{name} is in the API and not served"
        );
        // This node was started without the household's documents, which is what the operations on them answer.
        let no_place = served.status == 503 && reason.as_deref() == Some("no-configuration-files");
        assert!(
            matches!(served.status, 200 | 400) || no_place,
            "{name}: {}",
            served.status
        );
        assert_eq!(
            other.json()["reason"],
            "no-such-operation",
            "{name} is served as the wrong kind"
        );
    }
}

#[test]
fn a_program_can_carry_its_pages_inside_itself() {
    static FILES: &[(&str, &[u8])] = &[
        ("index.html", b"<!doctype html><title>Embedded</title>"),
        ("assets/index-B9HDbf03.js", b"console.log('embedded')"),
    ];
    let server = Server::start_with_pages(
        "127.0.0.1:0".parse().unwrap(),
        Pages::Embedded(FILES),
        |_| {
            let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
                .expect("the household is valid");
            let node = Node::start(&config, &Simulators::default(), None)?;
            Ok((node, Box::new(|_: &mut Node| {}) as Tick))
        },
    )
    .expect("the server starts");
    let at = server.address();

    // The same answers as from a folder: the page with its policy, asked for again every time, and the files
    // the build named after their content, kept for ever.
    let page = get(at, "/");
    assert_eq!(
        (page.status, page.body.as_slice()),
        (200, &b"<!doctype html><title>Embedded</title>"[..])
    );
    assert!(
        page.head.contains("cache-control: no-cache"),
        "{}",
        page.head
    );
    assert!(
        page.head
            .contains("content-security-policy: default-src 'self'"),
        "{}",
        page.head
    );
    let script = get(at, "/assets/index-B9HDbf03.js");
    assert_eq!(
        (script.status, script.body.as_slice()),
        (200, &b"console.log('embedded')"[..])
    );
    assert!(
        script.head.contains("content-type: text/javascript"),
        "{}",
        script.head
    );
    assert!(script.head.contains("immutable"), "{}", script.head);

    for path in [
        "/assets/missing.js",
        "/../index.html",
        "/assets",
        "/index.htm",
    ] {
        assert_eq!(get(at, path).status, 404, "{path}");
    }
}

/// `screen.users` over HTTP: a screen of the library, one it does not have, and none (D31).
#[test]
fn the_users_of_a_screen_are_asked_for_over_http() {
    let server = serve();
    let at = server.address();
    let users = get(at, "/api/v1/queries/screen.users?screen=stories");
    assert_eq!(users.status, 200);
    assert_eq!(
        users.json(),
        json!({ "screen": "stories", "profiles": ["family"] })
    );
    let unknown = get(at, "/api/v1/queries/screen.users?screen=jazz");
    assert_eq!(
        (unknown.status, unknown.json()["reason"].as_str()),
        (400, Some("no-such-screen"))
    );
    let none = get(at, "/api/v1/queries/screen.users");
    assert_eq!(
        (none.status, none.json()["reason"].as_str()),
        (400, Some("malformed"))
    );
}

/// `station.blocked` over HTTP: with and without `after`, and a malformed one (S-09, D31).
#[test]
fn the_blocked_interactions_are_asked_for_over_http() {
    let expect = |reply: Reply, status: u16, kind: &str, reason: &str| {
        let answer = reply.json();
        assert_eq!(
            (
                reply.status,
                answer["kind"].as_str(),
                answer["reason"].as_str()
            ),
            (status, Some(kind), Some(reason))
        );
    };
    let server = serve();
    let at = server.address();
    let blocked = get(at, "/api/v1/queries/station.blocked?station=demo");
    assert_eq!(blocked.status, 200);
    assert_eq!(blocked.json(), json!({ "station": "demo", "blocked": [] }));
    let after = get(at, "/api/v1/queries/station.blocked?station=demo&after=3");
    assert_eq!(after.status, 200);
    assert_eq!(after.json()["blocked"], json!([]));
    expect(
        get(
            at,
            "/api/v1/queries/station.blocked?station=demo&after=soon",
        ),
        400,
        "validation",
        "malformed",
    );
    expect(
        get(at, "/api/v1/queries/station.blocked?station=elsewhere"),
        400,
        "validation",
        "no-such-station",
    );
}

/// What the node logs as it stops reaches the program's tick, which prints the node's log: a mark kept to send is
/// given up at the stop, and the line comes out after the server stopped.
#[test]
fn what_the_stop_logs_reaches_the_tick() {
    let document = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts: { home: {} }
    permissions: [favourites]
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family:
    name: Rodzina
    home: music
    behaviours: { core.favourite.to-account: true }
screens:
  music:
    name: Music
    placements:
      song: { order: 10, item: { source: streaming, path: songs/1 } }
"#;
    let printed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let lines = printed.clone();
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let config = jukelet_host::config::parse(document, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        plugins.accounts.sign_in("home");
        let mut node = Node::start(&config, &plugins, None)?;
        // A mark the source asks to wait for is kept to send.
        plugins.throttle.wait(3600);
        node.set_favourite(
            &Caller::local(),
            &jukelet_api::favourite::SetFavourite {
                profile: "family".parse().unwrap(),
                item: jukelet_domain::id::ItemId::derive(
                    &"simulated-source".parse().unwrap(),
                    "songs/1",
                ),
                favourite: true,
            },
        )
        .expect("the favourite is set");
        // The program's tick prints the node's log; this one keeps it.
        Ok((
            node,
            Box::new(move |node: &mut Node| {
                lines.lock().unwrap().extend(node.take_log());
            }) as Tick,
        ))
    })
    .expect("the server starts");
    server.stop();
    let printed = printed.lock().unwrap().join("\n");
    assert!(
        printed.contains(
            "'songs/1' was not marked as a favourite at the account 'home' of 'family': the node stopped; it \
             stays a favourite on the node only"
        ),
        "{printed}"
    );
}
