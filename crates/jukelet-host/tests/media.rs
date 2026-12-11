//! The file server (ADR 0015): a local file reaches an output that only fetches HTTP.

mod common;

use common::*;
use jukelet_domain::id::Slug;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_api::types::{HttpStream, LocalFile, PlayableForm};
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The simulators, with a source whose one item is a file on disk, or a stream if one is named.
struct WithFile {
    simulators: Simulators,
    file: PathBuf,
    stream: Option<String>,
}

impl Plugins for WithFile {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        let form = match &self.stream {
            Some(url) => PlayableForm::HttpStream(HttpStream {
                url: url.clone(),
                encoding: Default::default(),
                live: true,
            }),
            None => PlayableForm::LocalFile(LocalFile {
                path: self.file.to_str().unwrap().into(),
                encoding: Default::default(),
            }),
        };
        Ok(Box::new(SimulatedSource::new(vec![Entry::track(
            "sam/1",
            "Wielki pożar",
            form,
        )])))
    }
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.simulators.output(plugin, settings, host)
    }
    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.simulators.surface(plugin, settings, host)
    }
}

/// A file of a thousand bytes whose content says where each byte is.
fn fixture(test: &str) -> (PathBuf, Vec<u8>) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("media")
        .join(test)
        .join("Stories for children");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Wielki pożar.MP3");
    let bytes: Vec<u8> = (0..1000u32).map(|index| (index % 251) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();
    (file, bytes)
}

/// A server whose simulated output is a browser tab that fetches HTTP only. The address the output was handed
/// appears in the returned cell once the key has been pressed.
fn serve(file: PathBuf) -> (Server, Arc<Mutex<Option<String>>>) {
    serve_with(file, None)
}

/// As [`serve`], with a listener for media at `media` besides the API's.
fn serve_with(
    file: PathBuf,
    media: Option<std::net::SocketAddr>,
) -> (Server, Arc<Mutex<Option<String>>>) {
    serve_any(file, None, media, None, None)
}

/// As [`serve`], with a stream at `url` for the source's one item.
fn serve_stream(url: String) -> (Server, Arc<Mutex<Option<String>>>) {
    serve_any(PathBuf::new(), Some(url), None, None, None)
}

/// As [`serve_with`] a listener for media, with the node's log at its detailed level, its lines kept in `lines` as
/// the node gives them.
fn serve_logged(
    file: PathBuf,
    lines: Arc<Mutex<Vec<String>>>,
) -> (Server, Arc<Mutex<Option<String>>>) {
    serve_any(
        file,
        None,
        Some("127.0.0.1:0".parse().unwrap()),
        Some(lines),
        None,
    )
}

/// As [`serve_any`], where `found` holds the address the machine has on its local network, if any.
fn serve_any(
    file: PathBuf,
    stream: Option<String>,
    media: Option<std::net::SocketAddr>,
    lines: Option<Arc<Mutex<Vec<String>>>>,
    found: Option<Arc<Mutex<Option<std::net::IpAddr>>>>,
) -> (Server, Arc<Mutex<Option<String>>>) {
    let handed = Arc::new(Mutex::new(None));
    let seen = handed.clone();
    let pages = jukelet_host::server::Pages::None;
    let server =
        Server::start_with_media("127.0.0.1:0".parse().unwrap(), pages, media, move |media| {
            // An output that fetches plain HTTP only, so that a stream of HTTPS goes through the proxy.
            let household = HOUSEHOLD.replace(
                "browser: { plugin: simulated-output }",
                "browser: { plugin: simulated-output, settings: { https: false } }",
            );
            assert_ne!(household, HOUSEHOLD);
            let config = jukelet_host::config::parse(&household, "home.yaml")
                .expect("the household is valid");
            let plugins = WithFile {
                simulators: Simulators::default(),
                file,
                stream,
            };
            let mut node = Node::start(&config, &plugins, Some(media))?;
            node.log_in_detail(lines.is_some());
            if let Some(found) = found {
                node.find_address_with(move || *found.lock().unwrap());
            }
            let output = plugins
                .simulators
                .output
                .borrow()
                .clone()
                .expect("the output was created");
            let tick = move || {
                output.borrow_mut().tick();
                let output = output.borrow();
                if let Some(PlayableForm::HttpStream(stream)) =
                    output.taken("tab").map(|request| &request.form)
                {
                    *seen.lock().unwrap() = Some(stream.url.clone());
                }
            };
            let kept = move |node: &mut Node| {
                if let Some(lines) = &lines {
                    lines.lock().unwrap().extend(node.take_lines());
                }
            };
            Ok((
                node,
                Box::new(move |node: &mut Node| {
                    tick();
                    kept(node);
                }) as Tick,
            ))
        })
        .expect("the server starts");
    (server, handed)
}

/// Presses the tile of the file and returns the path of the address the output was handed.
fn play(server: &Server, handed: &Mutex<Option<String>>) -> String {
    let at = server.address();
    let pressed = post(
        at,
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    loop {
        if let Some(url) = handed.lock().unwrap().clone() {
            let path = url
                .strip_prefix(&format!("http://{at}"))
                .expect("the address is this server's");
            return path.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the output was handed nothing"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_local_file_is_handed_to_an_http_output_as_an_address_of_this_server() {
    let (file, bytes) = fixture("whole");
    let (server, handed) = serve(file);
    let path = play(&server, &handed);

    // The address says nothing about the node's folders, and keeps the extension for players that go by it.
    let name = path
        .strip_prefix("/media/")
        .expect("local files are under /media");
    assert!(name.ends_with(".mp3"), "{name}");
    assert_eq!(name.len(), 32 + 4);
    assert!(!name.contains("Stories") && !name.contains('/'), "{name}");

    let whole = get(server.address(), &path);
    assert_eq!(whole.status, 200);
    assert!(
        whole.head.contains("content-type: audio/mpeg"),
        "{}",
        whole.head
    );
    assert!(
        whole.head.contains("accept-ranges: bytes"),
        "{}",
        whole.head
    );
    assert!(
        whole.head.contains("content-length: 1000"),
        "{}",
        whole.head
    );
    assert_eq!(whole.body, bytes);

    // The tile follows the simulated output as with any stream.
    let playing = get(
        server.address(),
        "/api/v1/queries/playback.now-playing?output=browser/tab",
    )
    .json();
    assert_eq!(playing["now"]["title"], "Wielki pożar");
}

#[test]
fn each_request_of_a_file_is_in_the_detailed_log_with_what_it_was_sent() {
    let (file, _) = fixture("logged");
    // A file larger than what a connection holds on the systems the tests run on, so that a client that closes early
    // is seen to.
    std::fs::write(&file, vec![7u8; 64 * 1024 * 1024]).unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let (server, handed) = serve_logged(file, lines.clone());
    let media = server.media_address().unwrap();
    let pressed = post(
        server.address(),
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    let url = loop {
        if let Some(url) = handed.lock().unwrap().clone() {
            break url;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the output was handed nothing"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let path = url
        .strip_prefix(&format!("http://{media}"))
        .unwrap()
        .to_owned();
    let name = path.strip_prefix("/media/").unwrap();
    let shown = format!("/media/{}….mp3", &name[..8]);
    let part = request(media, "GET", &path, &["Range: bytes=10-19"], "");
    assert_eq!(part.status, 206);
    {
        use std::io::{Read, Write};
        let address = media;
        let mut early = std::net::TcpStream::connect(address).unwrap();
        write!(early, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
        let mut head = [0u8; 1024];
        early.read_exact(&mut head).unwrap();
    }
    let ends = |lines: &[String]| {
        (lines.iter())
            .filter(|line| line.contains(" bytes sent in "))
            .count()
    };
    let start = Instant::now();
    while ends(&lines.lock().unwrap()) < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{:#?}",
            lines.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let lines = lines.lock().unwrap().clone();
    let said: Vec<&String> = (lines.iter())
        .filter(|line| line.starts_with("the media server"))
        .collect();
    assert_eq!(said.len(), 4, "{lines:#?}");
    assert_eq!(
        *said[0],
        format!("the media server: 127.0.0.1 asks for {shown}, bytes=10-19")
    );
    assert!(
        said[1].starts_with(&format!(
            "the media server: 127.0.0.1 asks for {shown}, bytes=10-19: answered 206 Partial Content, bytes \
             10-19/67108864; 10 bytes sent in "
        )) && said[1].ends_with(" s, all of it"),
        "{said:#?}"
    );
    assert_eq!(
        *said[2],
        format!("the media server: 127.0.0.1 asks for {shown}")
    );
    assert!(
        said[3].starts_with(&format!(
            "the media server: 127.0.0.1 asks for {shown}: answered 200 OK; "
        )) && said[3].ends_with(" s, then the client closed it"),
        "{said:#?}"
    );
    // The name that would fetch the file is in no line.
    assert!(lines.iter().all(|line| !line.contains(name)), "{lines:#?}");
}

#[test]
fn a_player_can_seek_with_byte_ranges() {
    let (file, bytes) = fixture("ranges");
    let (server, handed) = serve(file);
    let path = play(&server, &handed);
    let range = |header: &str| {
        request(
            server.address(),
            "GET",
            &path,
            &[&format!("Range: {header}")],
            "",
        )
    };

    let cases: [(&str, &str, &[u8]); 5] = [
        ("bytes=10-19", "bytes 10-19/1000", &bytes[10..20]),
        ("bytes=990-", "bytes 990-999/1000", &bytes[990..]),
        ("bytes=-5", "bytes 995-999/1000", &bytes[995..]),
        ("bytes=0-99999", "bytes 0-999/1000", &bytes[..]),
        ("bytes=999-999", "bytes 999-999/1000", &bytes[999..]),
    ];
    for (header, content_range, expected) in cases {
        let part = range(header);
        assert_eq!(part.status, 206, "{header}");
        assert!(
            part.head
                .contains(&format!("content-range: {content_range}")),
            "{header}: {}",
            part.head
        );
        assert!(
            part.head
                .contains(&format!("content-length: {}", expected.len())),
            "{header}: {}",
            part.head
        );
        assert_eq!(part.body, expected, "{header}");
    }

    // What the file does not have.
    for header in [
        "bytes=1000-",
        "bytes=5-2",
        "bytes=-0",
        "bytes=abc-",
        "lines=1-2",
    ] {
        let refused = range(header);
        assert_eq!(refused.status, 416, "{header}");
        assert!(
            refused.head.contains("content-range: bytes */1000"),
            "{header}: {}",
            refused.head
        );
    }
}

#[test]
fn only_what_was_played_is_served() {
    let (file, _) = fixture("guard");
    let (server, handed) = serve(file.clone());
    let at = server.address();
    let missing = |path: &str| {
        let reply = get(at, path);
        assert_eq!(
            (reply.status, reply.json()["reason"].as_str()),
            (400, Some("no-such-media")),
            "{path}"
        );
    };

    // Before the household played it, the file has no address; guessing a path gives nothing.
    missing("/media/00000000000000000000000000000000.mp3");
    missing(&format!(
        "/media/{}",
        file.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .replace(' ', "%20")
    ));
    missing("/media/..%2F..%2F..%2Fetc%2Fpasswd");
    let nested = get(at, "/media/a/b");
    assert_eq!(nested.json()["reason"], "no-such-path");

    let path = play(&server, &handed);
    assert_eq!(get(at, &path).status, 200);

    // Another site cannot make a browser fetch it.
    assert_eq!(
        request(at, "GET", &path, &["Origin: http://evil.example"], "").status,
        403
    );

    // A file that was deleted since is gone here too.
    std::fs::remove_file(&file).unwrap();
    missing(&path);
}

#[test]
fn a_node_without_a_server_cannot_serve_a_file() {
    // The same household, started without a media address: the browser tab cannot be given the file.
    let (file, _) = fixture("no-server");
    let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = WithFile {
        simulators: Simulators::default(),
        file,
        stream: None,
    };
    let mut node = Node::start(&config, &plugins, None).unwrap();
    let surface = plugins.simulators.surface.borrow().clone().unwrap();
    node.take_events();
    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    let events = node.take_events();
    assert!(
        matches!(
            &events[..],
            [jukelet_core::Event::PlayRefused {
                reason: jukelet_core::Refusal::NotPlayable(_),
                ..
            }]
        ),
        "{events:?}"
    );
}

/// A listener for media on the local network (D1): the output is handed an address there, the file is served there,
/// and nothing else is: not the API, not a name the node did not hand out (decision D1 of `plan-0.1.md`).
#[test]
fn a_listener_for_media_serves_the_files_handed_out_and_nothing_else() {
    let (file, bytes) = fixture("listener");
    let (server, handed) = serve_with(file, Some("127.0.0.1:0".parse().unwrap()));
    let media = server
        .media_address()
        .expect("the server listens for media");
    assert_ne!(media, server.address());
    let pressed = post(
        server.address(),
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    let url = loop {
        if let Some(url) = handed.lock().unwrap().clone() {
            break url;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the output was handed nothing"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let path = url
        .strip_prefix(&format!("http://{media}"))
        .unwrap_or_else(|| panic!("{url} is an address of the media listener"));
    let fetched = get(media, path);
    assert_eq!(
        (fetched.status, fetched.body.as_slice()),
        (200, bytes.as_slice())
    );
    assert_eq!(get(media, "/api/v1/queries/node.overview").status, 404);
    assert_eq!(get(media, "/").status, 404);
    assert_eq!(
        get(media, "/media/00000000000000000000000000000000.mp3").status,
        400
    );
}

/// A listener of every interface is named to outputs by the address this machine has on its local network when a file
/// is handed out, never by the unspecified one: a node starts before the network gives it an address, refuses a file
/// while it has none and says why, and hands the file out once it has one.
#[test]
fn a_listener_on_every_interface_is_named_when_a_file_is_handed_out() {
    let (file, _) = fixture("every-interface");
    let found = Arc::new(Mutex::new(None));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let (server, handed) = serve_any(
        file,
        None,
        Some("0.0.0.0:0".parse().unwrap()),
        Some(lines.clone()),
        Some(found.clone()),
    );
    let port = server.media_address().unwrap().port();
    assert_ne!(port, 0);

    let pressed = post(
        server.address(),
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    while !lines
        .lock()
        .unwrap()
        .iter()
        .any(|line| line.contains("no address on the local network now"))
    {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            lines.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*handed.lock().unwrap(), None);

    // A made-up address of a private network.
    *found.lock().unwrap() = Some("10.0.0.7".parse().unwrap());
    let pressed = post(
        server.address(),
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    let url = loop {
        if let Some(url) = handed.lock().unwrap().clone() {
            break url;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the output was handed nothing: {:?}",
            lines.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        url.starts_with(&format!("http://10.0.0.7:{port}/media/")),
        "{url}"
    );
    server.stop();
}

/// The address the program says for a listener of every interface is this machine's on a local network, or the
/// unspecified one while it has none; never the loopback.
#[test]
fn a_listener_on_every_interface_is_said_by_a_local_address() {
    let (file, _) = fixture("every-interface-said");
    let (server, _) = serve_with(file, Some("0.0.0.0:0".parse().unwrap()));
    let said = server.media_address().unwrap();
    assert!(!said.ip().is_loopback(), "{said}");
    assert_ne!(said.port(), 0);
    server.stop();
}

/// A download that a speaker holds open without reading, as a paused one, does not keep the server from stopping.
#[test]
fn an_open_download_does_not_hold_the_server_when_it_stops() {
    use std::io::Write;
    let (file, _) = fixture("held-open");
    // A file large enough to fill what the connection holds.
    std::fs::write(&file, vec![7u8; 8 * 1024 * 1024]).unwrap();
    let (server, handed) = serve_with(file, Some("127.0.0.1:0".parse().unwrap()));
    let media = server.media_address().unwrap();
    let pressed = post(
        server.address(),
        "/api/v1/commands/surface.press",
        json!({ "surface": "deck", "key": 0 }),
    );
    assert_eq!(pressed.status, 200);
    let start = Instant::now();
    let url = loop {
        if let Some(url) = handed.lock().unwrap().clone() {
            break url;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the output was handed nothing"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let path = url
        .strip_prefix(&format!("http://{media}"))
        .unwrap()
        .to_owned();
    let mut held = std::net::TcpStream::connect(media).unwrap();
    write!(held, "GET {path} HTTP/1.1\r\nHost: {media}\r\n\r\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let stopping = Instant::now();
    server.stop();
    assert!(
        stopping.elapsed() < Duration::from_secs(4),
        "stopped after {:?}",
        stopping.elapsed()
    );
    drop(held);
}

/// A server of HTTPS on this machine, with the certificate of the tests, that answers every request with `body` as a
/// radio station would, and keeps the head of each request it was sent, in lower case.
fn https_station(body: Vec<u8>) -> (u16, Arc<Mutex<Vec<String>>>) {
    https_station_of("audio/mpeg", body)
}

/// As [`https_station`], with this type of content.
fn https_station_of(kind: &'static str, body: Vec<u8>) -> (u16, Arc<Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let certificate =
        rustls::pki_types::CertificateDer::from(include_bytes!("fixtures/tls/server.der").to_vec());
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(
        include_bytes!("fixtures/tls/server-key.der")
            .to_vec()
            .into(),
    );
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![certificate], key)
    .unwrap();
    let config = Arc::new(config);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let heads = Arc::new(Mutex::new(Vec::new()));
    let kept = heads.clone();
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let Ok(connection) = connection else { continue };
            let session = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut stream = rustls::StreamOwned::new(session, connection);
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            kept.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&head).to_lowercase());
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nicy-name: Radio Test\r\n\
                 icy-metaint: 8192\r\nX-Other: hidden\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.write_all(&body);
            stream.conn.send_close_notify();
            let _ = stream.flush();
        }
    });
    (port, heads)
}

/// An HTTPS stream is handed to an output that fetches plain HTTP only as an address of this server, which opens the
/// stream and passes on its status, the headers a player needs and its bytes (ADR 0015, row C3b of the plan).
#[test]
fn an_https_stream_is_served_again_as_plain_http() {
    jukelet_host::reach_a_test_server(include_bytes!("fixtures/tls/authority.der"));
    let bytes: Vec<u8> = (0..50_000u32).map(|index| (index % 253) as u8).collect();
    let (port, heads) = https_station(bytes.clone());
    let (server, handed) = serve_stream(format!("https://127.0.0.1:{port}/live.mp3"));
    let path = play(&server, &handed);
    assert!(path.starts_with("/media/"), "{path}");

    let reply = request(server.address(), "GET", &path, &["Icy-MetaData: 1"], "");
    assert_eq!(reply.status, 200, "{}", reply.head);
    assert_eq!(reply.body, bytes);
    assert!(
        reply.head.contains("content-type: audio/mpeg"),
        "{}",
        reply.head
    );
    assert!(
        reply.head.contains("icy-name: radio test"),
        "{}",
        reply.head
    );
    assert!(reply.head.contains("icy-metaint: 8192"), "{}", reply.head);
    assert!(!reply.head.contains("x-other"), "{}", reply.head);
    let asked = heads.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with("get /live.mp3 http/1.1"),
        "{}",
        asked[0]
    );
    assert!(asked[0].contains("icy-metadata: 1"), "{}", asked[0]);
    assert!(asked[0].contains("user-agent: jukelet/"), "{}", asked[0]);
    server.stop();
}

/// A stream whose server cannot be reached is answered with a refusal that says so, not with silence.
#[test]
fn a_stream_that_cannot_be_opened_is_refused() {
    // The client is made once for the process, by whichever test opens a stream first.
    jukelet_host::reach_a_test_server(include_bytes!("fixtures/tls/authority.der"));
    // A port that nothing listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let (server, handed) = serve_stream(format!("https://127.0.0.1:{port}/live.mp3"));
    let path = play(&server, &handed);
    let reply = get(server.address(), &path);
    assert_eq!(reply.status, 503, "{}", reply.head);
    // Refused by the server's machine, not by the proxy's check of addresses, which the tests lift.
    assert!(!String::from_utf8_lossy(&reply.body).contains("host not found"));
    assert!(
        String::from_utf8_lossy(&reply.body).contains("stream-unreachable"),
        "{:?}",
        String::from_utf8_lossy(&reply.body)
    );
    server.stop();
}

/// A stream that turns out to be a playlist of HLS is refused, not passed on, and a request from a proxy of Jukelet,
/// as a redirect to the node's own address would make, is not fetched again (found by the review of C3b).
#[test]
fn a_playlist_and_a_loop_are_refused() {
    jukelet_host::reach_a_test_server(include_bytes!("fixtures/tls/authority.der"));
    let (port, _) = https_station_of("application/vnd.apple.mpegurl", b"#EXTM3U\n".to_vec());
    let (server, handed) = serve_stream(format!("https://127.0.0.1:{port}/live"));
    let path = play(&server, &handed);
    let playlist = get(server.address(), &path);
    assert_eq!(playlist.status, 503, "{}", playlist.head);
    assert!(String::from_utf8_lossy(&playlist.body).contains("HLS"));
    let looped = request(
        server.address(),
        "GET",
        &path,
        &["User-Agent: Jukelet/0.0.0"],
        "",
    );
    assert_eq!(looped.status, 400, "{}", looped.head);
    assert!(String::from_utf8_lossy(&looped.body).contains("proxy-loop"));
    server.stop();
}
