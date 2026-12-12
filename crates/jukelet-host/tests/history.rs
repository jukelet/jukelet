//! Reading a profile's history (ADR 0017, F-STAT-4, F-STAT-7): `history.list` gives the plays of a profile, a start
//! with its end, a hundred at a time and of the household dates asked for, to a caller who may view the profile, and
//! says when the profile's history is not recorded.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::history::{End, List, Listened, Origin, Recording};
use jukelet_core::storage::{MemoryStore, Store, Write};
use jukelet_host::caller::{Caller, Role};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;
use std::path::Path;

/// Mia, Leo and Dad, whose history is off; the household's history is on.
const HOME: &str = r#"
schema: 1
household: { history: true }
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  hall:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: mia
    selectable-profiles: [mia, leo]
profiles:
  mia: { name: Mia, home: stories }
  leo: { name: Leo, home: stories }
  dad: { name: Dad, home: stories, history: false }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

/// How many entries one answer reads at most for the starts of its plays, and past them for their ends.
const ENTRIES_AT_ONCE: u64 = 1_000;
const ENDS_AHEAD: u64 = 500;

fn session(number: u64) -> String {
    format!("ses_{number:0>26}")
}

fn started(number: u64, output: &str, date: Option<&str>) -> Json {
    let mut entry = json!({
        "version": 1,
        "session": session(number),
        "at": 1_796_299_200_000_u64 + number * 1_000,
        "confidence": "trusted",
        "entry": "started",
        "item": "itm_00000000000000000000000002",
        "title": format!("Song {number}"),
        "owner": "mia",
        "output": output,
        "station": "hall",
        "origin": "device",
    });
    if let Some(date) = date {
        entry["date"] = json!(date);
    }
    entry
}

fn ended(number: u64, heard_ms: u64) -> Json {
    json!({
        "version": 1,
        "session": session(number),
        "at": 1_796_299_200_000_u64 + number * 1_000 + heard_ms,
        "confidence": "trusted",
        "entry": "ended",
        "heard-ms": heard_ms,
        "finished": false,
    })
}

/// A node of [`HOME`] whose state holds these entries of the history of `profile`, in their order.
fn node_with(name: &str, profile: &str, entries: &[Json]) -> Node {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("history")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut store = MemoryStore::default();
    let batch = (entries.iter())
        .map(|entry| Write::Append {
            journal: format!("history/{profile}"),
            entry: match entry {
                Json::String(raw) => raw.as_bytes().to_vec(),
                entry => serde_json::to_vec(entry).unwrap(),
            },
        })
        .collect();
    store.apply(batch).unwrap();
    let config = parse(HOME, "home.yaml").unwrap();
    Node::start_keeping(
        &folder,
        Box::new(store),
        &config,
        &Simulators::default(),
        None,
    )
    .expect("the node starts")
}

fn list(profile: &str) -> List {
    List {
        profile: profile.parse().unwrap(),
        from: None,
        to: None,
        after: None,
    }
}

fn read(node: &mut Node, query: &List) -> Listened {
    node.history_list(&Caller::local(), query)
        .expect("whoever uses this machine views every profile")
}

/// The titles of the plays an answer gives, with the time heard of each that has an end.
fn plays(listened: &Listened) -> Vec<(String, Option<u64>)> {
    (listened.plays.iter())
        .map(|play| {
            let heard = play.end.as_ref().map(|end| end.heard_ms);
            (play.title.clone(), heard)
        })
        .collect()
}

/// Two hundred and twenty-five plays, those on the kitchen's speaker ending after the next has started on the hall's:
/// the first answer gives a hundred with their ends, read on past its last start for the end of the last, and the
/// next answers the rest, each play once.
#[test]
fn plays_pair_a_start_with_its_end_and_come_a_hundred_at_a_time() {
    let mut entries = Vec::new();
    for number in 2..=151 {
        let output = if number % 2 == 0 { "kitchen" } else { "tab" };
        entries.push(started(number, output, Some("2026-12-03")));
        if number % 2 == 1 {
            entries.push(ended(number, number));
        } else {
            entries.push(started(number + 1000, "tab", Some("2026-12-03")));
            entries.push(ended(number + 1000, 1));
            entries.push(ended(number, number));
        }
    }
    let mut node = node_with("pages", "mia", &entries);
    let mut pages = vec![read(&mut node, &list("mia"))];
    while let Some(after) = pages.last().unwrap().more_after {
        assert!(pages.len() < 4, "the history reads on");
        pages.push(read(
            &mut node,
            &List {
                after: Some(after),
                ..list("mia")
            },
        ));
    }
    let sizes: Vec<usize> = pages.iter().map(|page| page.plays.len()).collect();
    assert_eq!(sizes, [100, 100, 25]);
    let first = &pages[0];
    assert_eq!(first.state, Recording::Recorded);
    let last = first.plays.last().unwrap();
    assert_eq!(first.more_after, Some(last.position));
    // The hundredth play is the kitchen's, whose end comes after another start.
    assert_eq!(last.title, "Song 68");
    let all: Vec<&str> = (pages.iter())
        .flat_map(|page| page.plays.iter())
        .map(|play| play.title.as_str())
        .collect();
    assert_eq!(
        all.iter().collect::<BTreeSet<_>>().len(),
        225,
        "no play comes twice"
    );
    assert!(
        (pages.iter()).all(|page| page.plays.iter().all(|play| play.end.is_some())),
        "every play has its end"
    );
}

/// A start whose end was lost is a play without an end once a later start on the same speaker shows it lost; an end
/// without its start is passed over, and an entry that cannot be read is said in the log, once.
#[test]
fn entries_without_their_pair_are_taken_as_they_are() {
    let entries = [
        ended(9, 500),
        started(1, "tab", Some("2026-12-03")),
        started(2, "kitchen", Some("2026-12-03")),
        Json::String("not an entry".into()),
        started(3, "tab", Some("2026-12-03")),
        ended(3, 3_000),
        ended(2, 2_000),
    ];
    let mut node = node_with("unpaired", "mia", &entries);
    node.take_log();
    let listened = read(&mut node, &list("mia"));
    assert_eq!(
        plays(&listened),
        [
            ("Song 1".into(), None),
            ("Song 2".into(), Some(2_000)),
            ("Song 3".into(), Some(3_000))
        ]
    );
    let play = &listened.plays[2];
    assert_eq!(play.position, 5);
    assert_eq!(play.session, session(3));
    assert_eq!(play.output, "tab".parse().unwrap());
    assert_eq!(play.station, Some("hall".parse().unwrap()));
    assert_eq!(play.origin, Origin::Device);
    assert_eq!(play.started.as_deref(), Some("2026-12-03T12:00:03Z"));
    assert_eq!(play.date.as_deref(), Some("2026-12-03"));
    assert_eq!(
        play.end,
        Some(End {
            at: Some("2026-12-03T12:00:06Z".into()),
            heard_ms: 3_000,
            finished: false
        })
    );
    let said = |log: &[String]| {
        (log.iter())
            .filter(|line| line.contains("the entry 4 of the history of mia cannot be read"))
            .count()
    };
    let log = node.take_log();
    assert_eq!(said(&log), 1, "{log:?}");
    // Read again, it is not said again.
    read(&mut node, &list("mia"));
    let log = node.take_log();
    assert_eq!(said(&log), 0, "{log:?}");
}

/// A period gives the plays that started on its household dates, both ends in it; a play from before the node read a
/// clock is in none, and the answer counts it. A date that is not one, and a period that ends before it begins, are
/// refused.
#[test]
fn a_period_gives_the_plays_that_started_on_its_dates() {
    let entries = [
        started(1, "tab", None),
        started(2, "tab", Some("2026-12-01")),
        started(3, "tab", Some("2026-12-02")),
        started(4, "tab", Some("2026-12-03")),
    ];
    let mut node = node_with("period", "mia", &entries);
    let titles = |node: &mut Node, from: Option<&str>, to: Option<&str>| {
        let query = List {
            from: from.map(Into::into),
            to: to.map(Into::into),
            ..list("mia")
        };
        (read(node, &query).plays.into_iter())
            .map(|play| play.title)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        titles(&mut node, None, None),
        ["Song 1", "Song 2", "Song 3", "Song 4"]
    );
    assert_eq!(
        titles(&mut node, Some("2026-12-02"), None),
        ["Song 3", "Song 4"]
    );
    assert_eq!(
        titles(&mut node, None, Some("2026-12-02")),
        ["Song 2", "Song 3"]
    );
    assert_eq!(
        titles(&mut node, Some("2026-12-02"), Some("2026-12-02")),
        ["Song 3"]
    );
    // The answer counts the play without a date that it left out, and one without a period gives it.
    let undated = |node: &mut Node, from: Option<&str>| {
        let query = List {
            from: from.map(Into::into),
            ..list("mia")
        };
        read(node, &query).undated
    };
    assert_eq!(undated(&mut node, Some("2026-12-02")), Some(1));
    assert_eq!(undated(&mut node, None), None);
    let mut refused = |from: &str, to: Option<&str>| {
        let query = List {
            from: Some(from.into()),
            to: to.map(Into::into),
            ..list("mia")
        };
        let refused = node.history_list(&Caller::local(), &query);
        let refused = refused.expect_err("the period is refused");
        (refused.kind, refused.reason, refused.message)
    };
    assert_eq!(
        refused("yesterday", None),
        (
            ErrorKind::Validation,
            Some("not-a-date".into()),
            "'from' is a date as in 2026-12-03, not 'yesterday'".into()
        )
    );
    assert_eq!(
        refused("2026-12-03", Some("2026-12-01")),
        (
            ErrorKind::Validation,
            Some("not-a-period".into()),
            "the period from 2026-12-03 to 2026-12-01 ends before it begins".into()
        )
    );
}

/// An answer reads at most a bounded number of entries for the starts of its plays and says where to read on, so that
/// the plays of a period spread over a long history are reached in short answers, none of which holds the node for
/// long: here a play of the period comes first, recorded while the clock was ahead, so that the period begins at the
/// history's first entry whatever the day index says. The first answer gives it and no play from before the period,
/// and the next gives the period's other plays.
#[test]
fn an_answer_reads_a_bounded_part_of_the_history() {
    // Two entries a play, before the period: more than one answer reads, fewer than two.
    let before = ENTRIES_AT_ONCE * 3 / 4;
    let mut entries = vec![started(0, "kitchen", Some("2026-12-03"))];
    for number in 1..before {
        entries.push(started(number, "tab", Some("2026-12-01")));
        entries.push(ended(number, 1_000));
    }
    for number in before + 1..=before + 3 {
        entries.push(started(number, "tab", Some("2026-12-03")));
        entries.push(ended(number, 1_000));
    }
    let mut node = node_with("bounded", "mia", &entries);
    // The node folds the history, and makes its day index.
    for _ in 0..4 {
        node.advance(std::time::Duration::from_millis(20));
    }
    let query = List {
        from: Some("2026-12-03".into()),
        ..list("mia")
    };
    let first = read(&mut node, &query);
    assert_eq!(
        (plays(&first), first.more_after),
        (vec![("Song 0".into(), None)], Some(ENTRIES_AT_ONCE))
    );
    let next = read(
        &mut node,
        &List {
            after: first.more_after,
            ..query
        },
    );
    let titles: Vec<String> = (before + 1..=before + 3)
        .map(|number| format!("Song {number}"))
        .collect();
    assert_eq!(
        plays(&next),
        titles
            .into_iter()
            .map(|title| (title, Some(1_000)))
            .collect::<Vec<_>>()
    );
    assert_eq!(next.more_after, None, "the history is read to its end");
}

/// A full answer reads on for the ends of its plays only so far: a play whose end was lost on a speaker the profile
/// does not play on again, or whose end comes later than that, is given without an end, and the next answer goes on
/// after the answer's last play.
#[test]
fn an_answer_looks_for_the_ends_of_its_plays_only_so_far() {
    // The kitchen's play ends only after 600 entries of plays on the hall's tab, which close nothing there.
    let mut entries = vec![started(1, "kitchen", Some("2026-12-03"))];
    for number in 2..=400 {
        entries.push(started(number, "tab", Some("2026-12-03")));
        entries.push(ended(number, 1_000));
    }
    entries.push(ended(1, 5_000));
    let mut node = node_with("ends", "mia", &entries);
    let first = read(&mut node, &list("mia"));
    assert_eq!(first.plays.len(), 100);
    assert_eq!(first.plays[0].title, "Song 1");
    assert_eq!(first.plays[0].end, None, "its end is too far on");
    assert!(
        first.plays[1..].iter().all(|play| play.end.is_some()),
        "{first:?}"
    );
    assert_eq!(first.more_after, Some(first.plays[99].position));
    assert!(
        entries.len() as u64 - first.plays[99].position > ENDS_AHEAD,
        "the end comes past what an answer reads for ends"
    );
    let next = read(
        &mut node,
        &List {
            after: first.more_after,
            ..list("mia")
        },
    );
    assert_eq!(next.plays[0].title, "Song 101");
}

/// Only a caller who may view a profile reads its history (F-STAT-7): a member permitted Mia and Leo reads theirs, and
/// Dad's is refused as a profile the household does not have would be, so that the answer does not tell that it
/// exists.
#[test]
fn only_a_caller_who_may_view_the_profile_reads_its_history() {
    let mut node = node_with("access", "mia", &[started(1, "tab", Some("2026-12-03"))]);
    let permitted = BTreeSet::from(["mia".parse().unwrap(), "leo".parse().unwrap()]);
    let member = Caller::user("mum", Role::Member, None, BTreeSet::new(), permitted).unwrap();
    assert_eq!(
        node.history_list(&member, &list("mia"))
            .unwrap()
            .plays
            .len(),
        1
    );
    assert_eq!(
        node.history_list(&member, &list("leo"))
            .unwrap()
            .plays
            .len(),
        0
    );
    let unknown =
        (node.history_list(&Caller::local(), &list("grandma"))).expect_err("no such profile");
    assert_eq!(
        (unknown.kind, unknown.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-profile"))
    );
    let refused = node
        .history_list(&member, &list("dad"))
        .expect_err("Dad's is not hers");
    assert_eq!(
        (refused.kind, refused.reason.as_deref(), refused.message),
        (
            unknown.kind,
            unknown.reason.as_deref(),
            "the household has no profile 'dad'".into()
        )
    );
    let guest = Caller::user(
        "visitor",
        Role::Guest,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap();
    let refused = node
        .history_list(&guest, &list("mia"))
        .expect_err("a guest views none");
    assert_eq!(refused.reason.as_deref(), Some("no-such-profile"));
}

/// The household's profile, which owns what plays when nobody names a profile and which the node makes where the
/// configuration names none, keeps no history (ADR 0014): whoever uses this machine is told that it is not recorded,
/// with what its journal holds, as for a profile whose history is off, and a member who is not permitted it is
/// answered as for a profile the household does not have.
#[test]
fn the_households_own_profile_keeps_no_history() {
    let mut node = node_with(
        "household",
        "household",
        &[started(1, "tab", Some("2026-12-03")), ended(1, 1_000)],
    );
    let listened = read(&mut node, &list("household"));
    assert_eq!(listened.state, Recording::NotRecorded);
    assert_eq!(plays(&listened), [("Song 1".into(), Some(1_000))]);
    let permitted = BTreeSet::from(["mia".parse().unwrap()]);
    let member = Caller::user("mum", Role::Member, None, BTreeSet::new(), permitted).unwrap();
    let refused = (node.history_list(&member, &list("household"))).expect_err("not hers");
    assert_eq!(refused.reason.as_deref(), Some("no-such-profile"));
}

/// A profile whose history is off answers `not-recorded`, with what was recorded before it was switched off (F-STAT-6).
#[test]
fn a_profile_whose_history_is_off_says_so_with_what_was_recorded() {
    let mut node = node_with(
        "off",
        "dad",
        &[started(1, "tab", Some("2026-12-03")), ended(1, 1_000)],
    );
    let listened = read(&mut node, &list("dad"));
    assert_eq!(listened.state, Recording::NotRecorded);
    assert_eq!(plays(&listened), [("Song 1".into(), Some(1_000))]);
    let listened = read(&mut node, &list("leo"));
    assert_eq!(
        (listened.state, listened.plays.len()),
        (Recording::Recorded, 0)
    );
}

/// What a press plays is in the history of the station's profile once it is heard, and its end once it stopped.
#[test]
fn a_press_is_read_back_from_the_history() {
    let mut home = household(HOME);
    home.press(0, 0);
    home.tick();
    home.tick();
    let listened = read(&mut home.node, &list("mia"));
    assert_eq!(listened.plays.len(), 1, "{listened:?}");
    let play = &listened.plays[0];
    assert_eq!(play.item, item("sam/1"));
    assert_eq!(
        (play.origin.clone(), play.end.clone()),
        (Origin::Device, None)
    );
    home.node
        .stop(
            &Caller::local(),
            &jukelet_api::playback::Stop {
                output: "browser/tab".parse().unwrap(),
            },
        )
        .expect("the station stops");
    home.node.pump();
    let listened = read(&mut home.node, &list("mia"));
    assert!(listened.plays[0].end.is_some(), "{listened:?}");
}
