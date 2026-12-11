//! The artwork of items at the addresses their sources name is fetched several pictures at once (row C1 of
//! `plan-0.4.md`, 2026-12-07). A file of its own: it lets the node's client reach a server on this machine, which the
//! other tests must not.

mod common;

use common::*;
use jukelet_domain::id::Slug;
use jukelet_host::node::{Node, Plugins, Settings};
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_api::types::{
    AccountId, Artwork, Error, ExternalId, Item, ItemKind, ItemPage, Page, Picture, PlayableForm,
};
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A home screen with four items of the simulated catalogue.
const DOCUMENT: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam } }
      episode: { order: 20, item: { source: catalogue, path: sam/1 } }
      trojka: { order: 30, item: { source: catalogue, path: trojka } }
      album: { order: 40, item: { source: catalogue, path: album } }
"#;

/// The simulators, with every item's artwork at an address of `server`, its name ending in `cover`.
struct Addressed {
    inner: Simulators,
    server: String,
    cover: &'static str,
}

impl Plugins for Addressed {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        let inner = self.inner.source(plugin, settings)?;
        Ok(Box::new(AtAddress {
            inner,
            server: self.server.clone(),
            cover: self.cover,
        }))
    }
    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.inner.output(plugin, settings, host)
    }
    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.inner.surface(plugin, settings, host)
    }
}

struct AtAddress {
    inner: Box<dyn Source>,
    server: String,
    cover: &'static str,
}

impl Source for AtAddress {
    fn roots(&mut self, account: Option<AccountId>) -> Result<Vec<Item>, Error> {
        self.inner.roots(account)
    }
    fn get(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Item, Error> {
        let mut item = self.inner.get(id.clone(), account)?;
        let name = id.replace('/', "-");
        item.artwork = Some(Artwork::Url(format!(
            "{}/{name}{}.png",
            self.server, self.cover
        )));
        Ok(item)
    }
    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.inner.children(id, page, account)
    }
    fn forms(
        &mut self,
        id: ExternalId,
        account: Option<AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        self.inner.forms(id, account)
    }
    fn artwork(&mut self, id: ExternalId, account: Option<AccountId>) -> Result<Picture, Error> {
        self.inner.artwork(id, account)
    }
    fn search(
        &mut self,
        query: String,
        kinds: Vec<ItemKind>,
        page: Page,
        account: Option<AccountId>,
    ) -> Result<ItemPage, Error> {
        self.inner.search(query, kinds, page, account)
    }
    fn set_favourite(
        &mut self,
        id: ExternalId,
        favourite: bool,
        account: Option<AccountId>,
    ) -> Result<(), Error> {
        self.inner.set_favourite(id, favourite, account)
    }
}

/// A PNG file of one pixel.
fn dot() -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[10, 20, 30, 255]).unwrap();
    writer.finish().unwrap();
    file
}

/// How many requests a server of pictures has under way, and the most it had at once, with the signal that one came.
type Counts = Arc<(Mutex<(usize, usize)>, Condvar)>;

/// A server of pictures that answers none until `together` are asked of it at the same time, or ten seconds have
/// passed; it says how many it was asked at once at most.
fn server(together: usize) -> (String, Counts) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let came: Counts = Arc::default();
    let counted = came.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let came = came.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                    line.clear();
                }
                let (counts, signal) = &*came;
                let mut counts = counts.lock().unwrap();
                counts.0 += 1;
                counts.1 = counts.1.max(counts.0);
                signal.notify_all();
                let wait = Duration::from_secs(10);
                let (mut counts, _) = (signal
                    .wait_timeout_while(counts, wait, |counts| counts.1 < together))
                .unwrap();
                counts.0 -= 1;
                drop(counts);
                let body = dot();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    (address, counted)
}

#[test]
fn the_pictures_of_a_screen_are_fetched_four_at_once() {
    jukelet_host::http::reach_this_machine();
    let (address, came) = server(jukelet_host::pictures::ARTWORK_FETCHES);
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("artwork-fetches");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let plugins = Addressed {
        inner: Simulators::default(),
        server: address,
        cover: "",
    };
    let config = jukelet_host::config::parse(DOCUMENT, "home.yaml").unwrap();
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let mut node = Node::start_cached(&folder, store, cache, &config, &plugins, None).unwrap();
    // The server answers when four pictures are asked of it together; one at a time, it would wait ten seconds for
    // each.
    let began = Instant::now();
    while came.0.lock().unwrap().1 < 4 && began.elapsed() < Duration::from_secs(8) {
        node.advance(Duration::from_millis(20));
        node.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        came.0.lock().unwrap().1,
        4,
        "pictures asked of the server at once"
    );
}

/// A server of pictures that answers each at once, and counts them.
fn counting_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let fetched = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = fetched.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                line.clear();
            }
            fetched.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = dot();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    (address, counted)
}

/// A node that starts again takes the pictures its cache kept from the run before, also of items whose source gives
/// no lifetime and is asked for them again, rather than fetch them again (D230: what is not needed is not fetched).
/// A picture whose source names another address now is fetched from there: the one kept is not that one.
#[test]
fn a_restart_takes_the_pictures_the_cache_kept_without_fetching_them() {
    jukelet_host::http::reach_this_machine();
    let (address, fetched) = counting_server();
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("artwork-kept");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let plugins = Addressed {
        inner: Simulators::default(),
        server: address,
        cover: "",
    };
    let config = jukelet_host::config::parse(DOCUMENT, "home.yaml").unwrap();
    // A run lasts at least `least`, and until the cache keeps the picture of each item from the address its source
    // names now. The server counts a picture as it is asked for, and the node keeps it a moment after the answer: a
    // run that ended on the server's count could let the node go before it kept the last picture, which the next run
    // would then fetch again.
    let run = |plugins: &Addressed, least: Duration| {
        let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
        let store = Box::new(jukelet_core::storage::MemoryStore::default());
        let mut node =
            Node::start_cached(&folder, store, cache.clone(), &config, plugins, None).unwrap();
        let kept = || {
            config.items.iter().all(|item| {
                let name = item.external.replace('/', "-");
                let url = format!("{}/{name}{}.png", plugins.server, plugins.cover);
                cache.has_artwork_from(item.id, Some(&url))
            })
        };
        let began = Instant::now();
        while began.elapsed() < least || (!kept() && began.elapsed() < Duration::from_secs(20)) {
            node.advance(Duration::from_millis(20));
            node.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(kept(), "the cache keeps each picture");
    };
    run(&plugins, Duration::ZERO);
    assert_eq!(
        fetched.load(std::sync::atomic::Ordering::SeqCst),
        4,
        "the first run fetches each"
    );
    // Long enough for a node that fetches to have asked for each picture.
    run(&plugins, Duration::from_secs(2));
    assert_eq!(
        fetched.load(std::sync::atomic::Ordering::SeqCst),
        4,
        "the restart fetches none"
    );
    // The covers move to new addresses: each is fetched again.
    let moved = Addressed {
        cover: "-new",
        ..plugins
    };
    run(&moved, Duration::ZERO);
    assert_eq!(
        fetched.load(std::sync::atomic::Ordering::SeqCst),
        8,
        "the restart fetches each from its new address"
    );
}
