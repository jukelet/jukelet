//! A source whose service asks to wait (D172 of `plan-0.4.md`): the node leaves the source alone for as long as its
//! `rate-limited` says, shows what it knows of its items meanwhile, says so once, and tells in `node.overview` how
//! long is left and how many requests the source made.

mod common;

use common::*;
use jukelet_api::node::SourceRequests;
use jukelet_api::surface::Screen;
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::Live;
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
    let mut requests = home.node.overview().requests;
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
            .screen(&deck)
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
