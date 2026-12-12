//! What the node asks its sources by itself (D230 of `plan-0.4.md`, the owner's decision of 2026-12-08): only the
//! items on the pages the surfaces show, and those only again once the lifetime their source gave is over; an item
//! pressed before it was described is asked for then; a wait a service asked for outlives a restart; and reading the
//! node through its API asks no source anything.

mod common;

use common::*;
use jukelet_api::surface::Screen;
use jukelet_core::storage::{MemoryStore, Store, Write};
use jukelet_host::cache::Cache;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::{DESCRIBE_EVERY, DESCRIBE_SOON, Node, SERVICE_WAITS};
use jukelet_host::storage::SqliteStore;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("in-sight")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The catalogue, with the episode on the first key let be kept for an hour, as a service gives its descriptions a
/// lifetime.
fn kept_for_an_hour() -> SimulatedSource {
    SimulatedSource::new(vec![
        Entry::folder(
            "sam",
            "Strażak Sam",
            vec![
                Entry::track("sam/1", "Wielki pożar", stream("http://files/sam-1.mp3"))
                    .kept_for(3600),
            ],
        ),
        Entry::track(
            "trojka",
            "Trójka",
            stream("https://stream.example/trojka.aac"),
        ),
        Entry::track("album", "Kind of Blue", stream("http://files/album.flac")),
    ])
}

fn times_asked(household: &Household, path: &str) -> usize {
    (household.plugins.gotten.borrow().iter())
        .filter(|asked| *asked == path)
        .count()
}

/// An item in sight is asked for again only once the lifetime its source gave is over, however long the screen stays
/// in sight; an item its source gave no lifetime, as a folder of files, is asked every minute while it is in sight.
#[test]
fn an_item_in_sight_is_asked_again_only_after_its_lifetime() {
    let plugins = Simulators::default();
    plugins.changed.set(Some(kept_for_an_hour));
    let mut household = household_with(HOUSEHOLD, plugins);
    assert_eq!(times_asked(&household, "sam/1"), 1);
    assert_eq!(times_asked(&household, "trojka"), 1);
    for _ in 0..59 {
        household.node.advance(DESCRIBE_EVERY);
    }
    assert_eq!(times_asked(&household, "sam/1"), 1, "within its hour");
    assert!(times_asked(&household, "trojka") > 50);
    household.node.advance(DESCRIBE_EVERY);
    household.node.advance(DESCRIBE_SOON);
    assert_eq!(times_asked(&household, "sam/1"), 2, "once its hour is over");
}

/// A screen that opens shows at once what the node knows of its items, and only then are those whose lifetime is
/// over asked for again: the household does not wait for a source to see a screen it has seen before.
#[test]
fn a_screen_seen_before_is_drawn_before_its_items_are_asked_again() {
    const TWO_SCREENS: &str = r#"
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
      away: { order: 0, screen: radio }
      sam: { order: 10, item: { source: catalogue, path: sam/1 } }
  radio:
    name: Radio
    placements:
      back: { order: 0, screen: stories }
"#;
    let plugins = Simulators::default();
    plugins.changed.set(Some(kept_for_an_hour));
    let mut household = household_with(TWO_SCREENS, plugins);
    let sam = household.key(0, 1).expect("the episode is shown");
    household.press(0, 0);
    assert!(household.key(0, 1).as_ref() != Some(&sam));
    household.node.advance(Duration::from_secs(61 * 60));
    assert_eq!(
        times_asked(&household, "sam/1"),
        1,
        "not asked out of sight"
    );

    let shown = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (surface, seen) = (household.surface.clone(), shown.clone());
    *household.plugins.on_get.borrow_mut() = Some(Box::new(move |path: &str| {
        let drawn = surface.borrow().image("deck", 0, 1) == Some(&sam);
        seen.borrow_mut().push((path.to_owned(), drawn));
    }));
    household.press(0, 0);
    assert_eq!(
        *shown.borrow(),
        [("sam/1".to_owned(), true)],
        "the episode's tile was drawn when it was asked for"
    );
}

/// A press on an item the node could not describe yet, as one whose service asked to wait when its screen came into
/// sight, is served at once, as a press passes a wait: the node asks the source for that item alone, then plays it.
#[test]
fn a_press_on_an_item_not_described_is_served_with_its_own_request() {
    let plugins = Simulators::default();
    plugins.throttle.wait(40);
    let mut household = household_with(HOUSEHOLD, plugins);
    household.node.take_events();
    household.plugins.throttle.wait(0);
    household.plugins.gotten.borrow_mut().clear();
    let asked = household.plugins.throttle.asked();
    let events = household.press(0, 0);
    assert!(
        matches!(&events[..], [jukelet_core::Event::PlayRequested { item: played, .. }] if *played == item("sam/1")),
        "{events:?}"
    );
    assert_eq!(*household.plugins.gotten.borrow(), ["sam/1"]);
    let made = household.plugins.throttle.asked() - asked;
    assert!((1..=2).contains(&made), "{made} requests");
}

/// A press on an item the node does not know, whose service asks to wait no longer than a press is waited for, waits
/// for it with the key busy and plays it once the source says what it is.
#[test]
fn a_press_waits_out_a_short_wait_of_the_service() {
    let plugins = Simulators::default();
    plugins.throttle.wait(40);
    let mut household = household_with(HOUSEHOLD, plugins);
    household.node.take_events();
    household.plugins.throttle.wait(5);
    let events = household.press(0, 0);
    assert!(
        !(events.iter()).any(|event| matches!(
            event,
            jukelet_core::Event::PlayRefused { .. } | jukelet_core::Event::PlayRequested { .. }
        )),
        "{events:?}"
    );
    // The service's wait is over within the 10 s a press is waited for: the press is served then.
    household.plugins.throttle.wait(0);
    let mut events = Vec::new();
    for _ in 0..6 {
        household.node.advance(Duration::from_secs(1));
        events.extend(household.node.take_events());
    }
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            jukelet_core::Event::PlayRequested { item: played, .. } if *played == item("sam/1")
        )),
        "{events:?}"
    );
}

/// A press on an item the node does not know, whose service asks to wait longer than a press is waited for, is
/// refused as offline, as a press on an item the node knows would be when its service is away, not as an item the
/// node does not know; the log says that the service asks to wait.
#[test]
fn a_press_on_an_item_its_service_will_not_say_now_is_refused_as_offline() {
    let plugins = Simulators::default();
    plugins.throttle.wait(60 * 60);
    let mut household = household_with(HOUSEHOLD, plugins);
    household.node.take_events();
    household.node.take_log();
    let events = household.press(0, 0);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            jukelet_core::Event::PlayRefused { item: refused, reason: jukelet_core::Refusal::Offline, .. }
                if *refused == item("sam/1")
        )),
        "{events:?}"
    );
    let log = household.node.take_log().join("\n");
    assert!(log.contains("its service asks to wait"), "{log}");
}

/// While a service asks to wait, the node does not read the cache again and again for the items in sight it has
/// nothing of: once for each, however many ticks pass.
#[test]
fn a_wait_does_not_read_the_cache_at_every_tick() {
    let folder = folder("ticks");
    let plugins = Simulators::default();
    plugins.throttle.wait(60 * 60);
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let store = Box::new(jukelet_core::storage::MemoryStore::default());
    let mut node = jukelet_host::node::Node::start_cached(
        &folder,
        store,
        cache.clone(),
        &config,
        &plugins,
        None,
    )
    .expect("the node starts");
    let before = node.looks();
    for _ in 0..3000 {
        node.advance(Duration::from_millis(20));
    }
    // The four items of the home screen, each read once.
    assert!(cache.looked_up() <= 4, "{} reads", cache.looked_up());
    // And looked at when one of them is to be asked again, not at each of the 3000 ticks: after 2 s, then every 30 s.
    let looks = node.looks() - before;
    assert!(looks <= 5, "{looks} looks");
}

/// The item a rule plays is described though no surface shows it, so that the rule, firing with nobody looking, plays
/// it rather than refuse it as an item the node does not know.
#[test]
fn the_item_a_rule_plays_is_described_out_of_sight() {
    const RULED: &str = r#"
schema: 1
household: { timezone: Europe/Warsaw }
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
      sam: { order: 10, item: { source: catalogue, path: sam/1 } }
rules:
  radio-at-half-past-one:
    scope: { station: demo }
    template: schedule
    with: { at: "13:30", item: { source: catalogue, path: trojka } }
"#;
    /// 2026-12-03 12:00 UTC, 13:00 in Warsaw.
    const NOON: u64 = 1_796_299_200_000;
    #[derive(Clone)]
    struct SetClock(std::sync::Arc<std::sync::atomic::AtomicU64>);
    impl jukelet_host::clock::Clock for SetClock {
        fn read(&self) -> jukelet_host::clock::WallClock {
            jukelet_host::clock::WallClock {
                unix_ms: self.0.load(std::sync::atomic::Ordering::Relaxed),
                synchronised: true,
            }
        }
    }
    let clock = SetClock(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(NOON)));
    let mut household = household_with(RULED, Simulators::default());
    household.node.use_clock(Box::new(clock.clone()));
    household.node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    assert_eq!(
        times_asked(&household, "trojka"),
        1,
        "asked though out of sight"
    );
    household.node.take_events();
    (clock.0).store(NOON + 30 * 60 * 1000, std::sync::atomic::Ordering::Relaxed);
    household.node.advance(jukelet_host::node::READ_CLOCK_EVERY);
    let events = household.node.take_events();
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            jukelet_core::Event::PlayRequested { item: played, .. } if *played == item("trojka")
        )),
        "{events:?}"
    );
}

/// A household whose home screen is a group (`core.next: group`) of the items at `paths` of the catalogue, in order,
/// on a deck of 2 × 3 keys: the first page shows the first four, or the key of next first and the first three after
/// it. `many/<n>` is a track of the catalogue for `n` up to 8, and one it does not have above; `sam` is a folder.
fn grouped(paths: &[&str], next_key: bool) -> Household {
    let mut placements = String::new();
    for (n, path) in paths.iter().enumerate() {
        placements.push_str(&format!(
            "      t{n}: {{ order: {}, item: {{ source: catalogue, path: {path} }} }}\n",
            n + 1
        ));
    }
    if next_key {
        placements.push_str("      next: { order: 0, action: playback.next }\n");
    }
    let document = format!(
        r#"
schema: 1
sources:
  catalogue: {{ plugin: simulated-source, settings: {{ many: 8 }} }}
outputs:
  browser: {{ plugin: simulated-output }}
stations:
  demo:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ rows: 2, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: tracks }}
screens:
  tracks:
    name: Tracks
    behaviours: {{ core.next: group }}
    placements:
{placements}"#
    );
    household_with(&document, Simulators::default())
}

/// What the household's events say of the queue: the item a press or the queue asked to play, the end of the queue.
fn queue_said(
    events: &[jukelet_core::Event],
) -> (Option<jukelet_domain::id::ItemId>, Option<String>) {
    let played = (events.iter()).find_map(|event| match event {
        jukelet_core::Event::PlayRequested { item, .. } => Some(*item),
        _ => None,
    });
    let ended = (events.iter()).find_map(|event| match event {
        jukelet_core::Event::QueueEnded { reason, .. } => Some(format!("{reason:?}")),
        _ => None,
    });
    (played, ended)
}

/// The item that plays next in a queue is described though no surface shows it: the next of a group whose page the
/// surface does not show is asked for once the one before it plays. One taken into the queue before it was described
/// that turns out to be a folder is passed over when its turn comes near, as it would have been had it been known.
#[test]
fn the_next_item_of_a_queue_is_described_out_of_sight() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "sam", "many/7", "many/8",
    ];
    let mut household = grouped(&paths, false);
    for n in 1..=8 {
        let asked = times_asked(&household, &format!("many/{n}"));
        assert_eq!(asked, usize::from(n <= 4), "many/{n} at the start");
    }
    // The last of the first page is pressed: the fifth, which follows it, is asked for as it plays.
    household.press(1, 0);
    household.tick();
    household.node.advance(DESCRIBE_SOON);
    assert_eq!(
        times_asked(&household, "many/5"),
        1,
        "asked as the next to play"
    );
    // The fifth plays; the folder after it is described, and passed over: the seventh follows the fifth.
    assert_eq!(to_the_end(&mut household), Some(item("many/5")));
    household.node.advance(DESCRIBE_SOON);
    assert_eq!(times_asked(&household, "sam"), 1, "the folder is described");
    assert_eq!(to_the_end(&mut household), Some(item("many/7")));
}

/// An entry of a group its source does not have is passed over, as the node passed over it when it knew every entry:
/// one out of sight, found missing as it comes next; one in sight, known missing before the press; and one after a
/// folder. The queue never ends at an entry merely not known yet.
#[test]
fn a_queue_passes_over_an_entry_its_source_does_not_have() {
    // Out of sight, next after the one pressed.
    let mut household = grouped(
        &[
            "many/1", "many/2", "many/3", "many/4", "many/99", "many/6", "many/7",
        ],
        false,
    );
    assert_eq!(times_asked(&household, "many/99"), 0, "out of sight");
    household.press(1, 0);
    household.tick();
    household.node.advance(DESCRIBE_SOON);
    assert_eq!(times_asked(&household, "many/99"), 1, "asked as the next");
    // Passed over at once, so that the one after it is described before its turn.
    assert_eq!(times_asked(&household, "many/6"), 1, "described ahead");
    assert_eq!(
        to_the_end(&mut household),
        Some(item("many/6")),
        "out of sight"
    );

    // In sight, known missing before the press: not asked again, passed over.
    let mut household = grouped(&["many/1", "many/99", "many/3", "many/4"], false);
    assert_eq!(times_asked(&household, "many/99"), 1, "asked at the start");
    household.press(0, 0);
    household.tick();
    household.node.advance(DESCRIBE_SOON);
    let asked = household.plugins.throttle.asked();
    assert_eq!(to_the_end(&mut household), Some(item("many/3")), "in sight");
    assert_eq!(
        household.plugins.throttle.asked(),
        asked,
        "the source is not asked again"
    );

    // A folder, then an entry the source does not have, both out of sight.
    let mut household = grouped(
        &[
            "many/1", "many/2", "many/3", "many/4", "sam", "many/99", "many/7",
        ],
        false,
    );
    household.press(1, 0);
    household.tick();
    household.node.advance(DESCRIBE_SOON);
    household.node.advance(DESCRIBE_SOON);
    assert_eq!(times_asked(&household, "many/7"), 1, "described ahead");
    assert_eq!(
        to_the_end(&mut household),
        Some(item("many/7")),
        "after a folder"
    );
}

/// The key of next goes on to an entry the node does not know yet once its source said what it is, past one its
/// source does not have, rather than refusing it as unknown.
#[test]
fn next_asks_for_an_entry_not_described_yet() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "many/99", "many/7",
    ];
    let mut household = grouped(&paths, true);
    // The first page shows the first three and the key of next; nothing past it is known.
    assert_eq!(times_asked(&household, "many/4"), 0, "out of sight");
    household.press(1, 0);
    household.tick();
    household.tick();
    // Next at once, before the node looked at what follows: the fourth is asked for, and plays.
    let (played, ended) = queue_said(&household.press(0, 0));
    assert_eq!((played, ended), (Some(item("many/4")), None));
    assert_eq!(times_asked(&household, "many/4"), 1);
    household.tick();
    household.tick();
    let (played, _) = queue_said(&household.press(0, 0));
    assert_eq!(played, Some(item("many/5")));
    household.tick();
    household.tick();
    // Past the entry the source does not have, to the seventh.
    let (played, ended) = queue_said(&household.press(0, 0));
    assert_eq!((played, ended), (Some(item("many/7")), None));
}

/// A queue that waits for what its next entry is gives up when something else is played meanwhile: the entry does not
/// start over what was pressed.
#[test]
fn a_queue_waiting_for_its_next_entry_gives_way_to_a_press() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "many/6", "many/7",
    ];
    let mut household = grouped(&paths, true);
    household.press(1, 0);
    household.tick();
    household.tick();
    // The service asks to wait a few seconds: next waits for the fourth, with its key busy.
    household.plugins.throttle.wait(5);
    let events = household.press(0, 0);
    assert!(
        !(events.iter()).any(|event| matches!(
            event,
            jukelet_core::Event::PlayRequested { .. }
                | jukelet_core::Event::PlayRefused { .. }
                | jukelet_core::Event::SkipRefused { .. }
        )),
        "next waits: {events:?}"
    );
    // Meanwhile the first is pressed, and plays.
    let (played, _) = queue_said(&household.press(0, 1));
    assert_eq!(played, Some(item("many/1")));
    household.plugins.throttle.wait(0);
    let mut events = Vec::new();
    for _ in 0..6 {
        household.node.advance(Duration::from_secs(1));
        events.extend(household.node.take_events());
    }
    let (played, ended) = queue_said(&events);
    assert_eq!((played, ended), (None, None), "{events:?}");
}

/// A press of next that waits for its entry is overtaken when the item that plays comes to its end meanwhile: the
/// queue goes on by itself to that entry, and the key of next is no longer busy.
#[test]
fn next_waiting_when_the_queue_goes_on_by_itself_leaves_its_key() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "many/6", "many/7",
    ];
    let mut household = grouped(&paths, true);
    household.press(1, 0);
    household.tick();
    household.tick();
    let idle = household.key(0, 0);
    household.plugins.throttle.wait(5);
    let (played, _) = queue_said(&household.press(0, 0));
    assert_eq!(played, None, "next waits");
    assert_ne!(household.key(0, 0), idle, "the key of next is busy");
    // The third comes to its end while next waits.
    (household.output.borrow_mut()).report_position("tab", 59_000, Some(60_000));
    household.node.pump();
    household.output.borrow_mut().finish("tab").unwrap();
    household.node.pump();
    household.plugins.throttle.wait(0);
    let mut events = household.node.take_events();
    for _ in 0..6 {
        household.node.advance(Duration::from_secs(1));
        events.extend(household.node.take_events());
    }
    assert_eq!(queue_said(&events), (Some(item("many/4")), None));
    household.node.advance(Duration::from_secs(30));
    assert_eq!(household.key(0, 0), idle, "the key of next is not busy");
}

/// What the source said of the entry a press of next waited for is not kept when the press's surface is gone before
/// the answer came: the queue that reaches that entry later asks again rather than take an answer that is old.
#[test]
fn an_answer_for_a_surface_gone_is_not_kept_for_the_queue() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "many/6", "many/7",
    ];
    let mut household = grouped(&paths, true);
    household.press(1, 0);
    household.tick();
    household.tick();
    household.plugins.throttle.wait(5);
    let (played, _) = queue_said(&household.press(0, 0));
    assert_eq!(played, None, "next waits");
    // The deck is unplugged, and the service then asks to wait longer than a list is waited for: the answer is that
    // the fourth cannot be had now.
    household.surface.borrow_mut().unplug("deck");
    household.node.pump();
    household.plugins.throttle.wait(12);
    household.node.advance(Duration::from_secs(1));
    household.node.advance(Duration::from_secs(1));
    // The service then asks for short waits only, so the fourth is not described in the background; when the third
    // comes to its end, the fourth is asked for again, waited for, and plays.
    household.plugins.throttle.wait(5);
    household.node.advance(Duration::from_secs(15));
    household.node.take_events();
    (household.output.borrow_mut()).report_position("tab", 59_000, Some(60_000));
    household.node.pump();
    household.output.borrow_mut().finish("tab").unwrap();
    household.node.pump();
    let mut events = household.node.take_events();
    household.plugins.throttle.wait(0);
    for _ in 0..6 {
        household.node.advance(Duration::from_secs(1));
        events.extend(household.node.take_events());
    }
    assert_eq!(
        queue_said(&events),
        (Some(item("many/4")), None),
        "{events:?}"
    );
}

/// An entry not described because its service asks to wait ends the queue as offline, the reason a known item would
/// be refused for, not as an item the node does not know.
#[test]
fn a_queue_at_an_entry_its_service_will_not_say_now_ends_as_offline() {
    let paths = [
        "many/1", "many/2", "many/3", "many/4", "many/5", "many/6", "many/7",
    ];
    let mut household = grouped(&paths, false);
    assert_eq!(times_asked(&household, "many/5"), 0, "out of sight");
    household.plugins.throttle.wait(60 * 60);
    household.press(1, 0);
    household.tick();
    household.tick();
    (household.output.borrow_mut()).report_position("tab", 59_000, Some(60_000));
    household.node.pump();
    household.output.borrow_mut().finish("tab").unwrap();
    household.node.pump();
    let (played, ended) = queue_said(&household.node.take_events());
    assert_eq!((played, ended.as_deref()), (None, Some("Offline")));
}

/// Lets what the household's output plays come to its end: what plays next, if anything.
fn to_the_end(household: &mut Household) -> Option<jukelet_domain::id::ItemId> {
    household.tick();
    household.tick();
    (household.output.borrow_mut()).report_position("tab", 59_000, Some(60_000));
    household.node.pump();
    household.output.borrow_mut().finish("tab").unwrap();
    household.node.pump();
    (household.node.take_events().into_iter()).find_map(|event| match event {
        jukelet_core::Event::PlayRequested { item, .. } => Some(item),
        _ => None,
    })
}

/// What the cache kept of an item, within the lifetime its source gave, is trusted only with its picture: an item
/// whose picture the cache has not is asked of its source at a start, one without a picture to have is not.
#[test]
fn a_kept_item_is_trusted_only_with_its_picture() {
    let folder = folder("pictured");
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let kept = |path: &str, artwork: bool| jukelet_domain::item::Item {
        id: item(path),
        title: path.to_owned(),
        forms: Vec::new(),
        item_type: None,
        has_children: false,
        artwork,
        policy: Default::default(),
        ancestors: Vec::new(),
    };
    let now = SystemTime::now();
    cache
        .keep_for(&kept("sam/1", true), Some(60 * 60), now)
        .unwrap();
    cache
        .keep_for(&kept("trojka", false), Some(60 * 60), now)
        .unwrap();
    let household = household_in(HOUSEHOLD, &folder, Simulators::default());
    assert_eq!(
        times_asked(&household, "sam/1"),
        1,
        "its picture is not kept"
    );
    assert_eq!(
        times_asked(&household, "trojka"),
        0,
        "it has no picture to keep"
    );
}

fn sqlite(folder: &Path) -> Box<dyn Store> {
    Box::new(SqliteStore::open(folder.join("state.db")).expect("the store opens"))
}

fn started(folder: &Path, store: Box<dyn Store>, plugins: &Simulators) -> Node {
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let cache = Cache::open(&folder.join("cache")).unwrap();
    Node::start_cached(folder, store, cache, &config, plugins, None).expect("the node starts")
}

fn held(log: &[String]) -> usize {
    (log.iter())
        .filter(|line| line.contains("asked before the restart to wait until"))
        .count()
}

/// A wait a service asked for is kept in the node's state: a node that restarts within it asks the source nothing,
/// not even what is in sight, says once until when it holds it, and asks once the wait is over; the wait is then
/// forgotten, so that the next restart holds nothing.
#[test]
fn a_wait_a_service_asked_for_outlives_a_restart() {
    let folder = folder("wait");
    let before = Simulators::default();
    before.throttle.wait(2 * 60 * 60);
    let mut node = started(&folder, sqlite(&folder), &before);
    node.advance(DESCRIBE_SOON);
    assert!(before.throttle.asked() > 0);
    drop(node);

    let after = Simulators::default();
    let mut node = started(&folder, sqlite(&folder), &after);
    assert_eq!(held(&node.take_log()), 1);
    assert_eq!(after.throttle.asked(), 0, "nothing at the start");
    node.advance(Duration::from_secs(60 * 60));
    node.advance(DESCRIBE_EVERY);
    assert_eq!(after.throttle.asked(), 0, "nothing within the wait");
    node.advance(Duration::from_secs(60 * 60));
    node.advance(DESCRIBE_SOON);
    assert!(after.throttle.asked() > 0, "asked once the wait is over");
    drop(node);

    let again = Simulators::default();
    let node = started(&folder, sqlite(&folder), &again);
    drop(node);
    let mut node = started(&folder, sqlite(&folder), &again);
    assert_eq!(held(&node.take_log()), 0);
}

/// A wait kept beyond the longest the node takes from one answer, as a clock that went back leaves, is cut to that.
#[test]
fn a_wait_kept_beyond_the_longest_is_cut_to_it() {
    let folder = folder("longest");
    let mut store = MemoryStore::default();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let until = now + 10 * 24 * 60 * 60;
    store
        .apply(vec![Write::Put {
            collection: SERVICE_WAITS.into(),
            key: "catalogue".into(),
            value: format!("simulated-source {until}").into_bytes(),
        }])
        .unwrap();
    let plugins = Simulators::default();
    let mut node = started(&folder, Box::new(store), &plugins);
    assert_eq!(held(&node.take_log()), 1);
    let left = node.overview(&Caller::local()).unwrap().requests[0]
        .wait_s
        .expect("the source waits");
    assert!(left <= 24 * 60 * 60, "{left} s");
    assert_eq!(plugins.throttle.asked(), 0);
}

/// Reading the node through its API, as the WebUI does, asks no source anything.
#[test]
fn api_reads_ask_no_source() {
    let mut household = household(HOUSEHOLD);
    let asked = household.plugins.throttle.asked();
    let gotten = household.plugins.gotten.borrow().len();
    let node = &household.node;
    let _ = node.overview(&Caller::local()).unwrap();
    let _ = node.compatibility(&Caller::local()).unwrap();
    let _ = node.account_notices(&Caller::local()).unwrap();
    let _ = node.screen(
        &Caller::local(),
        &Screen {
            surface: "deck".parse().unwrap(),
        },
    );
    let _ = node.now_playing(
        &Caller::local(),
        &jukelet_api::playback::NowPlaying {
            output: "browser/tab".parse().unwrap(),
        },
    );
    assert_eq!(household.plugins.throttle.asked(), asked);
    assert_eq!(household.plugins.gotten.borrow().len(), gotten);
    let _ = household.node.take_changes();
}
