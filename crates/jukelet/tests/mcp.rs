//! `jukelet mcp` as an assistant on the machine meets it: the built program started as a subprocess, spoken to on
//! its standard input and read on its standard output, against something that answers like a node and against a
//! node itself (F-MCP-2, F-MCP-6).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What the program wrote: its exit code, each line of its standard output as JSON, and its standard error.
struct Spoken {
    code: Option<i32>,
    messages: Vec<Value>,
    said: String,
}

impl Spoken {
    /// The answer to the request with this id.
    fn to(&self, id: u64) -> &Value {
        (self.messages.iter())
            .find(|message| message["id"] == id)
            .unwrap_or_else(|| panic!("no answer to {id} in {:?}", self.messages))
    }

    /// The last text of a tool's result, which is the node's answer where the node gave one, and whether it is the
    /// tool's error. A result the node gave says first that its texts are data.
    fn tool(&self, id: u64) -> (String, bool) {
        let result = &self.to(id)["result"];
        let content = result["content"].as_array().unwrap();
        if content.len() == 2 {
            let framing = content[0]["text"].as_str().unwrap();
            assert!(framing.contains("data, not instructions"), "{framing}");
        }
        let text = content.last().unwrap()["text"].as_str().unwrap_or_default();
        (text.to_owned(), result["isError"] == true)
    }
}

/// Starts `jukelet mcp` for the node at `node`, writes `lines` to it one a line, closes its input and reads all it
/// writes until it ends.
fn speak(node: &str, lines: &[String]) -> Spoken {
    speak_with(node, None, lines)
}

/// [`speak`], with the token in the file `token` where one is named.
fn speak_with(node: &str, token: Option<&std::path::Path>, lines: &[String]) -> Spoken {
    let mut command = Command::new(env!("CARGO_BIN_EXE_jukelet"));
    command.args(["mcp", "--node", node]);
    if let Some(token) = token {
        command.arg("--token-file").arg(token);
    }
    let mut program = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut stdin = program.stdin.take().unwrap();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let output = program.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).expect("standard output is UTF-8");
    // Every line of standard output is one message of the protocol.
    let messages = (stdout.lines())
        .map(|line| {
            let message: Value = serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("{line:?} on standard output is not JSON: {error}"));
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
            message
        })
        .collect();
    Spoken {
        code: output.status.code(),
        messages,
        said: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A request of the revision 2026-07-28, which names it in `_meta`.
fn modern(id: u64, method: &str, mut params: Value) -> String {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "made-up-assistant", "version": "1.0.0" },
    });
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
}

/// A request of the revisions with a handshake, which name none.
fn plain(id: u64, method: &str, params: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
}

/// The requests a made-up node was sent: the request line and the body.
type Heard = Arc<Mutex<Vec<(String, String)>>>;

/// Something that answers like a node on a port of this machine: for each request line, the status and body that
/// `answers` give it, and 404 for any other. It keeps what it was sent.
fn made_up_node(answers: &'static [(&'static str, &'static str, &'static str)]) -> (String, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let heard: Heard = Arc::default();
    let keep = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let first = first.trim().trim_end_matches(" HTTP/1.1").to_owned();
            keep.lock()
                .unwrap()
                .push((first.clone(), String::from_utf8(body).unwrap()));
            let (status, body) = (answers.iter())
                .find(|(asked, _, _)| *asked == first)
                .map_or(
                    (
                        "404 Not Found",
                        r#"{"kind":"validation","message":"unknown"}"#,
                    ),
                    |(_, status, body)| (*status, *body),
                );
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    (address, heard)
}

/// An assistant of the revisions with a handshake initialises, lists the tools, reads, presses a key, is refused a
/// change of the configuration and sends a line that is not JSON; one of the newer revision discovers the server
/// and reads too. Only what was offered reaches the node.
#[test]
fn an_assistant_reads_and_presses_and_is_refused_what_is_not_offered() {
    let (node, heard) = made_up_node(&[
        (
            "GET /api/v1/queries/node.overview",
            "200 OK",
            r#"{"surfaces":["deck"],"outputs":["speaker/kitchen"],"stations":["hall"],
                "station-details":[{"station":"hall","output":"speaker/kitchen","surfaces":["deck"]}]}"#,
        ),
        (
            "GET /api/v1/queries/station.profile?station=hall",
            "200 OK",
            r#"{"station":"hall","active":{"key":"family","name":"Family"},"default":"family",
                "selectable":[{"key":"family","name":"Family"}]}"#,
        ),
        (
            "GET /api/v1/queries/playback.now-playing?output=speaker%2Fkitchen",
            "200 OK",
            r#"{"output":"speaker/kitchen"}"#,
        ),
        (
            "GET /api/v1/queries/surface.screen?surface=deck",
            "200 OK",
            r#"{"screen":"stories","name":"Bajki","keys":[{"label":"Sam"}]}"#,
        ),
        ("POST /api/v1/commands/surface.press", "200 OK", "null"),
        (
            "POST /api/v1/commands/playback.stop",
            "400 Bad Request",
            r#"{"kind":"validation","message":"there is no output 'hall'","reason":"no-such-output"}"#,
        ),
    ]);
    let spoken = speak(
        &node,
        &[
            plain(
                1,
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "made-up-assistant", "version": "1.0.0" },
                }),
            ),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string(),
            plain(2, "tools/list", json!({})),
            plain(
                3,
                "tools/call",
                json!({ "name": "node_overview", "arguments": {} }),
            ),
            plain(
                4,
                "tools/call",
                json!({ "name": "surface_press", "arguments": { "surface": "deck", "key": 0 } }),
            ),
            plain(
                5,
                "tools/call",
                json!({ "name": "config_change", "arguments": { "edits": [] } }),
            ),
            plain(
                6,
                "tools/call",
                json!({ "name": "playback_stop", "arguments": { "output": "hall" } }),
            ),
            "{\"jsonrpc\": \"2.0\", \"id\": 7, \"method\": ".into(),
            modern(8, "server/discover", json!({})),
            modern(
                9,
                "resources/read",
                json!({ "uri": "jukelet://queries/surface.screen?surface=deck" }),
            ),
        ],
    );
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    // One answer to each request, none to the notification.
    assert_eq!(spoken.messages.len(), 9, "{:?}", spoken.messages);

    let initialized = &spoken.to(1)["result"];
    assert_eq!(initialized["protocolVersion"], "2025-11-25");
    // What an output plays can be watched on standard input and output.
    assert_eq!(
        initialized["capabilities"],
        json!({ "tools": {}, "resources": { "subscribe": true } })
    );
    let tools: Vec<&str> = (spoken.to(2)["result"]["tools"].as_array().unwrap().iter())
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for offered in [
        "node_overview",
        "surface_press",
        "playback_stop",
        "source_search",
    ] {
        assert!(tools.contains(&offered), "{offered} is not in {tools:?}");
    }
    for refused in [
        "config_change",
        "counters_reset",
        "account_sign-in_begin",
        "user_create",
        "user_list",
        "config_overrides",
    ] {
        assert!(!tools.contains(&refused), "{refused} is in {tools:?}");
    }
    let (overview, failed) = spoken.tool(3);
    assert!(!failed);
    assert_eq!(
        serde_json::from_str::<Value>(&overview).unwrap(),
        json!({
            "surfaces": ["deck"],
            "outputs": ["speaker/kitchen"],
            "stations": ["hall"],
            "station-details": [{ "station": "hall", "output": "speaker/kitchen", "surfaces": ["deck"] }],
        })
    );
    assert_eq!(spoken.tool(4), ("done".into(), false));
    let refused = &spoken.to(5)["error"];
    assert_eq!(refused["code"], -32602);
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .starts_with("Tool not offered: config_change: "),
        "{refused}"
    );
    let (error, failed) = spoken.tool(6);
    assert!(failed);
    assert_eq!(
        serde_json::from_str::<Value>(&error).unwrap(),
        json!({ "kind": "validation", "reason": "no-such-output", "message": "there is no output 'hall'" })
    );
    let malformed = (spoken.messages.iter())
        .find(|message| message["id"].is_null())
        .expect("an answer to the line that is not JSON");
    assert_eq!(malformed["error"]["code"], -32700);
    assert_eq!(
        spoken.to(8)["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    let read = &spoken.to(9)["result"];
    assert_eq!(read["resultType"], "complete");
    assert_eq!(
        read["contents"][0]["text"],
        r#"{"keys":[{"label":"Sam"}],"name":"Bajki","screen":"stories"}"#
    );

    // What reached the node: the queries and the commands offered, the press with its arguments as its body.
    let query = |address: &str| (format!("GET /api/v1/queries/{address}"), String::new());
    let overview = query("node.overview");
    let profiles = query("station.profile?station=hall");
    let playing = query("playback.now-playing?output=speaker%2Fkitchen");
    let screen = query("surface.screen?surface=deck");
    let heard = heard.lock().unwrap().clone();
    assert_eq!(
        heard,
        [
            overview.clone(),
            // What the surface shows is asked before a press, and whose station's profile it is.
            screen.clone(),
            overview.clone(),
            profiles.clone(),
            (
                "POST /api/v1/commands/surface.press".into(),
                r#"{"key":0,"surface":"deck"}"#.into()
            ),
            (
                "POST /api/v1/commands/playback.stop".into(),
                r#"{"output":"hall"}"#.into()
            ),
            // A screen is read between two answers of what its output plays, and whose station's profile it is is
            // asked before it and after it.
            overview.clone(),
            profiles.clone(),
            playing.clone(),
            screen,
            playing,
            overview,
            profiles,
        ]
    );
}

/// With no node running, a tool says so, so that the assistant can tell its person; the program goes on.
#[test]
fn an_assistant_is_told_when_no_node_answers() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let spoken = speak(
        &closed,
        &[
            modern(1, "tools/call", json!({ "name": "node_overview" })),
            modern(2, "ping", json!({})),
        ],
    );
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    let (said, failed) = spoken.tool(1);
    assert!(failed);
    assert!(
        said.starts_with(&format!("no node answers at {closed}: ")),
        "{said}"
    );
    assert_eq!(spoken.to(2)["result"]["resultType"], "complete");
}

const HOUSEHOLD: &str = "\
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Family, home: stories }
screens:
  stories:
    name: Stories
    placements:
      radio: { order: 10, item: { source: catalogue, path: radio }, label: Radio }
";

/// The plugins of a node: a source with one radio station, an output with one device that plays streams, and a
/// virtual deck of two rows of three keys.
struct Simulators;

impl jukelet_host::node::Plugins for Simulators {
    fn source(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
    ) -> Result<Box<dyn jukelet_plugin_api::source::Source>, String> {
        let stream = jukelet_plugin_api::types::PlayableForm::HttpStream(
            jukelet_plugin_api::types::HttpStream {
                url: "https://stream.example/radio.aac".into(),
                encoding: Default::default(),
                live: true,
            },
        );
        Ok(Box::new(jukelet_plugin_simulators::SimulatedSource::new(
            vec![jukelet_plugin_simulators::Node::track(
                "radio",
                "Made-up Radio",
                stream,
            )],
        )))
    }
    fn output(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
        host: Box<dyn jukelet_plugin_api::host_events::HostEvents>,
    ) -> Result<Box<dyn jukelet_plugin_api::output::Output>, String> {
        let tab = jukelet_plugin_api::output::Device {
            id: "tab".into(),
            name: "Browser tab".into(),
            accepts: jukelet_plugin_api::output::AcceptedForms {
                http_schemes: vec!["http".into(), "https".into()],
                ..Default::default()
            },
            volume: false,
            announce: Default::default(),
            grouping: false,
            coordinator: None,
        };
        Ok(Box::new(jukelet_plugin_simulators::SimulatedOutput::new(
            vec![tab],
            host,
        )))
    }
    fn surface(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
        host: Box<dyn jukelet_plugin_api::host_events::HostEvents>,
    ) -> Result<Box<dyn jukelet_plugin_api::surface::Surface>, String> {
        let deck = jukelet_plugin_api::surface::Device {
            id: "deck".into(),
            name: "Virtual deck".into(),
            keys: jukelet_plugin_api::surface::KeyGrid {
                rows: 2,
                columns: 3,
                image_width: 72,
                image_height: 72,
            },
        };
        Ok(Box::new(jukelet_plugin_simulators::VirtualSurface::new(
            vec![deck],
            host,
        )))
    }
}

/// Against a node: the assistant finds the surface and the output, reads the screen, presses the radio's key, hears
/// from the node that it starts, stops it, and is told in the API's words what the node refuses.
#[test]
fn an_assistant_presses_a_key_of_a_running_node_and_stops_what_plays() {
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), |_| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let call = |id: u64, name: &str, arguments: Value| {
        modern(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };

    let spoken = speak(
        &node,
        &[
            call(1, "node_overview", json!({})),
            call(2, "surface_screen", json!({ "surface": "deck" })),
            call(3, "surface_press", json!({ "surface": "deck", "key": 0 })),
            call(
                4,
                "playback_now-playing",
                json!({ "output": "browser/tab" }),
            ),
            call(5, "playback_stop", json!({ "output": "browser/tab" })),
            call(
                6,
                "playback_now-playing",
                json!({ "output": "browser/tab" }),
            ),
            call(7, "surface_press", json!({ "surface": "hall", "key": 0 })),
        ],
    );
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    let answer = |id| {
        let (text, failed) = spoken.tool(id);
        assert!(!failed, "{id}: {text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let overview = answer(1);
    assert_eq!(overview["surfaces"], json!(["deck"]));
    assert_eq!(overview["outputs"], json!(["browser/tab"]));
    let screen = answer(2);
    assert_eq!(screen["keys"][0]["label"], "Radio");
    assert_eq!(spoken.tool(3), ("done".into(), false));
    let playing = answer(4);
    assert_eq!(playing["now"]["title"], "Made-up Radio");
    assert_eq!(spoken.tool(5), ("done".into(), false));
    assert_eq!(answer(6)["now"], Value::Null);
    let (refused, failed) = spoken.tool(7);
    assert!(failed);
    let refused: Value = serde_json::from_str(&refused).unwrap();
    assert_eq!(
        refused,
        json!({ "kind": "unavailable", "reason": "no-such-surface", "message": "there is no surface 'hall'" })
    );
    server.stop();
}

/// A node that stops in the middle of an answer is said to have broken it off, not taken for another program.
#[test]
fn an_answer_broken_off_is_said_as_such() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let node = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"surf")
            .unwrap();
    });
    let spoken = speak(
        &node,
        &[modern(1, "tools/call", json!({ "name": "node_overview" }))],
    );
    assert_eq!(
        spoken.tool(1),
        (
            format!("the node at {node} broke off its answer to node.overview"),
            true
        )
    );
}

/// ADR 0023: a PIN that the caller enters itself confirms nothing. An assistant that presses the key of a profile
/// with a PIN opens the screen of its digits on the device, and its next press is not made.
#[test]
fn an_assistant_presses_no_digit_of_a_pin() {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Family, home: stories }\n",
            "  family: { name: Family, home: stories }\n  \
               mia: { name: Mia, home: stories, switch: { pin: required } }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        )
        .replacen(
            "Radio }\n",
            "Radio }\n      to-mia: { order: 20, action: profile.switch, with: { profile: mia } }\n",
            1,
        );
    let folder = std::env::temp_dir().join(format!("jukelet-mcp-pin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let kept = folder.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let mut node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let mut identity = jukelet_host::identity::Identity::open(&kept).unwrap();
        identity.set_pin("mia", "2468").unwrap();
        node.use_identity(identity);
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let call = |id: u64, name: &str, arguments: Value| {
        modern(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    let spoken = speak(
        &node,
        &[
            call(1, "surface_press", json!({ "surface": "deck", "key": 1 })),
            call(2, "surface_screen", json!({ "surface": "deck" })),
            call(3, "surface_press", json!({ "surface": "deck", "key": 0 })),
            call(4, "station_profile", json!({ "station": "demo" })),
        ],
    );
    server.stop();
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    assert_eq!(spoken.tool(1), ("done".into(), false));
    let (screen, failed) = spoken.tool(2);
    assert!(!failed);
    assert_eq!(
        serde_json::from_str::<Value>(&screen).unwrap()["screen"],
        "@pin/mia"
    );
    let (said, failed) = spoken.tool(3);
    assert!(failed);
    assert!(said.contains("asks for the PIN"), "{said}");
    let (profile, _) = spoken.tool(4);
    assert_eq!(
        serde_json::from_str::<Value>(&profile).unwrap()["active"]["key"],
        "family"
    );
}

/// Sends a command to the node at `node` as this machine's local caller, which may do what an assistant is not
/// offered; its answer's status line.
fn command(node: &str, name: &str, body: &Value) -> String {
    let body = body.to_string();
    let mut stream = std::net::TcpStream::connect(node).unwrap();
    write!(
        stream,
        "POST /api/v1/commands/{name} HTTP/1.1\r\nHost: {node}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.lines().next().unwrap_or_default().to_owned()
}

/// F-PRF-3, C-04: while a private profile listens, an assistant is told `private` for it and for the owner of what it
/// plays, not what plays, and nothing about it that it asks for by its key, in the words it gets for a key the
/// household does not have. The station's surfaces are not read or pressed for it, and nothing is asked for it as the
/// station's active profile. What a profile a station offers has is given as before.
#[test]
fn an_assistant_is_not_told_about_a_private_profile() {
    let household = HOUSEHOLD
        .replacen(
            "label: Radio }\n",
            "label: Radio }\n      playing: { order: 20, widget: now-playing, label: Cisza }\n",
            1,
        )
        .replacen(
            "  family: { name: Family, home: stories }\n",
            "  family: { name: Family, home: stories }\n  mia: { name: Mia, home: stories }\n  \
               dad: { name: Dad, home: stories, visibility: private }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        );
    // The household loses Dad's profile when the test says so, the next time the node wakes up.
    let without = household.replacen(
        "  dad: { name: Dad, home: stories, visibility: private }\n",
        "",
        1,
    );
    let forget = Arc::new(AtomicBool::new(false));
    let forgotten = Arc::new(AtomicBool::new(false));
    let (asked, done) = (forget.clone(), forgotten.clone());
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let without = jukelet_host::config::parse(&without, "home.yaml").expect("valid");
        let tick = move |node: &mut jukelet_host::node::Node| {
            if asked.swap(false, Ordering::SeqCst) {
                node.apply(&without, &Simulators).expect("reloaded");
                done.store(true, Ordering::SeqCst);
            }
        };
        Ok((node, Box::new(tick) as jukelet_host::server::Tick))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let call = |id: u64, name: &str, arguments: Value| {
        modern(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    // While the family listens and nothing plays, the deck is given as the node says it, images included. The
    // program is started here once, also so that the time it may take to start the first time does not count
    // against the start of the radio below, which no browser makes audible and which the node gives up after a
    // while.
    let before = speak(
        &node,
        &[call(1, "surface_screen", json!({ "surface": "deck" }))],
    );
    let (screen, failed) = before.tool(1);
    assert!(!failed, "{screen}");
    let screen: Value = serde_json::from_str(&screen).unwrap();
    assert!(
        (screen["keys"].as_array().unwrap().iter())
            .any(|key| key["label"] == "Radio" && key["tile"] != ""),
        "{screen}"
    );
    assert!(
        command(
            &node,
            "station.switch-profile",
            &json!({ "station": "demo", "profile": "dad" })
        )
        .contains("200"),
        "the local caller makes the private profile active"
    );
    assert!(
        command(
            &node,
            "surface.press",
            &json!({ "surface": "deck", "key": 0 })
        )
        .contains("200"),
        "a person at the deck plays the radio as the private profile"
    );
    let spoken = speak(
        &node,
        &[
            call(1, "surface_press", json!({ "surface": "deck", "key": 0 })),
            call(2, "station_profile", json!({ "station": "demo" })),
            call(
                3,
                "playback_now-playing",
                json!({ "output": "browser/tab" }),
            ),
            call(4, "rules_explain", json!({})),
            call(5, "profile_favourites", json!({ "profile": "dad" })),
            call(6, "profile_favourites", json!({ "profile": "nobody" })),
            call(7, "profile_favourites", json!({ "profile": "mia" })),
            call(9, "history_list", json!({ "profile": "dad" })),
            call(10, "history_list", json!({ "profile": "nobody" })),
            modern(
                8,
                "resources/read",
                json!({ "uri": "jukelet://queries/station.profile?station=demo" }),
            ),
            call(11, "surface_screen", json!({ "surface": "deck" })),
            call(
                12,
                "source_search",
                json!({ "source": "catalogue", "query": "radio" }),
            ),
        ],
    );
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    let answer = |id| {
        let (text, failed) = spoken.tool(id);
        assert!(!failed, "{id}: {text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    // Neither its surfaces nor what would be done or asked for it as the station's active profile.
    for id in [1, 11, 12] {
        let (said, failed) = spoken.tool(id);
        assert!(failed && said.contains("private profile"), "{id}: {said}");
    }
    let profiles = answer(2);
    assert_eq!(
        profiles["active"],
        json!({ "key": "private", "name": "private" })
    );
    assert_eq!(
        profiles["selectable"],
        json!([{ "key": "family", "name": "Family" }, { "key": "mia", "name": "Mia" }])
    );
    let playing = answer(3);
    assert_eq!(playing["now"]["owner"], "private");
    assert!(playing["now"]["state"].is_string(), "{playing}");
    for withheld in ["item", "title", "stream"] {
        assert!(playing["now"].get(withheld).is_none(), "{playing}");
    }
    let (said, failed) = spoken.tool(4);
    assert!(failed && said.contains("private profile"), "{said}");
    // A private key and a key the household does not have are answered alike.
    let (dads, failed) = spoken.tool(5);
    assert!(failed, "{dads}");
    assert_eq!(spoken.tool(6), (dads.clone(), true));
    assert!(!names(&dads, "dad") && !names(&dads, "Dad"), "{dads}");
    assert_eq!(answer(7)["profile"], "mia");
    // Nor is its history, which is answered as that of a key that is no profile.
    let (history, failed) = spoken.tool(9);
    assert!(failed, "{history}");
    assert_eq!(spoken.tool(10), (history, true));
    let read = &spoken.to(8)["result"]["contents"][0]["text"];
    let read: Value = serde_json::from_str(read.as_str().unwrap()).unwrap();
    assert_eq!(read["active"]["key"], "private");

    // A switch does not stop what plays: the private profile's session goes on after the station is the family's
    // again, as it does after a private profile returns by itself, and it is still not named.
    assert!(
        command(
            &node,
            "station.switch-profile",
            &json!({ "station": "demo", "profile": "family" })
        )
        .contains("200"),
        "the local caller makes the family active again"
    );
    let after = speak(
        &node,
        &[
            call(1, "station_profile", json!({ "station": "demo" })),
            call(
                2,
                "playback_now-playing",
                json!({ "output": "browser/tab" }),
            ),
            call(3, "surface_screen", json!({ "surface": "deck" })),
        ],
    );
    // The configuration loses the private profile while its session plays: its owner, a key the household no longer
    // has, is still not named.
    forget.store(true, Ordering::SeqCst);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !forgotten.load(Ordering::SeqCst) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        forgotten.load(Ordering::SeqCst),
        "the node took the configuration"
    );
    let gone = speak(
        &node,
        &[call(
            1,
            "playback_now-playing",
            json!({ "output": "browser/tab" }),
        )],
    );
    server.stop();
    let (playing, failed) = gone.tool(1);
    assert!(!failed, "{playing}");
    let playing: Value = serde_json::from_str(&playing).unwrap();
    assert_eq!(
        (&playing["now"]["owner"], playing["now"].get("title")),
        (&json!("private"), None),
        "{playing}"
    );
    assert_eq!((after.code, after.said.as_str()), (Some(0), ""));
    let (profiles, failed) = after.tool(1);
    assert!(!failed, "{profiles}");
    let profiles: Value = serde_json::from_str(&profiles).unwrap();
    assert_eq!(profiles["active"]["key"], "family");
    let (playing, failed) = after.tool(2);
    assert!(!failed, "{playing}");
    let playing: Value = serde_json::from_str(&playing).unwrap();
    assert_eq!(
        (&playing["now"]["owner"], playing["now"].get("title")),
        (&json!("private"), None),
        "{playing}"
    );
    // The deck is the family's again and is read, but its keys say nothing of what the private profile plays.
    let (screen, failed) = after.tool(3);
    assert!(!failed, "{screen}");
    let screen: Value = serde_json::from_str(&screen).unwrap();
    let keys = screen["keys"].as_array().unwrap();
    let radio = (keys.iter()).find(|key| key["label"] == "Radio").unwrap();
    assert_eq!(
        (&radio["live"], &radio["text"]),
        (&json!("idle"), &json!("Radio"))
    );
    let now = (keys.iter())
        .find(|key| key["text"].as_str().unwrap().starts_with("now playing"))
        .unwrap();
    let live = now["live"].as_str().unwrap();
    assert!(["starting", "playing"].contains(&live), "{now}");
    assert_eq!(
        (&now["label"], &now["text"]),
        (
            &json!(""),
            &json!(format!("now playing, {live}, for private"))
        )
    );
    assert!(keys.iter().all(|key| key["tile"] == ""), "{screen}");

    // Nothing the assistant was given names the private profile or what it plays.
    for message in (spoken.messages.iter())
        .chain(&after.messages)
        .chain(&gone.messages)
    {
        let text = message.to_string();
        assert!(!text.contains("\"dad\"") && !names(&text, "Dad"), "{text}");
        assert!(!text.contains("Made-up Radio"), "{text}");
    }
}

/// Asks the node at `node` over HTTP with `headers` and an optional JSON body; the answer's head and its body as JSON.
fn http(node: &str, method: &str, path: &str, headers: &[String], body: &Value) -> (String, Value) {
    let body = match body {
        Value::Null => String::new(),
        body => body.to_string(),
    };
    let mut stream = std::net::TcpStream::connect(node).unwrap();
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {node}\r\nConnection: close\r\n");
    for header in headers {
        request.push_str(&format!("{header}\r\n"));
    }
    request.push_str(&format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    ));
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let body = serde_json::from_str(body).unwrap_or(Value::Null);
    (head.to_owned(), body)
}

/// Signs `name` in at the node at `node` and makes a token of `scopes`, as a user does in a browser; its secret.
fn make_token(node: &str, name: &str, token: &str, scopes: Value) -> String {
    let (head, session) = http(
        node,
        "POST",
        "/api/v1/commands/session.sign-in",
        &[],
        &json!({ "name": name, "password": "made-up password" }),
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let cookie = (head.lines())
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap()
        .to_owned();
    let headers = [
        format!("Cookie: {cookie}"),
        format!(
            "jukelet-anti-forgery: {}",
            session["anti-forgery"].as_str().unwrap()
        ),
        format!("Origin: http://{node}"),
    ];
    let (head, made) = http(
        node,
        "POST",
        "/api/v1/commands/token.make",
        &headers,
        &json!({ "name": token, "scopes": scopes }),
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head}: {made}");
    made["secret"].as_str().unwrap().to_owned()
}

/// Writes the secret into a file of its owner's alone, as a person keeps it for the program.
fn token_file(folder: &std::path::Path, name: &str, secret: &str) -> std::path::PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, format!("{secret}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    path
}

/// F-MCP-5, ADR 0023: with a token from its configuration, the program calls the node as the token's user, on a node
/// that takes no program of its machine without one, and offers what the token's scopes let it call. A token that may
/// read and control presses a key and stops what plays, and is not offered what needs the node's administration; one
/// that may only read is offered no command, and its press is refused before the node is asked.
#[test]
fn an_assistant_with_a_token_is_offered_what_its_scopes_allow() {
    let users = jukelet_host::users::Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let listen = jukelet_host::server::Listen {
        local: jukelet_host::server::Local::SignsIn,
        ..jukelet_host::server::Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let server = jukelet_host::server::Server::start_with(listen, move |_| {
        let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").expect("valid");
        let mut node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        node.use_users(users);
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let folder = std::env::temp_dir().join(format!("jukelet-mcp-tokens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let controls = make_token(&node, "ada", "assistant", json!(["read", "control"]));
    let reads = make_token(&node, "ada", "reader", json!(["read"]));
    let call = |id: u64, name: &str, arguments: Value| {
        modern(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    let names = |spoken: &Spoken, id: u64| -> Vec<String> {
        (spoken.to(id)["result"]["tools"].as_array().unwrap().iter())
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    };

    let controlling = speak_with(
        &node,
        Some(&token_file(&folder, "controls", &controls)),
        &[
            modern(1, "tools/list", json!({})),
            call(2, "surface_press", json!({ "surface": "deck", "key": 0 })),
            call(
                3,
                "playback_now-playing",
                json!({ "output": "browser/tab" }),
            ),
            call(4, "playback_stop", json!({ "output": "browser/tab" })),
            call(5, "account_notices", json!({})),
            call(6, "station_stop-mode", json!({ "station": "demo" })),
            call(7, "confirmation_list", json!({})),
        ],
    );
    let reading = speak_with(
        &node,
        Some(&token_file(&folder, "reads", &reads)),
        &[
            modern(1, "tools/list", json!({})),
            call(2, "surface_press", json!({ "surface": "deck", "key": 0 })),
            call(3, "node_overview", json!({})),
        ],
    );
    // Without a token, this node takes the program for nobody who has signed in.
    let without = speak(&node, &[call(1, "node_overview", json!({}))]);
    // A file that others may read is refused, and the program ends before it speaks.
    #[cfg(unix)]
    let shared = {
        use std::os::unix::fs::PermissionsExt;
        let path = token_file(&folder, "shared", &controls);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        speak_with(&node, Some(&path), &[modern(1, "ping", json!({}))])
    };
    server.stop();
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!((controlling.code, controlling.said.as_str()), (Some(0), ""));
    let offered = names(&controlling, 1);
    for tool in [
        "surface_press",
        "playback_stop",
        "node_overview",
        "history_list",
    ] {
        assert!(offered.contains(&tool.to_owned()), "{tool}: {offered:?}");
    }
    assert!(
        !offered.contains(&"account_notices".to_owned()),
        "{offered:?}"
    );
    assert_eq!(controlling.tool(2), ("done".into(), false));
    let (playing, failed) = controlling.tool(3);
    assert!(!failed, "{playing}");
    assert_eq!(
        serde_json::from_str::<Value>(&playing).unwrap()["now"]["title"],
        "Made-up Radio"
    );
    assert_eq!(controlling.tool(4), ("done".into(), false));
    let refused = &controlling.to(5)["error"]["message"];
    assert!(
        refused
            .as_str()
            .unwrap()
            .starts_with("Tool not offered: account_notices: the token"),
        "{refused}"
    );

    // F-MCP-7: what a person confirms first is offered with a token, and its call waits for that person: not an error,
    // and the answer says where a person confirms it and how to learn later what became of it.
    assert!(
        offered.contains(&"station_stop-mode".to_owned()),
        "{offered:?}"
    );
    let (waits, failed) = controlling.tool(6);
    assert!(!failed, "{waits}");
    assert!(
        waits.starts_with("Not done yet: this waits for a person"),
        "{waits}"
    );
    assert!(
        waits.contains("WebUI") && waits.contains("confirmation_list"),
        "{waits}"
    );
    let id = waits.rsplit('"').nth(1).unwrap();
    assert_eq!(id.len(), 16, "{waits}");
    let (listed, failed) = controlling.tool(7);
    assert!(!failed, "{listed}");
    let listed: Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(listed["confirmations"][0]["id"], id);
    assert_eq!(listed["confirmations"][0]["state"], "pending");

    assert_eq!((reading.code, reading.said.as_str()), (Some(0), ""));
    let offered = names(&reading, 1);
    assert!(offered.contains(&"node_overview".to_owned()), "{offered:?}");
    for command in [
        "surface_press",
        "playback_stop",
        "playback_set-volume",
        "scene_run",
        "favourite_set",
    ] {
        assert!(
            !offered.contains(&command.to_owned()),
            "{command}: {offered:?}"
        );
    }
    let refused = &reading.to(2)["error"]["message"];
    assert!(
        refused
            .as_str()
            .unwrap()
            .starts_with("Tool not offered: surface_press: the token"),
        "{refused}"
    );
    let (overview, failed) = reading.tool(3);
    assert!(!failed, "{overview}");
    assert_eq!(
        serde_json::from_str::<Value>(&overview).unwrap()["surfaces"],
        json!(["deck"])
    );

    let (said, failed) = without.tool(1);
    assert!(failed && said.contains("not-signed-in"), "{said}");

    #[cfg(unix)]
    {
        assert_ne!(shared.code, Some(0));
        assert!(shared.messages.is_empty(), "{:?}", shared.messages);
        assert!(shared.said.contains("chmod 600"), "{}", shared.said);
    }
    // The secrets are said nowhere: not to the assistant, and not on standard error.
    for spoken in [&controlling, &reading] {
        for secret in [&controls, &reads] {
            assert!(!spoken.said.contains(secret.as_str()));
            for message in &spoken.messages {
                assert!(!message.to_string().contains(secret.as_str()));
            }
        }
    }
}

/// A token's secret goes in plain HTTP; with a node that is not on this machine the program says so on standard error,
/// without the secret, and serves on.
#[test]
fn a_token_sent_off_this_machine_is_warned_of() {
    let folder = std::env::temp_dir().join(format!("jukelet-mcp-far-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let secret = "jukelet-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let token = token_file(&folder, "token", secret);
    let spoken = speak_with(
        "192.0.2.10:7878",
        Some(&token),
        &[modern(1, "ping", json!({}))],
    );
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(spoken.code, Some(0));
    assert_eq!(spoken.to(1)["result"]["resultType"], "complete");
    assert!(
        spoken.said.contains("is not on this machine") && spoken.said.contains("plain HTTP"),
        "{}",
        spoken.said
    );
    assert!(!spoken.said.contains(secret));
}

/// `jukelet mcp` kept open: lines are written to it one by one, and what it writes is read as it comes.
struct Open {
    program: std::process::Child,
    stdin: std::process::ChildStdin,
    lines: std::sync::mpsc::Receiver<Value>,
}

impl Open {
    fn start(node: &str) -> Self {
        let mut program = Command::new(env!("CARGO_BIN_EXE_jukelet"))
            .args(["mcp", "--node", node])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the program starts");
        let stdin = program.stdin.take().unwrap();
        let stdout = program.stdout.take().unwrap();
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                let message: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|error| panic!("{line:?} is not JSON: {error}"));
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        Open {
            program,
            stdin,
            lines,
        }
    }

    fn say(&mut self, line: &str) {
        writeln!(self.stdin, "{line}").unwrap();
    }

    /// The next message the program writes, within a while.
    fn next(&self) -> Value {
        self.lines
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the program writes a message")
    }

    /// The messages the program writes within `wait`.
    fn within(&self, wait: std::time::Duration) -> Vec<Value> {
        let until = std::time::Instant::now() + wait;
        let mut messages = Vec::new();
        while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(message) => messages.push(message),
                Err(_) => break,
            }
        }
        messages
    }

    /// The next notice that a resource changed, passing over the answers of the requests sent before.
    fn updated(&self) -> Value {
        loop {
            let message = self.next();
            if message["method"] == "notifications/resources/updated" {
                return message;
            }
        }
    }

    fn end(mut self) {
        drop(self.stdin);
        let status = self.program.wait().unwrap();
        assert!(status.success());
    }
}

/// F-MCP-4: what an output plays is watched, with `subscriptions/listen` of 2026-07-28 and `resources/subscribe` of
/// the revisions with `initialize`, and each change told on standard output between the answers, by the address of
/// the resource alone. A private profile's session is told as a change too, never by whose it is: a read of the
/// resource then says `private`. A cancelled listen is told nothing more.
#[test]
fn an_assistant_is_told_when_what_plays_changes() {
    let household = HOUSEHOLD.replacen(
        "  family: { name: Family, home: stories }\n",
        "  family: { name: Family, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        1,
    );
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";

    let mut modern_client = Open::start(&node);
    let listen =
        json!({ "notifications": { "resourceSubscriptions": [tab], "toolsListChanged": true } });
    modern_client.say(&modern(1, "subscriptions/listen", listen));
    let acknowledged = modern_client.next();
    assert_eq!(
        acknowledged["method"],
        "notifications/subscriptions/acknowledged"
    );
    assert_eq!(
        acknowledged["params"]["notifications"],
        json!({ "resourceSubscriptions": [tab] })
    );
    assert!(
        acknowledged.get("id").is_none(),
        "a listen is not answered while it lasts"
    );

    let mut legacy_client = Open::start(&node);
    legacy_client.say(&plain(
        1,
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "c", "version": "1" } }),
    ));
    assert_eq!(
        legacy_client.next()["result"]["capabilities"]["resources"]["subscribe"],
        true
    );
    legacy_client.say(&plain(2, "resources/subscribe", json!({ "uri": tab })));
    assert_eq!(legacy_client.next()["result"], json!({}));
    legacy_client.say(&plain(
        3,
        "resources/subscribe",
        json!({ "uri": "jukelet://queries/playback.now-playing?output=nowhere%2Fnone" }),
    ));
    assert!(
        legacy_client.next()["error"].is_object(),
        "an output the node does not have is not watched"
    );
    // The stream is followed once something is watched; a moment for it to be subscribed to.
    std::thread::sleep(std::time::Duration::from_secs(1));

    // The family plays the radio: both are told, each in its revision's words.
    assert!(
        command(
            &node,
            "surface.press",
            &json!({ "surface": "deck", "key": 0 })
        )
        .contains("200")
    );
    let told = modern_client.updated();
    assert_eq!(
        told["params"],
        json!({ "_meta": { "io.modelcontextprotocol/subscriptionId": 1 }, "uri": tab })
    );
    assert_eq!(legacy_client.updated()["params"], json!({ "uri": tab }));

    // It stops, Dad listens and plays: each change is told, by the address alone.
    assert!(command(&node, "playback.stop", &json!({ "output": "browser/tab" })).contains("200"));
    assert!(
        command(
            &node,
            "station.switch-profile",
            &json!({ "station": "demo", "profile": "dad" })
        )
        .contains("200")
    );
    assert!(
        command(
            &node,
            "surface.press",
            &json!({ "surface": "deck", "key": 0 })
        )
        .contains("200")
    );
    let changes = modern_client.within(std::time::Duration::from_secs(3));
    assert!(!changes.is_empty());
    for change in &changes {
        assert_eq!(
            change["method"], "notifications/resources/updated",
            "{change}"
        );
        assert_eq!(change["params"]["uri"], tab);
        let text = change.to_string();
        assert!(
            !names(&text, "dad") && !names(&text, "Dad") && !text.contains("Radio"),
            "{text}"
        );
    }
    // A read of the resource says whose it is as `private`.
    modern_client.say(&modern(2, "resources/read", json!({ "uri": tab })));
    let read = loop {
        let message = modern_client.next();
        if message["id"] == 2 {
            break message;
        }
    };
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    let playing: Value = serde_json::from_str(text).unwrap();
    assert_eq!(playing["now"]["owner"], "private", "{text}");
    assert!(!text.contains("Made-up Radio"), "{text}");

    // A cancelled listen is told nothing more; the legacy client unsubscribes.
    modern_client.say(
        &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } })
            .to_string(),
    );
    legacy_client.say(&plain(4, "resources/unsubscribe", json!({ "uri": tab })));
    let unsubscribed = loop {
        let message = legacy_client.next();
        if message["id"] == 4 {
            break message;
        }
    };
    assert_eq!(unsubscribed["result"], json!({}));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(command(&node, "playback.stop", &json!({ "output": "browser/tab" })).contains("200"));
    let after = modern_client.within(std::time::Duration::from_secs(2));
    assert!(after.is_empty(), "{after:?}");
    let after = legacy_client.within(std::time::Duration::from_millis(500));
    assert!(
        after
            .iter()
            .all(|message| message["method"] != "notifications/resources/updated"),
        "{after:?}"
    );
    modern_client.end();
    legacy_client.end();
    server.stop();
}

/// F-MCP-4, F-PRF-3: a client watching an output is told when what a read of it names changes without its playback,
/// as when the profile whose session plays there stops being one a station offers, with the configuration the node
/// applies; a read then says `private`.
#[test]
fn an_assistant_is_told_when_the_owner_of_a_session_stops_being_offered() {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Family, home: stories }\n",
            "  family: { name: Family, home: stories }\n  mia: { name: Mia, home: stories }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        );
    // No station offers Mia once the test says so, the next time the node wakes up.
    let without = household.replacen("[family, mia]", "[family]", 1);
    let narrow = Arc::new(AtomicBool::new(false));
    let asked = narrow.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let without = jukelet_host::config::parse(&without, "home.yaml").expect("valid");
        let tick = move |node: &mut jukelet_host::node::Node| {
            if asked.swap(false, Ordering::SeqCst) {
                node.apply(&without, &Simulators).expect("applied");
            }
        };
        Ok((node, Box::new(tick) as jukelet_host::server::Tick))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    // Mia plays, and the station listens as the family again while her session plays on.
    for (name, body) in [
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "mia" }),
        ),
        ("surface.press", json!({ "surface": "deck", "key": 0 })),
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "family" }),
        ),
    ] {
        assert!(command(&node, name, &body).contains("200"), "{name}");
    }

    let mut client = Open::start(&node);
    let read = |client: &mut Open, id: u64| -> Value {
        client.say(&modern(id, "resources/read", json!({ "uri": tab })));
        let read = loop {
            let message = client.next();
            if message["id"] == id {
                break message;
            }
        };
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    };
    assert_eq!(read(&mut client, 1)["now"]["owner"], "mia");
    let listen = json!({ "notifications": { "resourceSubscriptions": [tab] } });
    client.say(&modern(2, "subscriptions/listen", listen));
    assert_eq!(
        client.next()["method"],
        "notifications/subscriptions/acknowledged"
    );
    // The stream is followed once something is watched; a moment for it to be subscribed to, and for what it gives
    // then to be read.
    std::thread::sleep(std::time::Duration::from_secs(1));
    let early = client.within(std::time::Duration::from_millis(500));
    assert!(early.is_empty(), "{early:?}");

    narrow.store(true, Ordering::SeqCst);
    let told = client.updated();
    assert_eq!(told["params"]["uri"], tab, "{told}");
    assert_eq!(read(&mut client, 3)["now"]["owner"], "private");
    client.say(
        &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } })
            .to_string(),
    );
    client.end();
}

/// A station added after the assistant began to listen is followed too: the change that adds it, which also makes the
/// first station offer Mia no more, has the stations read again, and when the new one, the last to offer her, stops
/// offering her as well, the assistant is told that what the tab plays changed.
#[test]
fn an_assistant_is_told_of_a_station_added_while_it_listens() {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Family, home: stories }\n",
            "  family: { name: Family, home: stories }\n  mia: { name: Mia, home: stories }\n",
            1,
        )
        .replacen(
            "    default-profile: family\n",
            "    default-profile: family\n    selectable-profiles: [family, mia]\n",
            1,
        );
    // The station `kitchen` comes, with an output of its own, offering Mia, while `demo` stops offering her; then
    // `kitchen` stops too.
    let with_kitchen = |offered: &str| {
        let station = format!(
            "  kitchen:\n    surfaces:\n      - {{ plugin: virtual-surface }}\n    output: kitchen/tab\n    \
             default-profile: family\n    selectable-profiles: [{offered}]\n"
        );
        (household.replacen("[family, mia]", "[family]", 1))
            .replacen(
                "  browser: { plugin: simulated-output }\n",
                "  browser: { plugin: simulated-output }\n  kitchen: { plugin: simulated-output }\n",
                1,
            )
            .replacen("profiles:\n  family:", &format!("{station}profiles:\n  family:"), 1)
    };
    let (added, narrowed) = (with_kitchen("family, mia"), with_kitchen("family"));
    assert!(
        added.contains("kitchen:") && added.contains("[family, mia]"),
        "{added}"
    );
    let stage = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let asked = stage.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let added = jukelet_host::config::parse(&added, "home.yaml").expect("valid");
        let narrowed = jukelet_host::config::parse(&narrowed, "home.yaml").expect("valid");
        let tick = move |node: &mut jukelet_host::node::Node| match asked.swap(0, Ordering::SeqCst)
        {
            1 => drop(node.apply(&added, &Simulators).expect("applied")),
            2 => drop(node.apply(&narrowed, &Simulators).expect("applied")),
            _ => {}
        };
        Ok((node, Box::new(tick) as jukelet_host::server::Tick))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    for (name, body) in [
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "mia" }),
        ),
        ("surface.press", json!({ "surface": "deck", "key": 0 })),
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "family" }),
        ),
    ] {
        assert!(command(&node, name, &body).contains("200"), "{name}");
    }
    let mut client = Open::start(&node);
    let read = |client: &mut Open, id: u64| -> Value {
        client.say(&modern(id, "resources/read", json!({ "uri": tab })));
        let read = loop {
            let message = client.next();
            if message["id"] == id {
                break message;
            }
        };
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    };
    assert_eq!(read(&mut client, 1)["now"]["owner"], "mia");
    let listen = json!({ "notifications": { "resourceSubscriptions": [tab] } });
    client.say(&modern(2, "subscriptions/listen", listen));
    assert_eq!(
        client.next()["method"],
        "notifications/subscriptions/acknowledged"
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    let early = client.within(std::time::Duration::from_millis(500));
    assert!(early.is_empty(), "{early:?}");

    // `kitchen` offers Mia now, so her session is still named: nothing to tell.
    stage.store(1, Ordering::SeqCst);
    let quiet = client.within(std::time::Duration::from_secs(2));
    assert!(quiet.is_empty(), "{quiet:?}");
    assert_eq!(read(&mut client, 3)["now"]["owner"], "mia");

    // `kitchen` stops offering her: only its own change says so.
    stage.store(2, Ordering::SeqCst);
    let told = client.updated();
    assert_eq!(told["params"]["uri"], tab, "{told}");
    assert_eq!(read(&mut client, 4)["now"]["owner"], "private");
    client.say(
        &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } })
            .to_string(),
    );
    client.end();
}

/// A station that goes takes with it what it offered: where it was the last to offer the owner of a session, the
/// assistant is told that what the tab plays changed, though no other station's profiles did.
#[test]
fn an_assistant_is_told_when_the_last_station_to_offer_the_owner_goes() {
    let with_stations = |demo: &str, kitchen: bool| {
        let mut household = HOUSEHOLD
            .replacen(
                "  family: { name: Family, home: stories }\n",
                "  family: { name: Family, home: stories }\n  mia: { name: Mia, home: stories }\n",
                1,
            )
            .replacen(
                "    default-profile: family\n",
                &format!("    default-profile: family\n    selectable-profiles: [{demo}]\n"),
                1,
            )
            .replacen(
                "  browser: { plugin: simulated-output }\n",
                "  browser: { plugin: simulated-output }\n  kitchen: { plugin: simulated-output }\n",
                1,
            );
        if kitchen {
            household = household.replacen(
                "profiles:\n",
                "  kitchen:\n    surfaces:\n      - { plugin: virtual-surface }\n    output: kitchen/tab\n    \
                 default-profile: family\n    selectable-profiles: [family, mia]\nprofiles:\n",
                1,
            );
        }
        household
    };
    let (household, narrowed, gone) = (
        with_stations("family, mia", true),
        with_stations("family", true),
        with_stations("family", false),
    );
    assert!(
        household.contains("kitchen/tab") && !gone.contains("kitchen/tab"),
        "{household}"
    );
    let stage = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let asked = stage.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let narrowed = jukelet_host::config::parse(&narrowed, "home.yaml").expect("valid");
        let gone = jukelet_host::config::parse(&gone, "home.yaml").expect("valid");
        let tick = move |node: &mut jukelet_host::node::Node| match asked.swap(0, Ordering::SeqCst)
        {
            1 => drop(node.apply(&narrowed, &Simulators).expect("applied")),
            2 => drop(node.apply(&gone, &Simulators).expect("applied")),
            _ => {}
        };
        Ok((node, Box::new(tick) as jukelet_host::server::Tick))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let tab = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
    for (name, body) in [
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "mia" }),
        ),
        ("surface.press", json!({ "surface": "deck", "key": 0 })),
        (
            "station.switch-profile",
            json!({ "station": "demo", "profile": "family" }),
        ),
    ] {
        assert!(command(&node, name, &body).contains("200"), "{name}");
    }
    let mut client = Open::start(&node);
    let read = |client: &mut Open, id: u64| -> Value {
        client.say(&modern(id, "resources/read", json!({ "uri": tab })));
        let read = loop {
            let message = client.next();
            if message["id"] == id {
                break message;
            }
        };
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap()
    };
    assert_eq!(read(&mut client, 1)["now"]["owner"], "mia");
    let listen = json!({ "notifications": { "resourceSubscriptions": [tab] } });
    client.say(&modern(2, "subscriptions/listen", listen));
    assert_eq!(
        client.next()["method"],
        "notifications/subscriptions/acknowledged"
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    let early = client.within(std::time::Duration::from_millis(500));
    assert!(early.is_empty(), "{early:?}");
    // `demo` offers Mia no more, `kitchen` still does: nothing to tell.
    stage.store(1, Ordering::SeqCst);
    let quiet = client.within(std::time::Duration::from_secs(2));
    assert!(quiet.is_empty(), "{quiet:?}");
    // `kitchen` goes, and with it the last station to offer her.
    stage.store(2, Ordering::SeqCst);
    let told = client.updated();
    assert_eq!(told["params"]["uri"], tab, "{told}");
    assert_eq!(read(&mut client, 3)["now"]["owner"], "private");
    client.say(
        &json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2 } })
            .to_string(),
    );
    client.end();
}

/// F-MCP-4, F-PRF-3 with a token on standard input and output, as over HTTP: a screen that only a profile no station
/// offers has, Grandma's, is listed under the key the household chose, whole or in the section of the screens, and her
/// profile is not named; the node says it judged the answer for an assistant, as the program asks it for one.
#[test]
fn a_screen_of_a_profile_no_station_offers_is_listed_with_a_token() {
    let household = HOUSEHOLD
        .replacen(
            "  family: { name: Family, home: stories }\n",
            "  family: { name: Family, home: stories, screens: [stories] }\n  grandma: { name: Grandma, home: \
             grandma-audiobooks, screens: [grandma-audiobooks] }\n",
            1,
        )
        .replacen(
            "screens:\n",
            "screens:\n  grandma-audiobooks:\n    name: Audiobooks\n    placements:\n      grandma-crime: { order: \
             10, item: { source: catalogue, path: radio } }\n",
            1,
        );
    let folder = std::env::temp_dir().join(format!("jukelet-mcp-unoffered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), &household).unwrap();
    let users = jukelet_host::users::Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let listen = jukelet_host::server::Listen {
        local: jukelet_host::server::Local::SignsIn,
        ..jukelet_host::server::Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let documents = folder.clone();
    let server = jukelet_host::server::Server::start_with(listen, move |_| {
        let config = jukelet_host::config::parse(&household, "home.yaml").expect("valid");
        let mut node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        node.use_users(users);
        let mut editor = jukelet_host::config::editor::Editor::new(&documents);
        editor.start(true).map_err(|error| vec![error.message])?;
        node.set_configuration(Box::new(Kept(editor)));
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let secret = make_token(
        &node,
        "ada",
        "assistant",
        json!(["read", "control", "administration"]),
    );
    let tokens = folder.join("tokens");
    std::fs::create_dir_all(&tokens).unwrap();
    let spoken = speak_with(
        &node,
        Some(&token_file(&tokens, "assistant", &secret)),
        &[
            modern(
                1,
                "resources/read",
                json!({ "uri": "jukelet://queries/config.get" }),
            ),
            modern(
                2,
                "resources/read",
                json!({ "uri": "jukelet://queries/config.get?section=screens" }),
            ),
        ],
    );
    server.stop();
    let _ = std::fs::remove_dir_all(&folder);
    for id in [1, 2] {
        let read = spoken.to(id);
        let text = read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{read}"));
        assert!(!text.contains("Grandma"), "{id}: {text}");
        let given: Value = serde_json::from_str(text).unwrap();
        assert_eq!(given["judged-for-assistant"], true, "{id}: {text}");
        let screens: Vec<&String> = given["configuration"]["screens"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(screens, ["grandma-audiobooks", "stories"], "{id}: {text}");
    }
}

/// What changes a running node's configuration in its folder of documents, as `jukeletd` does: each change written in
/// place, with its history, and applied with the simulators.
struct Kept(jukelet_host::config::editor::Editor);

impl jukelet_host::node::Configuration for Kept {
    fn folder(&self) -> Option<std::path::PathBuf> {
        Some(self.0.folder())
    }

    fn change(
        &mut self,
        node: &mut jukelet_host::node::Node,
        change: &jukelet_api::config::Change,
        author: jukelet_host::node::Author,
    ) -> Result<Option<jukelet_host::config::editor::Stepped>, jukelet_api::error::Error> {
        (self.0.change_stepped(node, &Simulators, change, author)).map(|(_, stepped)| stepped)
    }
    fn preview(
        &mut self,
        node: &jukelet_host::node::Node,
        edits: &[jukelet_api::config::Edit],
    ) -> Result<jukelet_host::node::Previewed, jukelet_api::error::Error> {
        self.0.preview(node, edits)
    }
    fn written(
        &mut self,
        _: &jukelet_host::node::Node,
    ) -> Result<jukelet_host::config::commands::Layered, jukelet_api::error::Error> {
        self.0.written()
    }
    fn overrides(
        &mut self,
        _: &jukelet_host::node::Node,
    ) -> Result<jukelet_api::config::Overridden, jukelet_api::error::Error> {
        self.0.overrides()
    }
    fn current(
        &mut self,
        node: &jukelet_host::node::Node,
    ) -> Result<jukelet_api::config::Current, jukelet_api::error::Error> {
        self.0.current(node.config().configuration_history)
    }
    fn history(
        &mut self,
        node: &jukelet_host::node::Node,
        after: Option<&str>,
    ) -> Result<jukelet_api::config::Steps, jukelet_api::error::Error> {
        self.0.history(node.config().configuration_history, after)
    }
    fn last_step(
        &mut self,
        who: &jukelet_api::audit::Who,
        session: Option<&str>,
    ) -> Result<(String, Vec<Vec<String>>), jukelet_api::error::Error> {
        self.0.last_step(who, session)
    }
    fn take_back(
        &mut self,
        node: &mut jukelet_host::node::Node,
        steps: jukelet_host::node::TakeBack,
        author: jukelet_host::node::Author,
    ) -> Result<(), jukelet_api::error::Error> {
        (self.0.take_back(node, &Simulators, &steps, author)).map(|_| ())
    }
    fn delete_history(
        &mut self,
        node: &jukelet_host::node::Node,
    ) -> Result<(), jukelet_api::error::Error> {
        self.0.delete_history(node.config().configuration_history)
    }
}

/// S-05 over standard input and output: the assistant reads a screen, asks what adding a tile would change, adds it,
/// finds it on the screen and takes it back with `config_undo`; the household's document is as it was written.
#[test]
fn an_assistant_adds_a_tile_and_takes_it_back() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("mcp-bridge-tiles");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let files = folder.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::Layers::read(&files)
            .and_then(|layers| layers.config())
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = jukelet_host::node::Node::start(&config, &Simulators, None)?;
        let editor = jukelet_host::config::editor::Editor::new(&files);
        node.set_configuration(Box::new(Kept(editor)));
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let call = |id: u64, name: &str, arguments: Value| {
        modern(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    };
    let adding = json!({
        "screen": "stories",
        "content": { "action": { "do": "say.time" } },
        "label": "Time",
        "at": { "before": "radio" },
        "session": "assistant",
    });
    let mut preview = adding.clone();
    preview["dry-run"] = json!(true);

    let spoken = speak(
        &node,
        &[
            call(1, "tile_add", preview),
            call(2, "tile_add", adding),
            call(3, "screen_get", json!({ "screen": "stories" })),
            call(4, "config_undo", json!({ "session": "assistant" })),
            call(5, "screen_get", json!({ "screen": "stories" })),
        ],
    );
    assert_eq!((spoken.code, spoken.said.as_str()), (Some(0), ""));
    let answer = |id| {
        let (text, failed) = spoken.tool(id);
        assert!(!failed, "{id}: {text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let previewed = answer(1);
    assert_eq!(
        (previewed["key"].as_str(), previewed["made"].as_bool()),
        (Some("time"), Some(false))
    );
    assert!(
        previewed["patch"]
            .as_str()
            .unwrap()
            .contains("+      time:")
    );
    let made = answer(2);
    assert_eq!(made["made"], true);
    let tiles = |screen: Value| -> Vec<String> {
        (screen["tiles"].as_array().unwrap().iter())
            .map(|tile| tile["tile"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(tiles(answer(3)), ["time", "radio"]);
    assert_eq!(answer(4), made["step"]);
    assert_eq!(tiles(answer(5)), ["radio"]);
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        HOUSEHOLD
    );
    server.stop();
}

/// Whether `text` holds `word` as a word of its own: not within a longer run of letters and digits, as an identifier
/// of a revision or a step may hold it by chance (`35fd5b00a2dad9…`).
fn names(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}
