//! A source whose service asks to wait (D172 of `plan-0.4.md`): the node leaves the source alone for as long as its
//! `rate-limited` says, shows what it knows of its items meanwhile, says so once, and tells in `node.overview` how
//! long is left and how many requests the source made.

mod common;

use common::*;
use jukelet_api::node::SourceRequests;
use jukelet_api::surface::Screen;
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
use jukelet_host::node::{DESCRIBE_EVERY, LISTING_WAIT};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(100);

/// The household with the folder of the catalogue on its last key.
fn with_folder() -> String {
    HOUSEHOLD.replace(
        "      gone:",
        "      folder: { order: 50, item: { source: catalogue, path: sam } }\n      gone:",
    )
}

fn requests(home: &Household) -> SourceRequests {
    let mut requests = home.node.overview(&Caller::local()).unwrap().requests;
    assert_eq!(requests.len(), 1, "{requests:?}");
    requests.remove(0)
}

fn advance(home: &mut Household, time: Duration) {
    for _ in 0..(time.as_millis() / TICK.as_millis()) {
        home.node.advance(TICK);
    }
}

fn waits(log: &[String]) -> Vec<&String> {
    (log.iter())
        .filter(|line| line.contains("asks to wait"))
        .collect()
}

/// While the service asks to wait, the source is asked once and then left alone until the wait is over, however often
/// the node would ask; the tiles stay as they were, the log says it once, and the overview counts the seconds down.
#[test]
fn a_source_whose_service_asks_to_wait_is_left_alone_until_then() {
    let mut home = household(HOUSEHOLD);
    let tiles = |home: &Household| {
        [(0, 0), (0, 1), (0, 2), (1, 0)].map(|(row, column)| home.key(row, column))
    };
    let before = tiles(&home);
    assert_eq!(before[1], drawn(None, "Radio", Live::Idle));
    assert_eq!(requests(&home).wait_s, None);
    home.node.take_log();

    // The minute's asking for every item meets the limit at its first call.
    let throttle = home.plugins.throttle.clone();
    throttle.wait(40);
    let asked = throttle.asked();
    advance(&mut home, DESCRIBE_EVERY);
    assert_eq!(
        throttle.asked(),
        asked + 1,
        "one call met the limit, and none after it"
    );
    advance(&mut home, TICK);
    assert_eq!(tiles(&home), before);
    let log = home.node.take_log();
    assert_eq!(
        waits(&log),
        [
            "source 'catalogue': its service asks to wait 40 s; the source is not asked until then, and what is \
          known of its items stays"
        ],
        "{log:?}"
    );
    let left = requests(&home).wait_s.expect("the source waits");
    assert!((38..=40).contains(&left), "{left}");

    // Half a minute on, with the node asking again for what it could not ask: still nothing reaches the source.
    advance(&mut home, Duration::from_secs(30));
    assert_eq!(throttle.asked(), asked + 1);
    assert_eq!(tiles(&home), before);
    let left = requests(&home).wait_s.expect("the source still waits");
    assert!((8..=10).contains(&left), "{left}");

    // The wait is over and the service answers: the items are asked for again, and nothing more is said of waiting.
    throttle.wait(0);
    advance(&mut home, Duration::from_secs(45));
    assert!(throttle.asked() > asked + 1);
    assert_eq!(requests(&home).wait_s, None);
    assert_eq!(tiles(&home), before);
    let log = home.node.take_log();
    assert_eq!(waits(&log), Vec::<&String>::new(), "{log:?}");
}

/// A service that still asks to wait when the wait is over is asked once for each wait, and each is said.
#[test]
fn a_service_that_asks_to_wait_again_is_asked_once_a_wait() {
    let mut home = household(HOUSEHOLD);
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();
    throttle.wait(20);
    let asked = throttle.asked();
    advance(&mut home, DESCRIBE_EVERY + Duration::from_secs(120));
    advance(&mut home, TICK);
    let calls = throttle.asked() - asked;
    // Three minutes hold at most nine waits of 20 s, and the node asks again only every half a minute.
    assert!((2..=9).contains(&calls), "{calls}");
    let log = home.node.take_log();
    assert_eq!(waits(&log).len() as u64, calls, "{log:?}");
}

/// A press on a container while its source waits: a long wait is said at once and marks the key, and pressing again
/// does not ask the service; a wait shorter than a listing is waited for is waited out, and the list comes.
#[test]
fn a_listing_says_a_long_wait_at_once_and_waits_out_a_short_one() {
    let mut home = household(&with_folder());
    let screen = |home: &Household| {
        let deck = Screen {
            surface: "deck".parse().unwrap(),
        };
        home.node
            .screen(&Caller::local(), &deck)
            .expect("the deck shows a screen")
            .screen
    };
    let start = screen(&home);
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();

    throttle.wait(120);
    let asked = throttle.asked();
    home.press(1, 1);
    assert_eq!(screen(&home), start, "nothing was listed");
    assert_eq!(throttle.asked(), asked + 1);
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("its service asks to wait 120 s")),
        "{log:?}"
    );
    home.press(1, 1);
    home.press(1, 1);
    assert_eq!(
        throttle.asked(),
        asked + 1,
        "a press does not ask a service that waits"
    );
    assert_eq!(screen(&home), start);

    // The service is asked again when the wait is over, and now asks for a few seconds only.
    throttle.wait(0);
    advance(&mut home, Duration::from_secs(121));
    assert_eq!(requests(&home).wait_s, None);
    assert!(Duration::from_secs(3) < LISTING_WAIT);
    throttle.wait(3);
    home.node.take_log();
    let asked = throttle.asked();
    home.press(1, 1);
    assert_eq!(screen(&home), start, "the list is waited for");
    throttle.wait(0);
    advance(&mut home, Duration::from_secs(2));
    assert_eq!(throttle.asked(), asked + 1, "not before the wait is over");
    advance(&mut home, Duration::from_secs(2));
    assert_eq!(screen(&home), ScreenId::Children(item("sam")));
}

/// The requests a source's plugin sends through the node's client are counted in the count the node made for the
/// source, and the overview says the number.
#[test]
fn the_overview_says_how_many_requests_a_source_made() {
    let home = household(HOUSEHOLD);
    assert_eq!(
        requests(&home),
        SourceRequests {
            source: "catalogue".parse().unwrap(),
            requests: 0,
            wait_s: None,
        }
    );
    let count = home.plugins.requests.borrow()[&"catalogue".parse().unwrap()].clone();
    count.count();
    count.count();
    assert_eq!(requests(&home).requests, 2);
}

/// The household with a folder that plays when it is pressed and the same folder as a node to explore.
fn playing_and_exploring() -> String {
    with_folder()
        .replace(
            "      gone:",
            "      browse: { order: 60, explore: catalogue/sam, label: \"Browse\" }\n      gone:",
        )
        .replace("screens:", "behaviours:\n  core.on-enter: play\nscreens:")
}

fn played(events: &[jukelet_core::Event]) -> bool {
    (events.iter()).any(|event| matches!(event, jukelet_core::Event::PlayRequested { .. }))
}

/// A source that holds its exploration back, to keep room for what plays, answers `rate-limited` as one whose
/// service said so: the node cannot tell the two apart, and waits with what it asks of its own accord and with
/// browsing. What a press to play needs is asked all the same, and the source answers it (D172, D176).
#[test]
fn a_wait_does_not_stand_in_the_way_of_a_press_to_play() {
    let mut home = household(&playing_and_exploring());
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();
    throttle.wait_to_explore(300);

    // Browsing meets the source's own limit, and the node's wait begins.
    home.press(1, 2);
    advance(&mut home, TICK);
    let log = home.node.take_log();
    assert_eq!(
        waits(&log).len(),
        2,
        "the wait, and the node not listed: {log:?}"
    );
    assert!(requests(&home).wait_s.is_some());

    // What the node asks of its own accord waits, and browsing again does not ask.
    let asked = throttle.asked();
    advance(&mut home, DESCRIBE_EVERY);
    home.press(1, 2);
    assert_eq!(
        throttle.asked(),
        asked,
        "nothing but a play reaches the source"
    );

    // A press that plays the folder asks the source, which lets it through, and it plays.
    let pressed = home.press(1, 1);
    assert!(played(&pressed), "{pressed:?}");
    assert!(throttle.asked() > asked);
    assert!(
        requests(&home).wait_s.is_some(),
        "the wait goes on for the rest"
    );
}

/// A press to play is refused by the source itself when its service said to wait: the node asks, the source
/// answers `rate-limited`, and nothing plays.
#[test]
fn a_press_to_play_is_refused_by_a_service_that_asks_to_wait() {
    let mut home = household(&playing_and_exploring());
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();
    throttle.wait(120);
    let asked = throttle.asked();
    let pressed = home.press(1, 1);
    assert!(!played(&pressed), "{pressed:?}");
    assert_eq!(
        throttle.asked(),
        asked + 1,
        "the source was asked, and refused"
    );
    // The source said so itself: it is not asked for a play either until the seconds it said have passed.
    let pressed = home.press(1, 1);
    assert!(!played(&pressed), "{pressed:?}");
    assert_eq!(throttle.asked(), asked + 1, "not asked again meanwhile");
    throttle.wait(0);
    home.node.advance(Duration::from_secs(121));
    let asked = throttle.asked();
    let pressed = home.press(1, 1);
    assert!(played(&pressed), "{pressed:?}");
    assert!(throttle.asked() > asked);
}

/// A limit that begins in the middle of a page, while the forms of its entries are asked: the page is not listed
/// with entries that cannot be played, and the cache keeps nothing of it; the listing waits and comes whole when the
/// wait is over. The log says the wait once, and nothing for each entry.
#[test]
fn a_limit_in_the_middle_of_a_page_lists_no_entry_as_one_that_cannot_be_played() {
    let folder =
        std::env::temp_dir().join(format!("jukelet-limit-in-a-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let written = with_folder().replace(
        "      gone:",
        "      browse: { order: 60, explore: catalogue/sam, label: \"Browse\" }\n      gone:",
    );
    let mut home = household_in(&written, &folder, Simulators::default());
    home.node.take_log();
    // Whether the cache keeps the entry in what a node listed.
    let kept = || {
        (std::fs::read_dir(folder.join("cache/items")).unwrap())
            .filter_map(Result::ok)
            .filter(|file| file.file_name().to_string_lossy().starts_with("node-"))
            .any(|file| {
                std::fs::read_to_string(file.path()).is_ok_and(|text| text.contains("\"sam/1\""))
            })
    };
    let throttle = home.plugins.throttle.clone();
    let shown = |home: &Household| {
        let deck = Screen {
            surface: "deck".parse().unwrap(),
        };
        let shown = home
            .node
            .screen(&Caller::local(), &deck)
            .expect("the deck shows a screen");
        (shown.keys.iter())
            .map(|key| key.text.clone())
            .collect::<Vec<String>>()
    };

    // The node's child nodes and its page of entries are answered; the limit begins with the forms of an entry.
    throttle.wait_after(2, 3);
    home.press(1, 2);
    advance(&mut home, TICK);
    let waiting = shown(&home);
    assert!(
        waiting[1..].iter().all(String::is_empty),
        "the node is open and its listing waits: {waiting:?}"
    );
    assert!(!kept(), "the entry is not kept without its forms");
    let log = home.node.take_log();
    assert_eq!(waits(&log).len(), 1, "{log:?}");
    assert!(!log.iter().any(|line| line.contains("entry '")), "{log:?}");

    // The wait is over: the page comes whole, and no entry says that it cannot be played.
    throttle.wait(0);
    advance(&mut home, Duration::from_secs(4));
    let listed = shown(&home);
    assert_eq!(listed[1], "Wielki pożar", "{listed:?}");
    assert!(kept(), "the page is kept once it is whole");
    let _ = std::fs::remove_dir_all(&folder);
}

/// A change of a source's settings makes its plugin anew, and the service is the same one: the wait it asked for goes
/// on, and the items of the source are not all asked for at once.
#[test]
fn a_wait_goes_on_when_a_change_of_the_configuration_makes_the_source_anew() {
    let mut home = household(HOUSEHOLD);
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();
    throttle.wait(300);
    advance(&mut home, DESCRIBE_EVERY);
    let left = requests(&home).wait_s.expect("the source waits");
    let asked = throttle.asked();

    let changed = HOUSEHOLD.replace(
        "catalogue: { plugin: simulated-source }",
        "catalogue: { plugin: simulated-source, settings: { service: false } }",
    );
    assert_ne!(changed, HOUSEHOLD);
    let config = jukelet_host::config::parse(&changed, "home.yaml").unwrap();
    assert_eq!(home.node.apply(&config, &home.plugins), Ok(true));
    assert_eq!(home.plugins.sources.get(), 2, "the source was made anew");
    assert_eq!(
        throttle.asked(),
        asked,
        "and is not asked while its service waits"
    );
    let now = requests(&home).wait_s.expect("the source still waits");
    assert!(now <= left && now + 2 >= left, "{now} of {left}");
}

/// A press to play that the source answers with a short wait is waited for, and the source is not asked at every
/// tick meanwhile: once, and again when the seconds it said have passed.
#[test]
fn a_play_that_waits_for_a_short_limit_asks_the_source_once_until_it_is_over() {
    let mut home = household(&playing_and_exploring());
    home.node.take_log();
    let throttle = home.plugins.throttle.clone();
    throttle.wait(5);
    let asked = throttle.asked();
    let pressed = home.press(1, 1);
    assert!(!played(&pressed), "{pressed:?}");
    assert_eq!(throttle.asked(), asked + 1);
    advance(&mut home, Duration::from_secs(4));
    assert_eq!(
        throttle.asked(),
        asked + 1,
        "asked once while the source's seconds go by"
    );
    throttle.wait(0);
    advance(&mut home, Duration::from_secs(2));
    assert!(played(&home.node.take_events()), "the press is answered");
}

/// The list of a series is what the node asks for by itself, every hour: it waits as everything of that kind does.
#[test]
fn the_list_of_a_series_is_not_asked_for_while_the_service_asks_to_wait() {
    let written = format!(
        "{}{}",
        HOUSEHOLD.replace(
            "    placements:\n",
            "    placements:\n      next: { order: 5, series: sam }\n"
        ),
        "series:\n  sam:\n    name: Sam\n    recipe: { from: { source: catalogue, path: sam } }\n"
    );
    let mut home = household(&written);
    let throttle = home.plugins.throttle.clone();
    throttle.wait(2 * 60 * 60);
    advance(&mut home, DESCRIBE_EVERY);
    assert!(requests(&home).wait_s.is_some(), "the source waits");
    let asked = throttle.asked();
    // Over an hour on the series is due, and the wait is not over.
    home.node.advance(Duration::from_secs(61 * 60));
    advance(&mut home, Duration::from_secs(2));
    assert_eq!(throttle.asked(), asked);
}

/// Thirty-six tracks of the catalogue's folder `many`, in three twelves by their identifiers, which is the order of
/// the configuration's items: the first on the attic, the second on the shelf, the third on the home screen, after a
/// key that opens the shelf. So the configuration names the attic's first, then the shelf's, then the home screen's.
fn in_sight() -> (String, Vec<String>, Vec<String>, Vec<String>) {
    let mut paths: Vec<String> = (1..=36).map(|n| format!("many/{n}")).collect();
    paths.sort_by_key(|path| item(path));
    let (attic, rest) = paths.split_at(12);
    let (shelf, home) = rest.split_at(12);
    let placements = |paths: &[String]| {
        (paths.iter().enumerate())
            .map(|(order, path)| {
                let name = path.replace('/', "-");
                format!(
                    "      {name}: {{ order: {}, item: {{ source: catalogue, path: {path} }} }}\n",
                    order + 1
                )
            })
            .collect::<String>()
    };
    let document = format!(
        r#"
schema: 1
sources:
  catalogue: {{ plugin: simulated-source, settings: {{ many: 36 }} }}
outputs:
  browser: {{ plugin: simulated-output }}
stations:
  demo:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ rows: 2, columns: 3, size: 72 }} }}
    output: browser/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: stories }}
screens:
  attic:
    name: Attic
    placements:
{}  shelf:
    name: Shelf
    placements:
{}  stories:
    name: Stories
    placements:
      to-shelf: {{ order: 0, screen: shelf }}
{}"#,
        placements(attic),
        placements(shelf),
        placements(home)
    );
    (document, shelf.to_vec(), home.to_vec(), attic.to_vec())
}

/// Only the items on the pages the surfaces show are asked for, at the start and later: those of screens no one looks
/// at are never asked, however long the node runs, and those of a screen opened are asked when it opens (D230, the
/// owner's decision of 2026-12-08). The configuration names the attic's and the shelf's items before the home
/// screen's.
#[test]
fn only_the_items_in_sight_are_asked_for() {
    let (document, shelf, home, attic) = in_sight();
    let mut household = household(&document);
    let gotten = |household: &Household| household.plugins.gotten.borrow().clone();
    // At the start the page of the home screen the deck shows: at most its six keys, none of another screen.
    let asked = gotten(&household);
    assert!(!asked.is_empty() && asked.len() <= 6, "{asked:?}");
    assert!(asked.iter().all(|path| home.contains(path)), "{asked:?}");
    // Hours later nothing of the shelf or the attic was asked.
    advance(&mut household, DESCRIBE_EVERY * 3);
    let asked = gotten(&household);
    assert!(asked.iter().all(|path| home.contains(path)), "{asked:?}");

    // The shelf opens: its first page is asked, and still nothing of the attic.
    household.press(0, 0);
    assert_eq!(
        (household.node)
            .screen(
                &Caller::local(),
                &Screen {
                    surface: "deck".parse().unwrap()
                }
            )
            .unwrap()
            .screen,
        ScreenId::Library("shelf".parse().unwrap())
    );
    let asked = gotten(&household);
    assert!(asked.iter().any(|path| shelf.contains(path)), "{asked:?}");
    advance(&mut household, DESCRIBE_EVERY * 3);
    let asked = gotten(&household);
    assert!(!asked.iter().any(|path| attic.contains(path)), "{asked:?}");
}
