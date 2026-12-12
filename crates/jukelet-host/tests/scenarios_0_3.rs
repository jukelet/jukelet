//! The scenarios of milestone 0.3 (row G1 of `plan-0.3.md`) as tests of a node with the simulators of demo mode: a
//! virtual Stream Deck, a simulated speaker, the simulated source and, for S-20, the radio source over a made-up
//! directory and the local files. Each test is named after its scenario and covers its criteria as D38 reads them.
//! S-28 is in `scenarios.rs`, in Mia's room of the scenarios of 0.2, beside the criteria of S-01 and S-31 that waited
//! for rules. S-04 and S-23 came with row B5.

mod common;

use common::*;
use jukelet_api::rules::{CounterCount, Explain};
use jukelet_api::surface::Screen;
use jukelet_core::time::Confidence;
use jukelet_core::{Event, Refusal};
use jukelet_domain::id::Slug;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::cache::Cache;
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::connectivity::{Host, Probe, Reach};
use jukelet_host::node::{DESCRIBE_SOON, Node, Plugins, READ_CLOCK_EVERY, Settings};
use jukelet_host::storage::SqliteStore;
use jukelet_plugin_api::host_events::HostEvents;
use jukelet_plugin_api::output::{NowPlaying, Output};
use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_api::surface::Surface;
use jukelet_plugin_local_files::LocalFiles;
use jukelet_plugin_radio::{Fetch, Radio, Station};
use jukelet_plugin_simulators::SimulatedOutput;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

const HOUR: u64 = 3_600_000;

const TICK: Duration = Duration::from_millis(100);

/// A clock that stands at noon, synchronised.
struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: NOON,
            synchronised: true,
        }
    }
}

/// A clock the test sets.
#[derive(Clone)]
struct SetClock(Arc<Mutex<WallClock>>);

impl SetClock {
    fn new(unix_ms: u64, synchronised: bool) -> Self {
        Self(Arc::new(Mutex::new(WallClock {
            unix_ms,
            synchronised,
        })))
    }

    fn set(&self, unix_ms: u64, synchronised: bool) {
        *self.0.lock().unwrap() = WallClock {
            unix_ms,
            synchronised,
        };
    }
}

impl Clock for SetClock {
    fn read(&self) -> WallClock {
        *self.0.lock().unwrap()
    }
}

/// A probe of the network that the test sets: the local network is there, the internet as the test says.
#[derive(Clone, Default)]
struct Internet(Arc<Mutex<Option<bool>>>);

impl Internet {
    fn set(&self, there: bool) {
        *self.0.lock().unwrap() = Some(there);
    }
}

impl Probe for Internet {
    fn reach(&self) -> Option<Reach> {
        (*self.0.lock().unwrap()).map(|internet| Reach {
            local: true,
            internet,
        })
    }
    fn ask(&self) {}
    fn aim(&self, _: Vec<Host>) {}
}

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("scenarios-0.3")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn offline_tile(icon: Option<&str>, label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
        badges: vec![Badge {
            kind: BadgeKind::Offline,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

/// The household of the tests, the stories of Strażak Sam limited to three a day for the family, counted as soon as
/// they are heard. Strażak Sam is a file on a server of the local network, `files`, as the lullabies are; the radio
/// station is on the internet, as a Spotify tile is (D38). The album is a service's, which the simulated output does
/// not play in any case, so it is neither offline nor a stand-in for one.
fn evening() -> String {
    format!(
        "{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\n{}",
        r#"rules:
  stories-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with: { limit: 3, grace: 0s, items: [ { source: catalogue, path: sam } ] }
"#
    )
}

/// A node over the state database and the cache of `folder`, with a clock at noon and the probe given.
fn evening_node(folder: &Path, plugins: &Simulators, internet: &Internet) -> Node {
    let config = parse(&evening(), "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let mut node =
        Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    node.use_probe(Box::new(internet.clone()));
    node
}

/// Presses a key of the first row and lets the output start what it asked for; what the node said.
fn press(node: &mut Node, plugins: &Simulators, column: u8) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, column).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

fn key(plugins: &Simulators, column: u8) -> Option<Image> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow().image("deck", 0, column).cloned()
}

/// The key of the first row in words, as the API gives it to assistive technology.
fn said(node: &Node, column: usize) -> String {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    shown.keys[column].text.clone()
}

fn stories_today(node: &Node) -> u32 {
    let explain = Explain {
        station: None,
        profile: None,
        item: None,
    };
    let counters: Vec<CounterCount> = node
        .explain_rules(&Caller::local(), &explain)
        .unwrap()
        .counters;
    (counters.iter())
        .find(|count| count.rule.to_string() == "stories-a-day")
        .expect("the limit's counter is explained")
        .count
}

fn played(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
}

fn refused_offline(events: &[Event]) -> bool {
    (events.iter()).any(|event| {
        matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Offline,
                ..
            }
        )
    })
}

const SAM: u8 = 0;
const RADIO: u8 = 1;
const ALBUM: u8 = 2;

/// S-16, "Evening without internet": the node restarts without the internet. The library screen looks as it did
/// online, from the persistent cache; the stories from files play and the limit holds the count from before the
/// restart; the radio, on the internet, is offline and refused at once; when the internet returns its tile recovers
/// without a restart.
#[test]
fn s_16_evening_without_internet() {
    let folder = folder("s-16");

    // The afternoon, online: one story heard, and the screen drawn as the source describes it.
    let plugins = Simulators::default();
    let internet = Internet::default();
    internet.set(true);
    let mut node = evening_node(&folder, &plugins, &internet);
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 1);
    assert_eq!(
        key(&plugins, ALBUM),
        unavailable("Kind of Blue", Live::Idle)
    );
    node.shut_down();
    drop(node);

    // The evening: the node restarts with no internet, before its sources have answered again.
    let plugins = Simulators::default();
    plugins.offline.set(true);
    let internet = Internet::default();
    internet.set(false);
    let mut node = evening_node(&folder, &plugins, &internet);
    // The labels are those the cache kept, the album's too, which the placement does not repeat.
    assert_eq!(
        key(&plugins, ALBUM),
        offline_tile(None, "Kind of Blue", Live::Idle)
    );
    assert_eq!(
        key(&plugins, SAM),
        offline_tile(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    // The limit holds the count from before the restart.
    assert_eq!(stories_today(&node), 1, "a restart keeps the count");

    // The source on the local network answers: the files are back, the radio stays offline without the internet.
    plugins.offline.set(false);
    node.advance(DESCRIBE_SOON);
    assert_eq!(
        key(&plugins, SAM),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(key(&plugins, RADIO), offline("Radio", Live::Idle));

    // The stories from files play, and count; the radio gives its feedback at once.
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 2);
    let radio = press(&mut node, &plugins, RADIO);
    assert!(refused_offline(&radio) && !played(&radio), "{radio:?}");
    assert_eq!(key(&plugins, RADIO), offline("Radio", Live::Refused));
    assert_eq!(
        said(&node, RADIO as usize),
        "Radio, cannot be played, offline"
    );

    // The internet returns: the tile recovers and plays, without a restart.
    internet.set(true);
    node.advance(TICK);
    // The offline badge goes; the mark of the refused press stays until the next press, as it does on every key.
    assert_eq!(key(&plugins, RADIO), drawn(None, "Radio", Live::Refused));
    assert!(played(&press(&mut node, &plugins, RADIO)));
}

/// The household of S-27: the limit of `evening`, and the radio played at 13:30 in Warsaw, 12:30 UTC, every day.
fn half_past_one() -> String {
    format!(
        "{}{}",
        evening(),
        r#"  radio-at-half-past-one:
    scope: { station: demo }
    template: schedule
    with: { at: "13:30", item: { source: catalogue, path: trojka } }
"#
    )
}

/// A node over the state database of `folder` with the clock given.
fn clocked_node(
    folder: &Path,
    plugins: &Simulators,
    clock: &SetClock,
    internet: &Internet,
) -> Node {
    let config = parse(&half_past_one(), "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let mut node =
        Node::start_keeping(folder, store, &config, plugins, None).expect("the node starts");
    node.use_clock(Box::new(clock.clone()));
    node.use_probe(Box::new(internet.clone()));
    node
}

fn fired(events: &[Event]) -> bool {
    (events.iter()).any(|event| {
        matches!(event, Event::RuleFired { rule, .. } if rule.to_string() == "radio-at-half-past-one")
    })
}

/// S-27, "Restart with an unknown time": a node without a clock module restarts with no network and its clock behind.
/// The time is uncertain and never earlier than the last time kept; the limit does not reset; a schedule that the
/// clock's jump alone would pass does not fire; when a trusted time brings the next day, the limit resets once.
#[test]
fn s_27_restart_with_an_unknown_time() {
    let folder = folder("s-27");
    let plugins = Simulators::default();
    let clock = SetClock::new(NOON, true);
    let internet = Internet::default();
    internet.set(true);
    let mut node = clocked_node(&folder, &plugins, &clock, &internet);
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 1);
    let kept = node.time().unwrap().unix_ms;
    node.shut_down();
    drop(node);

    // The restart: no network, and the clock a day behind and not synchronised.
    let plugins = Simulators::default();
    let clock = SetClock::new(NOON - 24 * HOUR, false);
    let internet = Internet::default();
    internet.set(false);
    let mut node = clocked_node(&folder, &plugins, &clock, &internet);
    let now = node.time().unwrap();
    assert_eq!(now.confidence, Confidence::Uncertain);
    assert!(now.unix_ms >= kept, "{} < {kept}", now.unix_ms);
    assert_eq!(now.date.to_string(), "2026-12-03");
    assert_eq!(stories_today(&node), 1, "the limit does not reset");

    // The clock jumps past 13:30, first unsynchronised, then synchronised: the schedule does not fire for the jump.
    clock.set(NOON + HOUR, false);
    node.advance(READ_CLOCK_EVERY);
    assert!(!fired(&node.take_events()));
    // The network and with it a time source return.
    internet.set(true);
    clock.set(NOON + HOUR, true);
    node.advance(READ_CLOCK_EVERY);
    assert_eq!(node.time().unwrap().confidence, Confidence::Trusted);
    assert!(!fired(&node.take_events()));
    assert_eq!(stories_today(&node), 1, "the same day keeps its count");

    // A trusted time of the next day resets the limit, once.
    clock.set(NOON + 24 * HOUR, true);
    node.advance(READ_CLOCK_EVERY);
    assert_eq!(stories_today(&node), 0);
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 1);
    clock.set(NOON + 24 * HOUR + 60_000, true);
    node.advance(READ_CLOCK_EVERY);
    assert_eq!(stories_today(&node), 1, "the limit resets once");
    assert!(!fired(&node.take_events()), "nothing fires before 13:30");

    // At 13:30 of that day, by a trusted clock, the schedule fires as it does every day.
    clock.set(NOON + 24 * HOUR + HOUR / 2, true);
    node.advance(READ_CLOCK_EVERY);
    assert!(fired(&node.take_events()));
}

const DIRECTORY: &str = "https://directory.test";

/// A radio directory as radio-browser answers: the tags jazz, with 30 stations, and children, with two; Poland, with
/// two of the jazz stations. While `away` is set it cannot be reached.
fn directory(away: Arc<AtomicBool>) -> Fetch {
    Arc::new(move |url: &str| -> Result<Vec<u8>, String> {
        if away.load(Ordering::SeqCst) {
            return Err("the directory cannot be reached".into());
        }
        let path = url.strip_prefix(DIRECTORY).ok_or("another server")?;
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parameter = |name: &str| -> usize {
            (query.split('&'))
                .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0)
        };
        let station = |n: usize, name: &str, country: &str, tag: &str| {
            json!({
                "stationuuid": format!("00{n:02}"), "name": name, "countrycode": country,
                "url": format!("http://stream.test/{n}.mp3"), "url_resolved": format!("http://stream.test/{n}.mp3"),
                "codec": "MP3", "hls": 0, "lastcheckok": 1, "tags": tag,
            })
        };
        let jazz: Vec<_> = (1..=30)
            .map(|n| {
                station(
                    n,
                    &format!("Jazz {n}"),
                    if n <= 2 { "PL" } else { "US" },
                    "jazz",
                )
            })
            .collect();
        let children = vec![
            station(31, "Bajkowe Radio", "PL", "children"),
            station(32, "Kids FM", "GB", "children"),
        ];
        let page = |stations: Vec<serde_json::Value>| {
            let (offset, limit) = (parameter("offset"), parameter("limit"));
            json!(
                stations
                    .into_iter()
                    .skip(offset)
                    .take(limit)
                    .collect::<Vec<_>>()
            )
        };
        let body = match path {
            "/json/tags" => json!([
                { "name": "jazz", "stationcount": 30 },
                { "name": "children", "stationcount": 2 }
            ]),
            "/json/countries" => {
                json!([{ "name": "Poland", "iso_3166_1": "PL", "stationcount": 2 }])
            }
            "/json/languages" => json!([]),
            "/json/stations/bytagexact/jazz" => page(jazz),
            "/json/stations/bytagexact/children" => page(children),
            "/json/stations/bycountrycodeexact/PL" => page(jazz.into_iter().take(2).collect()),
            _ => return Err(format!("no such path: {path}")),
        };
        Ok(body.to_string().into_bytes())
    })
}

/// The simulators, the radio source over [`directory`] and the local files source over a folder of the test.
struct Explorer(Simulators, PathBuf, Arc<AtomicBool>);

impl Plugins for Explorer {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "radio" => Ok(Box::new(Radio::answering_at_once(
                Vec::new(),
                Some((DIRECTORY.into(), directory(self.2.clone()))),
            ))),
            "local-files" => Ok(Box::new(LocalFiles::new(&self.1))),
            _ => self.0.source(plugin, settings),
        }
    }

    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.0.output(plugin, settings, host)
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.0.surface(plugin, settings, host)
    }
}

/// The explorer's household: the radio directory, the local files, a tree the household writes of them, and the
/// profile `kids`, limited to the branch "children" of the radio.
const EXPLORER: &str = r#"
schema: 1
sources:
  radio: { plugin: radio }
  files: { plugin: local-files }
outputs:
  browser: { plugin: simulated-output, settings: { plays: [mp3], local-files: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, kids]
profiles:
  family: { name: Rodzina, home: home }
  kids: { name: Dzieci, home: home }
screens:
  home:
    name: Home
    placements:
      radio: { order: 10, explore: radio, label: Radio }
      library: { order: 20, explore: library, label: Biblioteka }
      kids: { order: 30, action: profile.switch, with: { profile: kids } }
trees:
  library:
    roots:
      - key: stories
        name: Bajki
        children:
          - { key: sam, name: Strażak Sam, from: [files/Bajki/Strażak Sam] }
rules:
  kids-radio:
    scope: { profile: kids }
    then:
      - restrict: { explore: deny, nodes: [radio], except: [radio/tag/children] }
"#;

/// The words of the keys the deck shows, without the empty ones.
fn shown_keys(node: &Node) -> (String, Vec<String>) {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    let texts = (shown.keys.into_iter())
        .map(|key| key.text)
        .filter(|text| !text.is_empty())
        .collect();
    (shown.screen.to_string(), texts)
}

/// Presses the key whose words are `text` and lets the node take the answers of the sources.
fn press_text(node: &mut Node, plugins: &Explorer, text: &str) -> Vec<Event> {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    let at = (shown.keys.iter())
        .position(|key| key.text == text || key.label == text)
        .unwrap_or_else(|| {
            panic!(
                "no key {text:?} on {}: {:?}",
                shown.screen,
                shown_keys(node).1
            )
        });
    let surface = plugins.0.surface.borrow().clone().unwrap();
    surface
        .borrow_mut()
        .press("deck", (at / 3) as u8, (at % 3) as u8)
        .unwrap();
    node.pump();
    for _ in 0..4 {
        node.advance(TICK);
    }
    node.take_events()
}

/// Goes back to the home screen, a page back first where the page has no key back.
fn go_home(node: &mut Node, plugins: &Explorer) {
    while shown_keys(node).0 != "home" {
        let back = if shown_keys(node).1.iter().any(|text| text == "↩") {
            "↩"
        } else {
            "⬅"
        };
        press_text(node, plugins, back);
    }
}

/// A node of the explorer's household over the state and the cache of `folder`, whose directory is away while `away`
/// is set.
fn explorer(folder: &Path, away: bool) -> (Node, Explorer) {
    let media = folder.join("media");
    for file in [
        "Bajki/Strażak Sam/01 Wielki pożar.mp3",
        "Bajki/Strażak Sam/02 Kot na drzewie.mp3",
    ] {
        std::fs::create_dir_all(media.join(file).parent().unwrap()).unwrap();
        std::fs::write(media.join(file), b"ID3").unwrap();
    }
    let plugins = Explorer(
        Simulators::default(),
        media,
        Arc::new(AtomicBool::new(away)),
    );
    let config = parse(EXPLORER, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let cache = Cache::open(&folder.join("cache")).unwrap();
    let node =
        Node::start_cached(folder, store, cache, &config, &plugins, None).expect("the node starts");
    (node, plugins)
}

/// Opens the keys `path` one after the other from the home screen; the screen it reaches and its keys.
fn open(node: &mut Node, plugins: &Explorer, path: &[&str]) -> (String, Vec<String>) {
    go_home(node, plugins);
    for text in path {
        press_text(node, plugins, text);
    }
    shown_keys(node)
}

/// S-20, "Browse a full category tree": the explorer browses the radio directory to a station. The tree is the radio
/// source's (its tags and countries side by side, as row E1b built it, so the station is reached as Radio → Tags →
/// jazz and Radio → Countries → Poland); its screens are made of what it lists, paged, and kept in the cache, from
/// which a restart without the directory shows them. A tree the household writes over the local folders is explored
/// the same way. The profile limited to the branch "children" sees no other branch.
#[test]
fn s_20_browse_a_full_category_tree() {
    let folder = folder("s-20");
    let (mut node, plugins) = explorer(&folder, false);
    let strings = |texts: &[&str]| {
        texts
            .iter()
            .map(|text| text.to_string())
            .collect::<Vec<_>>()
    };

    // Radio → Tags → jazz, in pages, to a station that plays.
    assert_eq!(
        open(&mut node, &plugins, &["Radio"]),
        (
            "@tree/radio".into(),
            strings(&["↩", "Countries", "Languages", "Tags"])
        )
    );
    assert_eq!(
        open(&mut node, &plugins, &["Radio", "Tags"]).1,
        strings(&["↩", "jazz", "children"])
    );
    assert_eq!(
        open(&mut node, &plugins, &["Radio", "Tags", "jazz"]),
        (
            "@tree/radio/tag/jazz".into(),
            strings(&["↩", "🔍", "Jazz 1", "Jazz 2", "➡"])
        )
    );
    press_text(&mut node, &plugins, "➡");
    assert_eq!(
        shown_keys(&node).1,
        strings(&["Jazz 3", "Jazz 4", "Jazz 5", "Jazz 6", "⬅", "➡"])
    );
    assert!(played(&press_text(&mut node, &plugins, "Jazz 3")));
    // Radio → Countries → Poland.
    assert_eq!(
        open(&mut node, &plugins, &["Radio", "Countries", "Poland"]).1,
        strings(&["↩", "Jazz 1", "Jazz 2"])
    );
    assert!(played(&press_text(&mut node, &plugins, "Jazz 1")));

    // The household's tree over the local folders.
    assert_eq!(
        open(&mut node, &plugins, &["Biblioteka", "Bajki", "Strażak Sam"]),
        (
            "@tree/library/sam".into(),
            strings(&["↩", "01 Wielki pożar", "02 Kot na drzewie"])
        )
    );
    let file = press_text(&mut node, &plugins, "01 Wielki pożar");
    assert!(played(&file), "{file:?}");

    // A profile limited to the branch "children": the other branches are not shown.
    open(&mut node, &plugins, &["Dzieci"]);
    assert_eq!(
        open(&mut node, &plugins, &["Radio"]).1,
        strings(&["↩", "children"])
    );
    assert_eq!(
        open(&mut node, &plugins, &["Radio", "children"]).1,
        strings(&["↩", "Bajkowe Radio", "Kids FM"])
    );
    node.shut_down();
    drop(node);

    // A restart with the directory away: the screens are as the cache kept them.
    let (mut node, plugins) = explorer(&folder, true);
    assert_eq!(
        open(&mut node, &plugins, &["Radio", "Tags", "jazz"]).1,
        strings(&["↩", "🔍", "Jazz 1", "Jazz 2", "➡"])
    );
}

/// The household of S-04 and S-23: the limit of `evening`, a speaker whose volume can be set, and the screen of the
/// lullabies, with Strażak Sam beside them and a louder key. At 20:00 in Warsaw a rule sets the volume to 20 and starts
/// the mode "evening" on the station until 07:00; the mode shows the lullabies alone, and stops what plays, fading it
/// out, 20 minutes after the last press, by the template `sleep-timer` (D157, D158).
fn evening_mode() -> String {
    let household = evening()
        .replacen(
            "browser: { plugin: simulated-output }",
            "browser: { plugin: simulated-output, settings: { volume: true } }",
            1,
        )
        .replacen(
            "screens:\n",
            r#"screens:
  lullabies:
    name: Lullabies
    placements:
      lullaby: { order: 10, item: { source: catalogue, path: trojka }, label: "Kołysanki" }
      sam: { order: 20, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      louder: { order: 30, action: volume.step, with: { by: 5 }, label: "Louder" }
"#,
            1,
        );
    format!(
        "{household}{}",
        r#"  evening-starts:
    scope: { station: demo }
    when: { time: "20:00" }
    then:
      - do: volume.set
        with: { percent: 20 }
      - do: mode.start
        with: { mode: evening, until: "07:00" }
modes:
  evening:
    name: Wieczór
    screens: [lullabies]
    rules:
      evening-sleep: { scope: household, template: sleep-timer, with: { after: 20m } }
"#
    )
}

/// 20:00 in Warsaw on the day of [`NOON`], an hour ahead of UTC in December.
const EIGHT_PM: u64 = NOON + 7 * HOUR;

/// A node of [`evening_mode`] over the state database of `folder`, with the clock given, the internet there and the
/// speaker at 45.
fn evening_mode_node(folder: &Path, plugins: &Simulators, clock: &SetClock) -> Node {
    let config = parse(&evening_mode(), "home.yaml").expect("the document is valid");
    let store = Box::new(SqliteStore::open(folder.join("state.db")).unwrap());
    let mut node =
        Node::start_keeping(folder, store, &config, plugins, None).expect("the node starts");
    node.use_clock(Box::new(clock.clone()));
    let internet = Internet::default();
    internet.set(true);
    node.use_probe(Box::new(internet));
    let speaker = plugins.output.borrow().clone().unwrap();
    speaker.borrow_mut().set_volume("tab".into(), 45).unwrap();
    node.advance(READ_CLOCK_EVERY);
    node.take_events();
    node
}

fn volume(plugins: &Simulators) -> u8 {
    let speaker = plugins.output.borrow().clone().unwrap();
    speaker.borrow_mut().volume("tab".into()).unwrap()
}

fn sounds(plugins: &Simulators) -> bool {
    let speaker = plugins.output.borrow().clone().unwrap();
    (speaker.borrow().current("tab")).is_some_and(|(_, playing)| playing)
}

fn active_mode(node: &Node) -> Option<String> {
    let modes = node
        .station_mode(
            &Caller::local(),
            &jukelet_api::station::Mode {
                station: "demo".parse().unwrap(),
            },
        )
        .unwrap();
    modes.active.map(|active| active.key.to_string())
}

/// The clock moves to `unix_ms` and the node reads it.
fn at_time(node: &mut Node, clock: &SetClock, unix_ms: u64) -> Vec<Event> {
    clock.set(unix_ms, true);
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

/// S-04, "Evening": at 20:00 the volume drops to 20 and the mode "evening" shows the lullabies alone, while the family
/// still listens with its limit as it was; 20 minutes after the last press what plays fades out and stops; the louder
/// key raises the volume past 20, since the 20 was a one-off action and no standing restriction holds it.
#[test]
fn s_04_evening() {
    let folder = folder("s-04");
    let plugins = Simulators::default();
    let clock = SetClock::new(NOON, true);
    let mut node = evening_mode_node(&folder, &plugins, &clock);
    assert!(played(&press(&mut node, &plugins, SAM)));
    let stories = stories_today(&node);
    assert!(
        said(&node, 0).starts_with("Wielki pożar"),
        "{}",
        said(&node, 0)
    );

    let events = at_time(&mut node, &clock, EIGHT_PM + 10_000);
    assert!(
        (events.iter()).any(|event| matches!(event, Event::ModeStarted { mode, .. } if mode.to_string() == "evening")),
        "{events:?}"
    );
    assert_eq!(volume(&plugins), 20);
    assert_eq!(active_mode(&node).as_deref(), Some("evening"));
    // Only the lullabies' screen is shown; the family still listens, and its limit is as it was.
    assert!(
        said(&node, 0).starts_with("Kołysanki"),
        "{}",
        said(&node, 0)
    );
    let profiles = node
        .station_profile(
            &Caller::local(),
            &jukelet_api::station::Profile {
                station: "demo".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(profiles.active.key.to_string(), "family");
    assert_eq!(stories_today(&node), stories);

    // The lullabies play; 20 minutes after the last press they fade out and stop.
    assert!(played(&press(&mut node, &plugins, 0)));
    assert!(sounds(&plugins));
    let speaker = plugins.output.borrow().clone().unwrap();
    for _ in 0..19 {
        node.advance(Duration::from_secs(60));
        speaker.borrow_mut().tick();
        node.pump();
    }
    assert!(sounds(&plugins), "nothing stops before 20 minutes");
    let mut fired_sleep = false;
    for _ in 0..40 {
        node.advance(Duration::from_secs(5));
        speaker.borrow_mut().tick();
        node.pump();
        fired_sleep |= (node.take_events().iter()).any(
            |event| matches!(event, Event::RuleFired { rule, .. } if rule.to_string() == "evening-sleep"),
        );
    }
    assert!(fired_sleep, "the sleep timer of the mode fires");
    assert!(!sounds(&plugins), "what played faded out and stopped");
    // The fade gives the speaker its volume back.
    assert_eq!(volume(&plugins), 20);

    // The louder key raises the volume past 20: no restriction holds it there.
    press(&mut node, &plugins, 2);
    assert_eq!(volume(&plugins), 25);

    // At 07:00 the mode ends and the station shows the family's home again.
    at_time(&mut node, &clock, NOON + 18 * HOUR + 10_000);
    assert_eq!(active_mode(&node), None);
    assert!(
        said(&node, 0).starts_with("Wielki pożar"),
        "{}",
        said(&node, 0)
    );
}

/// S-23, "A mode does not reset a limit": the family heard its three stories; under the evening Strażak Sam stays closed
/// with 🌙 on the mode's screen and is refused, the lullabies play, and the count is the same before, during and after
/// the mode.
#[test]
fn s_23_a_mode_does_not_reset_a_limit() {
    let folder = folder("s-23");
    let plugins = Simulators::default();
    let clock = SetClock::new(NOON, true);
    let mut node = evening_mode_node(&folder, &plugins, &clock);
    // Three stories, each started again after the radio.
    for _ in 0..3 {
        assert!(played(&press(&mut node, &plugins, SAM)));
        assert!(played(&press(&mut node, &plugins, RADIO)));
    }
    assert_eq!(stories_today(&node), 3);

    at_time(&mut node, &clock, EIGHT_PM + 10_000);
    assert_eq!(active_mode(&node).as_deref(), Some("evening"));
    let sam = said(&node, 1);
    assert!(sam.contains("limit"), "{sam}");
    let events = press(&mut node, &plugins, 1);
    assert!(!played(&events), "{events:?}");
    assert!((events.iter()).any(|event| matches!(
        event,
        Event::PlayRefused { reason: Refusal::Restricted { rule, .. }, .. } if rule.to_string() == "stories-a-day"
    )));
    assert!(
        played(&press(&mut node, &plugins, 0)),
        "the lullabies are outside the limit"
    );
    assert_eq!(stories_today(&node), 3);

    // The mode ends before midnight, by the API: the count is still the same.
    (node)
        .stop_mode(
            &Caller::local(),
            &jukelet_api::station::StopMode {
                station: "demo".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(active_mode(&node), None);
    assert_eq!(stories_today(&node), 3);
    assert!(said(&node, 0).contains("limit"), "{}", said(&node, 0));
}

/// The simulators, with the radio source over one station of the configuration, Radio Zet.
struct Tuner(Simulators);

impl Plugins for Tuner {
    fn source(&self, plugin: &Slug, settings: &Settings) -> Result<Box<dyn Source>, String> {
        match plugin.as_str() {
            "radio" => Ok(Box::new(Radio::answering_at_once(
                vec![Station {
                    key: "zet".into(),
                    name: "Radio Zet".into(),
                    url: "http://stream.test/zet.mp3".into(),
                }],
                None,
            ))),
            _ => self.0.source(plugin, settings),
        }
    }

    fn output(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Output>, String> {
        self.0.output(plugin, settings, host)
    }

    fn surface(
        &self,
        plugin: &Slug,
        settings: &Settings,
        host: Box<dyn HostEvents>,
    ) -> Result<Box<dyn Surface>, String> {
        self.0.surface(plugin, settings, host)
    }
}

/// The household of S-03: a profile that speaks Polish in the voice `fake`, whose engine writes a WAV header
/// and the text it was given; a key of the radio, counted by a limit, and a key of "what's this song?". The speaker
/// sets its volume and makes an announcement by pausing what it plays and playing it again afterwards. The household
/// keeps history.
const RADIO_ROOM: &str = r#"
schema: 1
household: { history: true }
sources:
  radio: { plugin: radio }
outputs:
  browser:
    plugin: simulated-output
    settings: { plays: [mp3, wav, pcm], local-files: true, volume: true, announce: [pause-resume] }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: kids
profiles:
  kids: { name: Dzieci, home: home, language: pl, voice: fake }
screens:
  home:
    name: Home
    placements:
      zet: { order: 10, item: { source: radio, path: station/zet }, label: Radio }
      what: { order: 20, action: say.now-playing }
rules:
  radio-a-day:
    scope: { profile: kids }
    template: daily-count-limit
    with: { limit: 5, grace: 0s, items: [ { source: radio, path: station/zet } ] }
speech:
  voices:
    fake: { command: [sh, -c, '{ printf ''RIFF\0\0\0\0WAVE''; cat; } > "$1"', engine, '{output}'] }
"#;

/// Presses "what's this song?" and plays the announcement to its end; the words the speaker was handed, and the
/// events of the press and of the radio played again after it.
fn ask_the_song(node: &mut Node, plugins: &Tuner) -> (String, Vec<Event>) {
    let surface = plugins.0.surface.borrow().clone().unwrap();
    let output = plugins.0.output.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 1).unwrap();
    node.pump();
    node.wait_for_speech(Duration::from_secs(10));
    node.pump();
    let said = output
        .borrow()
        .taken("tab")
        .expect("the speaker was handed the words")
        .title
        .clone();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    output.borrow_mut().finish("tab").unwrap();
    node.pump();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    (said, node.take_events())
}

fn radio_today(node: &Node) -> u32 {
    let explain = Explain {
        station: None,
        profile: None,
        item: None,
    };
    let counters: Vec<CounterCount> = node
        .explain_rules(&Caller::local(), &explain)
        .unwrap()
        .counters;
    (counters.iter())
        .find(|count| count.rule.to_string() == "radio-a-day")
        .expect("the limit's counter is explained")
        .count
}

/// S-03, "What's this song?" during radio: the station names its song in its stream, and a press says its title and
/// artist in the profile's language and voice; a station that names none is said not to tell. After each, the same
/// station plays again at the volume it had, and the limit that counts the radio does not count it again. A live
/// stream has no progress. The history has the radio once, played again after each announcement as the same play,
/// and nothing of the announcements.
#[test]
fn s_03_whats_this_song_during_radio() {
    let here = folder("s-03");
    let plugins = Tuner(Simulators::default());
    let config = parse(RADIO_ROOM, "home.yaml").unwrap();
    let store = Box::new(SqliteStore::open(here.join("state.db")).unwrap());
    let cache = Cache::open(&here.join("cache")).unwrap();
    let mut node =
        Node::start_cached(&here, store, cache, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    node.use_speech_folder(here.join("speech"));
    let output = plugins.0.output.borrow().clone().unwrap();
    let surface = plugins.0.surface.borrow().clone().unwrap();
    let radio = |output: &SimulatedOutput| {
        let taken = output.taken("tab").expect("the speaker plays");
        (taken.title.clone(), taken.form.clone())
    };

    surface.borrow_mut().press("deck", 0, 0).unwrap();
    node.pump();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    assert!(played(&node.take_events()));
    let playing = radio(&output.borrow());
    let volume = output.borrow_mut().volume("tab".into()).unwrap();
    assert_eq!(radio_today(&node), 1);

    output.borrow_mut().report_metadata(
        "tab",
        NowPlaying {
            title: Some("Dziewczyna z Ipanemy".into()),
            artist: Some("Astrud Gilberto".into()),
            album: None,
        },
    );
    node.pump();
    let (said, events) = ask_the_song(&mut node, &plugins);
    assert_eq!(
        said,
        "Teraz gra: Dziewczyna z Ipanemy. Wykonawca: Astrud Gilberto."
    );
    assert_eq!(radio(&output.borrow()), playing, "{events:?}");
    assert_eq!(
        output.borrow().current("tab").map(|(_, plays)| plays),
        Some(true)
    );
    assert_eq!(output.borrow_mut().volume("tab".into()).unwrap(), volume);

    // The radio played again is a new request, which has named no song yet: what it named before is not said of it.
    let (said, events) = ask_the_song(&mut node, &plugins);
    assert_eq!(said, "Ta stacja nie mówi, co gra.");
    assert_eq!(radio(&output.borrow()), playing, "{events:?}");
    assert_eq!(
        output.borrow().current("tab").map(|(_, plays)| plays),
        Some(true)
    );
    assert_eq!(output.borrow_mut().volume("tab".into()).unwrap(), volume);

    node.advance(READ_CLOCK_EVERY);
    assert_eq!(
        radio_today(&node),
        1,
        "the announcements did not count as plays"
    );
    let history = node
        .history_list(
            &Caller::local(),
            &jukelet_api::history::List {
                profile: "kids".parse().unwrap(),
                from: None,
                to: None,
                after: None,
            },
        )
        .expect("the history is read");
    let plays: Vec<(&str, bool)> = (history.plays.iter())
        .map(|play| (play.title.as_str(), play.end.is_some()))
        .collect();
    assert_eq!(
        plays,
        [("Radio Zet", false)],
        "the radio plays on, as one play"
    );
    let _ = std::fs::remove_dir_all(&here);
}
