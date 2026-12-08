//! How long the screen a household looks at takes to be described and drawn, how long a press waits meanwhile, and
//! how many requests a node makes over hours and a day: the plugin's own code against a stand-in for the Web API on
//! this machine that takes a set time over every request, asked as the node asks it.
//!
//! The node is followed here, not run. It asks only for the items on the page a surface shows (D230): at its start
//! and whenever the page changes, those it does not know and those whose description is older than the lifetime its
//! source gave (`cache-for`, a day for Spotify); one it could not have is asked again after `DESCRIBE_SOON`, then every
//! `DESCRIBE_AGAIN`, while it is in sight. A source that answers `rate-limited` is asked nothing for as long as it
//! says (D172), also after a restart (D232); a list a press opens is waited for `LISTING_WAIT`, and refused after; the
//! picture of an item is fetched once its description names it, four at a time (`node.rs` and `pictures.rs` of
//! `jukelet-host`). The figures are measured by hand, not checked:
//!
//! ```text
//! cargo test -p jukelet-plugin-spotify --test pacing -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The figures of the node before D230 are those of this file as it was at the commit before, run there. The start
//! runs the plugin's worker on the time of this machine; the hours and the day run it without its worker, answering on
//! the caller's thread, on a made-up clock. The answers are made up, with made-up identifiers and addresses.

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
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The items a configuration places, over screens of a page each, as on a deck of 32 keys: the home screen is the
/// first. A household's first real run had about a hundred; what the node asks does not depend on how many.
const ITEMS: u32 = 192;
const PAGE: usize = 32;
/// What the stand-in takes over a request, and the image server over a picture.
const REQUEST: Duration = Duration::from_millis(200);
const PICTURE: Duration = Duration::from_millis(300);
/// The node's own, as `jukelet-host` has them.
const TICK: Duration = Duration::from_millis(20);
const DESCRIBE_SOON: Duration = Duration::from_secs(2);
const DESCRIBE_AGAIN: Duration = Duration::from_secs(30);
const DESCRIBE_EVERY: Duration = Duration::from_secs(60);
const LISTING_WAIT: Duration = Duration::from_secs(10);
const PICTURES_AT_ONCE: usize = 4;
/// How many albums presses open at most, each another.
const PRESSES: u32 = 200;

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

/// The items in the configuration's order, and the screens: pages of [`PAGE`] items in that order.
fn placed() -> (Vec<String>, Vec<Vec<usize>>) {
    let items: Vec<String> = (1..=ITEMS)
        .map(|number| format!("spotify:artist:madeUpArtist{number}"))
        .collect();
    let screens = (0..items.len())
        .collect::<Vec<_>>()
        .chunks(PAGE)
        .map(<[usize]>::to_vec)
        .collect();
    (items, screens)
}

/// The node as it asks: what it holds, the screen it shows, and when it asks next. Time is what `now` says.
struct Node {
    source: Spotify,
    items: Vec<String>,
    screens: Vec<Vec<usize>>,
    shown: usize,
    /// When each item was described and for how many seconds its source lets that be kept.
    said: BTreeMap<usize, (f64, f64)>,
    /// The items that could not be had, and when each is asked again.
    unreached: BTreeSet<usize>,
    ask_after: BTreeMap<usize, f64>,
    held_until: f64,
    /// The pictures to fetch, and when each came.
    pictures: Option<mpsc::Sender<usize>>,
    pictured: Arc<Mutex<BTreeMap<usize, f64>>>,
    /// The list a press waits for, since when, and what came of the presses.
    press: Option<(u32, f64)>,
    presses: Vec<Result<f64, f64>>,
    /// What each press was answered, when it changed, and how many questions the source had open then.
    told: Vec<(u32, f64, String, usize)>,
}

impl Node {
    fn new(source: Spotify) -> Self {
        let (items, screens) = placed();
        Node {
            source,
            items,
            screens,
            shown: 0,
            said: BTreeMap::new(),
            unreached: BTreeSet::new(),
            ask_after: BTreeMap::new(),
            held_until: 0.0,
            pictures: None,
            pictured: Arc::default(),
            press: None,
            presses: Vec::new(),
            told: Vec::new(),
        }
    }

    /// Asks for the items of the screen shown that are due, as the node's `look` does at its start, at every tick and
    /// when a surface shows another page.
    fn look(&mut self, now: f64) {
        for index in self.screens[self.shown].clone() {
            if self.ask_after.get(&index).is_some_and(|after| now < *after) {
                continue;
            }
            if (self.said.get(&index)).is_some_and(|(at, life)| now - at < *life) {
                continue;
            }
            self.ask(index, now);
        }
    }

    fn ask(&mut self, index: usize, now: f64) {
        let answer = match now < self.held_until {
            true => Err(Error::RateLimited(0)),
            false => self.source.get(self.items[index].clone(), None),
        };
        match answer {
            Ok(item) => {
                self.unreached.remove(&index);
                self.ask_after.remove(&index);
                let life = item
                    .cache_for
                    .map_or(DESCRIBE_EVERY.as_secs_f64(), f64::from);
                let first = self.said.insert(index, (now, life)).is_none();
                if first && let Some(pictures) = &self.pictures {
                    let _ = pictures.send(index);
                }
            }
            Err(error) => {
                if let Error::RateLimited(seconds) = error
                    && seconds > 0
                {
                    self.held_until = now + f64::from(seconds);
                }
                let again = match self.unreached.insert(index) {
                    true => DESCRIBE_SOON,
                    false => DESCRIBE_AGAIN,
                };
                self.ask_after.insert(index, now + again.as_secs_f64());
            }
        }
    }

    /// Shows another screen, as a press that opens it does.
    fn show(&mut self, screen: usize, now: f64) {
        self.shown = screen;
        self.look(now);
    }

    fn tick(&mut self, now: f64) {
        self.look(now);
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

    /// When the last item of the screen shown was described, if all were.
    fn shown_described(&self) -> Option<f64> {
        let times = self.screens[self.shown]
            .iter()
            .map(|index| self.said.get(index).map(|(at, _)| *at));
        times
            .collect::<Option<Vec<_>>>()
            .map(|times| times.into_iter().fold(0.0, f64::max))
    }

    fn shown_drawn(&self) -> Option<f64> {
        let pictured = self.pictured.lock().unwrap();
        let times = self.screens[self.shown]
            .iter()
            .map(|index| pictured.get(index).copied());
        times
            .collect::<Option<Vec<_>>>()
            .map(|times| times.into_iter().fold(0.0, f64::max))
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
#[ignore = "measured by hand: takes a minute"]
fn a_start_with_nothing_remembered() {
    start_and_press(false);
}

/// A node that restarts with every item and its picture in the cache, kept a moment ago: the tiles are drawn from
/// the cache at once, and the presses are all that is asked (D230).
#[test]
#[ignore = "measured by hand: takes a minute"]
fn a_restart_with_everything_kept() {
    start_and_press(true);
}

fn start_and_press(kept: bool) {
    let api = service();
    api.slow(REQUEST.as_millis() as u64);
    let source = Spotify::new(client(&api, Arc::new(seconds_now))).with_audiobooks(true);
    let mut node = Node::new(source);
    if kept {
        for index in 0..node.items.len() {
            node.said.insert(index, (0.0, 24.0 * 60.0 * 60.0));
            node.pictured.lock().unwrap().insert(index, 0.0);
        }
    }
    let began = Instant::now();
    let since = move || began.elapsed().as_secs_f64();
    let (sender, fetched) = mpsc::channel::<usize>();
    let fetched = Arc::new(Mutex::new(fetched));
    for _ in 0..PICTURES_AT_ONCE {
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
    node.look(since());
    let mut presses: VecDeque<(f64, u32)> = [(10.0, 1), (45.0, 2), (100.0, 3)].into();
    while since() < 420.0 {
        let now = since();
        if presses.front().is_some_and(|(at, _)| now >= *at) && node.press.is_none() {
            let (_, album) = presses.pop_front().unwrap();
            node.press(album, now);
        }
        node.tick(now);
        if node.shown_drawn().is_some() && presses.is_empty() && node.press.is_none() {
            break;
        }
        std::thread::sleep(TICK);
    }
    if node.presses.iter().any(Result::is_err) || std::env::var("JUKELET_PACING_LOG").is_ok() {
        println!("told: {:?}", node.told);
    }
    let asked = api.asked();
    let lists = asked
        .iter()
        .filter(|path| path.starts_with("/v1/albums/"))
        .count();
    println!(
        "{}: the screen described {}, drawn {}, requests {} (descriptions {}, presses' lists {lists}), presses {:?}",
        if kept {
            "restart, all kept"
        } else {
            "start, nothing kept"
        },
        shown(node.shown_described()),
        shown(node.shown_drawn()),
        asked.len(),
        asked.len() - lists,
        node.presses,
    );
}

/// A node on a made-up clock that answers at once, without the plugin's worker: the clock is the test's, and a request
/// takes no time. `before` is called before each second of the node, which then ticks once.
fn on_a_made_up_clock(
    api: &Host,
    seconds: u64,
    mut before: impl FnMut(&mut Node, u64),
) -> (Node, Vec<usize>) {
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let start = now.load(Ordering::SeqCst);
    let source =
        Spotify::answering_at_once(client(api, Arc::new(move || clock.load(Ordering::SeqCst))));
    let mut node = Node::new(source);
    let mut asked_at = Vec::new();
    let mut counted = api.asked().len();
    for second in 0..seconds {
        now.store(start + second, Ordering::SeqCst);
        before(&mut node, second);
        node.tick(second as f64);
        let asked = api.asked().len();
        asked_at.extend(std::iter::repeat_n(second as usize, asked - counted));
        counted = asked;
    }
    (node, asked_at)
}

/// Two hours on one screen after the start: what is in sight was described at the start, and nothing is asked again
/// within the day its source lets a description be kept.
#[test]
#[ignore = "measured by hand"]
fn two_hours_on_one_screen() {
    let api = service();
    let (_, asked_at) = on_a_made_up_clock(&api, 10 * 60 + 2 * 60 * 60, |_, _| {});
    let start = asked_at.iter().filter(|at| **at < 600).count();
    println!(
        "two hours on one screen: {start} requests in the first ten minutes, {} in the two hours after",
        asked_at.len() - start
    );
}

/// Two days of a household that looks at its home screen all day and browses five other screens in the evening, ten
/// minutes each: each item is asked once a day, when it is looked at after its day is over.
#[test]
#[ignore = "measured by hand"]
fn two_days_browsing_five_screens() {
    let api = service();
    let day = 24 * 60 * 60;
    let evening = 18 * 60 * 60;
    let (node, asked_at) = on_a_made_up_clock(&api, 2 * day, |node, second| {
        let into = second % day;
        let screen = match into.checked_sub(evening) {
            Some(after) if after < 5 * 600 => 1 + (after / 600) as usize,
            _ => 0,
        };
        if screen != node.shown {
            node.show(screen, second as f64);
        }
    });
    let first = asked_at.iter().filter(|at| (**at as u64) < day).count();
    println!(
        "two days browsing five screens of {PAGE}: {first} requests on the first day, {} on the second, {} screens",
        asked_at.len() - first,
        node.screens.len()
    );
}

/// A restart while the service asks to wait (the 429 with five hours of 2026-12-08): the node that restarts keeps the
/// wait (D232) and asks nothing until it is over, then the screen it shows.
#[test]
#[ignore = "measured by hand"]
fn a_restart_during_a_wait() {
    // The service answers the first request 429; its items are routed only after, as a route is answered first.
    let api = Host::start();
    let wait = 18_354;
    api.will_say((429, vec!["Retry-After: 18354"], "{}".into()));
    let (first, asked_at) = on_a_made_up_clock(&api, 60, |_, _| {});
    let held_until = first.held_until;
    assert!(held_until > 0.0, "the first node waits");
    let before = asked_at.len();
    for number in 1..=ITEMS {
        let path = format!("/v1/artists/madeUpArtist{number}");
        api.at(&path, Route::One(artist(number)));
    }
    // The restart a minute in: the wait the node kept is taken up again, with what is left of it.
    let (_, asked_at) = on_a_made_up_clock(&api, wait + 120, |node, second| {
        if second == 0 {
            node.held_until = held_until - 60.0;
        }
    });
    let within = asked_at
        .iter()
        .filter(|at| (**at as u64) < wait - 60)
        .count();
    println!(
        "a restart during a wait of {wait} s: {before} request before it, {within} from the restart until the wait \
         is over, {} after",
        asked_at.len() - within
    );
}

/// A press on an artist with many releases, on a deck of [`PAGE`] keys, 100 s after a start, while the node describes
/// in the background at its share: every placed item, as the node did before D230 after a restart, or only those in
/// sight. The host lists a container whole, up to `ENTRIES` (500) of its entries, before it shows any (`entries` of
/// `node.rs`), and the service gives an artist's releases ten a request: how long until the first screen's entries have
/// come, and the whole list, against `LISTING_WAIT`.
#[test]
#[ignore = "measured by hand"]
fn a_press_on_an_artist_with_hundreds_of_releases() {
    const ENTRIES: usize = 500;
    const PRESSED_AT: u64 = 100;
    for releases in [60, 180, 300] {
        for every in [true, false] {
            let api = service();
            api.at(
                "/v1/artists/madeUpArtist1/albums",
                Route::Paged {
                    items: (1..=releases).map(album).collect(),
                    most: 10,
                },
            );
            let (mut first_screen, mut whole) = (None, None);
            let (_, asked_at) = on_a_made_up_clock(&api, 15 * 60, |node, second| {
                if every && second == 0 {
                    node.screens = vec![(0..node.items.len()).collect()];
                }
                if second < PRESSED_AT || whole.is_some() {
                    return;
                }
                // As the host's `entries` asks at each try: from the first page on, each the plugin has not answered
                // yet costing a request, until one is held back.
                let (mut found, mut cursor) = (0, None);
                loop {
                    let page = Page {
                        cursor: cursor.take(),
                        limit: 100,
                    };
                    let listed =
                        (node.source).children("spotify:artist:madeUpArtist1".into(), page, None);
                    let Ok(listed) = listed else { break };
                    found += listed.items.len();
                    match listed.next {
                        Some(next) if !listed.items.is_empty() && found < ENTRIES => {
                            cursor = Some(next)
                        }
                        _ => {
                            whole = Some(second - PRESSED_AT);
                            break;
                        }
                    }
                }
                if found >= PAGE.min(releases as usize) && first_screen.is_none() {
                    first_screen = Some(second - PRESSED_AT);
                }
            });
            let lists = (api.asked().iter())
                .filter(|path| path.contains("/albums?"))
                .count();
            println!(
                "a press on an artist of {releases} releases {PRESSED_AT} s after a start describing {}: the first \
                 {PAGE} entries after {}, all after {}, LISTING_WAIT {} s; {lists} requests of the list, {} in all",
                match every {
                    true => "every placed item",
                    false => "the items in sight",
                },
                first_screen.map_or("never".into(), |at| format!("{at} s")),
                whole.map_or("never".into(), |at| format!("{at} s")),
                LISTING_WAIT.as_secs(),
                asked_at.len(),
            );
        }
    }
}
