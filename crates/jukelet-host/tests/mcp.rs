//! MCP over Streamable HTTP at `/mcp` (F-MCP-6, NF-SEC-8; ADR 0007, ADR 0023), as an assistant on the local network
//! meets it: a node over the simulators, a real token made with `token.make`, and requests on the wire.

mod common;

use common::*;
use jukelet_host::node::Node;
use jukelet_host::server::{Listen, Server, Tick};
use jukelet_host::users::Users;
use serde_json::{Value, json};
use std::net::SocketAddr;

const MODERN: &str = "2026-07-28";

/// The household's node, whose users are ada, an administrator, and bob, a guest; programs of this machine that do not
/// sign in are its local caller, as `jukeletd run` takes them.
fn serve() -> Server {
    serve_document(HOUSEHOLD)
}

/// [`serve`], of the household's document `document`.
fn serve_document(document: &'static str) -> Server {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", jukelet_host::caller::Role::Guest, "made-up password")
        .unwrap();
    Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let config = jukelet_host::config::parse(document, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// The headers of a command of the session that `name` signs in to.
fn signed_in(at: SocketAddr, name: &str) -> Vec<String> {
    let body = json!({ "name": name, "password": "made-up password" }).to_string();
    let reply = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json"],
        &body,
    );
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let cookie = (reply.head.lines())
        .find_map(|line| line.strip_prefix("set-cookie: jukelet-session="))
        .and_then(|line| line.split(';').next())
        .unwrap()
        .to_owned();
    let anti_forgery = reply.json()["anti-forgery"].as_str().unwrap().to_owned();
    vec![
        format!("Cookie: jukelet-session={cookie}"),
        format!("jukelet-anti-forgery: {anti_forgery}"),
        format!("Origin: http://{at}"),
        "Content-Type: application/json".into(),
    ]
}

/// The secret of a token that `person` makes signed in, with `scopes`.
fn token(at: SocketAddr, person: &str, scopes: Value) -> String {
    token_named(at, person, "assistant", scopes)
}

/// [`token`], named `name`: a user's tokens have names of their own.
fn token_named(at: SocketAddr, person: &str, name: &str, scopes: Value) -> String {
    let session = signed_in(at, person);
    let headers: Vec<&str> = session.iter().map(String::as_str).collect();
    let body = json!({ "name": name, "scopes": scopes }).to_string();
    let made = request(at, "POST", "/api/v1/commands/token.make", &headers, &body);
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    made.json()["secret"].as_str().unwrap().to_owned()
}

/// A request of 2026-07-28, with its revision and the client's capabilities in `_meta`.
fn modern(id: u64, method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "made-up-client", "version": "1.0.0" },
    });
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// The headers a client of 2026-07-28 sends with `message`, with the token's secret.
fn mirrored(secret: &str, message: &Value) -> Vec<String> {
    let mut headers = vec![
        format!("Authorization: Bearer {secret}"),
        format!("MCP-Protocol-Version: {MODERN}"),
        format!("Mcp-Method: {}", message["method"].as_str().unwrap()),
    ];
    let name = (message["params"]["name"].as_str()).or(message["params"]["uri"].as_str());
    if let Some(name) = name {
        headers.push(format!("Mcp-Name: {name}"));
    }
    headers
}

/// `POST /mcp` with `body` and `headers`, as JSON that takes JSON or an event stream back.
fn post_raw(at: SocketAddr, headers: &[String], body: &str) -> Reply {
    let mut all: Vec<&str> = vec![
        "Content-Type: application/json",
        "Accept: application/json, text/event-stream",
    ];
    all.extend(headers.iter().map(String::as_str));
    request(at, "POST", "/mcp", &all, body)
}

fn send(at: SocketAddr, headers: &[String], message: &Value) -> Reply {
    post_raw(at, headers, &message.to_string())
}

/// A request of 2026-07-28 with the headers that mirror it.
fn call(at: SocketAddr, secret: &str, message: Value) -> Reply {
    send(at, &mirrored(secret, &message), &message)
}

fn tool_names(listed: &Value) -> Vec<String> {
    (listed["result"]["tools"].as_array().unwrap().iter())
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

/// A token of `read` and `control` is offered what it may call, reads, presses a key and stops what plays, each call
/// asked of the node as the API's route asks it, and counted for the token in the audit trail.
#[test]
fn a_token_lists_and_calls_the_tools_it_may_over_http() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control"]));

    let discovered = call(at, &secret, modern(1, "server/discover", json!({})));
    assert_eq!(discovered.status, 200);
    assert!(discovered.head.contains("content-type: application/json"));
    assert!(!discovered.head.contains("mcp-session-id"));
    assert_eq!(
        discovered.json()["result"]["supportedVersions"],
        json!([MODERN])
    );

    let listed = call(at, &secret, modern(2, "tools/list", json!({}))).json();
    let names = tool_names(&listed);
    for offered in [
        "node_overview",
        "surface_screen",
        "surface_press",
        "playback_stop",
    ] {
        assert!(names.contains(&offered.to_owned()), "{offered}: {names:?}");
    }
    // What the catalogue refuses, and what a token of these scopes may not call, is not listed.
    for unoffered in ["config_change", "audit_log", "account_notices"] {
        assert!(
            !names.contains(&unoffered.to_owned()),
            "{unoffered}: {names:?}"
        );
    }
    assert_eq!(listed["result"]["cacheScope"], "private");

    let overview = call(
        at,
        &secret,
        modern(3, "tools/call", json!({ "name": "node_overview" })),
    )
    .json();
    assert_eq!(overview["result"]["isError"], false, "{overview}");
    let given: Value =
        serde_json::from_str(overview["result"]["content"][1]["text"].as_str().unwrap()).unwrap();
    let surface = given["surfaces"][0].as_str().unwrap().to_owned();

    let press = json!({ "name": "surface_press", "arguments": { "surface": surface, "key": 0 } });
    let pressed = call(at, &secret, modern(4, "tools/call", press)).json();
    assert_eq!(pressed["result"]["isError"], false, "{pressed}");
    assert_eq!(pressed["result"]["content"][0]["text"], "done");
    let playing =
        json!({ "name": "playback_now-playing", "arguments": { "output": "browser/tab" } });
    let playing = call(at, &secret, modern(5, "tools/call", playing)).json();
    assert_eq!(playing["result"]["isError"], false, "{playing}");
    let stop = json!({ "name": "playback_stop", "arguments": { "output": "browser/tab" } });
    let stopped = call(at, &secret, modern(6, "tools/call", stop)).json();
    assert_eq!(stopped["result"]["isError"], false, "{stopped}");

    let read = call(
        at,
        &secret,
        modern(
            7,
            "resources/read",
            json!({ "uri": "jukelet://queries/node.overview" }),
        ),
    )
    .json();
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.contains(&surface), "{text}");

    // The node's refusal of a call is the tool's error, in the API's words.
    let unknown = json!({ "name": "playback_stop", "arguments": { "output": "nowhere/none" } });
    let refused = call(at, &secret, modern(8, "tools/call", unknown)).json();
    assert_eq!(refused["result"]["isError"], true, "{refused}");

    // F-MCP-7: a tool that a person confirms first is listed with its marks, and its call waits for a person: the
    // answer is no error, says so plainly with the identifier, and nothing is done until a person approves it.
    let tools = listed["result"]["tools"].as_array().unwrap();
    let stop_mode = (tools.iter())
        .find(|tool| tool["name"] == "station_stop-mode")
        .unwrap();
    assert!(
        (stop_mode["description"].as_str().unwrap()).contains("A person confirms it first"),
        "{stop_mode}"
    );
    assert_eq!(stop_mode["annotations"]["readOnlyHint"], false);
    assert_eq!(stop_mode["annotations"]["destructiveHint"], false);
    let reset = (tools.iter()).find(|tool| tool["name"] == "counters_reset");
    assert!(
        reset.is_none(),
        "a token without administration is not offered it"
    );
    let ending = json!({ "name": "station_stop-mode", "arguments": { "station": "demo" } });
    let waits = call(at, &secret, modern(9, "tools/call", ending)).json();
    assert_eq!(waits["result"]["isError"], false, "{waits}");
    let said = waits["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        said.starts_with("Not done yet: this waits for a person"),
        "{said}"
    );
    assert!(
        said.contains("WebUI") && said.contains("confirmation_list"),
        "{said}"
    );
    let id = said.rsplit('"').nth(1).unwrap().to_owned();
    let session = signed_in(at, "ada");
    let headers: Vec<&str> = session.iter().map(String::as_str).collect();
    let pending = request(
        at,
        "GET",
        &format!("/api/v1/queries/confirmation.list?id={id}"),
        &headers,
        "",
    )
    .json();
    assert_eq!(pending["confirmations"][0]["state"], "pending", "{pending}");
    assert_eq!(
        pending["confirmations"][0]["operation"],
        "station.stop-mode"
    );

    // The trail has the press and the stops, by the token.
    let trail = request(at, "GET", "/api/v1/queries/audit.log", &headers, "").json();
    let used: Vec<(String, String)> = (trail["entries"].as_array().unwrap().iter())
        .filter(|entry| entry["what"]["kind"] == json!("token-used"))
        .map(|entry| {
            (
                entry["what"]["operation"].as_str().unwrap().to_owned(),
                entry["who"]["token"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        used.contains(&("surface.press".into(), "assistant".into()))
            && used.contains(&("playback.stop".into(), "assistant".into())),
        "{used:?}"
    );
}

/// A token of `read` alone is offered no command; a call of one is refused before the node is asked.
#[test]
fn a_token_of_read_alone_is_offered_no_command() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let listed = call(at, &secret, modern(1, "tools/list", json!({}))).json();
    let names = tool_names(&listed);
    assert!(names.contains(&"node_overview".to_owned()), "{names:?}");
    assert!(!names.contains(&"surface_press".to_owned()), "{names:?}");
    let press = json!({ "name": "surface_press", "arguments": { "surface": "made-up", "key": 0 } });
    let refused = call(at, &secret, modern(2, "tools/call", press));
    assert_eq!(refused.status, 200);
    let refused = refused.json();
    assert_eq!(refused["error"]["code"], -32602);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Tool not offered: surface_press: the token"),
        "{refused}"
    );
    // A guest's token of every scope gives no more than the guest may.
    let guest = token(at, "bob", json!(["read", "control", "administration"]));
    let listed = call(at, &guest, modern(3, "tools/list", json!({}))).json();
    let names = tool_names(&listed);
    assert!(
        names.contains(&"node_overview".to_owned()) && !names.contains(&"surface_press".to_owned())
    );
}

/// The node serves MCP to a token alone: not to a program of its own machine, which it takes for its local caller,
/// not to a signed-in browser, and not to a secret that is no token's.
#[test]
fn a_request_without_a_valid_token_is_refused() {
    let server = serve();
    let at = server.address();
    let message = modern(1, "tools/list", json!({}));
    let mut headers = mirrored("unused", &message);
    headers.remove(0);
    // The API takes this machine for its local caller; MCP does not.
    assert_eq!(
        request(at, "GET", "/api/v1/queries/node.overview", &[], "").status,
        200
    );
    let local = send(at, &headers, &message);
    assert_eq!(
        local.status,
        401,
        "{}",
        String::from_utf8_lossy(&local.body)
    );
    assert!(
        local.head.contains("www-authenticate: bearer"),
        "{}",
        local.head
    );
    assert_eq!(local.json()["reason"], "token-needed");

    let unknown = "jukelet-0000000000000000000000000000000000000000000000000000000000000000";
    let refused = send(at, &mirrored(unknown, &message), &message);
    assert_eq!(refused.status, 401);
    assert_eq!(refused.json()["reason"], "token-not-valid");

    let mut session = signed_in(at, "ada");
    session.retain(|header| !header.starts_with("Content-Type"));
    session.extend(headers);
    let browser = send(at, &session, &message);
    assert_eq!(
        browser.status,
        401,
        "{}",
        String::from_utf8_lossy(&browser.body)
    );

    // A revoked token is refused at once.
    let secret = token(at, "ada", json!(["read"]));
    assert_eq!(call(at, &secret, message.clone()).status, 200);
    let ada = signed_in(at, "ada");
    let headers: Vec<&str> = ada.iter().map(String::as_str).collect();
    let body = json!({ "name": "assistant" }).to_string();
    let revoked = request(at, "POST", "/api/v1/commands/token.revoke", &headers, &body);
    assert_eq!(revoked.status, 200);
    assert_eq!(call(at, &secret, message).status, 401);
}

/// DNS rebinding and pages of other sites: an `Origin` that is not the node's own page, and a `Host` that is not a
/// name of the local network at the node's port, are refused with 403, the token notwithstanding.
#[test]
fn a_foreign_origin_or_host_is_refused() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let message = modern(1, "tools/list", json!({}));
    let with = |extra: &str| {
        let mut headers = mirrored(&secret, &message);
        headers.push(extra.to_owned());
        send(at, &headers, &message)
    };
    let foreign = with("Origin: http://made-up.example");
    assert_eq!(foreign.status, 403);
    assert_eq!(foreign.json()["reason"], "foreign-origin");
    let rebound = with(&format!("Host: made-up.example:{}", at.port()));
    assert_eq!(rebound.status, 403);
    assert_eq!(rebound.json()["reason"], "foreign-origin");
    let other_port = with("Host: 192.168.0.10:1");
    assert_eq!(other_port.status, 403);
    // The node's own page is its own origin.
    assert_eq!(with(&format!("Origin: http://{at}")).status, 200);
}

/// The headers of a request of 2026-07-28 mirror its body; one that is missing or says otherwise is refused with 400
/// and `HeaderMismatch`, and the node is not asked.
#[test]
fn the_headers_of_a_modern_request_mirror_its_body() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let message = modern(1, "tools/call", json!({ "name": "node_overview" }));
    let mismatch = |headers: Vec<String>| {
        let reply = send(at, &headers, &message);
        assert_eq!(reply.status, 400, "{headers:?}");
        let error = reply.json();
        assert_eq!(error["id"], 1);
        assert_eq!(error["error"]["code"], -32020, "{error}");
    };
    let headers = mirrored(&secret, &message);
    for left_out in 1..headers.len() {
        let mut fewer = headers.clone();
        fewer.remove(left_out);
        mismatch(fewer);
    }
    let other = |at: usize, value: &str| {
        let mut changed = headers.clone();
        changed[at] = value.to_owned();
        changed
    };
    mismatch(other(1, "MCP-Protocol-Version: 2025-11-25"));
    mismatch(other(2, "Mcp-Method: tools/list"));
    mismatch(other(3, "Mcp-Name: surface_press"));
    // A name may come in Base64, as a client writes one that is not plain ASCII.
    let encoded = send(
        at,
        &other(3, "Mcp-Name: =?base64?bm9kZV9vdmVydmlldw==?="),
        &message,
    );
    assert_eq!(
        encoded.status,
        200,
        "{}",
        String::from_utf8_lossy(&encoded.body)
    );
    assert_eq!(encoded.json()["result"]["isError"], false);

    // A revision the node does not speak, named in both, is refused with those it does.
    let mut old = modern(2, "tools/list", json!({}));
    old["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("1900-01-01");
    let mut headers = mirrored(&secret, &old);
    headers[1] = "MCP-Protocol-Version: 1900-01-01".into();
    let unsupported = send(at, &headers, &old);
    assert_eq!(unsupported.status, 400);
    assert_eq!(unsupported.json()["error"]["code"], -32022);
    assert_eq!(
        unsupported.json()["error"]["data"]["supported"],
        json!([MODERN, "2025-11-25", "2025-06-18"])
    );
    // A method the node does not have is 404 with JSON-RPC's own error, so a client knows it reached MCP.
    let missing = call(at, &secret, modern(3, "prompts/list", json!({})));
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json()["error"]["code"], -32601);
}

/// A client of the revisions with `initialize` opens without a session, and names the revision it agreed to in its
/// header with every request after it; one that does not is refused.
#[test]
fn a_legacy_client_initialises_and_names_its_revision_in_each_request() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control"]));
    let bearer = vec![format!("Authorization: Bearer {secret}")];
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": { "name": "made-up-client", "version": "1.0.0" },
        },
    });
    let opened = send(at, &bearer, &initialize);
    assert_eq!(opened.status, 200);
    assert!(!opened.head.contains("mcp-session-id"), "{}", opened.head);
    assert_eq!(opened.json()["result"]["protocolVersion"], "2025-06-18");
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let mut agreed = bearer.clone();
    agreed.push("MCP-Protocol-Version: 2025-06-18".into());
    let taken = send(at, &agreed, &initialized);
    assert_eq!(taken.status, 202);
    assert!(taken.body.is_empty());

    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let listed = send(at, &agreed, &list).json();
    assert!(tool_names(&listed).contains(&"surface_press".to_owned()));
    assert!(listed["result"].get("resultType").is_none());
    let overview = json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "node_overview" },
    });
    let called = send(at, &agreed, &overview).json();
    assert_eq!(called["result"]["isError"], false, "{called}");
    // A session that a client sends is ignored: none is made or kept.
    let mut with_session = agreed.clone();
    with_session.push("Mcp-Session-Id: made-up-session".into());
    let answered = send(at, &with_session, &list);
    assert_eq!(answered.status, 200);
    assert!(!answered.head.contains("mcp-session-id"));

    // Without the header the request is taken for 2025-03-26, which is not spoken.
    let headerless = send(at, &bearer, &list);
    assert_eq!(headerless.status, 400);
    let error = headerless.json();
    assert_eq!(error["error"]["code"], -32022);
    assert_eq!(error["error"]["data"]["requested"], "2025-03-26");
    // The header of 2026-07-28 with a body of the earlier revisions says two things.
    let mut modern_header = bearer.clone();
    modern_header.push(format!("MCP-Protocol-Version: {MODERN}"));
    let mixed = send(at, &modern_header, &list);
    assert_eq!(mixed.status, 400);
    assert_eq!(mixed.json()["error"]["code"], -32020);
    // A client that sends the header with `initialize` too, naming the revision it would speak, is answered with the
    // newest spoken here, as over standard input, whatever the header says.
    for (asked, header) in [
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("2025-03-26", MODERN),
        ("2025-06-18", "2025-06-18"),
    ] {
        let mut opening = initialize.clone();
        opening["params"]["protocolVersion"] = json!(asked);
        let mut headers = bearer.clone();
        headers.push(format!("MCP-Protocol-Version: {header}"));
        let opened = send(at, &headers, &opening);
        assert_eq!(
            opened.status,
            200,
            "{asked}, {header}: {}",
            String::from_utf8_lossy(&opened.body)
        );
        let agreed = match asked {
            "2025-06-18" => "2025-06-18",
            _ => "2025-11-25",
        };
        assert_eq!(
            opened.json()["result"]["protocolVersion"],
            agreed,
            "{asked}, {header}"
        );
    }
    // A ping may come before `initialize`, without the header.
    let ping = json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" });
    assert_eq!(send(at, &bearer, &ping).json()["result"], json!({}));
}

/// No stream is opened and no session ended: `GET` and `DELETE` are 405.
#[test]
fn no_stream_is_opened_and_no_session_is_ended() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let bearer = format!("Authorization: Bearer {secret}");
    for method in ["GET", "DELETE"] {
        let reply = request(
            at,
            method,
            "/mcp",
            &[
                &bearer,
                "Accept: text/event-stream",
                "Mcp-Session-Id: made-up-session",
            ],
            "",
        );
        assert_eq!(reply.status, 405, "{method}");
        assert!(reply.head.contains("allow: post"), "{}", reply.head);
    }
}

/// What is not one JSON-RPC message of at most a mebibyte, in JSON, for a client that takes JSON, is refused.
#[test]
fn a_malformed_or_oversized_message_is_refused() {
    let server = serve();
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let bearer = vec![
        format!("Authorization: Bearer {secret}"),
        format!("MCP-Protocol-Version: {MODERN}"),
        "Mcp-Method: tools/list".to_owned(),
    ];
    let padding = "x".repeat((1 << 20) + 1);
    let mut large = modern(1, "tools/list", json!({}));
    large["params"]["padding"] = json!(padding);
    let oversized = send(at, &bearer, &large);
    assert_eq!(oversized.status, 413);
    assert_eq!(oversized.json()["error"]["code"], -32600);

    let unreadable = post_raw(at, &bearer, "{not json");
    assert_eq!(unreadable.status, 400);
    assert_eq!(unreadable.json()["error"]["code"], -32700);
    assert_eq!(unreadable.json()["id"], Value::Null);
    let batch = post_raw(at, &bearer, "[]");
    assert_eq!(batch.status, 400);
    assert_eq!(batch.json()["error"]["code"], -32600);

    let headers: Vec<&str> = vec![&bearer[0], "Content-Type: text/plain"];
    let plain = request(
        at,
        "POST",
        "/mcp",
        &headers,
        &modern(2, "ping", json!({})).to_string(),
    );
    assert_eq!(plain.status, 415);
    let headers: Vec<&str> = vec![
        &bearer[0],
        "Content-Type: application/json",
        "Accept: text/event-stream",
    ];
    let streams = request(
        at,
        "POST",
        "/mcp",
        &headers,
        &modern(3, "ping", json!({})).to_string(),
    );
    assert_eq!(streams.status, 406);
}

/// A key of playback is not pressed over HTTP either on an output that plays a private profile's session, also once
/// the station listens as a profile it offers: the node is not asked, and what plays goes on.
#[test]
fn no_key_of_playback_acts_on_a_private_profile_s_session_over_http() {
    let document = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        1,
    );
    let server = serve_document(Box::leak(document.into_boxed_str()));
    let at = server.address();
    // The machine's own programs, which sign in to nothing, may make a private profile active.
    let headers = ["Content-Type: application/json"];
    let command = |name: &str, body: Value| {
        let reply = request(
            at,
            "POST",
            &format!("/api/v1/commands/{name}"),
            &headers,
            &body.to_string(),
        );
        assert_eq!(
            reply.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&reply.body)
        );
    };
    // Dad listens and plays the radio, and the station goes back to the family; Dad's session plays on.
    command(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "dad" }),
    );
    command("surface.press", json!({ "surface": "deck", "key": 1 }));
    command(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );
    let owner = || {
        let reply = request(
            at,
            "GET",
            "/api/v1/queries/playback.now-playing?output=browser/tab",
            &headers,
            "",
        );
        reply.json()["now"]["owner"].clone()
    };
    assert_eq!(owner(), json!("dad"));

    let secret = token(at, "ada", json!(["read", "control"]));
    let pause = json!({ "name": "playback_pause", "arguments": { "output": "browser/tab" } });
    let paused = call(at, &secret, modern(1, "tools/call", pause)).json();
    assert_eq!(paused["result"]["isError"], true, "{paused}");
    let said = paused["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(said.contains("session of a private profile"), "{paused}");
    // The node was not asked: the trail has no pause by the token.
    let session = signed_in(at, "ada");
    let signed: Vec<&str> = session.iter().map(String::as_str).collect();
    let trail = request(at, "GET", "/api/v1/queries/audit.log", &signed, "").json();
    let paused_by_token = (trail["entries"].as_array().unwrap().iter())
        .any(|entry| entry["what"]["operation"] == json!("playback.pause"));
    assert!(!paused_by_token, "{trail}");
    assert_eq!(owner(), json!("dad"));
}

/// A token of `control` alone may act as no profile but its user's own private ones (ADR 0023): its key of playback on
/// the family's session is not withheld by the bridge but refused by the node, which judges for whom the call acts, and
/// what plays goes on.
#[test]
fn a_token_of_control_alone_is_refused_a_key_of_playback_by_the_node() {
    let server = serve();
    let at = server.address();
    let headers = ["Content-Type: application/json"];
    let reply = request(
        at,
        "POST",
        "/api/v1/commands/surface.press",
        &headers,
        &json!({ "surface": "deck", "key": 1 }).to_string(),
    );
    assert_eq!(reply.status, 200);
    let state = || {
        let reply = request(
            at,
            "GET",
            "/api/v1/queries/playback.now-playing?output=browser/tab",
            &headers,
            "",
        );
        reply.json()["now"]["state"].clone()
    };
    let playing = state();
    let secret = token(at, "ada", json!(["control"]));
    let pause = json!({ "name": "playback_pause", "arguments": { "output": "browser/tab" } });
    let paused = call(at, &secret, modern(1, "tools/call", pause)).json();
    assert_eq!(paused["result"]["isError"], true, "{paused}");
    let said = paused["result"]["content"][1]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(said.contains("token-cannot-act"), "{paused}");
    assert_eq!(state(), playing);
}

/// A going on is not asked over HTTP either where the output let go of a private profile's session while it held it
/// paused: nothing plays there, but the going on would play the session again for its owner.
#[test]
fn no_going_on_brings_back_a_private_session_the_output_let_go_of_over_http() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let document = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        1,
    );
    let document: &'static str = Box::leak(document.into_boxed_str());
    // The output plays on with every tick of the node, and lets go of what it holds once the test says.
    let let_go = Arc::new(AtomicBool::new(false));
    let letting = let_go.clone();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let server = Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let config = jukelet_host::config::parse(document, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        let mut node = Node::start(&config, &plugins, None)?;
        node.use_users(users);
        let tick = move |_: &mut Node| {
            let output = plugins.output.borrow().clone().unwrap();
            output.borrow_mut().tick();
            if letting.swap(false, Ordering::SeqCst) {
                output.borrow_mut().finish("tab").unwrap();
            }
        };
        Ok((node, Box::new(tick) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    let headers = ["Content-Type: application/json"];
    let command = |name: &str, body: Value| {
        let reply = request(
            at,
            "POST",
            &format!("/api/v1/commands/{name}"),
            &headers,
            &body.to_string(),
        );
        assert_eq!(
            reply.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&reply.body)
        );
    };
    let playing = || {
        request(
            at,
            "GET",
            "/api/v1/queries/playback.now-playing?output=browser/tab",
            &headers,
            "",
        )
        .json()
    };
    let until = |what: &dyn Fn(&Value) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let now = playing();
            if what(&now) {
                return now;
            }
            assert!(std::time::Instant::now() < deadline, "{now}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // Dad plays the radio and pauses it, the output lets go of it, and the station goes back to the family.
    command(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "dad" }),
    );
    command("surface.press", json!({ "surface": "deck", "key": 1 }));
    until(&|now| now["now"]["state"] == "playing");
    command("playback.pause", json!({ "output": "browser/tab" }));
    until(&|now| now["now"]["state"] == "paused");
    let_go.store(true, Ordering::SeqCst);
    let left = until(&|now| now["now"].is_null());
    assert_eq!(left["left-owner"], "dad", "{left}");
    command(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );

    let secret = token(at, "ada", json!(["read", "control"]));
    let resume = json!({ "name": "playback_resume", "arguments": { "output": "browser/tab" } });
    let resumed = call(at, &secret, modern(1, "tools/call", resume)).json();
    assert_eq!(resumed["result"]["isError"], true, "{resumed}");
    let said = resumed["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(said.contains("session of a private profile"), "{resumed}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(playing()["now"].is_null(), "nothing plays again");
}

/// The household's node as [`serve_document`] makes it, with its documents in a folder of its own, which the API
/// reads and changes (ADR 0044), so that `config.get` answers.
fn serve_files(name: &str, document: String) -> Server {
    serve_documents(name, &[("home.yaml", document)])
}

/// A node over HTTP with the household's documents, each by its file's name, in a folder of its own.
fn serve_documents(name: &str, documents: &[(&str, String)]) -> Server {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("mcp")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (file, document) in documents {
        std::fs::write(folder.join(file), document).unwrap();
    }
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", jukelet_host::caller::Role::Guest, "made-up password")
        .unwrap();
    Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = jukelet_host::config::Layers::read(&folder).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        node.use_users(users);
        let mut editor = jukelet_host::config::editor::Editor::new(&folder);
        editor.start(true).map_err(|error| vec![error.message])?;
        node.set_configuration(Box::new(Kept { editor, plugins }));
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// The household with Dad's private profile, which a rule names, and a request whose header grants access.
fn household_with_dad() -> String {
    let mut document = HOUSEHOLD.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        1,
    );
    document.push_str(
        r#"http-requests:
  lights-off:
    method: POST
    url: "https://hub.example/api/webhook/lights?token=made-up-0123456789"
    headers:
      Authorization: "Bearer made-up-0123456789"
rules:
  quiet-evenings:
    scope: { profile: dad }
    then:
      - restrict: { play: deny, items: [ { source: catalogue, path: sam/1 } ] }
"#,
    );
    document
}

fn resource_uris(listed: &Value) -> Vec<String> {
    (listed["result"]["resources"]
        .as_array()
        .unwrap_or_else(|| panic!("{listed}"))
        .iter())
    .map(|resource| resource["uri"].as_str().unwrap().to_owned())
    .collect()
}

/// F-MCP-4 over HTTP: the configuration is a resource for a token that may edit it, which the node shows the screens
/// alone, as a token changes only those without a person's confirmation, and no part of Dad's private profile or of
/// what grants access; the section of the profiles is not listed to a token, and the node refuses it. A token of `read`
/// and a guest's token are not offered the configuration and are refused a read as of a resource not there. The schema
/// is a resource for every token.
#[test]
fn the_configuration_is_a_resource_over_http() {
    let server = serve_files("configuration", household_with_dad());
    let at = server.address();
    let administrator = token(at, "ada", json!(["read", "control", "administration"]));
    let reader = token_named(at, "ada", "reader", json!(["read"]));
    let guest = token(at, "bob", json!(["read", "control"]));

    let listed = call(at, &administrator, modern(1, "resources/list", json!({}))).json();
    let uris = resource_uris(&listed);
    for uri in [
        "jukelet://queries/config.get",
        "jukelet://queries/config.schema",
    ] {
        assert!(uris.contains(&uri.to_owned()), "{uri}: {uris:?}");
    }
    assert!(
        !uris.iter().any(|uri| uri.contains("section=profiles")),
        "{uris:?}"
    );
    let read = |secret: &str, id: u64, uri: &str| {
        call(
            at,
            secret,
            modern(id, "resources/read", json!({ "uri": uri })),
        )
        .json()
    };
    let answer = read(&administrator, 2, "jukelet://queries/config.get");
    let text = answer["result"]["contents"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("{answer}"));
    assert!(!names(text, "dad") && !names(text, "Dad"), "{text}");
    assert!(!text.contains("made-up-0123456789"), "{text}");
    let given: Value = serde_json::from_str(text).unwrap();
    let sections: Vec<&String> = given["configuration"].as_object().unwrap().keys().collect();
    assert_eq!(sections, ["screens"], "{text}");
    let profiles = read(
        &administrator,
        3,
        "jukelet://queries/config.get?section=profiles",
    );
    assert!(profiles["error"].is_object(), "{profiles}");
    assert!(!names(&profiles.to_string(), "Dad"), "{profiles}");
    let schema = read(&administrator, 4, "jukelet://queries/config.schema");
    assert!(
        schema["result"]["contents"][0]["text"].is_string(),
        "{schema}"
    );

    for (secret, who) in [(&reader, "read"), (&guest, "guest")] {
        let uris = resource_uris(&call(at, secret, modern(5, "resources/list", json!({}))).json());
        assert!(
            !uris.iter().any(|uri| uri.contains("config.get")),
            "{who}: {uris:?}"
        );
        assert!(
            uris.contains(&"jukelet://queries/config.schema".to_owned()),
            "{who}: {uris:?}"
        );
        let refused = read(secret, 6, "jukelet://queries/config.get");
        assert_eq!(refused["error"]["code"], -32602, "{who}: {refused}");
        assert!(!refused.to_string().contains("Rodzina"), "{who}: {refused}");
    }
}

/// F-MCP-4, F-PRF-3 over HTTP with a token, which the node shows the screens alone: a screen that only a profile no
/// station offers has, Grandma's, is listed under the key the household chose, whole or in the section of the screens,
/// and her profile is not named; the node judges the answer for an assistant, as it knows every profile while the
/// token is shown none, and says so. The API asked with the same token, not for an assistant, says nothing of it.
#[test]
fn a_screen_of_a_profile_no_station_offers_is_listed_with_a_token() {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories, screens: [stories] }\n  grandma: { name: Grandma, home: \
             grandma-audiobooks, screens: [grandma-audiobooks] }\n",
            1,
        )
        .replacen(
            "screens:\n",
            "screens:\n  grandma-audiobooks:\n    name: Audiobooks\n    placements:\n      grandma-crime: { order: \
             10, item: { source: catalogue, path: album } }\n",
            1,
        );
    let server = serve_files("configuration-unoffered", household);
    let at = server.address();
    let administrator = token(at, "ada", json!(["read", "control", "administration"]));
    for (id, uri) in [
        (1, "jukelet://queries/config.get"),
        (2, "jukelet://queries/config.get?section=screens"),
    ] {
        let answer = call(
            at,
            &administrator,
            modern(id, "resources/read", json!({ "uri": uri })),
        )
        .json();
        let text = answer["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        assert!(!text.contains("Grandma"), "{uri}: {text}");
        let given: Value = serde_json::from_str(text).unwrap();
        let screens: Vec<&String> = given["configuration"]["screens"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(screens, ["grandma-audiobooks", "stories"], "{uri}: {text}");
        // The node says it judged the documents for an assistant, so the bridge does not judge their paths again.
        assert_eq!(given["judged-for-assistant"], true, "{uri}: {text}");
    }
    let bearer = format!("Authorization: Bearer {administrator}");
    let plain = request(at, "GET", "/api/v1/queries/config.get", &[&bearer], "");
    assert_eq!(plain.status, 200);
    let plain: Value = serde_json::from_slice(&plain.body).unwrap();
    assert!(
        plain["configuration"]["screens"]["grandma-audiobooks"].is_object(),
        "{plain}"
    );
    assert!(plain.get("judged-for-assistant").is_none(), "{plain}");
}

/// The protocol as `jukelet mcp` serves it without a token, asking the node at `at` over HTTP as the machine's local
/// caller, which the node shows everything.
fn local_assistant(at: SocketAddr) -> jukelet_host::mcp::Server {
    use jukelet_host::mcp::{Asked, Problem};
    jukelet_host::mcp::Server::new(Box::new(move |asked: &Asked| {
        let reply = match asked {
            Asked::Query(name, argument) => request(
                at,
                "GET",
                &format!("/api/v1/queries/{name}{argument}"),
                &[],
                "",
            ),
            Asked::Command(name, body) => request(
                at,
                "POST",
                &format!("/api/v1/commands/{name}"),
                &["Content-Type: application/json"],
                &body.to_string(),
            ),
        };
        let body: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
        match reply.status {
            200 => Ok(body),
            status => Err(Problem {
                kind: body["kind"].as_str().map(str::to_owned),
                reason: body["reason"].as_str().map(str::to_owned),
                message: body["message"].as_str().map(str::to_owned),
                said: format!("status {status}"),
            }),
        }
    }))
}

/// F-MCP-4, F-PRF-3: to an assistant on the node's machine, which the node shows the whole configuration, the
/// configuration and its section of profiles are given without Dad's private profile, which a rule names as
/// `private`, and without what grants access.
#[test]
fn the_configuration_reaches_a_local_assistant_without_a_private_profile() {
    let server = serve_files("configuration-local", household_with_dad());
    let at = server.address();
    let mut assistant = local_assistant(at);
    let message = |id: u64, method: &str, params: Value| modern(id, method, params).to_string();
    let listed = assistant
        .answer(&message(1, "resources/list", json!({})))
        .unwrap();
    let uris = resource_uris(&listed);
    assert!(
        uris.contains(&"jukelet://queries/config.get?section=profiles".to_owned()),
        "{uris:?}"
    );
    for (id, uri) in [
        (2, "jukelet://queries/config.get"),
        (3, "jukelet://queries/config.get?section=profiles"),
    ] {
        let answer = assistant
            .answer(&message(id, "resources/read", json!({ "uri": uri })))
            .unwrap();
        let text = answer["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        assert!(!names(text, "dad") && !names(text, "Dad"), "{text}");
        assert!(!text.contains("made-up-0123456789"), "{text}");
        let given: Value = serde_json::from_str(text).unwrap();
        let profiles: Vec<&String> = (given["configuration"]["profiles"].as_object().unwrap())
            .keys()
            .collect();
        assert_eq!(profiles, ["family"], "{text}");
        if id == 2 {
            let configuration = &given["configuration"];
            // Dad's own rule is listed under its key, with his read `private`.
            assert_eq!(
                configuration["rules"]["quiet-evenings"]["scope"]["profile"], "private",
                "{text}"
            );
            assert!(
                (given["withheld"].as_array().unwrap().iter())
                    .any(|path| *path == json!(["rules", "quiet-evenings", "scope", "profile"])),
                "{text}"
            );
            assert_eq!(
                configuration["http-requests"]["lights-off"]["headers"]["Authorization"],
                "[secret]"
            );
            assert!(
                (given["origins"].as_array().unwrap().iter())
                    .all(|origin| origin["path"][1] != "dad"),
                "{text}"
            );
        }
    }
    // A section without the profiles beside it is judged the same way.
    for (id, section) in [(4, "rules"), (5, "stations")] {
        let uri = format!("jukelet://queries/config.get?section={section}");
        let answer = assistant
            .answer(&message(id, "resources/read", json!({ "uri": uri })))
            .unwrap();
        let text = answer["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        assert!(
            !names(text, "dad") && !names(text, "Dad"),
            "{section}: {text}"
        );
        if section == "rules" {
            let given: Value = serde_json::from_str(text).unwrap();
            assert_eq!(
                given["configuration"]["rules"]["quiet-evenings"]["scope"]["profile"], "private",
                "{text}"
            );
        }
    }
}

/// F-MCP-4, F-PRF-3: a screen's and a tile's behaviours for Dad's private profile reach an assistant under `private`,
/// in place of his key, over HTTP with a token, which the node judges for an assistant, and through the bridge on the
/// node's machine, which judges the whole configuration the node gives it; where their values are written is said by
/// that path.
#[test]
fn behaviours_of_a_private_profile_reach_an_assistant_without_its_key() {
    let household = household_with_dad()
        .replacen(
            "    name: Stories\n    placements:\n",
            "    name: Stories\n    behaviours:\n      profiles:\n        dad: { core.next: group }\n    placements:\n",
            1,
        )
        .replacen(
            "label: \"Radio\" }",
            "label: \"Radio\", behaviours: { profiles: { dad: { core.next: group }, family: { core.next: group } } } }",
            1,
        );
    let server = serve_files("configuration-behaviours", household);
    let at = server.address();
    let administrator = token(at, "ada", json!(["read", "control", "administration"]));
    let mut local = local_assistant(at);
    let uri = "jukelet://queries/config.get?section=screens";
    let read = modern(1, "resources/read", json!({ "uri": uri }));
    let answers = [
        call(at, &administrator, read.clone()).json(),
        local.answer(&read.to_string()).unwrap(),
    ];
    for answer in answers {
        let text = answer["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        assert!(!names(text, "dad") && !names(text, "Dad"), "{text}");
        let given: Value = serde_json::from_str(text).unwrap();
        let stories = &given["configuration"]["screens"]["stories"];
        assert_eq!(
            stories["behaviours"]["profiles"],
            json!({ "private": { "core.next": "group" } }),
            "{text}"
        );
        assert_eq!(
            stories["placements"]["radio"]["behaviours"]["profiles"],
            json!({ "private": { "core.next": "group" }, "family": { "core.next": "group" } }),
            "{text}"
        );
        let path = json!([
            "screens",
            "stories",
            "behaviours",
            "profiles",
            "private",
            "core.next"
        ]);
        assert!(
            (given["origins"].as_array().unwrap().iter()).any(|origin| origin["path"] == path),
            "{text}"
        );
    }
}

/// `POST /mcp` of a listen, whose answer is an event stream that stays open: the connection, to be read as it comes.
fn open_listen(at: SocketAddr, secret: &str, message: &Value) -> std::net::TcpStream {
    use std::io::Write;
    let body = message.to_string();
    let mut text = format!(
        "POST /mcp HTTP/1.1\r\nHost: {at}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nContent-Length: {}\r\n",
        body.len()
    );
    for header in mirrored(secret, message) {
        text.push_str(&format!("{header}\r\n"));
    }
    let mut stream = std::net::TcpStream::connect(at).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_millis(200)))
        .unwrap();
    stream
        .write_all(format!("{text}\r\n{body}").as_bytes())
        .unwrap();
    stream
}

/// A token keeps a few listens open at once, each a stream the node holds open and reads for: one more is refused
/// with a JSON-RPC error whose data names the reason, and nothing is streamed for it; another token's listen is not
/// counted with them.
#[test]
fn a_token_keeps_a_few_listens_open_over_http() {
    let server = serve_document(Box::leak(household_with_dad().into_boxed_str()));
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    let listen = |id: u64| {
        modern(
            id,
            "subscriptions/listen",
            json!({ "notifications": { "resourceSubscriptions": [tab] } }),
        )
    };
    let wait = std::time::Duration::from_millis(500);
    let mut open = Vec::new();
    for id in 1..=4 {
        let mut stream = open_listen(at, &secret, &listen(id));
        let (head, messages) = events(&mut stream, wait);
        assert!(head.contains("content-type: text/event-stream"), "{head}");
        assert_eq!(messages.len(), 1, "{head}");
        open.push(stream);
    }
    let mut refused = open_listen(at, &secret, &listen(5));
    let (head, _) = events(&mut refused, wait);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let body: Value = serde_json::from_str(head.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["id"], 5, "{body}");
    assert_eq!(body["error"]["code"], -32001, "{body}");
    assert_eq!(
        body["error"]["data"]["reason"], "too-many-listens",
        "{body}"
    );
    // Another token listens beside them.
    let other = token_named(at, "ada", "another", json!(["read"]));
    let mut stream = open_listen(at, &other, &listen(1));
    let (head, _) = events(&mut stream, wait);
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    drop(open);
}

/// A listen of nothing that may be watched is answered at once, as complete, without a stream, and holds no place among
/// its token's: four listens that watch something are open beside it.
#[test]
fn a_listen_of_nothing_watched_is_answered_at_once() {
    let server = serve_document(Box::leak(household_with_dad().into_boxed_str()));
    let at = server.address();
    let secret = token(at, "ada", json!(["read"]));
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    let listen = |id: u64, uri: &str| {
        modern(
            id,
            "subscriptions/listen",
            json!({ "notifications": { "resourceSubscriptions": [uri] } }),
        )
    };
    let wait = std::time::Duration::from_millis(500);
    let mut idle = Vec::new();
    for (id, uri) in [
        (
            1,
            "jukelet://queries/playback.now-playing?output=nowhere%2Ftab",
        ),
        (2, "jukelet://queries/node.overview"),
    ] {
        let mut stream = open_listen(at, &secret, &listen(id, uri));
        let (head, _) = events(&mut stream, wait);
        assert!(head.contains("content-type: application/json"), "{head}");
        let body: Value = serde_json::from_str(head.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["id"], id, "{body}");
        assert_eq!(body["result"]["resultType"], "complete", "{body}");
        idle.push(stream);
    }
    let mut open = Vec::new();
    for id in 3..=6 {
        let mut stream = open_listen(at, &secret, &listen(id, tab));
        let (head, _) = events(&mut stream, wait);
        assert!(
            head.contains("content-type: text/event-stream"),
            "{id}: {head}"
        );
        open.push(stream);
    }
    drop((idle, open));
}

/// What came on a listen's connection within `wait`: its head, once, and the messages of its events.
fn events(stream: &mut std::net::TcpStream, wait: std::time::Duration) -> (String, Vec<Value>) {
    use std::io::Read;
    let until = std::time::Instant::now() + wait;
    let mut read = Vec::new();
    let mut piece = [0; 4096];
    while std::time::Instant::now() < until {
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => read.extend_from_slice(&piece[..count]),
            Err(_) => {}
        }
    }
    let text = String::from_utf8_lossy(&read).into_owned();
    let messages = (text.lines())
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str(data).ok())
        .collect();
    (text, messages)
}

/// F-MCP-4 over HTTP: `subscriptions/listen` is answered with an event stream, its acknowledgement first, then a notice
/// of each change of what the output plays, by the resource's address alone: Dad's private session too, which a read
/// then gives as `private`. A listen without `text/event-stream` in `Accept` is refused, and so is
/// `resources/subscribe` of the revisions with `initialize`, whose notices went to the stream of `GET`.
#[test]
fn what_plays_is_told_over_http_without_naming_a_private_profile() {
    let server = serve_document(Box::leak(household_with_dad().into_boxed_str()));
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control"]));
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    let listen = modern(
        1,
        "subscriptions/listen",
        json!({ "notifications": { "resourceSubscriptions": [tab, "jukelet://queries/node.overview"] } }),
    );

    // Without an event stream in what it takes, a listen is refused.
    let mut headers = mirrored(&secret, &listen);
    headers.push("Accept: application/json".into());
    let mut all: Vec<&str> = vec!["Content-Type: application/json"];
    all.extend(headers.iter().map(String::as_str));
    let refused = request(at, "POST", "/mcp", &all, &listen.to_string());
    assert_eq!(refused.status, 406);

    let mut stream = open_listen(at, &secret, &listen);
    let (head, messages) = events(&mut stream, std::time::Duration::from_secs(1));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    assert!(head.contains("x-accel-buffering: no"), "{head}");
    assert_eq!(
        messages,
        [json!({
            "jsonrpc": "2.0",
            "method": "notifications/subscriptions/acknowledged",
            "params": {
                "_meta": { "io.modelcontextprotocol/subscriptionId": 1 },
                "notifications": { "resourceSubscriptions": [tab] },
            },
        })]
    );

    let local = |name: &str, body: Value| {
        let reply = request(
            at,
            "POST",
            &format!("/api/v1/commands/{name}"),
            &["Content-Type: application/json"],
            &body.to_string(),
        );
        assert_eq!(
            reply.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&reply.body)
        );
    };
    let told = |stream: &mut std::net::TcpStream| {
        let (_, messages) = events(stream, std::time::Duration::from_secs(2));
        assert!(!messages.is_empty(), "a change is told");
        for message in &messages {
            assert_eq!(
                *message,
                json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/resources/updated",
                    "params": { "_meta": { "io.modelcontextprotocol/subscriptionId": 1 }, "uri": tab },
                })
            );
        }
    };
    // The family plays the radio, and it stops.
    local("surface.press", json!({ "surface": "deck", "key": 1 }));
    told(&mut stream);
    local("playback.stop", json!({ "output": "browser/tab" }));
    told(&mut stream);
    // Dad plays: told the same, and a read says `private`.
    local(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "dad" }),
    );
    local("surface.press", json!({ "surface": "deck", "key": 1 }));
    told(&mut stream);
    let read = call(
        at,
        &secret,
        modern(2, "resources/read", json!({ "uri": tab })),
    )
    .json();
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    let playing: Value = serde_json::from_str(text).unwrap();
    assert_eq!(playing["now"]["owner"], "private", "{text}");
    drop(stream);

    // The revisions with `initialize` subscribe to nothing over HTTP.
    let opened = send(
        at,
        &[format!("Authorization: Bearer {secret}")],
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "c", "version": "1" } } }),
    )
    .json();
    assert_eq!(opened["result"]["capabilities"]["resources"], json!({}));
    let subscribe = send(
        at,
        &[
            format!("Authorization: Bearer {secret}"),
            "MCP-Protocol-Version: 2025-11-25".into(),
        ],
        &json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/subscribe", "params": { "uri": tab } }),
    )
    .json();
    assert_eq!(subscribe["error"]["code"], -32601, "{subscribe}");
}

/// F-MCP-4, F-PRF-3 over HTTP: a listen is told when what a read of an output names changes without its playback, as
/// when the profile whose session plays there stops being one a station offers: a read then says `private`.
#[test]
fn a_listen_is_told_when_the_owner_of_a_session_stops_being_offered() {
    let household = HOUSEHOLD.replacen(
        "    default-profile: family\nprofiles:\n  family: { name: Rodzina, home: stories }\n",
        "    default-profile: family\n    selectable-profiles: [family, mia]\nprofiles:\n  family: { name: Rodzina, \
         home: stories }\n  mia: { name: Mia, home: stories }\n",
        1,
    );
    assert!(household.contains("mia: {"), "{household}");
    let server = serve_files("listen-offered", household);
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control"]));
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    let local = |name: &str, body: Value| {
        let reply = request(
            at,
            "POST",
            &format!("/api/v1/commands/{name}"),
            &["Content-Type: application/json"],
            &body.to_string(),
        );
        assert_eq!(
            reply.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&reply.body)
        );
    };
    let read = |id: u64| -> Value {
        let read = call(
            at,
            &secret,
            modern(id, "resources/read", json!({ "uri": tab })),
        )
        .json();
        let text = read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{read}"));
        serde_json::from_str(text).unwrap()
    };
    // Mia plays, and the station listens as the family again while her session plays on.
    local(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "mia" }),
    );
    local("surface.press", json!({ "surface": "deck", "key": 1 }));
    local(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );
    let before = read(1);
    assert_eq!(before["now"]["owner"], "mia", "{before}");

    let listen = modern(
        2,
        "subscriptions/listen",
        json!({ "notifications": { "resourceSubscriptions": [tab] } }),
    );
    let mut stream = open_listen(at, &secret, &listen);
    let (head, _) = events(&mut stream, std::time::Duration::from_secs(1));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // No station offers Mia any more: her session plays on, and a read names her no more.
    local(
        "config.change",
        json!({ "edits": [{ "set": {
            "path": ["stations", "demo", "selectable-profiles"],
            "value": ["family"],
        } }] }),
    );
    let (_, messages) = events(&mut stream, std::time::Duration::from_secs(2));
    assert!(
        messages
            .iter()
            .any(|message| message["params"]["uri"] == tab),
        "{messages:?}"
    );
    let after = read(3);
    assert_eq!(after["now"]["owner"], "private", "{after}");
}

/// A station that goes takes with it what it offered, though no other station's profiles change: where it was the last
/// to offer the owner of a session, a listen is told that what the output plays changed, and a read names her no more.
#[test]
fn a_listen_is_told_when_the_last_station_to_offer_the_owner_goes() {
    let household = HOUSEHOLD
        .replacen(
            "    default-profile: family\nprofiles:\n  family: { name: Rodzina, home: stories }\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n  kitchen:\n    surfaces:\n      - { \
             plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }\n    output: kitchen/tab\n    \
             default-profile: family\n    selectable-profiles: [family, mia]\nprofiles:\n  family: { name: Rodzina, \
             home: stories }\n  mia: { name: Mia, home: stories }\n",
            1,
        )
        .replacen(
            "  browser: { plugin: simulated-output }\n",
            "  browser: { plugin: simulated-output }\n  kitchen: { plugin: simulated-output }\n",
            1,
        );
    assert!(household.contains("kitchen/tab"), "{household}");
    let server = serve_files("listen-station-gone", household);
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control"]));
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    let local = |name: &str, body: Value| {
        let reply = request(
            at,
            "POST",
            &format!("/api/v1/commands/{name}"),
            &["Content-Type: application/json"],
            &body.to_string(),
        );
        assert_eq!(
            reply.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&reply.body)
        );
    };
    let read = |id: u64| -> Value {
        let read = call(
            at,
            &secret,
            modern(id, "resources/read", json!({ "uri": tab })),
        )
        .json();
        let text = read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{read}"));
        serde_json::from_str(text).unwrap()
    };
    local(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "mia" }),
    );
    local("surface.press", json!({ "surface": "deck", "key": 1 }));
    local(
        "station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );
    // `demo` offers Mia no more; `kitchen` still does, so her session is still named.
    local(
        "config.change",
        json!({ "edits": [{ "set": {
            "path": ["stations", "demo", "selectable-profiles"],
            "value": ["family"],
        } }] }),
    );
    assert_eq!(read(1)["now"]["owner"], "mia");
    let listen = modern(
        2,
        "subscriptions/listen",
        json!({ "notifications": { "resourceSubscriptions": [tab] } }),
    );
    let mut stream = open_listen(at, &secret, &listen);
    let (head, _) = events(&mut stream, std::time::Duration::from_secs(1));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // `kitchen` goes: no station's profiles change, and none offers Mia now.
    local(
        "config.change",
        json!({ "edits": [{ "drop": { "path": ["stations", "kitchen"] } }] }),
    );
    let (_, messages) = events(&mut stream, std::time::Duration::from_secs(2));
    assert!(
        messages
            .iter()
            .any(|message| message["params"]["uri"] == tab),
        "{messages:?}"
    );
    assert_eq!(read(3)["now"]["owner"], "private");
}

/// S-05 over HTTP: an assistant with a token that may edit screens reads a screen, asks what adding a tile would
/// change, adds it, sees it among the screen's tiles and takes it back with `config_undo`; `config_change` is not
/// offered to it. The household's document is as a person wrote it at the end.
#[test]
fn an_assistant_adds_a_tile_with_a_preview_and_takes_it_back_over_http() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("mcp-tiles");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let files = folder.clone();
    let server = Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let config = jukelet_host::config::Layers::read(&files)
            .and_then(|layers| layers.config())
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        let mut node = Node::start(&config, &plugins, None)?;
        node.use_users(users);
        let editor = jukelet_host::config::editor::Editor::new(&files);
        node.set_configuration(Box::new(Kept { editor, plugins }));
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control", "administration"]));

    let names = tool_names(&call(at, &secret, modern(1, "tools/list", json!({}))).json());
    for name in [
        "screen_get",
        "tile_add",
        "tile_move",
        "behaviour_set",
        "config_undo",
    ] {
        assert!(
            names.iter().any(|offered| offered == name),
            "{name}: {names:?}"
        );
    }
    assert!(!names.iter().any(|offered| offered == "config_change"));

    let tool = |id: u64, name: &str, arguments: Value| {
        let answer = call(
            at,
            &secret,
            modern(
                id,
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            ),
        )
        .json();
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        let text = (answer["result"]["content"].as_array().unwrap().iter())
            .filter_map(|content| content["text"].as_str())
            .find(|text| text.starts_with('{') || text.starts_with('"'))
            .unwrap_or_default()
            .to_owned();
        serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))
    };
    let screen = tool(2, "screen_get", json!({ "screen": "stories" }));
    assert_eq!(screen["tiles"][0]["tile"], "sam");

    let adding = json!({
        "screen": "stories",
        "content": { "item": { "source": "catalogue", "path": "trojka" } },
        "label": "Trójka",
        "at": { "after": "sam" },
        "session": "assistant",
    });
    let mut preview = adding.clone();
    preview["dry-run"] = json!(true);
    let previewed = tool(3, "tile_add", preview);
    assert_eq!(previewed["made"], false, "{previewed}");
    assert_eq!(previewed["key"], "trojka");
    assert!(
        previewed["patch"]
            .as_str()
            .unwrap()
            .contains("+      trojka:")
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        HOUSEHOLD
    );

    let made = tool(4, "tile_add", adding);
    assert_eq!(made["made"], true, "{made}");
    let step = made["step"].as_str().unwrap().to_owned();
    let screen = tool(5, "screen_get", json!({ "screen": "stories" }));
    assert_eq!(screen["tiles"][1]["tile"], "trojka", "{screen}");

    let undone = tool(6, "config_undo", json!({ "session": "assistant" }));
    assert_eq!(undone, json!(step));
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        HOUSEHOLD
    );
}

/// A label is a text the household chose: one that is a private profile's key names nobody (D610), so the answer of a
/// change with it is the answer with any other label, the patch and the profiles it names alike, and tells nothing of
/// whether such a profile is there.
#[test]
fn a_label_that_is_a_private_profile_s_key_tells_nothing_over_http() {
    let server = serve_files("label-of-a-profile", household_with_dad());
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control", "administration"]));
    let added = |id: u64, label: &str| -> String {
        let arguments = json!({
            "screen": "stories",
            "tile": "kx",
            "content": { "item": { "source": "catalogue", "path": "trojka" } },
            "label": label,
            "dry-run": true,
        });
        let answer = call(
            at,
            &secret,
            modern(
                id,
                "tools/call",
                json!({ "name": "tile_add", "arguments": arguments }),
            ),
        )
        .json();
        assert_eq!(answer["result"]["isError"], false, "{answer}");
        answer["result"]["content"].to_string()
    };
    let (dad, other) = (added(1, "dad"), added(2, "zzz"));
    assert!(dad.contains("label: dad"), "{dad}");
    assert_eq!(dad.replace("dad", "zzz"), other);
}

/// A command asked for an assistant is judged as `config.get` judges one: a caller told of Dad, whose profile no
/// station offers, is given `[withheld]` for `dad.yaml` in the patch's headers through MCP, and no `dad` in its
/// `profiles`, the answer saying `judged-for-assistant`; over the plain API the same caller is shown `dad.yaml`.
#[test]
fn a_command_for_an_assistant_is_judged_as_config_get_judges_one() {
    let dads = "schema: 1\nscreens:\n  den:\n    name: Den\n    placements:\n      y: { order: 10, label: Y, \
                action: say.time }\n";
    let server = serve_documents(
        "document-for-an-assistant",
        &[
            ("home.yaml", household_with_dad()),
            ("dad.yaml", dads.to_owned()),
        ],
    );
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control", "administration"]));
    let relabel = json!({ "screen": "den", "tile": "y", "label": "Z", "dry-run": true });
    let through_mcp = call(
        at,
        &secret,
        modern(
            1,
            "tools/call",
            json!({ "name": "tile_update", "arguments": relabel }),
        ),
    )
    .json();
    assert_eq!(through_mcp["result"]["isError"], false, "{through_mcp}");
    let text = (through_mcp["result"]["content"].as_array().unwrap().iter())
        .filter_map(|content| content["text"].as_str())
        .find(|text| text.starts_with('{'))
        .unwrap();
    let given: Value = serde_json::from_str(text).unwrap();
    let patch = given["patch"].as_str().unwrap();
    assert!(
        patch.starts_with("--- a/[withheld]\n+++ b/[withheld]\n"),
        "{given}"
    );
    assert!(!names(text, "dad"), "{given}");
    assert_eq!(given["judged-for-assistant"], true, "{given}");

    let bearer = format!("Authorization: Bearer {secret}");
    let plain = request(
        at,
        "POST",
        "/api/v1/commands/tile.update",
        &[&bearer, "Content-Type: application/json"],
        &relabel.to_string(),
    );
    assert_eq!(
        plain.status,
        200,
        "{}",
        String::from_utf8_lossy(&plain.body)
    );
    let plain: Value = serde_json::from_slice(&plain.body).unwrap();
    let patch = plain["patch"].as_str().unwrap();
    assert!(
        patch.starts_with("--- a/dad.yaml\n+++ b/dad.yaml\n"),
        "{plain}"
    );
    assert!(plain.get("judged-for-assistant").is_none(), "{plain}");
}

/// F-MCP-1, ADR 0023: what a token is listed is exactly what the permission code lets it call. For a user of each
/// role and a token of each set of scopes, made with `token.make` on a node and listed over `/mcp`, the tools are
/// those of the catalogue whose operations `permissions::callable` gives a caller built from that user's role and
/// the token's scopes, as `session.status` tells them: what a token may call at once and what waits for a person
/// are listed, what a token never makes is not. A tool of the catalogue that is not listed is refused when called,
/// without asking the node. An operation's permission, or what a token may do with it, that changes on one side and
/// not on the other fails here.
#[test]
fn a_token_of_each_scope_is_listed_exactly_what_the_permission_code_allows() {
    use jukelet_api::ByToken;
    use jukelet_api::token::Scope;
    use jukelet_host::caller::{Caller, Grants, Role};
    use jukelet_host::mcp::catalogue;
    use jukelet_host::permissions;
    use std::collections::BTreeSet;

    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("cleo", Role::Member, "made-up password")
        .unwrap();
    users
        .create("bob", Role::Guest, "made-up password")
        .unwrap();
    let server = Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();

    let offered = catalogue::tools();
    let words = [
        (Scope::Read, "read"),
        (Scope::Control, "control"),
        (Scope::Administration, "administration"),
    ];
    let mut id = 0;
    for (person, role) in [
        ("ada", Role::Administrator),
        ("cleo", Role::Member),
        ("bob", Role::Guest),
    ] {
        for bits in 1..8_usize {
            let set: Vec<(Scope, &str)> = (0..3)
                .filter(|bit| bits & (1 << bit) != 0)
                .map(|bit| words[bit])
                .collect();
            let scopes: Vec<Scope> = set.iter().map(|(scope, _)| *scope).collect();
            let named: Vec<&str> = set.iter().map(|(_, word)| *word).collect();
            let what = format!("{person}'s token of {}", named.join(" + "));

            // What the permission code lets such a token call: the node's own caller of a token, built here from
            // the user's role and the token's scopes alone.
            let limit = Grants::of_token(&scopes, None, &BTreeSet::new());
            let caller = Caller::user(person, role, None, BTreeSet::new(), BTreeSet::new())
                .unwrap()
                .with_token("assistant", &limit)
                .unwrap();
            let callable = permissions::callable(&caller, Some(false));
            let expected: BTreeSet<String> = (offered.iter())
                .filter(|tool| callable.contains(&tool.operation))
                .map(|tool| tool.name.clone())
                .collect();

            let secret = token_named(at, person, &format!("assistant-{bits}"), json!(named));
            id += 1;
            let listed = call(at, &secret, modern(id, "tools/list", json!({}))).json();
            let listed: BTreeSet<String> = tool_names(&listed).into_iter().collect();
            assert_eq!(
                listed, expected,
                "{what}: the tools listed (left) are not those the permission code allows (right)"
            );

            for tool in &offered {
                let on = listed.contains(&tool.name);
                // What a token never makes is never listed; what a person confirms first is listed only as a
                // command, whose call waits for that person.
                match tool.by_token {
                    ByToken::Never => {
                        assert!(!on, "{what}: {} is never made with a token", tool.name)
                    }
                    ByToken::Confirmed if on => assert_eq!(
                        tool.kind,
                        jukelet_api::Kind::Command,
                        "{what}: {} waits for a person, which no query does",
                        tool.name
                    ),
                    _ => {}
                }
                // Listed or not, as the operation's permission and what a token may do with it say.
                let (_, permission) = permissions::of(tool.operation).unwrap();
                let permitted =
                    match permissions::permit(&caller, tool.operation, permission, Some(false)) {
                        Ok(()) => true,
                        Err(refused) => {
                            tool.kind == jukelet_api::Kind::Command
                                && refused.reason.as_deref()
                                    == Some(permissions::CONFIRMATION_NEEDED)
                        }
                    };
                if on {
                    assert!(
                        permitted,
                        "{what}: {} is listed and not permitted",
                        tool.name
                    );
                    continue;
                }
                // Permitted and not listed only where the call names a profile and the token may view or act as
                // none, which `permit` cannot know before it reads the call.
                if permitted {
                    let names_a_profile = matches!(
                        permission,
                        jukelet_api::Permission::ViewProfile
                            | jukelet_api::Permission::ControlProfile
                    );
                    let grants = caller.grants();
                    assert!(
                        names_a_profile
                            && grants.see_profiles == jukelet_host::caller::Access::none()
                            && (permission == jukelet_api::Permission::ViewProfile
                                || grants.activate_private == jukelet_host::caller::Access::none()),
                        "{what}: {} is permitted ({permission:?}, {:?}) and not listed",
                        tool.name,
                        tool.by_token
                    );
                }
                // A tool not listed is refused before the node is asked.
                id += 1;
                let unlisted = json!({ "name": tool.name, "arguments": {} });
                let refused = call(at, &secret, modern(id, "tools/call", unlisted)).json();
                assert_eq!(
                    refused["error"]["code"], -32602,
                    "{what}: {}: {refused}",
                    tool.name
                );
                assert!(
                    (refused["error"]["message"].as_str().unwrap())
                        .starts_with(&format!("Tool not offered: {}", tool.name)),
                    "{what}: {refused}"
                );
            }
        }
    }
}

/// An assistant (`jukelet-via: mcp`) reads the behaviours of a screen keyed by Dad, private, and Grandma, whom no
/// station offers, as `private` and `private-2`, and writes them back as shown with Mia's changed: the change is made,
/// as the node numbers the stand-ins from the same hidden profiles for the step as for the read, and keeps both.
#[test]
fn an_assistant_writes_back_behaviours_keyed_by_profiles_it_is_not_told_of() {
    let household = household_with_dad()
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        )
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories }\n  mia: { name: Mia, home: stories }\n  \
             grandma: { name: Grandma, home: stories }\n",
            1,
        )
        .replacen(
            "    name: Stories\n    placements:\n",
            "    name: Stories\n    behaviours:\n      profiles:\n        dad: { core.next: group }\n        \
             grandma: { core.next: artist }\n        mia: { core.next: artist }\n    placements:\n",
            1,
        );
    let server = serve_files("assistant-behaviours-written-back", household);
    let at = server.address();
    let via = format!("{}: mcp", jukelet_host::mcp::VIA_HEADER);
    let read = request(
        at,
        "GET",
        "/api/v1/queries/config.get?section=screens",
        &[via.as_str()],
        "",
    );
    let given: Value = serde_json::from_slice(&read.body).unwrap();
    let mut behaviours = given["configuration"]["screens"]["stories"]["behaviours"].clone();
    assert_eq!(
        behaviours["profiles"],
        json!({
            "mia": { "core.next": "artist" },
            "private": { "core.next": "group" },
            "private-2": { "core.next": "artist" },
        }),
        "{given}"
    );
    behaviours["profiles"]["mia"]["core.next"] = json!("group");
    let change = json!({ "edits": [{ "set": {
        "path": ["screens", "stories", "behaviours"],
        "value": behaviours,
    } }] });
    let made = request(
        at,
        "POST",
        "/api/v1/commands/config.change",
        &["Content-Type: application/json", via.as_str()],
        &change.to_string(),
    );
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    let all = request(
        at,
        "GET",
        "/api/v1/queries/config.get?section=screens",
        &[],
        "",
    );
    let all: Value = serde_json::from_slice(&all.body).unwrap();
    assert_eq!(
        all["configuration"]["screens"]["stories"]["behaviours"]["profiles"],
        json!({
            "dad": { "core.next": "group" },
            "grandma": { "core.next": "artist" },
            "mia": { "core.next": "group" },
        })
    );
}

/// What an assistant asks of a profile no station offers, Dad's, is answered as what it asks of a profile there is not,
/// by every command of the profiles and by a rule whose scope names it; a profile it makes is no profile it names, and
/// its dry run is answered at once.
#[test]
fn a_profile_no_station_offers_is_one_there_is_not_to_the_commands_over_http() {
    let server = serve_files("profiles-for-an-assistant", household_with_dad());
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control", "administration"]));
    let answer = |id: u64, name: &str, arguments: Value| -> Value {
        call(
            at,
            &secret,
            modern(
                id,
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            ),
        )
        .json()
    };
    let asks = |profile: &str| {
        [
            (
                "profile_update",
                json!({ "profile": profile, "name": "X", "dry-run": true }),
            ),
            (
                "profile_remove",
                json!({ "profile": profile, "dry-run": true }),
            ),
            (
                "profile_attach-screen",
                json!({ "profile": profile, "screen": "stories", "dry-run": true }),
            ),
            (
                "profile_detach-screen",
                json!({ "profile": profile, "screen": "stories", "dry-run": true }),
            ),
            (
                "profile_set-home",
                json!({ "profile": profile, "screen": "stories", "dry-run": true }),
            ),
            (
                "rule_add",
                json!({ "template": "sleep-timer", "scope": { "profile": profile }, "dry-run": true }),
            ),
        ]
    };
    for (id, ((name, dad), (_, ghost))) in (asks("dad").into_iter().zip(asks("ghost"))).enumerate()
    {
        let id = 10 * id as u64;
        let dad = answer(id + 1, name, dad);
        let ghost = answer(id + 2, name, ghost);
        assert_eq!(dad["result"]["isError"], true, "{name}: {dad}");
        let (dad, ghost) = (dad["result"].to_string(), ghost["result"].to_string());
        assert!(!names(&dad, "dad"), "{name}: {dad}");
        assert_eq!(
            dad.replace("dad", "<p>"),
            ghost.replace("ghost", "<p>"),
            "{name}"
        );
    }
    let made = answer(
        100,
        "profile_create",
        json!({ "profile": "newbie", "name": "Newbie", "home": "stories", "dry-run": true }),
    );
    assert_eq!(made["result"]["isError"], false, "{made}");
    let text = made["result"]["content"].to_string();
    assert!(names(&text, "newbie"), "{made}");
}

/// The household's own profile, which the node makes where the documents write none, is not a key an assistant's new
/// profile is given: asked for, it is refused as a key in use, and made from the name "Household" it gets another.
#[test]
fn an_assistant_s_new_profile_is_not_given_the_household_s_key_over_http() {
    let server = serve_files("household-key-for-an-assistant", household_with_dad());
    assert!(!household_with_dad().contains("  household:"));
    let at = server.address();
    let secret = token(at, "ada", json!(["read", "control", "administration"]));
    let answer = |id: u64, arguments: Value| -> Value {
        call(
            at,
            &secret,
            modern(
                id,
                "tools/call",
                json!({ "name": "profile_create", "arguments": arguments }),
            ),
        )
        .json()
    };
    let asked = answer(
        1,
        json!({ "profile": "household", "name": "X", "home": "stories", "dry-run": true }),
    );
    assert_eq!(asked["result"]["isError"], true, "{asked}");
    assert!(
        asked["result"].to_string().contains("key-taken")
            || asked["result"].to_string().contains("is in use"),
        "{asked}"
    );
    let made = answer(
        2,
        json!({ "name": "Household", "home": "stories", "dry-run": true }),
    );
    assert_eq!(made["result"]["isError"], false, "{made}");
    let text = made["result"]["content"].to_string();
    assert!(names(&text, "household-2"), "{made}");

    // Over the API, the same.
    let bearer = format!("Authorization: Bearer {secret}");
    let plain = request(
        at,
        "POST",
        "/api/v1/commands/profile.create",
        &[&bearer, "Content-Type: application/json"],
        &json!({ "profile": "household", "name": "X", "home": "stories", "dry-run": true })
            .to_string(),
    );
    assert_eq!(
        plain.status,
        400,
        "{}",
        String::from_utf8_lossy(&plain.body)
    );
    let plain: Value = serde_json::from_slice(&plain.body).unwrap();
    assert_eq!(plain["reason"], "key-taken", "{plain}");
}
