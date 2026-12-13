//! The scenarios of milestone 0.4 as tests of a node with the simulators of demo mode: a virtual Stream Deck, a
//! simulated speaker and the simulated source, once as the household's files and radio and once as a streaming
//! service with accounts. Each test is named after its scenario.

mod common;

use common::*;
use jukelet_api::account::{BeginSignIn, FinishSignIn};
use jukelet_api::error::ErrorKind;
use jukelet_api::rules::{CounterCount, Explain};
use jukelet_api::station::SwitchProfile;
use jukelet_api::surface::Screen;
use jukelet_core::announce::Strategy;
use jukelet_core::{Event, Refusal};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Icon, Live, Tile};
use jukelet_host::caller::Caller;
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::node::{ACCOUNTS_EVERY, Node, READ_CLOCK_EVERY};
use jukelet_plugin_api::output::Output;
use jukelet_plugin_api::surface::Image;
use jukelet_plugin_simulators::Accounts;
use serde_json::json;
use std::time::Duration;

/// The household of S-19: Strażak Sam from the files, limited to two stories a day for the family, the radio, and a
/// streaming service with two accounts. The family listens to the service with the account `family`, Mia with
/// `kids`.
const STREAMING: &str = r#"
schema: 1
household: { timezone: Europe/Warsaw }
sources:
  catalogue: { plugin: simulated-source }
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts:
      family: { label: "The family's plan" }
      kids: {}
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, mia]
profiles:
  family: { name: Rodzina, home: stories }
  mia:
    name: Mia
    home: stories
    behaviours: { core.account.streaming: kids }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      radio: { order: 20, item: { source: catalogue, path: trojka }, label: "Radio" }
      song: { order: 30, item: { source: streaming, path: songs/1 } }
      tune: { order: 40, item: { source: streaming, path: tune } }
      songs: { order: 50, item: { source: streaming, path: songs } }
rules:
  stories-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with:
      limit: 2
      grace: 0s
      items: [ { source: catalogue, path: sam }, { source: streaming, path: songs/1 } ]
"#;

/// A clock that stands at 2026-12-03 12:00 UTC, synchronised, so that the limit counts its day.
struct Noon;

impl Clock for Noon {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: 1_796_299_200_000,
            synchronised: true,
        }
    }
}

/// A clock that the system does not say is synchronised, and that is wrong.
struct Unset;

impl Clock for Unset {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: 1_900_000_000_000,
            synchronised: false,
        }
    }
}

const SAM: (u8, u8) = (0, 0);
const RADIO: (u8, u8) = (0, 1);
const SONG: (u8, u8) = (0, 2);
const TUNE: (u8, u8) = (1, 0);
const SONGS: (u8, u8) = (1, 1);

/// Presses a key and lets the output start what it was asked for; what the node said.
fn press(node: &mut Node, plugins: &Simulators, (row, column): (u8, u8)) -> Vec<Event> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    let output = plugins.output.borrow().clone().unwrap();
    for _ in 0..2 {
        output.borrow_mut().tick();
        node.pump();
    }
    node.advance(READ_CLOCK_EVERY);
    node.take_events()
}

fn key(plugins: &Simulators, (row, column): (u8, u8)) -> Option<Image> {
    let surface = plugins.surface.borrow().clone().unwrap();
    surface.borrow().image("deck", row, column).cloned()
}

/// A key in words, as the API gives it to assistive technology.
fn said(node: &Node, (row, column): (u8, u8)) -> String {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    shown.keys[usize::from(row) * 3 + usize::from(column)]
        .text
        .clone()
}

/// The image of a tile whose account is not signed in: with the badge "authorisation needed".
fn needs_sign_in(icon: Option<&str>, label: &str, live: Live) -> Option<Image> {
    drawn_tile(&Tile {
        icon: icon.map(|emoji| Icon::Emoji(emoji.into())),
        label: label.into(),
        live,
        badges: vec![Badge {
            kind: BadgeKind::AuthorisationNeeded,
            corner: Corner::TopRight,
        }],
        ..Tile::default()
    })
}

fn played(events: &[Event]) -> bool {
    (events.iter()).any(|event| matches!(event, Event::PlayRequested { .. }))
}

/// Whether a press was refused because `account` of the streaming service is not signed in.
fn refused_for(events: &[Event], account: &str) -> bool {
    (events.iter()).any(|event| match event {
        Event::PlayRefused {
            reason:
                Refusal::AuthorisationNeeded {
                    source,
                    account: named,
                },
            ..
        } => {
            source.to_string() == "streaming"
                && named
                    .as_ref()
                    .is_some_and(|named| named.as_str() == account)
        }
        _ => false,
    })
}

fn stories_today(node: &Node) -> u32 {
    counted(node, "stories-a-day")
}

/// What the counter of a rule counts today: items, or the whole minutes heard.
fn counted(node: &Node, rule: &str) -> u32 {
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
        .find(|count| count.rule.to_string() == rule)
        .expect("the limit's counter is explained")
        .count
}

/// What the store in the folder keeps of where items are, of the counters of limits and of the time heard.
fn kept(folder: &std::path::Path) -> Vec<(&'static str, String, Vec<u8>)> {
    use jukelet_core::storage::Store;
    let store = jukelet_host::storage::SqliteStore::open(folder.join("state.db")).unwrap();
    (["progress", "counter", "time", "series"].into_iter())
        .flat_map(|collection| {
            (store.scan(collection, "", 1000).unwrap().into_iter())
                .map(move |record| (collection, record.key, record.value))
        })
        .collect()
}

fn switch_to(node: &mut Node, profile: &str) {
    node.switch_profile(
        &Caller::local(),
        &SwitchProfile {
            station: "demo".parse().unwrap(),
            profile: profile.parse().unwrap(),
        },
    )
    .unwrap();
}

/// The accounts of the streaming service as `node.overview` gives them: each with whether it is signed in.
fn accounts(node: &Node) -> serde_json::Value {
    serde_json::to_value(node.overview(&Caller::local()).unwrap()).unwrap()["sources"].clone()
}

/// The notices about accounts as the API gives them.
fn notices(node: &Node) -> serde_json::Value {
    serde_json::to_value(node.account_notices(&Caller::local()).unwrap()).unwrap()["notices"]
        .clone()
}

/// The time of [`Noon`], in seconds since 1970.
const NOON: u64 = 1_796_299_200;

/// S-19, "Authorisation expired": the sign-in of the family's account of the streaming service has run out. The
/// service's tiles show the badge "authorisation needed", and a press on one gives feedback and plays nothing; the
/// files, the radio and the limit work as before; the API names the account that waits for its sign-in; and once it is
/// signed in again the tiles recover without a restart. A profile that listens with another account, still signed
/// in, is not touched. The notice with its action "sign in again" is the API's, as D91 of `plan-0.4.md` reads the
/// criterion: the node says beforehand that a sign-in runs out and then that the account waits for one, and the
/// account is signed in again through the API's commands, which ask the source as they ask any (contract 0.10).
#[test]
fn s_19_authorisation_expired() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    node.take_log();

    // Signed in, the service plays as anything does, and the API says so.
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
    let account = |account: &str, label: &str, default: bool, signed_in: bool| {
        json!({
            "account": account, "label": label, "default": default, "signed-in": signed_in, "known": true,
        })
    };
    let streaming = |family: bool, kids: bool| {
        json!([{
            "source": "streaming",
            "plugin": "simulated-source",
            "redirect": "https://sign-in.example/back",
            "accounts": [
                account("family", "The family's plan", true, family),
                account("kids", "kids", false, kids),
            ],
            "refuses": false,
        }])
    };
    assert_eq!(accounts(&node), streaming(true, true));
    assert_eq!(notices(&node), json!([]));

    // The service says when the family's sign-in runs out. A month before, the node says nothing; within three
    // weeks it gives notice, with the days that are left, and the tiles still play.
    let day = 24 * 60 * 60;
    plugins
        .accounts
        .runs_out_at("family", Some(NOON + 30 * day));
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(notices(&node), json!([]));
    plugins
        .accounts
        .runs_out_at("family", Some(NOON + 9 * day + 60));
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        notices(&node),
        json!([{
            "kind": "sign-in-ends-soon", "source": "streaming", "account": "family",
            "label": "The family's plan", "days": 9,
            "message": "the sign-in of the account 'family' of the source 'streaming' runs out in 9 days: signing \
                        in again before then keeps its tiles playing",
        }])
    );
    assert_eq!(key(&plugins, SONG), drawn(None, "First song", Live::Idle));
    assert_eq!(node.take_log(), [] as [&str; 0]);

    // The family's sign-in runs out: the node learns it when it next asks its sources, and says it once.
    plugins.accounts.runs_out_at("family", None);
    plugins.accounts.run_out("family");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        node.take_log(),
        [
            "the account 'family' of the source 'streaming' is not signed in: its tiles say so, and play again \
             once it is"
        ]
    );
    assert_eq!(accounts(&node), streaming(false, true));
    let waits = json!([{
        "kind": "authorisation-needed", "source": "streaming", "account": "family",
        "label": "The family's plan",
        "message": "the account 'family' of the source 'streaming' is not signed in: its tiles play nothing until \
                    someone signs in again",
    }]);
    assert_eq!(notices(&node), waits);

    // The service's tiles show the badge; the others are as they were.
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Idle)
    );
    assert_eq!(
        key(&plugins, SONGS),
        needs_sign_in(None, "Songs", Live::Idle)
    );
    assert_eq!(said(&node, SONG), "First song, authorisation needed");
    assert_eq!(
        key(&plugins, SAM),
        drawn(Some("🚒"), "Wielki pożar", Live::Idle)
    );
    assert_eq!(key(&plugins, RADIO), drawn(None, "Radio", Live::Idle));

    // A press on one gives its feedback at once and plays nothing.
    let song = press(&mut node, &plugins, SONG);
    assert!(refused_for(&song, "family") && !played(&song), "{song:?}");
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Refused)
    );
    assert_eq!(
        said(&node, SONG),
        "First song, cannot be played, authorisation needed"
    );

    // The limit counts the service's song with the stories, and the press that played nothing did not count.
    assert_eq!(stories_today(&node), 0);

    // Files, radio, rules and limits work as before: two stories are heard and counted, the third is the limit's to
    // refuse, and the radio plays.
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 2);
    let third = press(&mut node, &plugins, SAM);
    assert!(
        (third.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Restricted { .. },
                ..
            }
        )) && !played(&third),
        "{third:?}"
    );
    assert!(played(&press(&mut node, &plugins, RADIO)));

    // A folder of the service is the family's to open with the account that is not signed in: a press on it is
    // refused as one that plays is, and the service is not asked for what it could not list.
    assert_eq!(said(&node, SONGS), "Songs, authorisation needed");
    let songs = press(&mut node, &plugins, SONGS);
    assert!(
        refused_for(&songs, "family") && !played(&songs),
        "{songs:?}"
    );

    // Mia listens with the account `kids`, which is signed in: her tiles have no badge, and play, and the
    // folder opens with what her account has there.
    switch_to(&mut node, "mia");
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, (0, 1)), "First song");
    assert_eq!(said(&node, (0, 2)), "Second song");
    switch_to(&mut node, "family");
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Idle)
    );
    node.take_log();

    // "Sign in again", through the API. Only a sign-in that was begun is finished, and only for an account the
    // household has.
    let sign_in = |account: &str| BeginSignIn {
        source: "streaming".parse().unwrap(),
        account: account.into(),
        origin: None,
    };
    let finish = |account: &str, answer: &str| FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: account.into(),
        answer: answer.into(),
    };
    let refused = |error: jukelet_api::error::Error| (error.kind, error.reason.unwrap());
    let answer = Accounts::answer("https://sign-in.example/authorize?account=family&state=made-up");
    assert_eq!(
        refused(
            node.finish_sign_in(&Caller::local(), &finish("family", &answer))
                .unwrap_err()
        ),
        (ErrorKind::Conflict, "not-begun".into())
    );
    assert_eq!(
        refused(
            node.begin_sign_in(&Caller::local(), &sign_in("guests"))
                .unwrap_err()
        ),
        (ErrorKind::Validation, "unknown-account".into())
    );
    let elsewhere = BeginSignIn {
        source: "catalogue".parse().unwrap(),
        account: "family".into(),
        origin: None,
    };
    assert_eq!(
        refused(
            node.begin_sign_in(&Caller::local(), &elsewhere)
                .unwrap_err()
        ),
        (ErrorKind::Validation, "unknown-account".into())
    );
    // The node hands on the address to open and what to bring back from there; the state in the address is the
    // node's, new for every sign-in.
    let begun = node
        .begin_sign_in(&Caller::local(), &sign_in("family"))
        .unwrap();
    let begun = serde_json::to_value(&begun).unwrap();
    let open = begun["open"].as_str().unwrap().to_owned();
    let state = (open.strip_prefix("https://sign-in.example/authorize?account=family&state="))
        .expect("the address of the simulated service with the node's state");
    assert!(
        state.len() >= 22
            && state
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "{state}"
    );
    assert_eq!(begun["bring-back"], json!("redirected-address"));
    let answer = Accounts::answer(&open);
    // What is not the answer leaves the sign-in waiting and the account as it was; a refusal of the service ends
    // the sign-in.
    assert_eq!(
        refused(
            node.finish_sign_in(&Caller::local(), &finish("family", "something else"))
                .unwrap_err()
        ),
        (ErrorKind::Validation, "not-the-answer".into())
    );
    assert_eq!(
        refused(
            node.finish_sign_in(
                &Caller::local(),
                &finish("family", &Accounts::refusal(&open))
            )
            .unwrap_err()
        ),
        (ErrorKind::Permission, "refused-by-service".into())
    );
    assert_eq!(
        refused(
            node.finish_sign_in(&Caller::local(), &finish("family", &answer))
                .unwrap_err()
        ),
        (ErrorKind::Conflict, "not-begun".into())
    );
    node.advance(Duration::from_millis(100));
    assert_eq!(notices(&node), waits);
    assert_eq!(
        key(&plugins, SONG),
        needs_sign_in(None, "First song", Live::Idle)
    );
    // What was brought back is in no line of the log.
    let log = node.take_log();
    assert_eq!(
        log,
        [
            "a sign-in of the account 'family' of the source 'streaming' was begun",
            "the sign-in of the account 'family' of the source 'streaming' was refused: the sign-in was not agreed \
             to",
        ]
    );

    // Begun again and finished with what the service sent back, the account is signed in: the answer names who
    // signed in, and the tiles recover at the node's next step, without a restart and without waiting for the
    // node to ask its sources in its own time.
    let begun = node
        .begin_sign_in(&Caller::local(), &sign_in("family"))
        .unwrap();
    let finished = node
        .finish_sign_in(
            &Caller::local(),
            &finish("family", &Accounts::answer(&begun.open)),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&finished).unwrap(),
        json!({ "state": "signed-in", "who": "simulated family" })
    );
    node.advance(Duration::from_millis(100));
    let log = node.take_log();
    assert_eq!(
        log,
        [
            "a sign-in of the account 'family' of the source 'streaming' was begun",
            "the account 'family' of the source 'streaming' was signed in",
            "the account 'family' of the source 'streaming' is signed in again: its tiles play again",
        ]
    );
    assert!(log.iter().all(|line| !line.contains(&answer)));
    assert_eq!(notices(&node), json!([]));
    assert_eq!(accounts(&node), streaming(true, true));
    assert_eq!(key(&plugins, SONGS), drawn(None, "Songs", Live::Idle));
    assert!(!said(&node, SONG).contains("authorisation needed"));
    // The song is under the day's limit, which the stories used up: it is the limit's to refuse now, and the count is
    // what the stories made it.
    let song = press(&mut node, &plugins, SONG);
    assert!(
        (song.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::Restricted { .. },
                ..
            }
        )) && !played(&song),
        "{song:?}"
    );
    assert_eq!(stories_today(&node), 2);
    // What the limit does not hold plays.
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, (0, 2)), "Second song");
    assert!(played(&press(&mut node, &plugins, (0, 2))));
}

/// Beside S-19: a source that could not keep an account's sign-in says so, and the node gives notice of it while it
/// lasts, beside the notice of a sign-in whose day has come. An account that is signed out has its one notice.
#[test]
fn a_sign_in_that_is_not_kept_or_is_due_is_given_notice_of() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    node.take_log();
    let why = "the state folder cannot be written";
    plugins.accounts.not_kept("kids", Some(why));
    plugins.accounts.runs_out_at("kids", Some(NOON - 60));
    node.advance(ACCOUNTS_EVERY);
    // It is said in the log once, and stays a notice while it lasts.
    let not_kept = "the sign-in of the account 'kids' of the source 'streaming' is not kept and ends when the node \
                    stops: the state folder cannot be written";
    assert_eq!(node.take_log(), [not_kept]);
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(node.take_log(), [] as [&str; 0]);
    let kinds = |node: &Node| -> Vec<(String, String)> {
        (node
            .account_notices(&Caller::local())
            .unwrap()
            .notices
            .iter())
        .map(|notice| {
            let kind = serde_json::to_value(notice.kind).unwrap();
            (notice.account.clone(), kind.as_str().unwrap().to_owned())
        })
        .collect()
    };
    let noticed = node.account_notices(&Caller::local()).unwrap().notices;
    assert_eq!(
        kinds(&node),
        [
            ("kids".to_owned(), "sign-in-ends-soon".to_owned()),
            ("kids".to_owned(), "sign-in-not-kept".to_owned()),
        ]
    );
    assert_eq!(
        (noticed[0].days, noticed[0].label.as_str()),
        (Some(0), "kids")
    );
    assert!(noticed[0].message.contains("runs out within a day"));
    assert_eq!(
        noticed[1].message,
        "the sign-in of the account 'kids' of the source 'streaming' is not kept and ends when the node stops: the \
         state folder cannot be written"
    );
    // A source that cannot say the day says so: no day is given, and nobody is told "within a day".
    plugins.accounts.not_kept("kids", None);
    plugins.accounts.runs_out_unknown(
        "kids",
        Some("the clock was not synchronised at the sign-in"),
    );
    node.advance(ACCOUNTS_EVERY);
    let noticed = node.account_notices(&Caller::local()).unwrap().notices;
    assert_eq!(
        kinds(&node),
        [("kids".to_owned(), "sign-in-end-unknown".to_owned())]
    );
    assert_eq!(noticed[0].days, None);
    assert_eq!(
        noticed[0].message,
        "the sign-in of the account 'kids' of the source 'streaming' runs out on a day that is not known, and no \
         notice can be given before it: the clock was not synchronised at the sign-in"
    );
    plugins.accounts.runs_out_unknown("kids", None);
    plugins.accounts.not_kept("kids", Some(why));
    node.take_log();
    plugins.accounts.run_out("kids");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        kinds(&node),
        [("kids".to_owned(), "authorisation-needed".to_owned())]
    );
    // Signed out through the API, an account waits for a sign-in as one whose sign-in ran out does, and a sign-in
    // that was begun for it is over. An account that is not signed in is signed out without a failure.
    let out = |account: &str| jukelet_api::account::SignOut {
        source: "streaming".parse().unwrap(),
        account: account.into(),
    };
    plugins.accounts.sign_in("kids");
    node.advance(ACCOUNTS_EVERY);
    node.take_log();
    let begin = BeginSignIn {
        source: "streaming".parse().unwrap(),
        account: "kids".into(),
        origin: None,
    };
    node.begin_sign_in(&Caller::local(), &begin).unwrap();
    for _ in 0..2 {
        assert_eq!(node.sign_out(&Caller::local(), &out("kids")), Ok(()));
    }
    node.advance(Duration::from_millis(100));
    assert_eq!(
        node.take_log(),
        [
            "a sign-in of the account 'kids' of the source 'streaming' was begun",
            "the account 'kids' of the source 'streaming' was signed out",
            "the account 'kids' of the source 'streaming' was signed out",
            "the account 'kids' of the source 'streaming' is not signed in: its tiles say so, and play again once \
             it is",
        ]
    );
    assert_eq!(
        kinds(&node),
        [("kids".to_owned(), "authorisation-needed".to_owned())]
    );
    let finish = FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: "kids".into(),
        answer: Accounts::answer("https://sign-in.example/authorize?account=kids&state=made-up"),
    };
    let refused = node.finish_sign_in(&Caller::local(), &finish).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("not-begun"));
    let guests = node.sign_out(&Caller::local(), &out("guests")).unwrap_err();
    assert_eq!(
        (guests.kind, guests.reason.as_deref()),
        (ErrorKind::Validation, Some("unknown-account"))
    );

    // A clock that is not synchronised says nothing of the days a sign-in has left.
    plugins.accounts.sign_in("kids");
    node.use_clock(Box::new(Unset));
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        kinds(&node),
        [("kids".to_owned(), "sign-in-not-kept".to_owned())]
    );
    node.use_clock(Box::new(Noon));
    plugins.accounts.not_kept("kids", None);
    plugins.accounts.runs_out_at("kids", None);
    node.take_log();
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(kinds(&node), []);
    assert_eq!(
        node.take_log(),
        ["the sign-in of the account 'kids' of the source 'streaming' is kept again"]
    );
}

/// What a program keeps of sign-ins, as a test has it: the keys, and whether each is of another app.
#[derive(Clone, Default)]
struct Keeping(
    std::rc::Rc<std::cell::RefCell<Vec<jukelet_host::node::KeptSignIn>>>,
    /// Why what is kept cannot be read or changed, while it cannot.
    std::rc::Rc<std::cell::RefCell<Option<String>>>,
);

impl Keeping {
    fn keep(&self, source: &str, account: &str, of_another_app: bool) {
        self.0.borrow_mut().push(jukelet_host::node::KeptSignIn {
            source: source.into(),
            account: account.into(),
            of_another_app,
        });
    }

    fn names(&self) -> Vec<String> {
        (self.0.borrow().iter())
            .map(|kept| format!("{}/{}", kept.source, kept.account))
            .collect()
    }
}

impl jukelet_host::node::KeptSignIns for Keeping {
    fn kept(&self) -> Result<Vec<jukelet_host::node::KeptSignIn>, String> {
        match self.1.borrow().clone() {
            Some(reason) => Err(reason),
            None => Ok(self.0.borrow().clone()),
        }
    }

    fn forget(&self, source: &str, account: &str) -> Result<bool, String> {
        if let Some(reason) = self.1.borrow().clone() {
            return Err(reason);
        }
        let mut kept = self.0.borrow_mut();
        let before = kept.len();
        kept.retain(|kept| kept.source != source || kept.account != account);
        Ok(kept.len() < before)
    }
}

/// D181: a sign-in the node keeps and nothing uses is listed, with the command that removes it, and removed when
/// someone asks, never by itself. Nothing of what is kept is in the notice.
#[test]
fn a_kept_sign_in_that_nothing_uses_is_listed_and_removed_on_request() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let keeping = Keeping::default();
    node.use_kept_sign_ins(Box::new(keeping.clone()));
    // What the accounts of the configuration use is not listed.
    keeping.keep("streaming", "family", false);
    keeping.keep("streaming", "kids", false);
    assert_eq!(node.account_notices(&Caller::local()).unwrap().notices, []);

    // An account that was taken out, a source that was taken out or given another key, and what is kept for an
    // account of another app than its source runs with now.
    keeping.keep("streaming", "guests", false);
    keeping.keep("music", "family", false);
    keeping.0.borrow_mut()[1].of_another_app = true;
    let noticed = node.account_notices(&Caller::local()).unwrap().notices;
    let said: Vec<_> = (noticed.iter())
        .map(|notice| {
            let kind = serde_json::to_value(notice.kind).unwrap();
            assert_eq!(kind, "sign-in-kept-unused");
            assert_eq!(notice.days, None);
            (
                format!("{}/{}", notice.source, notice.account),
                notice.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                "streaming/kids".to_owned(),
                "the node keeps a sign-in of the account 'kids' of the source 'streaming' that nothing uses: it is \
                 of another app at the service than the source 'streaming' runs with now, and the account is not \
                 signed in with it. It stays until the account is signed in again or it is removed: jukelet \
                 accounts sign-out streaming kids"
            ),
            (
                "streaming/guests".to_owned(),
                "the node keeps a sign-in of the account 'guests' of the source 'streaming' that nothing uses: the \
                 source 'streaming' has no account 'guests' in the configuration. It stays until it is removed: \
                 jukelet accounts sign-out streaming guests"
            ),
            (
                "music/family".to_owned(),
                "the node keeps a sign-in of the account 'family' of the source 'music' that nothing uses: the \
                 configuration has no source 'music'. It stays until it is removed: jukelet accounts sign-out \
                 music family"
            ),
        ]
    );
    // Nothing is removed by itself, however long the node runs.
    node.take_log();
    node.advance(ACCOUNTS_EVERY * 4);
    assert_eq!(keeping.names().len(), 4);
    assert_eq!(node.take_log(), [] as [&str; 0]);

    // While what is kept cannot be read no such notice is given: the log says so once, and once when it is over.
    *keeping.1.borrow_mut() = Some("the made-up file is not readable".into());
    node.advance(ACCOUNTS_EVERY * 3);
    assert_eq!(node.account_notices(&Caller::local()).unwrap().notices, []);
    assert_eq!(
        node.take_log(),
        [
            "what is kept of sign-ins cannot be read, so the notices do not list a kept sign-in that nothing uses: \
          the made-up file is not readable"
        ]
    );
    *keeping.1.borrow_mut() = None;
    node.advance(ACCOUNTS_EVERY * 3);
    assert_eq!(
        node.take_log(),
        ["what is kept of sign-ins can be read again"]
    );
    assert_eq!(
        node.account_notices(&Caller::local())
            .unwrap()
            .notices
            .len(),
        3
    );

    // Signed out, each is removed: by the node itself where no source runs for it, and through its source where
    // one does.
    let out = |source: &str, account: &str| jukelet_api::account::SignOut {
        source: source.parse().unwrap(),
        account: account.into(),
    };
    // What cannot be removed is refused without the store's words, which may name where on the node it keeps
    // things; the node's log has them.
    *keeping.1.borrow_mut() = Some("'/made-up/state/identity.json' cannot be written".into());
    let refused = node
        .sign_out(&Caller::local(), &out("streaming", "guests"))
        .unwrap_err();
    assert_eq!(
        (
            refused.kind,
            refused.reason.as_deref(),
            refused.message.as_str()
        ),
        (
            ErrorKind::Unavailable,
            Some("not-forgotten"),
            "what is kept of the sign-in of the account 'guests' of the source 'streaming' could not be removed; \
             the node's log says why"
        )
    );
    assert_eq!(
        node.take_log(),
        [
            "what is kept of the sign-in of the account 'guests' of the source 'streaming' could not be removed: \
             '/made-up/state/identity.json' cannot be written"
        ]
    );
    *keeping.1.borrow_mut() = None;
    assert_eq!(
        node.sign_out(&Caller::local(), &out("streaming", "guests")),
        Ok(())
    );
    assert_eq!(
        node.sign_out(&Caller::local(), &out("music", "family")),
        Ok(())
    );
    assert_eq!(keeping.names(), ["streaming/family", "streaming/kids"]);
    assert_eq!(
        node.take_log(),
        [
            "what was kept of the sign-in of the account 'guests' of the source 'streaming', which the \
             configuration does not name, was removed",
            "what was kept of the sign-in of the account 'family' of the source 'music', which the configuration \
             does not name, was removed",
        ]
    );
    // The account of the configuration is signed out by its source, which forgets what it keeps.
    assert_eq!(
        node.sign_out(&Caller::local(), &out("streaming", "kids")),
        Ok(())
    );
    assert_eq!(
        node.take_log(),
        ["the account 'kids' of the source 'streaming' was signed out"]
    );
    // Where nothing is kept, the refusal is the one of a source or an account that is not there.
    for (source, account, reason) in [
        ("streaming", "guests", "unknown-account"),
        ("music", "family", "unknown-source"),
    ] {
        let refused = node
            .sign_out(&Caller::local(), &out(source, account))
            .unwrap_err();
        assert_eq!(
            (refused.kind, refused.reason.as_deref()),
            (ErrorKind::Validation, Some(reason))
        );
    }
    // The audit trail has each sign-out that was made, and none that was refused.
    let trail = (node.audit_log(&Caller::local(), &jukelet_api::audit::Log::default()))
        .unwrap()
        .entries;
    let signed_out: Vec<_> = (trail.into_iter())
        .map(|entry| (entry.who, entry.what))
        .collect();
    let out = |source: &str, account: &str| {
        (
            jukelet_api::audit::Who::Local,
            jukelet_api::audit::Audited::SignedOut {
                source: source.parse().unwrap(),
                account: account.into(),
            },
        )
    };
    assert_eq!(
        signed_out,
        [
            out("streaming", "guests"),
            out("music", "family"),
            out("streaming", "kids"),
        ]
    );
}

/// The household of S-19 with the service's library in place of its folder of songs: as a folder to enter, or as a
/// node of the service's tree to explore.
fn with_library(placement: &str) -> String {
    let songs = "      songs: { order: 50, item: { source: streaming, path: songs } }\n";
    assert!(STREAMING.contains(songs));
    STREAMING.replace(
        songs,
        &format!("      library: {{ order: 50, {placement} }}\n"),
    )
}

/// What the keys of the first row after the first say, up to the first that says nothing.
fn listed(node: &Node) -> Vec<String> {
    (1..3)
        .map(|column| said(node, (0, column)))
        .take_while(|said| !said.is_empty())
        .collect()
}

/// Beside S-19, contract 0.11: a source is asked for the account of who listens, so a folder lists what that account
/// has at the service, and a profile whose account is signed in is not held up by another's that is not.
#[test]
fn a_folder_lists_what_the_account_of_the_listener_has() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let written = with_library("item: { source: streaming, path: library }");
    let config = parse(&written, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.take_log();

    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "News"]);
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);
    assert!(played(&press(&mut node, &plugins, (0, 2))));
    // Nothing was refused or failed on the way: the log has the changes of the listener only.
    let log = node.take_log();
    assert!(
        log.iter()
            .all(|line| line.starts_with("the station 'demo' listens as")),
        "{log:?}"
    );

    // The family's sign-in runs out: Mia's folder still opens and plays, and the family's is refused.
    plugins.accounts.run_out("family");
    node.advance(ACCOUNTS_EVERY);
    node.take_log();
    switch_to(&mut node, "family");
    switch_to(&mut node, "mia");
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby, playing"]);
    assert!(played(&press(&mut node, &plugins, (0, 1))));
    switch_to(&mut node, "family");
    let library = press(&mut node, &plugins, SONGS);
    assert!(refused_for(&library, "family"), "{library:?}");
    // Nothing was refused or failed on the way: the log has the changes of the listener only.
    let log = node.take_log();
    assert!(
        log.iter()
            .all(|line| line.starts_with("the station 'demo' listens as")),
        "{log:?}"
    );
}

/// A node that starts while the default account is not signed in describes the items of the screens with an account
/// that is, so that the profiles that listen with that one have their tiles; the others say what they need.
#[test]
fn a_node_that_starts_while_the_default_account_is_out_has_the_tiles_of_the_others() {
    let plugins = Simulators::default();
    plugins.accounts.run_out("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    assert_eq!(said(&node, TUNE), "Tune, authorisation needed");
    let tune = press(&mut node, &plugins, TUNE);
    assert!(refused_for(&tune, "family") && !played(&tune), "{tune:?}");
    switch_to(&mut node, "mia");
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
}

/// What a node of a service's tree listed for one account is not shown to another, from the service or from the
/// cache: each account has its own listing there, shown while the service cannot be reached.
#[test]
fn the_cache_keeps_a_listing_for_the_account_it_was_made_for() {
    let folder =
        std::env::temp_dir().join(format!("jukelet-account-of-a-call-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let written = with_library("explore: streaming/library, label: \"Library\"");
    let config = parse(&written, "home.yaml").unwrap();
    let store =
        Box::new(jukelet_host::storage::SqliteStore::open(folder.join("state.db")).unwrap());
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let mut node = Node::start_cached(&folder, store, cache, &config, &plugins, None)
        .expect("the node starts");

    // Mia opens the library: the service lists what `kids` has, and the cache keeps it.
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);

    // The service cannot be reached. The family has listed nothing yet, and is not shown what Mia's account has.
    plugins.offline.set(true);
    switch_to(&mut node, "family");
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, SONGS), "Library, cannot be played");

    // It answers again: the family's listing is its own, and is kept beside Mia's.
    plugins.offline.set(false);
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "News"]);
    plugins.offline.set(true);
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);
    switch_to(&mut node, "family");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "News"]);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A node of [`with_library`] that keeps its state and its cache in a folder of its own, with both accounts signed
/// in.
fn cached(test: &str, placement: &str, plugins: &Simulators) -> (std::path::PathBuf, Node) {
    let folder = std::env::temp_dir().join(format!("jukelet-0-4-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(&with_library(placement), "home.yaml").unwrap();
    let store =
        Box::new(jukelet_host::storage::SqliteStore::open(folder.join("state.db")).unwrap());
    let cache = jukelet_host::cache::Cache::open(&folder.join("cache")).unwrap();
    let node =
        Node::start_cached(&folder, store, cache, &config, plugins, None).expect("the node starts");
    (folder, node)
}

const EXPLORE: &str = "explore: streaming/library, label: \"Library\"";

/// What the cache kept of an account's tree is not shown once the account needs a sign-in, as it is while the
/// service cannot be reached: the key says that the node cannot be opened (D184).
#[test]
fn a_kept_listing_is_not_shown_for_an_account_that_needs_a_sign_in() {
    let plugins = Simulators::default();
    let (folder, mut node) = cached("signed-out-listing", EXPLORE, &plugins);
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);

    plugins.accounts.run_out("kids");
    node.advance(ACCOUNTS_EVERY);
    switch_to(&mut node, "family");
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, SONGS), "Library, cannot be played");
    let _ = std::fs::remove_dir_all(&folder);
}

/// What the tree listed for an account is forgotten when the account is signed out and when someone signs in for it,
/// who may be another person at the service: nothing of the one before is shown from the cache.
#[test]
fn the_listings_of_an_account_are_forgotten_when_it_is_signed_out_or_in() {
    let plugins = Simulators::default();
    let (folder, mut node) = cached("forgotten-listing", EXPLORE, &plugins);
    // What the second key says when the node is opened while the service is away: an entry, if the cache has the
    // listing, and what the home screen has there otherwise.
    let open_offline = |node: &mut Node, plugins: &Simulators| {
        plugins.offline.set(true);
        switch_to(node, "family");
        switch_to(node, "mia");
        press(node, plugins, SONGS);
        let second = said(node, (0, 1));
        plugins.offline.set(false);
        second
    };
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);
    assert_eq!(open_offline(&mut node, &plugins), "Anthem");

    // Signed out and in again, as someone else may be: the cache has nothing of the account's.
    node.sign_out(
        &Caller::local(),
        &jukelet_api::account::SignOut {
            source: "streaming".parse().unwrap(),
            account: "kids".into(),
        },
    )
    .unwrap();
    plugins.accounts.sign_in("kids");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(open_offline(&mut node, &plugins), "Radio");

    // Listed again and kept; a sign-in that finishes forgets it too.
    switch_to(&mut node, "family");
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);
    assert_eq!(open_offline(&mut node, &plugins), "Anthem");
    let begun = node
        .begin_sign_in(
            &Caller::local(),
            &BeginSignIn {
                source: "streaming".parse().unwrap(),
                account: "kids".into(),
                origin: None,
            },
        )
        .unwrap();
    node.finish_sign_in(
        &Caller::local(),
        &FinishSignIn {
            source: "streaming".parse().unwrap(),
            account: "kids".into(),
            answer: Accounts::answer(&begun.open),
        },
    )
    .unwrap();
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(open_offline(&mut node, &plugins), "Radio");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Calls for an account that is not signed in are refused as the contract says, and tell nothing of the source: a
/// profile whose account is out opens two nodes of the service's tree, and the tiles of the others keep playing.
#[test]
fn refusals_for_an_account_that_is_out_do_not_mark_the_source() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let written = with_library(EXPLORE).replace(
        "      song: { order: 30, item: { source: streaming, path: songs/1 } }\n",
        "      all: { order: 30, explore: streaming, label: \"All\" }\n",
    );
    let config = parse(&written, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    plugins.accounts.run_out("kids");
    node.advance(ACCOUNTS_EVERY);
    node.take_log();

    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONG);
    switch_to(&mut node, "family");
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    node.advance(ACCOUNTS_EVERY);
    let log = node.take_log();
    assert!(
        !log.iter().any(|line| line.contains("asks for a sign-in")),
        "{log:?}"
    );
    assert_eq!(accounts(&node)[0]["refuses"], json!(false));

    switch_to(&mut node, "family");
    assert_eq!(key(&plugins, TUNE), drawn(None, "Tune", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TUNE)));
}

/// The picture of an entry of one account's own library is asked for with the account the entry was listed for,
/// which has it, not with the household's, which does not.
#[test]
fn the_picture_of_a_listed_entry_is_asked_for_with_the_account_it_was_listed_for() {
    let plugins = Simulators::default();
    let (folder, mut node) = cached(
        "picture-of-an-account",
        "item: { source: streaming, path: library }",
        &plugins,
    );
    node.take_log();
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["Anthem", "Lullaby"]);
    // The tile without its cover, as it is drawn before the picture comes: the picture is read on a thread of its
    // own, and may already have come while the press was pumped (found by a run under load).
    let plain = drawn(None, "Lullaby", Live::Idle);
    node.wait_for_pictures(Duration::from_secs(10));
    assert_ne!(key(&plugins, (0, 2)), plain, "the tile has its cover");
    let log = node.take_log();
    assert!(!log.iter().any(|line| line.contains("artwork")), "{log:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The picture of an entry that its source does not let be kept is not written to the cache, though the tile shows
/// it: the lifetime is heeded for every item a source answers with, wherever it was listed.
#[test]
fn the_picture_of_an_entry_that_may_not_be_kept_is_not_kept() {
    let plugins = Simulators::default();
    let (folder, mut node) = cached(
        "picture-not-kept",
        "item: { source: streaming, path: songs }",
        &plugins,
    );
    press(&mut node, &plugins, SONGS);
    assert_eq!(said(&node, (1, 0)), "Third song");
    let plain = key(&plugins, (1, 0));
    node.wait_for_pictures(Duration::from_secs(10));
    assert_ne!(key(&plugins, (1, 0)), plain, "the tile has its cover");
    let pictures = (std::fs::read_dir(folder.join("cache/items")).unwrap())
        .filter_map(Result::ok)
        .filter(|file| file.file_name().to_string_lossy().contains(".picture"))
        .count();
    assert_eq!(pictures, 0, "what is not to be kept is not written");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Beside S-19: a list of the service's entries is on screen when the sign-in of the listener's account runs out.
/// Its entries carry the badge "authorisation needed" from the next image on, a press on one plays nothing, and they
/// play again once the account is signed in.
#[test]
fn the_entries_of_a_list_on_screen_show_the_badge_when_the_sign_in_runs_out() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    switch_to(&mut node, "mia");
    press(&mut node, &plugins, SONGS);
    assert_eq!(listed(&node), ["First song", "Second song"]);
    assert_eq!(key(&plugins, (0, 1)), drawn(None, "First song", Live::Idle));

    plugins.accounts.run_out("kids");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        key(&plugins, (0, 1)),
        needs_sign_in(None, "First song", Live::Idle)
    );
    assert_eq!(
        listed(&node),
        [
            "First song, authorisation needed",
            "Second song, authorisation needed"
        ]
    );
    let pressed = press(&mut node, &plugins, (0, 1));
    assert!(
        refused_for(&pressed, "kids") && !played(&pressed),
        "{pressed:?}"
    );

    plugins.accounts.sign_in("kids");
    node.advance(ACCOUNTS_EVERY);
    assert_eq!(
        key(&plugins, (0, 2)),
        drawn(None, "Second song", Live::Idle)
    );
    assert!(played(&press(&mut node, &plugins, (0, 2))));
}

/// The household of S-06: an explorer who may pin, at a deck of fifteen keys, with a way into the library of a
/// streaming service and two screens of the library to pin to. Albums play when they are entered, for everyone: a
/// value by item type, which reaches the albums that exploration lists (F-BEH-3).
const EXPLORING: &str = r#"
schema: 1
sources:
  streaming: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }
    output: browser/tab
    default-profile: explorer
profiles:
  explorer:
    name: Explorer
    home: music
    screens: [music, jazz]
    exploration: { pin-items: true }
behaviours:
  album: { core.on-enter: play }
screens:
  music:
    name: Music
    placements:
      library: { order: 10, explore: streaming, label: Library }
  jazz:
    name: Jazz
    placements:
      kind-of-blue: { order: 10, item: { source: streaming, path: album/davis-1 } }
"#;

/// The colour of every cover of [`library`].
const COVER: [u8; 4] = [40, 60, 200, 255];

/// A library of a streaming service as its tree lists it (row E1 of `plan-0.4.md`): a shelf of the artists the
/// account follows, each an entry that holds its albums, and each album an entry that holds its tracks, all with
/// covers, as the Spotify source lists `library/artists`. The identifiers are made up.
fn library() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_api::types::ItemKind;
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    let album = |artist: &str, n: usize, title: &str| {
        let key = format!("album/{artist}-{n}");
        let tracks = (1..=3)
            .map(|t| {
                Entry::track(
                    &format!("{key}/{t}"),
                    &format!("{title}, part {t}"),
                    stream(&format!("https://service.example/{artist}/{n}/{t}")),
                )
            })
            .collect();
        Entry::folder(&key, title, tracks)
            .with_kind(Some(ItemKind::Album))
            .with_picture(picture())
            .listed()
    };
    let artists = [
        ("armstrong", "Louis Armstrong"),
        ("baker", "Chet Baker"),
        ("brubeck", "Dave Brubeck"),
        ("coltrane", "John Coltrane"),
        ("davis", "Miles Davis"),
        ("ellington", "Duke Ellington"),
        ("evans", "Bill Evans"),
        ("fitzgerald", "Ella Fitzgerald"),
        ("getz", "Stan Getz"),
        ("holiday", "Billie Holiday"),
        ("mingus", "Charles Mingus"),
        ("mjq", "Modern Jazz Quartet"),
        ("monk", "Thelonious Monk"),
        ("parker", "Charlie Parker"),
        ("rollins", "Sonny Rollins"),
        ("simone", "Nina Simone"),
    ];
    let artists = (artists.iter())
        .map(|(key, name)| {
            let albums = match *key {
                "monk" => vec![
                    album(key, 1, "Brilliant Corners"),
                    album(key, 2, "Monk's Dream"),
                ],
                "davis" => vec![album(key, 1, "Kind of Blue")],
                _ => vec![album(key, 1, &format!("The best of {name}"))],
            };
            Entry::folder(&format!("artist/{key}"), name, albums)
                .with_kind(Some(ItemKind::Artist))
                .with_picture(picture())
                .listed()
        })
        .collect();
    SimulatedSource::new(vec![Entry::folder("library/artists", "Artists", artists)])
}

/// A cover that the source hands over: 2 × 2 pixels of [`COVER`], as a PNG file.
fn picture() -> jukelet_plugin_api::types::Picture {
    let mut file = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut file, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&COVER.repeat(4)).unwrap();
        writer.finish().unwrap();
    }
    jukelet_plugin_api::types::Picture {
        media_type: "image/png".into(),
        bytes: file,
    }
}

/// The image of the tile of an entry of [`library`] with its cover, at the deck's size.
fn covered(label: &str) -> Option<Image> {
    let tile = Tile {
        icon: Some(Icon::Picture {
            image: jukelet_domain::tile::ImageRef::File("cover".into()),
            instead: None,
            as_given: false,
        }),
        label: label.into(),
        ..Tile::default()
    };
    let picture = jukelet_render::Picture::new(2, 2, COVER.repeat(4))
        .unwrap()
        .fit_within(jukelet_host::pictures::kept_side());
    let image = jukelet_render::render(
        &tile,
        Some(&picture),
        &jukelet_render::Profile::new(72),
        &jukelet_render::Theme::default(),
        &jukelet_render::FontSet::bundled(),
    )
    .unwrap();
    Some(Image {
        width: 72,
        height: 72,
        rgb: image.as_rgb().to_vec(),
    })
}

type Deck = std::rc::Rc<std::cell::RefCell<jukelet_plugin_simulators::VirtualSurface>>;

/// Presses a key of the deck of fifteen keys, and what the node said; nothing else happens meanwhile, so a screen
/// shown after it was shown at once.
fn tap(node: &mut Node, deck: &Deck, (row, column): (u8, u8)) -> Vec<Event> {
    deck.borrow_mut().press("deck", row, column).unwrap();
    node.pump();
    node.take_events()
}

/// Presses the key of the deck of fifteen keys that says `text`, and what the node said.
fn tap_on(node: &mut Node, deck: &Deck, text: &str) -> Vec<Event> {
    let key = at(node, text);
    tap(node, deck, key)
}

/// Holds a key of the deck of fifteen keys until it is a long press, and lets go.
fn hold(node: &mut Node, deck: &Deck, (row, column): (u8, u8)) -> Vec<Event> {
    deck.borrow_mut().hold("deck", row, column).unwrap();
    node.pump();
    node.advance(Duration::from_millis(700));
    deck.borrow_mut().release("deck", row, column).unwrap();
    node.pump();
    node.take_events()
}

/// The screen the deck of fifteen keys shows, and what each of its keys says, up to the last that says something.
fn shows(node: &Node) -> (String, Vec<String>) {
    let shown = node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap();
    let mut keys: Vec<String> = (shown.keys.iter()).map(|key| key.text.clone()).collect();
    while keys.last().is_some_and(String::is_empty) {
        keys.pop();
    }
    (shown.screen.to_string(), keys)
}

/// Where the key that says `text` is on the deck of fifteen keys.
fn at(node: &Node, text: &str) -> (u8, u8) {
    let index = (shows(node).1.iter())
        .position(|said| said == text)
        .unwrap_or_else(|| panic!("no key says '{text}': {:?}", shows(node)));
    ((index / 5) as u8, (index % 5) as u8)
}

fn image(deck: &Deck, (row, column): (u8, u8)) -> Option<Image> {
    deck.borrow().image("deck", row, column).cloned()
}

fn simulated(external: &str) -> jukelet_domain::id::ItemId {
    jukelet_domain::id::ItemId::derive(&"simulated-source".parse().unwrap(), external)
}

/// S-06, "Find an artist without a phone", against the simulated library of a streaming service (row E1 of
/// `plan-0.4.md`): the explorer opens the library's artists, searches them by letters, "M" and then "O", and the
/// results narrow after each letter and include "Thelonious Monk", whose second word starts so (C-17). Tiles come
/// with their labels at once and their covers after. Entering the artist shows the albums, and an album plays as the
/// behaviour for albums says (F-BEH-3); a long press on an album opens its menu, and "pin" places it at the end of the
/// library screen chosen (F-EXP-6). Going back is immediate and asks the source nothing.
#[test]
fn s_06_find_an_artist_without_a_phone() {
    let folder = std::env::temp_dir().join(format!("jukelet-0-4-s-06-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), EXPLORING).unwrap();
    let editor = jukelet_host::config::editor::Editor::new(&folder);
    let config = (jukelet_host::config::Layers::read(&folder))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    plugins.changed.set(Some(library));
    let mut node = Node::start_in(&folder, &config, &plugins, None).expect("the node starts");
    let deck = plugins.surface.borrow().clone().unwrap();
    let speaker = plugins.output.borrow().clone().unwrap();
    let calls = plugins.calls.clone();
    node.set_configuration(Box::new(Kept { editor, plugins }));
    node.take_log();

    // The library, and its shelf of artists, more than a page of the deck: the key 🔍 searches it.
    tap(&mut node, &deck, (0, 0));
    assert_eq!(
        shows(&node),
        ("@tree/streaming".into(), vec!["↩".into(), "Artists".into()])
    );
    tap(&mut node, &deck, (0, 1));
    let (screen, keys) = shows(&node);
    assert_eq!(screen, "@tree/streaming/library/artists");
    assert_eq!(keys[..4], ["↩", "🔍", "Louis Armstrong", "Chet Baker"]);
    // Labels at once, covers after.
    assert_eq!(
        image(&deck, (0, 2)),
        drawn(None, "Louis Armstrong", Live::Idle)
    );
    node.wait_for_pictures(Duration::from_secs(10));
    assert_eq!(image(&deck, (0, 2)), covered("Louis Armstrong"));

    // "M", then "O": each letter narrows what was found, by the start of any word of a name.
    tap(&mut node, &deck, (0, 1));
    assert_eq!(shows(&node).0, "@letters//streaming/library/artists");
    tap_on(&mut node, &deck, "M");
    assert_eq!(
        shows(&node),
        (
            "@found/M/streaming/library/artists".into(),
            [
                "↩",
                "🔤",
                "Miles Davis",
                "Charles Mingus",
                "Modern Jazz Quartet",
                "Thelonious Monk"
            ]
            .map(String::from)
            .to_vec()
        )
    );
    tap_on(&mut node, &deck, "🔤");
    assert_eq!(
        shows(&node),
        (
            "@letters/M/streaming/library/artists".into(),
            ["↩", "I", "O"].map(String::from).to_vec()
        )
    );
    tap_on(&mut node, &deck, "O");
    assert_eq!(
        shows(&node),
        (
            "@found/M+O/streaming/library/artists".into(),
            ["↩", "🔤", "Modern Jazz Quartet", "Thelonious Monk"]
                .map(String::from)
                .to_vec()
        )
    );
    // The covers come after the labels, from a thread of their own, however soon.
    node.wait_for_pictures(Duration::from_secs(10));
    assert_eq!(
        image(&deck, at(&node, "Thelonious Monk")),
        covered("Thelonious Monk")
    );

    // The artist shows the albums, labels first and covers after; an album plays, as albums do for everyone.
    let monk = simulated("artist/monk");
    tap_on(&mut node, &deck, "Thelonious Monk");
    assert_eq!(
        shows(&node),
        (
            monk.to_string(),
            ["↩", "Brilliant Corners", "Monk's Dream"]
                .map(String::from)
                .to_vec()
        )
    );
    assert_eq!(
        image(&deck, (0, 1)),
        drawn(None, "Brilliant Corners", Live::Idle)
    );
    node.wait_for_pictures(Duration::from_secs(10));
    assert_eq!(image(&deck, (0, 1)), covered("Brilliant Corners"));
    let events = tap(&mut node, &deck, (0, 1));
    let first = simulated("album/monk-1/1");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::PlayRequested { item, .. } if *item == first)),
        "{events:?}"
    );
    assert!(speaker.borrow().taken("tab").is_some());

    // A long press opens the album's menu; "pin" asks for the screen, and the album goes after its last key.
    let dream = simulated("album/monk-2");
    hold(&mut node, &deck, (0, 2));
    assert_eq!(shows(&node).0, format!("@menu/{dream}"));
    tap_on(&mut node, &deck, "📌");
    assert_eq!(
        shows(&node),
        (
            format!("@pin-to/{dream}"),
            ["↩", "Music", "Jazz"].map(String::from).to_vec()
        )
    );
    let events = tap_on(&mut node, &deck, "Jazz");
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::ItemPinned { item, screen, .. } if *item == dream && screen.to_string() == "jazz"
        )),
        "{events:?}"
    );
    let name = dream.to_string().replacen("itm_", "pinned-", 1);
    // The placement is written into the household's document that has the screen.
    let layers = jukelet_host::config::Layers::read(&folder).unwrap();
    let effective = layers.effective().unwrap();
    assert_eq!(
        effective.document()["screens"]["jazz"]["placements"][&name],
        serde_json::json!({ "item": { "source": "streaming", "path": "album/monk-2" }, "order": 20 })
    );
    let origin = effective.origin(&format!("screens.jazz.placements.{name}.order"));
    assert!(origin.unwrap().file.ends_with("home.yaml"));
    assert_eq!(shows(&node).0, monk.to_string(), "back on the list");

    // Going back is immediate and asks the source nothing: each of the five screens is as it was, covers too, and
    // no call of any kind reaches the source on the way. Each artist's name is of more than one word, which no other
    // key says, and each artist has a cover.
    let before = calls.get();
    let found = |letters: &str, artists: &[&'static str]| {
        let mut keys = vec!["↩", "🔤"];
        keys.extend_from_slice(artists);
        (format!("@found/{letters}/streaming/library/artists"), keys)
    };
    let mut expected = vec![
        found("M+O", &["Modern Jazz Quartet", "Thelonious Monk"]),
        (
            "@letters/M/streaming/library/artists".into(),
            vec!["↩", "I", "O"],
        ),
        found(
            "M",
            &[
                "Miles Davis",
                "Charles Mingus",
                "Modern Jazz Quartet",
                "Thelonious Monk",
            ],
        ),
        (
            "@letters//streaming/library/artists".into(),
            vec![
                "↩", "AB", "CD", "EF", "G", "H", "J", "L", "M", "N", "P", "Q", "R", "S", "T",
            ],
        ),
    ]
    .into_iter();
    for _ in 0..4 {
        tap(&mut node, &deck, (0, 0));
        let (screen, keys) = expected.next().unwrap();
        assert_eq!(
            shows(&node),
            (screen, keys.iter().map(|key| key.to_string()).collect())
        );
        for artist in keys.iter().filter(|key| key.contains(' ')) {
            assert_eq!(image(&deck, at(&node, artist)), covered(artist), "{artist}");
        }
    }
    tap(&mut node, &deck, (0, 0));
    let (screen, keys) = shows(&node);
    assert_eq!(screen, "@tree/streaming/library/artists");
    assert_eq!(keys[..4], ["↩", "🔍", "Louis Armstrong", "Chet Baker"]);
    for artist in keys.iter().filter(|key| key.contains(' ')) {
        assert_eq!(image(&deck, at(&node, artist)), covered(artist), "{artist}");
    }
    assert_eq!(calls.get(), before);
    assert_eq!(
        node.take_log(),
        ["the item 'album/monk-2' of the source 'streaming' was pinned to the screen 'jazz'"]
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// The household of S-29: Mia's keys of a song of a streaming service, whose terms say that no other sound is heard
/// over it, of a story from the node's own files, and of "what's this song?", in the voice `fake`, whose engine
/// writes a WAV header and the text it was given. The speaker can lower what it plays under a clip, and pause it.
const ANNOUNCING: &str = r#"
schema: 1
sources:
  shelf: { plugin: simulated-source }
outputs:
  browser:
    plugin: simulated-output
    settings:
      plays: [mp3, wav, pcm]
      local-files: true
      services: [spotify]
      announce: [duck, pause-resume]
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
profiles:
  mia: { name: Mia, home: home, language: en, voice: fake }
screens:
  home:
    name: Home
    placements:
      song: { order: 10, item: { source: shelf, path: song }, label: Song }
      story: { order: 20, item: { source: shelf, path: story }, label: Story }
      what: { order: 30, action: say.now-playing }
speech:
  voices:
    fake: { command: [sh, -c, '{ printf ''RIFF\0\0\0\0WAVE''; cat; } > "$1"', engine, '{output}'] }
"#;

/// The song, flagged `no-overlap` and `no-alarm` as the Spotify plugin flags its tracks, and the story, a file of the
/// node's own.
fn shelf() -> jukelet_plugin_simulators::SimulatedSource {
    use jukelet_plugin_api::types::{ContentPolicy, Encoding, LocalFile, PlayableForm, ServiceUri};
    use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
    let song = PlayableForm::ServiceUri(ServiceUri {
        service: "spotify".into(),
        uri: "spotify:track:madeup".into(),
    });
    let story = PlayableForm::LocalFile(LocalFile {
        path: "/media/stories/fire.mp3".into(),
        encoding: Encoding {
            container: Some("mp3".into()),
            codec: Some("mp3".into()),
        },
    });
    SimulatedSource::new(vec![
        Entry::track("song", "Blue in Green", song).with_policy(ContentPolicy {
            no_overlap: true,
            no_alarm: true,
            ..ContentPolicy::default()
        }),
        Entry::track("story", "The big fire", story),
    ])
}

/// Presses "what's this song?" once its words are made; the strategy the node chose, and whether the clip plays in
/// the place of what played or over it.
fn whats_this(node: &mut Node, plugins: &Simulators) -> (Strategy, Option<String>, Option<String>) {
    let surface = plugins.surface.borrow().clone().unwrap();
    let output = plugins.output.borrow().clone().unwrap();
    surface.borrow_mut().press("deck", 0, 2).unwrap();
    node.pump();
    node.wait_for_speech(Duration::from_secs(10));
    node.pump();
    let events = node.take_events();
    let strategy = (events.iter())
        .find_map(|event| match event {
            Event::Announcing { strategy, .. } => Some(*strategy),
            _ => None,
        })
        .unwrap_or_else(|| panic!("an announcement starts: {events:?}"));
    let output = output.borrow();
    let over = output.clip("tab").map(|clip| clip.title.clone());
    let instead = (output.taken("tab"))
        .map(|taken| taken.title.clone())
        .filter(|title| title.starts_with("Now playing"));
    (strategy, over, instead)
}

/// S-29, "Announcement over service content": "what's this song?" over a song whose terms say that nothing is heard
/// over it pauses the song, says its words in its place and plays it again from where it was, though the speaker can
/// lower it under the clip (ADR 0015, ADR 0021, F-OUT-7, F-OUT-8). Over a story from the node's own files on the
/// same speaker the clip is heard over it, which is lowered and goes on. The scenario's third point, an alarm rule
/// over an item flagged "no alarm use", is [`s_29_an_alarm_over_an_item_flagged_no_alarm_use_is_refused`].
#[test]
fn s_29_announcement_over_service_content() {
    let folder = std::env::temp_dir().join(format!("jukelet-0-4-s-29-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(ANNOUNCING, "home.yaml").unwrap();
    let plugins = Simulators::default();
    plugins.changed.set(Some(shelf));
    let mut node = Node::start_in(&folder, &config, &plugins, None).expect("the node starts");
    node.use_speech_folder(folder.join("speech"));
    let speaker = plugins.output.borrow().clone().unwrap();

    // The song: paused, the words in its place, and the song again from where it was.
    press(&mut node, &plugins, (0, 0));
    let (song, plays) = speaker.borrow().current("tab").expect("the song plays");
    assert!(plays);
    speaker
        .borrow_mut()
        .report_position("tab", 30_000, Some(300_000));
    node.pump();
    let (strategy, over, instead) = whats_this(&mut node, &plugins);
    assert_eq!(strategy, Strategy::PauseResume);
    assert_eq!(over, None, "nothing is heard over the song");
    assert_eq!(instead.as_deref(), Some("Now playing: Blue in Green."));
    for _ in 0..2 {
        speaker.borrow_mut().tick();
        node.pump();
    }
    speaker.borrow_mut().finish("tab").unwrap();
    node.pump();
    for _ in 0..2 {
        speaker.borrow_mut().tick();
        node.pump();
    }
    let again = speaker.borrow().taken("tab").cloned().unwrap();
    assert_eq!(
        (again.title.as_str(), again.start_ms),
        ("Blue in Green", 30_000)
    );
    assert_ne!(again.play, song, "played again as a new request");
    assert!(
        (node.take_events().iter()).any(|event| matches!(event, Event::SessionRestored { .. }))
    );

    // The story: the clip over it, lowered, and it goes on under its own number.
    press(&mut node, &plugins, (0, 1));
    let (story, plays) = speaker.borrow().current("tab").expect("the story plays");
    assert!(plays);
    let (strategy, over, instead) = whats_this(&mut node, &plugins);
    assert_eq!(strategy, Strategy::Duck);
    assert_eq!(over.as_deref(), Some("Now playing: The big fire."));
    assert_eq!(instead, None, "the story is not replaced");
    assert_eq!(speaker.borrow().current("tab"), Some((story, true)));
    for _ in 0..2 {
        speaker.borrow_mut().tick();
        node.pump();
    }
    speaker.borrow_mut().finish_clip("tab").unwrap();
    node.pump();
    assert!((node.take_events().iter()).any(|event| matches!(event, Event::Announced { .. })));
    assert_eq!(speaker.borrow().current("tab"), Some((story, true)));
    let _ = std::fs::remove_dir_all(&folder);
}

/// A clock that the test moves, synchronised.
#[derive(Clone, Default)]
struct Moved(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl Clock for Moved {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: self.0.load(std::sync::atomic::Ordering::Relaxed),
            synchronised: true,
        }
    }
}

/// S-29's third point (row D6, D204): a rule that would play the song, whose terms say that nothing plays it by itself
/// at a set time, at a time of day is refused when the configuration is applied, naming the rule and the item (ADR
/// 0015). A node that has such a rule all the same, as one started with it, does not play the song when the rule
/// fires: the rule log and the node's log say why.
#[test]
fn s_29_an_alarm_over_an_item_flagged_no_alarm_use_is_refused() {
    let alarm = format!(
        "{ANNOUNCING}{}",
        r#"household: { timezone: Europe/Warsaw }
rules:
  wake-up:
    scope: { station: demo }
    when: { time: "13:30" }
    then:
      - do: play
        with: { item: { source: shelf, path: song } }
"#
    );
    let alarm = parse(&alarm, "home.yaml").unwrap();

    // Applied: refused, and the node runs on as it was.
    let plugins = Simulators::default();
    plugins.changed.set(Some(shelf));
    let config = format!("{ANNOUNCING}household: {{ timezone: Europe/Warsaw }}\n");
    let config = parse(&config, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let problems = node
        .apply(&alarm, &plugins)
        .expect_err("the rule is refused");
    assert_eq!(
        problems,
        [
            "rule 'wake-up': it would play 'Blue in Green' (shelf/song) at a set time, which its source does not \
             allow (no-alarm)"
        ]
    );
    assert_eq!(node.apply(&config, &plugins), Ok(false), "nothing changed");
    drop(node);

    // Fired: nothing plays.
    let plugins = Simulators::default();
    plugins.changed.set(Some(shelf));
    let mut node = Node::start(&alarm, &plugins, None).expect("the node starts");
    let clock = Moved::default();
    // 13:29:57 in Warsaw, then the clock goes on as the node's running time does, past 13:30.
    let before = 1_796_299_200_000 + 30 * 60_000 - 3_000;
    clock.0.store(before, std::sync::atomic::Ordering::Relaxed);
    node.use_clock(Box::new(clock.clone()));
    node.advance(READ_CLOCK_EVERY);
    node.take_events();
    node.take_log();
    let later = before + READ_CLOCK_EVERY.as_millis() as u64;
    clock.0.store(later, std::sync::atomic::Ordering::Relaxed);
    node.advance(READ_CLOCK_EVERY);
    let events = node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::PlayRefused { reason: Refusal::NoAlarm { rule }, .. } if rule.to_string() == "wake-up"
        )),
        "{events:?}"
    );
    let speaker = plugins.output.borrow().clone().unwrap();
    assert_eq!(speaker.borrow().current("tab"), None, "nothing plays");
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line
            == "the rule 'wake-up' did not play 'Blue in Green': its source does not let it play by itself at a \
                set time (no-alarm)"),
        "{log:?}"
    );
    let logged = node
        .rules_log(&Caller::local(), &jukelet_api::rules::Log::default())
        .unwrap();
    assert!(
        logged.entries.iter().any(|entry| matches!(
            &entry.what,
            jukelet_api::rules::RuleDid::Acted {
                action,
                outcome: jukelet_api::rules::Outcome::Refused {
                    reason: jukelet_api::rules::RefusedBecause::NoAlarm,
                    rule: None
                },
                ..
            } if action == "play"
        )),
        "{:?}",
        logged.entries
    );
}

/// The configuration of [`s_29_an_alarm_over_an_item_flagged_no_alarm_use_is_refused`] with the alarm at `time`, if
/// any, and the song's key labelled `label`.
fn alarm_at(time: Option<&str>, label: &str) -> jukelet_host::config::Config {
    let mut written = format!("{ANNOUNCING}household: {{ timezone: Europe/Warsaw }}\n")
        .replace("label: Song", &format!("label: {label}"));
    if let Some(time) = time {
        written.push_str(&format!(
            "rules:\n  wake-up:\n    scope: {{ station: demo }}\n    when: {{ time: \"{time}\" }}\n    then:\n      \
             - do: play\n        with: {{ item: {{ source: shelf, path: song }} }}\n"
        ));
    }
    parse(&written, "home.yaml").unwrap()
}

/// An alarm the node runs already, as one it started with, is not saved again by a change of something else: the
/// change is applied, and the node's log says at the start and at the change that the rule is refused when it fires.
/// A change of the rule saves it and is refused, and going back to a configuration the node ran is never refused
/// (found by the review of D204).
#[test]
fn s_29_an_alarm_the_node_runs_does_not_hold_up_other_changes() {
    let said = "the rule 'wake-up' would play 'Blue in Green' (shelf/song) at a set time, which its source does not \
                allow (no-alarm): it is refused each time it fires";
    let plugins = Simulators::default();
    plugins.changed.set(Some(shelf));
    let mut node =
        Node::start(&alarm_at(Some("13:30"), "Song"), &plugins, None).expect("the node starts");
    let log = node.take_log();
    assert!(log.iter().any(|line| line == said), "{log:?}");

    // Something else changes: applied, and said again.
    assert_eq!(
        node.apply(&alarm_at(Some("13:30"), "A song"), &plugins),
        Ok(true)
    );
    let log = node.take_log();
    assert!(log.iter().any(|line| line == said), "{log:?}");
    // The rule changes: saved, and refused.
    let problems = (node.apply(&alarm_at(Some("13:45"), "A song"), &plugins))
        .expect_err("the changed rule is refused");
    assert_eq!(
        problems,
        [
            "rule 'wake-up': it would play 'Blue in Green' (shelf/song) at a set time, which its source does not \
             allow (no-alarm)"
        ]
    );
    // The rule goes, and comes back as the node ran it before, as taking back a refused change brings it.
    assert_eq!(node.apply(&alarm_at(None, "A song"), &plugins), Ok(true));
    assert_eq!(
        node.apply(&alarm_at(Some("13:30"), "A song"), &plugins),
        Ok(true)
    );
}

/// The living room of S-22: the family and Mia on one deck, the family's ceiling of the volume at 40, a story that
/// counts towards a limit, the key of play and pause, the now-playing widget and two keys of the volume. Mia may play
/// nothing now.
const LIVING_ROOM: &str = r#"
schema: 1
household: { timezone: Europe/Warsaw }
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output, settings: { volume: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, mia]
profiles:
  family: { name: Rodzina, home: home, volume: { max: 40 } }
  mia: { name: Mia, home: home }
screens:
  home:
    name: Home
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
      toggle: { order: 20, action: playback.play-pause, label: Pause }
      now: { order: 30, widget: now-playing }
      louder: { order: 40, action: volume.step, with: { by: 5 }, label: Louder }
      loud: { order: 50, action: volume.set, with: { percent: 60 }, label: Loud }
rules:
  stories-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with:
      limit: 2
      grace: 0s
      items: [ { source: catalogue, path: sam } ]
  listening-time:
    scope: { profile: family }
    template: daily-time-limit
    with: { minutes: 45 }
  mia-sleeps:
    scope: { profile: mia }
    then:
      - restrict: { play: deny }
        feedback: { badge: limit }
"#;

const TOGGLE: (u8, u8) = (0, 1);
const NOW: (u8, u8) = (0, 2);
const LOUDER: (u8, u8) = (1, 0);
const LOUD: (u8, u8) = (1, 1);

/// S-22, "Playback started elsewhere": someone plays on the living room's speaker from a service's app while a story
/// of Jukelet's plays there (ADR 0014, F-SES-8, D196, D197). The now-playing tile shows the track without the badge
/// of an owner, though the station has two profiles to choose; the key of play and pause pauses it and goes on with
/// it through the speaker, and the volume keys work within the family's ceiling; the API's stop, which is of
/// Jukelet's own requests, leaves it alone; and nothing of it counts towards a limit, the family's time heard among
/// them, is kept in the store or is said as Jukelet's playback, while it plays for minutes, is paused and goes on.
/// Once it is over, the key plays the story again, whose time counts. The family's history has the story twice and
/// nothing of the other's track. The scenario's last point, a session of Jukelet's resumed by its owner, waits for
/// 0.5.
#[test]
fn s_22_playback_started_elsewhere() {
    let folder = std::env::temp_dir().join(format!("jukelet-s-22-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let plugins = Simulators::default();
    let keeping = LIVING_ROOM.replace(
        "household: { timezone: Europe/Warsaw }",
        "household: { timezone: Europe/Warsaw, history: true }",
    );
    let config = parse(&keeping, "home.yaml").unwrap();
    let store =
        Box::new(jukelet_host::storage::SqliteStore::open(folder.join("state.db")).unwrap());
    let mut node =
        Node::start_keeping(&folder, store, &config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    let speaker = plugins.output.borrow().clone().unwrap();
    speaker.borrow_mut().set_volume("tab".into(), 20).unwrap();
    node.pump();

    assert!(played(&press(&mut node, &plugins, SAM)));
    assert_eq!(stories_today(&node), 1);
    node.take_events();

    // Someone plays from the app: the story is over, and the tile shows the track, with no badge.
    let track = jukelet_plugin_api::output::NowPlaying {
        title: Some("Blue in Green".into()),
        artist: Some("Miles Davis".into()),
        album: None,
    };
    speaker.borrow_mut().play_elsewhere("tab", track).unwrap();
    node.pump();
    assert_eq!(speaker.borrow().current("tab"), None);
    assert_eq!(
        key(&plugins, NOW),
        drawn(None, "Blue in Green", Live::Playing)
    );
    assert_eq!(said(&node, NOW), "now playing, Blue in Green, playing");
    let before = kept(&folder);
    let minute = |node: &mut Node| {
        for _ in 0..60 {
            node.advance(Duration::from_secs(1));
        }
    };
    for _ in 0..5 {
        minute(&mut node);
    }

    // The key pauses it through the speaker, and goes on with it.
    let foreign = || speaker.borrow().foreign("tab").map(|foreign| foreign.state);
    press(&mut node, &plugins, TOGGLE);
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Paused)
    );
    assert_eq!(
        key(&plugins, NOW),
        drawn(None, "Blue in Green", Live::Paused)
    );
    minute(&mut node);
    let events = press(&mut node, &plugins, TOGGLE);
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Playing)
    );
    assert!(!played(&events), "nothing of Jukelet's is played over it");

    // The volume, within the family's ceiling.
    let volume = || speaker.borrow_mut().volume("tab".into()).unwrap();
    press(&mut node, &plugins, LOUDER);
    assert_eq!(volume(), 25);
    press(&mut node, &plugins, LOUD);
    assert_eq!(volume(), 40, "60 is above the family's ceiling");
    press(&mut node, &plugins, LOUDER);
    assert_eq!(volume(), 40);

    // A stop of the API is of Jukelet's own requests.
    node.stop(
        &Caller::local(),
        &jukelet_api::playback::Stop {
            output: "browser/tab".parse().unwrap(),
        },
    )
    .unwrap();
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Playing)
    );

    // Nothing of it is Jukelet's playback, counts or is said by the API as what Jukelet plays.
    speaker
        .borrow_mut()
        .report_position("tab", 60_000, Some(337_000));
    node.pump();
    node.advance(READ_CLOCK_EVERY);
    for _ in 0..5 {
        minute(&mut node);
    }
    assert_eq!(stories_today(&node), 1);
    assert_eq!(
        counted(&node, "listening-time"),
        0,
        "no minute of it is heard"
    );
    assert_eq!(kept(&folder), before, "nothing of it is kept");
    let events = node.take_events();
    assert!(
        !(events.iter()).any(|event| matches!(
            event,
            Event::PlayRequested { .. } | Event::PlaybackChanged { .. }
        )),
        "{events:?}"
    );
    let now = node
        .now_playing(
            &Caller::local(),
            &jukelet_api::playback::NowPlaying {
                output: "browser/tab".parse().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(now.now, None);

    // Once the other stops, the tile is empty and the key plays the story again.
    speaker.borrow_mut().end_elsewhere("tab");
    node.pump();
    assert_eq!(key(&plugins, NOW), drawn(None, "", Live::Idle));
    assert!(played(&press(&mut node, &plugins, TOGGLE)));
    assert!(speaker.borrow().current("tab").is_some());
    // The story's time counts, as the same minutes of the other's did not.
    for _ in 0..2 {
        minute(&mut node);
    }
    assert!(counted(&node, "listening-time") >= 1);
    assert_ne!(kept(&folder), before);
    let history = node
        .history_list(
            &Caller::local(),
            &jukelet_api::history::List {
                profile: "family".parse().unwrap(),
                from: None,
                to: None,
                after: None,
            },
        )
        .unwrap();
    let plays: Vec<(&str, bool)> = (history.plays.iter())
        .map(|play| (play.title.as_str(), play.end.is_some()))
        .collect();
    assert_eq!(
        plays,
        [("Wielki pożar", true), ("Wielki pożar", false)],
        "the story ended when the other began, and plays again"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// Going on with what someone else plays is a command of the profile that presses, which its rules may deny as they
/// deny everything that plays now; a pause always works (F-SES-2, F-SES-3, ADR 0014). Mia, whom a rule denies
/// everything now, pauses the other's track and cannot go on with it: the key is refused, the rule's log says why,
/// and the track stays paused. The family goes on with it.
#[test]
fn a_profile_denied_everything_pauses_what_someone_else_plays_and_cannot_go_on() {
    let plugins = Simulators::default();
    let config = parse(LIVING_ROOM, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.use_clock(Box::new(Noon));
    let speaker = plugins.output.borrow().clone().unwrap();
    let track = jukelet_plugin_api::output::NowPlaying {
        title: Some("Blue in Green".into()),
        ..Default::default()
    };
    speaker.borrow_mut().play_elsewhere("tab", track).unwrap();
    node.pump();
    switch_to(&mut node, "mia");
    let foreign = || speaker.borrow().foreign("tab").map(|foreign| foreign.state);

    press(&mut node, &plugins, TOGGLE);
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Paused)
    );
    let events = press(&mut node, &plugins, TOGGLE);
    assert!(
        (events.iter()).any(|event| matches!(
            event,
            Event::ResumeRefused { rule, .. } if rule.to_string() == "mia-sleeps"
        )),
        "{events:?}"
    );
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Paused)
    );
    let log = node.take_log();
    assert!(
        log.contains(
            &"the rule 'mia-sleeps' does not let what someone else plays on 'browser/tab' go on now; the key \
              was refused (limit)"
                .to_string()
        ),
        "the node's log names the rule: {log:?}"
    );
    let toggle = &node
        .screen(
            &Caller::local(),
            &Screen {
                surface: "deck".parse().unwrap(),
            },
        )
        .unwrap()
        .keys[1];
    assert_eq!(toggle.live, jukelet_api::surface::Live::Refused);
    let logged = serde_json::to_value(
        node.rules_log(&Caller::local(), &jukelet_api::rules::Log::default())
            .unwrap(),
    )
    .unwrap();
    assert!(
        logged
            .to_string()
            .contains(r#""command":"resume","output":"browser/tab""#),
        "{logged}"
    );

    switch_to(&mut node, "family");
    press(&mut node, &plugins, TOGGLE);
    assert_eq!(
        foreign(),
        Some(jukelet_plugin_api::output::Transport::Playing)
    );
}

/// The household of S-21: Mia's room and the living room, each with its deck and an output of its own, and a
/// streaming service whose items only its own clients play, with the accounts `family` and `kids`. Mia listens with
/// `kids` where `mia` says so. `outputs` are the two outputs' lines.
fn two_rooms(mia: &str, outputs: &str) -> String {
    format!(
        r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: {{ service: true, by-service: spotify }}
    accounts:
      family: {{ label: "The family's plan" }}
      kids: {{}}
    default-account: family
outputs:
{outputs}
stations:
  kids-room:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ id: kids, rows: 1, columns: 3, size: 72 }} }}
    output: upstairs/tab
    default-profile: mia
  living-room:
    surfaces:
      - {{ plugin: virtual-surface, settings: {{ id: living, rows: 1, columns: 3, size: 72 }} }}
    output: downstairs/tab
    default-profile: family
profiles:
  family: {{ name: Rodzina, home: music }}
  mia: {{ name: Mia, home: music{mia} }}
screens:
  music:
    name: Music
    placements:
      song: {{ order: 10, item: {{ source: streaming, path: songs/1 }} }}
      tune: {{ order: 20, item: {{ source: streaming, path: tune }} }}
      toggle: {{ order: 30, action: playback.play-pause }}
"#
    )
}

/// Two devices that play with the account a request names, as the devices a service's app plays on do.
const CONNECT: &str = "  upstairs: { plugin: simulated-output, settings: { services: [spotify] } }\n  \
                       downstairs: { plugin: simulated-output, settings: { services: [spotify] } }";

/// Mia listens with the account `kids`.
const MIA_KIDS: &str = ", behaviours: { core.account.streaming: kids }";

/// The node of `config`, with both accounts signed in.
fn rooms(config: &str) -> (Node, Simulators) {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.sign_in("kids");
    let config = parse(config, "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

/// Presses a key of a room's deck, `kids` or `living`, and lets both outputs start what they were asked for.
fn press_in(node: &mut Node, plugins: &Simulators, room: &str, column: u8) -> Vec<Event> {
    let deck = match room {
        "kids" => plugins.surfaces.borrow()[0].clone(),
        _ => plugins.surfaces.borrow()[1].clone(),
    };
    deck.borrow_mut().press(room, 0, column).unwrap();
    node.pump();
    for _ in 0..2 {
        for output in plugins.outputs.borrow().iter() {
            output.borrow_mut().tick();
        }
        node.pump();
    }
    node.take_events()
}

/// What an output plays, and in what state, as the API says it.
fn playing_on(node: &Node, output: &str) -> Option<(String, jukelet_api::playback::State)> {
    let playing = node.now_playing(
        &Caller::local(),
        &jukelet_api::playback::NowPlaying {
            output: output.parse().unwrap(),
        },
    );
    playing.unwrap().now.map(|now| (now.title, now.state))
}

/// What the API says of a room's key.
fn room_key(node: &Node, room: &str, column: usize) -> jukelet_api::surface::Key {
    let shown = node.screen(
        &Caller::local(),
        &Screen {
            surface: room.parse().unwrap(),
        },
    );
    shown.unwrap().keys[column].clone()
}

const ROOM_SONG: u8 = 0;
const ROOM_TUNE: u8 = 1;

/// S-21, "Two rooms, two accounts", as `docs/scenarios.md` words it: Mia plays in her room with the account
/// `kids` while the living room plays with `family`, on devices that play with the account a request names, and both
/// streams play. With one account, the second start is refused at once with feedback on its key, the first stream goes
/// on, and the API says why: the account streams on the other room's output. Speakers that play with an account of
/// their own play with the one their output names, so two of them named with two accounts both play.
#[test]
fn s_21_two_rooms_two_accounts() {
    use jukelet_api::playback::State;
    use jukelet_api::rules::RefusedBecause;
    use jukelet_api::surface::KeyRefusal;

    let (mut node, plugins) = rooms(&two_rooms(MIA_KIDS, CONNECT));
    assert!(played(&press_in(&mut node, &plugins, "kids", ROOM_SONG)));
    assert!(played(&press_in(&mut node, &plugins, "living", ROOM_TUNE)));
    assert_eq!(
        playing_on(&node, "upstairs/tab"),
        Some(("First song".into(), State::Playing))
    );
    assert_eq!(
        playing_on(&node, "downstairs/tab"),
        Some(("Tune".into(), State::Playing))
    );

    // Both rooms with the family's account: the living room's start is refused, and Mia's song goes on.
    let (mut node, plugins) = rooms(&two_rooms("", CONNECT));
    assert!(played(&press_in(&mut node, &plugins, "kids", ROOM_SONG)));
    node.take_log();
    let tune = press_in(&mut node, &plugins, "living", ROOM_TUNE);
    assert!(!played(&tune), "{tune:?}");
    assert_eq!(
        playing_on(&node, "upstairs/tab"),
        Some(("First song".into(), State::Playing))
    );
    assert_eq!(playing_on(&node, "downstairs/tab"), None);
    let key = room_key(&node, "living", usize::from(ROOM_TUNE));
    assert_eq!(key.live, jukelet_api::surface::Live::Refused);
    assert_eq!(
        key.refused,
        Some(KeyRefusal {
            because: RefusedBecause::AccountBusy,
            source: Some("streaming".parse().unwrap()),
            account: Some("family".parse().unwrap()),
            rule: None,
            output: Some("upstairs/tab".parse().unwrap()),
        })
    );
    assert_eq!(
        node.take_log(),
        [
            "'Tune' would stream with the account 'family' of the source 'streaming', which streams on \
             'upstairs/tab'; the key was refused"
        ]
    );
    // Paused, Mia's song lets the living room play, and then waits its turn.
    press_in(&mut node, &plugins, "kids", 2);
    assert_eq!(
        playing_on(&node, "upstairs/tab"),
        Some(("First song".into(), State::Paused))
    );
    assert!(played(&press_in(&mut node, &plugins, "living", ROOM_TUNE)));
    assert_eq!(
        room_key(&node, "living", usize::from(ROOM_TUNE)).refused,
        None
    );
    let on = press_in(&mut node, &plugins, "kids", 2);
    assert!(
        (on.iter()).any(|event| matches!(
            event,
            Event::PlayRefused {
                reason: Refusal::AccountBusy { .. },
                ..
            }
        )),
        "{on:?}"
    );
    assert_eq!(
        playing_on(&node, "upstairs/tab"),
        Some(("First song".into(), State::Paused))
    );

    // Speakers that hold their own account, both of the household's account for nobody in particular: whoever
    // listens, the second is refused.
    let speakers = |upstairs: &str, downstairs: &str| {
        let settings = "settings: { services: [spotify], own-accounts: [spotify] }";
        format!(
            "  upstairs: {{ plugin: simulated-output, {settings}{upstairs} }}\n  \
             downstairs: {{ plugin: simulated-output, {settings}{downstairs} }}"
        )
    };
    let (mut node, plugins) = rooms(&two_rooms(MIA_KIDS, &speakers("", "")));
    assert!(played(&press_in(&mut node, &plugins, "kids", ROOM_SONG)));
    assert!(!played(&press_in(&mut node, &plugins, "living", ROOM_TUNE)));
    // Named with two accounts, both play.
    let (mut node, plugins) = rooms(&two_rooms(
        "",
        &speakers(
            ", accounts: { streaming: kids }",
            ", accounts: { streaming: family }",
        ),
    ));
    assert!(played(&press_in(&mut node, &plugins, "kids", ROOM_SONG)));
    assert!(played(&press_in(&mut node, &plugins, "living", ROOM_TUNE)));
}

/// A key refused again says the reason of its last refusal, also when its tile does not change: the living room's
/// press is refused while the account streams in Mia's room, and again once it streams in the bedroom instead.
#[test]
fn a_key_refused_again_says_why_this_time() {
    use jukelet_api::playback::Stop;
    let config = two_rooms(
        "",
        &format!("{CONNECT}\n  bedroom: {{ plugin: simulated-output, settings: {{ services: [spotify] }} }}"),
    )
    .replace(
        "stations:\n",
        "stations:\n  bedroom:\n    surfaces:\n      - { plugin: virtual-surface, settings: { id: bed, rows: 1, \
         columns: 3, size: 72 } }\n    output: bedroom/tab\n    default-profile: family\n",
    );
    let (mut node, plugins) = rooms(&config);
    // The stations, and so their decks, come in the order of their keys: the bedroom, Mia's room, the living room.
    let press = |node: &mut Node, deck: usize, name: &str, column: u8| {
        let surface = plugins.surfaces.borrow()[deck].clone();
        surface.borrow_mut().press(name, 0, column).unwrap();
        node.pump();
        for output in plugins.outputs.borrow().iter() {
            output.borrow_mut().tick();
        }
        node.pump();
        node.take_events()
    };
    let busy_on = |node: &Node| {
        let key = room_key(node, "living", usize::from(ROOM_TUNE));
        key.refused
            .and_then(|refused| refused.output)
            .map(|output| output.to_string())
    };
    assert!(played(&press(&mut node, 1, "kids", ROOM_SONG)));
    assert!(!played(&press(&mut node, 2, "living", ROOM_TUNE)));
    assert_eq!(busy_on(&node).as_deref(), Some("upstairs/tab"));

    node.stop(
        &Caller::local(),
        &Stop {
            output: "upstairs/tab".parse().unwrap(),
        },
    )
    .unwrap();
    assert!(played(&press(&mut node, 0, "bed", ROOM_SONG)));
    assert!(!played(&press(&mut node, 2, "living", ROOM_TUNE)));
    assert_eq!(busy_on(&node).as_deref(), Some("bedroom/tab"));
}
