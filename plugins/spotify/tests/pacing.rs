//! How long the screens of a household take to be described and drawn, how long a press waits meanwhile, and how
//! many requests an idle node makes: the plugin's own code against a stand-in for the Web API on this machine that
//! takes a set time over every request, asked as the node asks it.
//!
//! The node is followed here, not run: it asks every placed item at its start, those it could not have again after
//! `DESCRIBE_SOON` and then every `DESCRIBE_AGAIN`, and all of them every `DESCRIBE_EVERY`, `DESCRIBE_AT_ONCE` a
//! tick; a source that answers `rate-limited` is asked nothing for as long as it says (D172); a list a press opens is
//! waited for `LISTING_WAIT`, and refused after; the picture of an item is fetched once its description names it, by
//! as many fetches at once as the node has (`node.rs` and `pictures.rs` of `jukelet-host`). The figures are measured
//! by hand, not checked:
//!
//! ```text
//! cargo test -p jukelet-plugin-spotify --test pacing -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `JUKELET_PACING=before` asks as the node asked before the items in sight came first: in the configuration's
//! order, one picture at a time, and what the cache kept is not trusted. The plugin is the one this file is built
//! with: for the figures of the plugin before, this file and `tests/common/mod.rs` are copied into a checkout of
//! the commit before (`git worktree add --detach <folder> <commit>`) and run there with `JUKELET_PACING=before`,
//! which is how section 4 of `plan-0.4.md` measured them. The start runs the plugin's worker on the time of this
//! machine; the idle hours run it without its worker, answering on the caller's thread, on a made-up clock. The
//! answers are made up, with made-up identifiers and addresses.

mod common;

use common::{ACCOUNT, Host, Route, Shared, exchange};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Error, Page};
use jukelet_plugin_spotify::Spotify;
use jukelet_plugin_spotify::client::Client;
use jukelet_plugin_spotify::limits::Limits;
use jukelet_plugin_spotify::sign_in::{App, Hosts, REDIRECT};
use jukelet_plugin_spotify::tokens::{Kept, TokenStore};
use serde_json::{Value, json as object};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The items a configuration places, as many as a household's first real run had, and those of its home screen:
/// every third of the first 96, so that the home screen's are spread over the configuration.
const ITEMS: u32 = 102;
const HOME: u32 = 32;
/// What the stand-in takes over a request, and the image server over a picture.
const REQUEST: Duration = Duration::from_millis(200);
const PICTURE: Duration = Duration::from_millis(300);
/// The node's own, as `jukelet-host` has them.
const TICK: Duration = Duration::from_millis(20);
const DESCRIBE_SOON: Duration = Duration::from_secs(2);
const DESCRIBE_AGAIN: Duration = Duration::from_secs(30);
const DESCRIBE_EVERY: Duration = Duration::from_secs(60);
const DESCRIBE_AT_ONCE: usize = 8;
const LISTING_WAIT: Duration = Duration::from_secs(10);
/// How many albums presses open at most, each another.
const PRESSES: u32 = 200;

/// How the node asks: before or after the items in sight came first and pictures were fetched four at a time.
#[derive(Clone, Copy)]
struct Asking {
    in_sight_first: bool,
    pictures: usize,
}

impl Asking {
    fn now() -> Self {
        match std::env::var("JUKELET_PACING").as_deref() {
            Ok("before") => Asking {
                in_sight_first: false,
                pictures: 1,
            },
            _ => Asking {
                in_sight_first: true,
                pictures: 4,
            },
        }
    }

    fn name(&self) -> &'static str {
        match self.in_sight_first {
            true => "after",
            false => "before",
        }
    }
}

fn artist(number: u32) -> Value {
    object!({
        "external_urls": {"spotify": "https://open.example/artist"},
        "href": "https://api.example/artist",
        "id": format!("madeUpArtist{number}"),
        "images": [{"url": format!("https://images.example/artist{number}.jpg"), "height": 300, "width": 300}],
        "name": format!("Made-up Artist {number}"),
        "type": "artist",
        "uri": format!("spotify:artist:madeUpArtist{number}"),
    })
}

fn album(number: u32) -> Value {
    object!({
        "album_type": "album",
        "total_tracks": 1,
        "external_urls": {"spotify": "https://open.example/album"},
        "href": "https://api.example/album",
        "id": format!("madeUpAlbum{number}"),
        "images": [{"url": format!("https://images.example/album{number}.jpg"), "height": 300, "width": 300}],
        "name": format!("Made-up Album {number}"),
        "release_date": "2019-05-17",
        "release_date_precision": "day",
        "type": "album",
        "uri": format!("spotify:album:madeUpAlbum{number}"),
        "artists": [{"id": "madeUpArtist1", "name": "Made-up Artist 1", "type": "artist"}],
    })
}

fn track(number: u32) -> Value {
    object!({
        "artists": [{"id": "madeUpArtist1", "name": "Made-up Artist 1", "type": "artist"}],
        "disc_number": 1,
        "duration_ms": 180_000,
        "explicit": false,
        "href": "https://api.example/track",
        "id": format!("madeUpTrack{number}"),
        "name": format!("Made-up Track {number}"),
        "track_number": 1,
        "type": "track",
        "uri": format!("spotify:track:madeUpTrack{number}"),
        "is_local": false,
    })
}

/// The stand-in, with the artists the configuration places and the albums presses open.
fn service() -> Host {
    let api = Host::start();
    for number in 1..=ITEMS {
        let path = format!("/v1/artists/madeUpArtist{number}");
        api.at(&path, Route::One(artist(number)));
    }
    for number in 1..=PRESSES {
        api.at(
            &format!("/v1/albums/madeUpAlbum{number}"),
            Route::One(album(number)),
        );
        api.at(
            &format!("/v1/albums/madeUpAlbum{number}/tracks"),
            Route::Paged {
                items: vec![track(number)],
                most: 50,
            },
        );
    }
    api
}

fn client(api: &Host, clock: Arc<dyn Fn() -> u64 + Send + Sync>) -> Client {
    let mut store = Shared::default();
    let now = clock();
    let kept = Kept {
        access: "made-up-access".into(),
        access_until: now + 10 * 24 * 60 * 60,
        refresh: "made-up-refresh".into(),
        signed_in: now,
        scope: "user-library-read".into(),
        day_unsure: false,
        app: None,
    };
    store.save(ACCOUNT, &kept.to_text()).unwrap();
    Client::new(
        App {
            client_id: "0123456789abcdef0123456789abcdef".into(),
            redirect: REDIRECT.into(),
        },
        Hosts {
            accounts: api.url.clone(),
            api: api.url.clone(),
        },
        ACCOUNT,
        exchange(),
        clock,
        Box::new(store),
        Limits::default(),
    )
}

/// The items in the configuration's order, and those of the home screen.
fn placed() -> (Vec<String>, BTreeSet<usize>) {
    let items = (1..=ITEMS)
        .map(|number| format!("spotify:artist:madeUpArtist{number}"))
        .collect();
    let home = (1..=HOME as usize).map(|third| third * 3 - 1).collect();
    (items, home)
}

/// The node as it asks: what it holds, and when it asks next. Time is what `now` says.
struct Node {
    source: Spotify,
    asking: Asking,
    items: Vec<String>,
    home: BTreeSet<usize>,
    described: BTreeMap<usize, f64>,
    unreached: BTreeSet<usize>,
    held_until: f64,
    again_at: Option<f64>,
    sweep_at: f64,
    sweep: VecDeque<usize>,
    /// The pictures to fetch, and when each came.
    pictures: Option<mpsc::Sender<usize>>,
    pictured: Arc<Mutex<BTreeMap<usize, f64>>>,
    /// The list a press waits for, since when, and what came of the presses.
    press: Option<(u32, f64)>,
    presses: Vec<Result<f64, f64>>,
    /// Until when what is described counts as kept by the cache in the first half of its life.
    trusted_until: f64,
    /// What each press was answered, when it changed, and how many questions the source had open then.
    told: Vec<(u32, f64, String, usize)>,
}

impl Node {
    fn new(source: Spotify, asking: Asking) -> Self {
        let (items, home) = placed();
        Node {
            source,
            asking,
            items,
            home,
            described: BTreeMap::new(),
            unreached: BTreeSet::new(),
            held_until: 0.0,
            again_at: None,
            sweep_at: DESCRIBE_EVERY.as_secs_f64(),
            sweep: VecDeque::new(),
            pictures: None,
            pictured: Arc::default(),
            press: None,
            presses: Vec::new(),
            trusted_until: 0.0,
            told: Vec::new(),
        }
    }

    /// The items in the order the node asks for them.
    fn order(&self, among: impl Iterator<Item = usize>) -> Vec<usize> {
        let mut order: Vec<usize> = among.collect();
        if self.asking.in_sight_first {
            order.sort_by_key(|index| (!self.home.contains(index), *index));
        }
        order
    }

    /// Asks for `indexes` in their order, as one call of the node's `describe` does.
    fn ask_all(&mut self, indexes: Vec<usize>, now: f64) {
        for index in indexes {
            self.ask(index, now);
        }
    }

    fn ask(&mut self, index: usize, now: f64) {
        if self.described.contains_key(&index) && now < self.trusted_until {
            // What the cache kept from the first half of its life is not asked for (D223).
            return;
        }
        if now < self.held_until {
            self.unreached.insert(index);
            return;
        }
        match self.source.get(self.items[index].clone(), None) {
            Ok(_) => {
                self.unreached.remove(&index);
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    self.described.entry(index)
                {
                    entry.insert(now);
                    if let Some(pictures) = &self.pictures {
                        let _ = pictures.send(index);
                    }
                }
            }
            Err(Error::RateLimited(seconds)) => {
                self.held_until = now + f64::from(seconds);
                self.unreached.insert(index);
            }
            Err(_) => {
                self.unreached.insert(index);
            }
        }
    }

    fn start(&mut self, now: f64) {
        let order = self.order(0..self.items.len());
        self.ask_all(order, now);
        if !self.unreached.is_empty() {
            self.again_at = Some(now + DESCRIBE_SOON.as_secs_f64());
        }
    }

    fn tick(&mut self, now: f64) {
        if self.again_at.is_some_and(|at| now >= at) {
            let unreached = std::mem::take(&mut self.unreached);
            let order = self.order(unreached.into_iter());
            self.ask_all(order, now);
            self.again_at =
                (!self.unreached.is_empty()).then_some(now + DESCRIBE_AGAIN.as_secs_f64());
        }
        if now >= self.sweep_at {
            self.sweep_at = now + DESCRIBE_EVERY.as_secs_f64();
            self.sweep = self.order(0..self.items.len()).into();
        }
        let batch: Vec<usize> = (0..DESCRIBE_AT_ONCE)
            .map_while(|_| self.sweep.pop_front())
            .collect();
        let had = !self.unreached.is_empty();
        self.ask_all(batch, now);
        if had && self.unreached.is_empty() {
            self.again_at = None;
        }
        if let Some((album, since)) = self.press {
            let waited = now - since;
            let left = self.held_until - now;
            if left > LISTING_WAIT.as_secs_f64() - waited || waited >= LISTING_WAIT.as_secs_f64() {
                self.presses.push(Err(waited));
                self.press = None;
            } else if left <= 0.0 {
                let id = format!("spotify:album:madeUpAlbum{album}");
                let answer = self.source.children(id, first(), None);
                let said = match &answer {
                    Ok(_) => "listed".to_owned(),
                    Err(error) => format!("{error:?}"),
                };
                if (self.told.last()).is_none_or(|(of, _, last, _)| *of != album || *last != said) {
                    let open = self.source.questions_open();
                    self.told.push((album, now, said, open));
                }
                match answer {
                    Ok(_) => {
                        self.presses.push(Ok(waited));
                        self.press = None;
                    }
                    Err(Error::RateLimited(seconds)) => self.held_until = now + f64::from(seconds),
                    Err(_) => {}
                }
            }
        }
    }

    fn press(&mut self, album: u32, now: f64) {
        self.press = Some((album, now));
    }

    fn home_described(&self) -> Option<f64> {
        let times = self
            .home
            .iter()
            .map(|index| self.described.get(index).copied());
        times
            .collect::<Option<Vec<_>>>()
            .map(|times| times.into_iter().fold(0.0, f64::max))
    }

    fn all_described(&self) -> Option<f64> {
        (self.described.len() == self.items.len())
            .then(|| self.described.values().copied().fold(0.0, f64::max))
    }

    fn home_drawn(&self) -> Option<f64> {
        let pictured = self.pictured.lock().unwrap();
        let times = self.home.iter().map(|index| pictured.get(index).copied());
        times
            .collect::<Option<Vec<_>>>()
            .map(|times| times.into_iter().fold(0.0, f64::max))
    }

    fn all_drawn(&self) -> Option<f64> {
        let pictured = self.pictured.lock().unwrap();
        (pictured.len() == self.items.len()).then(|| pictured.values().copied().fold(0.0, f64::max))
    }
}

fn first() -> Page {
    Page {
        cursor: None,
        limit: 50,
    }
}

fn seconds_now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

fn shown(time: Option<f64>) -> String {
    time.map_or("never".into(), |time| format!("{time:.1} s"))
}

/// A node that starts with nothing remembered, on the plugin's own thread and the time of this machine; presses
/// open a list 10, 45 and 100 seconds in.
#[test]
#[ignore = "measured by hand: takes some minutes"]
fn a_start_with_nothing_remembered() {
    start_and_press(false);
}

/// A node that restarts with every item and its picture in the cache, kept a moment ago: the tiles are drawn from
/// the cache at once, and the presses are all that is asked, where before the node asked for every item again
/// (D223).
#[test]
#[ignore = "measured by hand: takes some minutes"]
fn a_restart_with_everything_kept() {
    start_and_press(true);
}

fn start_and_press(kept: bool) {
    let asking = Asking::now();
    let api = service();
    api.slow(REQUEST.as_millis() as u64);
    let source = Spotify::new(client(&api, Arc::new(seconds_now))).with_audiobooks(true);
    let mut node = Node::new(source, asking);
    if kept {
        // Before, the cache drew the tiles at once but the node asked for every item all the same (D185).
        if asking.in_sight_first {
            node.trusted_until = f64::INFINITY;
        }
        for index in 0..node.items.len() {
            node.described.insert(index, 0.0);
            node.pictured.lock().unwrap().insert(index, 0.0);
        }
    }
    let began = Instant::now();
    let since = move || began.elapsed().as_secs_f64();
    let (sender, fetched) = mpsc::channel::<usize>();
    let fetched = Arc::new(Mutex::new(fetched));
    for _ in 0..asking.pictures {
        let (fetched, pictured) = (fetched.clone(), node.pictured.clone());
        std::thread::spawn(move || {
            loop {
                let Ok(index) = fetched.lock().unwrap().recv() else {
                    return;
                };
                std::thread::sleep(PICTURE);
                pictured.lock().unwrap().insert(index, since());
            }
        });
    }
    node.pictures = Some(sender);
    node.start(since());
    let mut presses: VecDeque<(f64, u32)> = [(10.0, 1), (45.0, 2), (100.0, 3)].into();
    while since() < 420.0 {
        let now = since();
        if presses.front().is_some_and(|(at, _)| now >= *at) && node.press.is_none() {
            let (_, album) = presses.pop_front().unwrap();
            node.press(album, now);
        }
        node.tick(now);
        if node.all_drawn().is_some() && presses.is_empty() && node.press.is_none() {
            break;
        }
        std::thread::sleep(TICK);
    }
    if node.presses.iter().any(Result::is_err) || std::env::var("JUKELET_PACING_LOG").is_ok() {
        println!("told: {:?}", node.told);
        let at = |seen: &common::Seen| (seen.at - began).as_secs_f64();
        let asked: Vec<String> = (api.seen().iter())
            .map(|seen| {
                format!(
                    "{:.2} {}",
                    at(seen),
                    seen.line.split(' ').nth(1).unwrap_or_default()
                )
            })
            .collect();
        println!("asked: {asked:?}");
    }
    println!(
        "{}: home described {}, home drawn {}, all described {}, all drawn {}, requests {}, presses {:?}",
        asking.name(),
        shown(node.home_described()),
        shown(node.home_drawn()),
        shown(node.all_described()),
        shown(node.all_drawn()),
        api.asked().len(),
        node.presses,
    );
}

/// Two hours of a node that started and has every item described, on the time of a made-up clock, long enough for
/// the descriptions to be asked for again (D222); a press opens a list in the fifth second of every minute, a list
/// the plugin does not remember. The plugin answers at once, on the caller's thread, without its worker: the clock
/// is the test's, and a request takes no time.
#[test]
#[ignore = "measured by hand"]
fn two_hours_idling() {
    let asking = Asking::now();
    let api = service();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let start = now.load(Ordering::SeqCst);
    let source =
        Spotify::answering_at_once(client(&api, Arc::new(move || clock.load(Ordering::SeqCst))));
    let mut node = Node::new(source, asking);
    node.start(0.0);
    let mut minutes: HashMap<u64, usize> = HashMap::new();
    let mut counted = api.asked().len();
    let (began, ended) = (10 * 60, 130 * 60);
    for second in 0..ended {
        now.store(start + second, Ordering::SeqCst);
        let at = second as f64;
        if second >= began && second % 60 == 5 {
            node.press(u32::try_from((second - began) / 60 + 1).unwrap(), at);
        }
        // A second of ticks: the sweep's items are all asked within it, as they are within a few ticks.
        for tick in 0..50 {
            node.tick(at + f64::from(tick) * TICK.as_secs_f64());
        }
        let asked = api.asked().len();
        if second >= began {
            *minutes.entry((second - began) / 60).or_default() += asked - counted;
        }
        counted = asked;
    }
    let total: usize = minutes.values().sum();
    let busiest = minutes.values().copied().max().unwrap_or(0);
    // The lists presses open are albums, which the items placed are not.
    let asked = api.asked();
    let lists = (asked[asked.len() - total..].iter())
        .filter(|path| path.starts_with("/v1/albums/"))
        .count();
    let refused = node.presses.iter().filter(|press| press.is_err()).count();
    let waited = (node.presses.iter())
        .filter_map(|press| press.ok())
        .fold(0.0, f64::max);
    println!(
        "{}: in the two hours {total} requests, {lists} of them for presses' lists, {busiest} in the busiest minute, \
         {} minutes with any; presses served {}, refused {refused}, the longest wait {waited:.1} s",
        asking.name(),
        minutes.values().filter(|count| **count > 0).count(),
        node.presses.len() - refused,
    );
}
