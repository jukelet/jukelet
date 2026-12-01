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
use jukelet_plugin_api::types::{LocalFile, PlayableForm};
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The simulators, with a source whose one item is a file on disk.
struct WithFile {
    simulators: Simulators,
    file: PathBuf,
}

impl Plugins for WithFile {
    fn source(&self, _: &Slug, _: &Settings) -> Result<Box<dyn Source>, String> {
        let form = PlayableForm::LocalFile(LocalFile {
            path: self.file.to_str().unwrap().into(),
            encoding: Default::default(),
        });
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
    let handed = Arc::new(Mutex::new(None));
    let seen = handed.clone();
    let pages = jukelet_host::server::Pages::None;
    let server =
        Server::start_with_media("127.0.0.1:0".parse().unwrap(), pages, media, move |media| {
            let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml")
                .expect("the household is valid");
            let plugins = WithFile {
                simulators: Simulators::default(),
                file,
            };
            let node = Node::start(&config, &plugins, Some(media))?;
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
            Ok((node, Box::new(move |_: &mut Node| tick()) as Tick))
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

/// An address of every interface is named to outputs by an address of this machine on a local network, never by the
/// unspecified one; a machine without such an address refuses to start, and says why.
#[test]
fn a_listener_on_every_interface_is_named_by_a_local_address() {
    let (file, _) = fixture("every-interface");
    let pages = jukelet_host::server::Pages::None;
    let started = Server::start_with_media(
        "127.0.0.1:0".parse().unwrap(),
        pages,
        Some("0.0.0.0:0".parse().unwrap()),
        move |media| {
            let config = jukelet_host::config::parse(HOUSEHOLD, "home.yaml").unwrap();
            let plugins = WithFile {
                simulators: Simulators::default(),
                file,
            };
            let node = Node::start(&config, &plugins, Some(media))?;
            Ok((node, Box::new(|_: &mut Node| {}) as Tick))
        },
    );
    match started {
        Ok(server) => {
            let named = server.media_address().unwrap();
            assert!(
                !named.ip().is_unspecified() && !named.ip().is_loopback(),
                "{named}"
            );
            server.stop();
        }
        Err(problems) => assert!(
            problems
                .iter()
                .any(|problem| problem.contains("name an address of its own")),
            "{problems:?}"
        ),
    }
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
