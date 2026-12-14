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
    let session = signed_in(at, person);
    let headers: Vec<&str> = session.iter().map(String::as_str).collect();
    let body = json!({ "name": "assistant", "scopes": scopes }).to_string();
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
