//! The statistics of each profile's history (ADR 0017, F-STAT-3, F-STAT-7): how long a profile listened each day of a
//! period and what it played most, read from the totals the node keeps, and what the node keeps of a history, each for
//! whoever may view the profile's history; S-10's dashboard of listening time and its member's view.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::history::{
    Count, Counting, DayListened, List, Listening, RankBy, Recording, Status, Top,
};
use jukelet_core::history::{Count as Counted, Day};
use jukelet_core::storage::{MemoryStore, Store, Write};
use jukelet_host::caller::{Caller, Role};
use jukelet_host::clock::{Clock, WallClock};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Mia and Leo, whose presses are not counted, and Dad's private profile, whose history he keeps; the household keeps a
/// week of plays and two weeks of their totals.
const HOME: &str = r#"
schema: 1
household:
  history: true
  statistics: true
  timezone: Europe/Warsaw
  retention: { detail: 7d, totals: 14d }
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
  leo: { name: Leo, home: stories, statistics: false }
  dad: { name: Dad, home: stories, visibility: private, history: true }
series:
  sam: { name: Fireman Sam, recipe: { from: { source: catalogue, path: sam } } }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, item: { source: catalogue, path: sam/1 }, icon: { emoji: "🚒" } }
"#;

/// 2026-12-14 12:00 UTC, 13:00 in Warsaw: a Monday.
const NOON: u64 = 1_797_249_600_000;
const TICK: Duration = Duration::from_millis(100);

/// A node with the simulated devices it runs with.
struct Home {
    node: Node,
    clock: Set,
    _plugins: Simulators,
}

/// A synchronised clock the test sets, at [`NOON`] first.
#[derive(Clone)]
struct Set(Arc<Mutex<u64>>);

impl Clock for Set {
    fn read(&self) -> WallClock {
        WallClock {
            unix_ms: *self.0.lock().unwrap(),
            synchronised: true,
        }
    }
}

fn item(number: u64) -> String {
    format!("itm_{number:0>26}")
}

/// A play of `profile`, numbered `number`, of the item `of` on `date`, heard for `heard_ms`, in its artist and series.
fn play(
    profile: &str,
    number: u64,
    of: u64,
    date: &str,
    heard_ms: u64,
    artist: Option<u64>,
    series: Option<&str>,
) -> [Json; 2] {
    let session = format!("ses_{number:0>26}");
    let mut started = json!({
        "version": 1,
        "session": session,
        "at": NOON - 86_400_000,
        "confidence": "trusted",
        "entry": "started",
        "item": item(of),
        "title": format!("Song {of}"),
        "owner": profile,
        "output": "tab",
        "station": "hall",
        "origin": "device",
        "date": date,
    });
    if let Some(artist) = artist {
        started["artist"] = json!(item(artist));
    }
    if let Some(series) = series {
        started["series"] = json!(series);
    }
    let ended = json!({
        "version": 1,
        "session": session,
        "entry": "ended",
        "heard-ms": heard_ms,
        "finished": true,
    });
    [started, ended]
}

/// A node of [`HOME`] whose histories hold the plays of the test, as the recorder would have written them: Mia's on
/// three dates of the week and one of November, which is past the totals the household keeps; Leo's and Dad's on one.
/// The node folds them into totals and trims them as the household says.
fn household_with_plays(name: &str) -> Home {
    let mut store = MemoryStore::default();
    let plays = [
        play("mia", 1, 1, "2026-11-25", 5_000, None, None),
        play("mia", 2, 1, "2026-12-08", 60_000, Some(100), Some("sam")),
        play("mia", 3, 2, "2026-12-08", 30_000, Some(100), Some("sam")),
        play("mia", 4, 1, "2026-12-10", 120_000, Some(100), Some("sam")),
        play("mia", 5, 3, "2026-12-10", 10_000, Some(101), None),
        play("mia", 6, 3, "2026-12-14", 20_000, Some(101), None),
        play("leo", 7, 4, "2026-12-09", 600_000, None, Some("sam")),
        play("dad", 8, 5, "2026-12-09", 300_000, None, None),
    ];
    let mut batch: Vec<Write> = (plays.iter().flatten())
        .map(|entry| Write::Append {
            journal: format!("history/{}", entry["owner"].as_str().unwrap_or("mia")),
            entry: serde_json::to_vec(entry).unwrap(),
        })
        .collect();
    // An end names no owner: it goes into the journal of the start before it.
    let mut owner = String::new();
    for write in &mut batch {
        let Write::Append { journal, entry } = write else {
            unreachable!()
        };
        let entry: Json = serde_json::from_slice(entry).unwrap();
        match entry["owner"].as_str() {
            Some(started) => owner = started.to_owned(),
            None => *journal = format!("history/{owner}"),
        }
    }
    for profile in ["mia", "leo", "dad"] {
        batch.push(Write::Put {
            collection: "history-profiles".into(),
            key: profile.into(),
            value: Vec::new(),
        });
    }
    // A record of Mia's totals that cannot be read, on a date she played nothing.
    batch.push(Write::Put {
        collection: "history-totals/mia".into(),
        key: "2026-12-11".into(),
        value: b"not json".to_vec(),
    });
    store.apply(batch).unwrap();
    start_on(name, HOME, store)
}

/// A node of `document` over `store`, whose clock says [`NOON`], after the ticks at which it folds and trims.
fn start_on(name: &str, document: &str, store: MemoryStore) -> Home {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("statistics")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(document, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let clock = Set(Arc::new(Mutex::new(NOON)));
    node.use_clock(Box::new(clock.clone()));
    // A tick reads the clock, and the node folds and trims a history a tick.
    for _ in 0..30 {
        node.advance(TICK);
    }
    Home {
        node,
        clock,
        _plugins: plugins,
    }
}

fn key(profile: &str) -> jukelet_domain::id::ConfigKey {
    profile.parse().unwrap()
}

/// A member of the household permitted Mia's and Leo's profiles, as S-10's parent is.
fn member() -> Caller {
    let permitted: BTreeSet<_> = [key("mia"), key("leo")].into();
    Caller::user("bob", Role::Member, None, BTreeSet::new(), permitted).unwrap()
}

fn administrator() -> Caller {
    Caller::user(
        "ada",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .unwrap()
}

fn listening(profile: &str, from: &str, to: &str) -> Listening {
    Listening {
        profile: key(profile),
        from: from.into(),
        to: to.into(),
    }
}

fn top(profile: &str, from: &str, to: &str) -> Top {
    Top {
        profile: key(profile),
        from: from.into(),
        to: to.into(),
        limit: None,
        by: None,
    }
}

fn day(date: &str, plays: u64, heard_ms: u64) -> DayListened {
    DayListened {
        date: date.into(),
        plays: Some(plays),
        heard_ms: Some(heard_ms),
        unreadable: false,
    }
}

/// A date whose totals the node could not read.
fn unread(date: &str) -> DayListened {
    DayListened {
        date: date.into(),
        plays: None,
        heard_ms: None,
        unreadable: true,
    }
}

/// S-10, its first criterion as far as the node answers it: the dashboard shows the listening time of Mia and Leo per
/// day of the week, from the totals of their histories, a date for each day of the period up to today, none skipped.
#[test]
fn s_10_the_dashboard_shows_listening_time_per_profile_and_day() {
    let mut home = household_with_plays("per-day");
    let parent = member();
    let mia = (home.node)
        .statistics_listening(&parent, &listening("mia", "2026-12-08", "2026-12-14"))
        .unwrap();
    assert_eq!(mia.state, Recording::Recorded);
    assert_eq!(mia.kept_from, None, "the week is within what is kept");
    assert_eq!(
        mia.days,
        [
            day("2026-12-08", 2, 90_000),
            day("2026-12-09", 0, 0),
            day("2026-12-10", 2, 130_000),
            unread("2026-12-11"),
            day("2026-12-12", 0, 0),
            day("2026-12-13", 0, 0),
            day("2026-12-14", 1, 20_000),
        ]
    );
    assert_eq!(
        mia.all,
        Count {
            plays: 5,
            heard_ms: 240_000
        }
    );
    assert_eq!(
        mia.unreadable,
        Some(1),
        "the record of the 11th is not read"
    );

    let leo = (home.node)
        .statistics_listening(&parent, &listening("leo", "2026-12-08", "2026-12-14"))
        .unwrap();
    assert_eq!(leo.days.len(), 7);
    assert_eq!(leo.days[1], day("2026-12-09", 1, 600_000));
    assert_eq!(leo.all.heard_ms, 600_000);
    assert_eq!(leo.unreadable, None);
}

/// S-10, its third criterion: the member sees Mia's and Leo's history and statistics, and not Dad's private profile,
/// which every query answers as it answers a profile the household does not have. The administrator sees it.
#[test]
fn s_10_the_member_sees_mia_and_leo_and_not_dad() {
    let mut home = household_with_plays("member");
    let parent = member();
    let refusal = |answer: Result<Json, jukelet_api::error::Error>| {
        let error = answer.unwrap_err();
        (error.kind, error.reason)
    };
    let not_a_profile = (ErrorKind::Validation, Some("no-such-profile".to_owned()));
    for profile in ["mia", "leo"] {
        let listed = (home.node).history_list(
            &parent,
            &List {
                profile: key(profile),
                from: None,
                to: None,
                after: None,
            },
        );
        assert!(!listed.unwrap().plays.is_empty(), "{profile}");
        let ranked = (home.node).statistics_top(&parent, &top(profile, "2026-12-08", "2026-12-14"));
        assert!(!ranked.unwrap().items.rows.is_empty(), "{profile}");
        assert!(
            (home.node)
                .history_status(
                    &parent,
                    &Status {
                        profile: key(profile)
                    }
                )
                .is_ok()
        );
    }
    for profile in ["dad", "nobody"] {
        let node = &mut home.node;
        let answers = [
            refusal(
                node.statistics_listening(&parent, &listening(profile, "2026-12-08", "2026-12-14"))
                    .map(|answer| json!(answer)),
            ),
            refusal(
                node.statistics_top(&parent, &top(profile, "2026-12-08", "2026-12-14"))
                    .map(|answer| json!(answer)),
            ),
            refusal(
                node.history_status(
                    &parent,
                    &Status {
                        profile: key(profile),
                    },
                )
                .map(|answer| json!(answer)),
            ),
            refusal(
                node.history_list(
                    &parent,
                    &List {
                        profile: key(profile),
                        from: None,
                        to: None,
                        after: None,
                    },
                )
                .map(|answer| json!(answer)),
            ),
        ];
        for answer in answers {
            assert_eq!(answer, not_a_profile, "{profile}");
        }
    }
    let dad = (home.node)
        .statistics_listening(
            &administrator(),
            &listening("dad", "2026-12-08", "2026-12-14"),
        )
        .unwrap();
    assert_eq!(dad.all.heard_ms, 300_000);
}

/// What a profile played most: its items, the artists of those items and its series, ranked by plays or by the time
/// heard, at most the limit of each, with what the rows past it counted; the series by its name.
#[test]
fn the_top_ranks_items_artists_and_series_of_the_period() {
    let mut home = household_with_plays("top");
    let parent = member();
    let ranked = (home.node)
        .statistics_top(&parent, &top("mia", "2026-12-08", "2026-12-14"))
        .unwrap();
    assert_eq!(
        ranked.all,
        Count {
            plays: 5,
            heard_ms: 240_000
        }
    );
    let rows = |rows: &[jukelet_api::history::RankedItem]| -> Vec<(String, u64, u64)> {
        (rows.iter())
            .map(|row| (row.item.to_string(), row.plays, row.heard_ms))
            .collect()
    };
    // Items 1 and 3 have two plays each; 1 was heard longer. Item 2 has one.
    assert_eq!(
        rows(&ranked.items.rows),
        [
            (item(1), 2, 180_000),
            (item(3), 2, 30_000),
            (item(2), 1, 30_000)
        ]
    );
    assert_eq!(ranked.items.rest, Count::default());
    assert_eq!(ranked.items.other, Count::default());
    assert_eq!(
        rows(&ranked.artists.rows),
        [(item(100), 3, 210_000), (item(101), 2, 30_000)]
    );
    assert_eq!(ranked.series.rows.len(), 1);
    assert_eq!(ranked.series.rows[0].series, key("sam"));
    assert_eq!(ranked.series.rows[0].name.as_deref(), Some("Fireman Sam"));
    assert_eq!(
        (ranked.series.rows[0].plays, ranked.series.rows[0].heard_ms),
        (3, 210_000)
    );

    let by_heard = Top {
        limit: Some(1),
        by: Some(RankBy::Heard),
        ..top("mia", "2026-12-08", "2026-12-14")
    };
    let ranked = home.node.statistics_top(&parent, &by_heard).unwrap();
    assert_eq!(rows(&ranked.items.rows), [(item(1), 2, 180_000)]);
    assert_eq!(
        ranked.items.rest,
        Count {
            plays: 3,
            heard_ms: 60_000
        },
        "the rows past the limit"
    );
    let too_many = Top {
        limit: Some(101),
        ..top("mia", "2026-12-08", "2026-12-14")
    };
    assert_eq!(
        (home.node.statistics_top(&parent, &too_many))
            .unwrap_err()
            .reason
            .as_deref(),
        Some("malformed")
    );
}

/// A period that begins before the totals the household keeps says where they begin and gives no date before it, nor
/// one after today; a period of more than 366 dates, a reversed one and one that is not of dates are refused.
#[test]
fn a_period_says_where_the_totals_kept_begin() {
    let mut home = household_with_plays("period");
    let parent = member();
    let mia = (home.node)
        .statistics_listening(&parent, &listening("mia", "2026-11-20", "2026-12-31"))
        .unwrap();
    assert_eq!(mia.kept_from.as_deref(), Some("2026-12-01"));
    assert_eq!(mia.days.first().unwrap().date, "2026-12-01");
    assert_eq!(mia.days.last().unwrap().date, "2026-12-14");
    assert_eq!(mia.all.plays, 5, "the play of November is not counted");

    let future = (home.node)
        .statistics_listening(&parent, &listening("mia", "2026-12-20", "2026-12-31"))
        .unwrap();
    assert!(future.days.is_empty());

    for (from, to, reason) in [
        ("2025-12-13", "2026-12-14", "period-too-long"),
        ("2026-12-14", "2026-12-08", "not-a-period"),
        ("last week", "2026-12-08", "not-a-date"),
    ] {
        let refused = (home.node)
            .statistics_listening(&parent, &listening("mia", from, to))
            .unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some(reason), "{from} to {to}");
        let refused = (home.node)
            .statistics_top(&parent, &top("mia", from, to))
            .unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some(reason), "{from} to {to}");
    }
    assert!(
        (home.node)
            .statistics_listening(&parent, &listening("mia", "2025-12-14", "2026-12-14"))
            .is_ok(),
        "366 dates"
    );
}

/// `history.status` says whether a profile's history and statistics are kept, the household's switches and periods,
/// the oldest play and totals kept, and what the household keeps from as of today.
#[test]
fn the_status_says_what_is_kept_of_a_history() {
    let mut home = household_with_plays("status");
    let parent = member();
    let mia = (home.node)
        .history_status(
            &parent,
            &Status {
                profile: key("mia"),
            },
        )
        .unwrap();
    let answer = json!(mia);
    assert_eq!(
        answer,
        json!({
            "profile": "mia",
            "history": "recorded",
            "statistics": "counted",
            "household": { "history": true, "statistics": true },
            "retention": { "detail": "7d", "totals": "14d" },
            "oldest-play": "2026-12-08",
            "oldest-totals": "2026-12-08",
            "keeps-from": { "today": "2026-12-14", "detail": "2026-12-08", "totals": "2026-12-01" },
        })
    );
    let leo = (home.node)
        .history_status(
            &parent,
            &Status {
                profile: key("leo"),
            },
        )
        .unwrap();
    assert_eq!(
        (leo.history, leo.statistics),
        (Recording::Recorded, Counting::NotCounted)
    );
}

/// A profile whose history is not kept answers its statistics `not-recorded`, with nothing counted.
#[test]
fn a_profile_without_history_answers_not_recorded() {
    let document = HOME.replace(
        "leo: { name: Leo, home: stories, statistics: false }",
        "leo: { name: Leo, home: stories, history: false }",
    );
    let mut home = household(&document);
    let listened = (home.node)
        .statistics_listening(
            &Caller::local(),
            &listening("leo", "2026-12-08", "2026-12-14"),
        )
        .unwrap();
    assert_eq!(listened.state, Recording::NotRecorded);
    assert_eq!(listened.all, Count::default());
    let status = (home.node)
        .history_status(
            &Caller::local(),
            &Status {
                profile: key("leo"),
            },
        )
        .unwrap();
    assert_eq!(
        (status.history, status.statistics, status.keeps_from),
        (Recording::NotRecorded, Counting::NotCounted, None)
    );
}

/// A clock that jumps months ahead gives a date the node does not trim by until it has run a day with it: until then the
/// answers neither cut the period at that date nor say that the household keeps only what follows it, as the totals are
/// all still there.
#[test]
fn a_date_the_clock_jumped_ahead_to_cuts_nothing() {
    let mut home = household_with_plays("jump");
    // 2027-03-01, as a time server that answered wrongly might say.
    *home.clock.0.lock().unwrap() = NOON + 77 * 86_400_000;
    // The node reads its clock every minute or so; ticks after it look at the date it read.
    home.node.advance(Duration::from_secs(60));
    for _ in 0..3 {
        home.node.advance(TICK);
    }
    let parent = member();
    let mia = (home.node)
        .statistics_listening(&parent, &listening("mia", "2026-12-08", "2026-12-14"))
        .unwrap();
    assert_eq!(mia.kept_from, None);
    assert_eq!(mia.days.len(), 7);
    assert_eq!(mia.all.plays, 5);
    let status = (home.node)
        .history_status(
            &parent,
            &Status {
                profile: key("mia"),
            },
        )
        .unwrap();
    assert_eq!(status.keeps_from, None);
    assert_eq!(status.oldest_totals.as_deref(), Some("2026-12-08"));
}

/// A day's totals that name a hundred items, artists and series each, as large as a day's record gets with the plays
/// alone: some 20 KB.
fn full_day() -> Day {
    let one = Counted {
        plays: 1,
        heard_ms: 60_000,
    };
    let named = |offset: u64| -> std::collections::BTreeMap<_, _> {
        (0..100_u64)
            .map(|number| (item(offset + number).parse().unwrap(), one))
            .collect()
    };
    Day {
        version: 1,
        all: Counted {
            plays: 100,
            heard_ms: 6_000_000,
        },
        items: named(0),
        artists: named(1_000),
        series: (0..100)
            .map(|number| (key(&format!("a-series-of-stories-{number}")), one))
            .collect(),
        ..Day::default()
    }
}

/// An answer of `statistics.listening` reads a bounded part of large totals, so that a press does not wait long for
/// it: over a year of the largest records it gives the days up to where it stopped and where to go on, and the answers
/// that go on from there give every day once. `statistics.top`, which needs every day of its period whole, takes a
/// month at most.
#[test]
fn an_answer_reads_a_bounded_part_of_the_totals() {
    let mut store = MemoryStore::default();
    let value = serde_json::to_vec(&full_day()).unwrap();
    assert!(value.len() > 15_000, "{}", value.len());
    let last: jukelet_core::time::Date = "2026-12-14".parse().unwrap();
    let batch = (0..366)
        .map(|back| Write::Put {
            collection: "history-totals/mia".into(),
            key: jukelet_core::time::Date::from_days(last.days() - back).to_string(),
            value: value.clone(),
        })
        .collect();
    store.apply(batch).unwrap();
    let document = HOME.replace("totals: 14d", "totals: 3y");
    let mut home = start_on("bounded", &document, store);
    let parent = member();
    let mut from = "2025-12-14".to_owned();
    let mut answers = 0;
    let mut days = Vec::new();
    loop {
        answers += 1;
        let answer = (home.node)
            .statistics_listening(&parent, &listening("mia", &from, "2026-12-14"))
            .unwrap();
        assert!(answer.days.len() < 366 || answer.more_from.is_none());
        assert_eq!(answer.all.plays, 100 * answer.days.len() as u64);
        days.extend(answer.days.into_iter().map(|day| day.date));
        match answer.more_from {
            Some(more) => from = more,
            None => break,
        }
    }
    assert!(
        answers > 1,
        "a year of the largest records is more than one answer"
    );
    assert_eq!(days.len(), 366);
    assert_eq!(days.first().map(String::as_str), Some("2025-12-14"));
    assert_eq!(days.last().map(String::as_str), Some("2026-12-14"));
    assert!(
        days.windows(2).all(|pair| pair[0] < pair[1]),
        "each day once"
    );

    let refused = (home.node)
        .statistics_top(&parent, &top("mia", "2026-11-13", "2026-12-14"))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("period-too-long"));
    let month = (home.node)
        .statistics_top(&parent, &top("mia", "2026-11-14", "2026-12-14"))
        .unwrap();
    assert_eq!(month.all.plays, 3_100);
}

/// A node that starts after a run in which its clock jumped ahead finds the count towards that date, and its clock is
/// right again: the present date is within a day of the last trim's, which the trim goes by, though the count stays
/// until the trim next looks at it, after the fold the node begins at its start. The answers cut by that date and say
/// what the household keeps meanwhile too.
#[test]
fn a_count_towards_a_date_left_from_a_run_before_cuts_by_the_present_date() {
    let mut store = MemoryStore::default();
    let batch = [
        ("date", "2026-12-14"),
        // An earlier run counted ten minutes towards a date months ahead.
        ("waiting", "2027-03-01 600"),
    ]
    .into_iter()
    .map(|(key, value)| Write::Put {
        collection: "history-trimmed".into(),
        key: key.into(),
        value: value.as_bytes().to_vec(),
    })
    .chain((1..=20).map(|day| Write::Put {
        collection: "history-totals/mia".into(),
        key: format!("2026-11-{day:02}"),
        value: br#"{"version":1,"plays":1,"heard-ms":1000}"#.to_vec(),
    }))
    .collect();
    store.apply(batch).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("statistics")
        .join("left-waiting");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let config = parse(HOME, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    node.use_clock(Box::new(Set(Arc::new(Mutex::new(NOON)))));
    let parent = member();
    let mia = node
        .statistics_listening(&parent, &listening("mia", "2026-11-20", "2026-12-31"))
        .unwrap();
    assert_eq!(mia.kept_from.as_deref(), Some("2026-12-01"));
    assert_eq!(
        mia.days.last().map(|day| day.date.as_str()),
        Some("2026-12-14")
    );
    let status = node
        .history_status(
            &parent,
            &Status {
                profile: key("mia"),
            },
        )
        .unwrap();
    assert_eq!(
        status.keeps_from.map(|keeps| keeps.today).as_deref(),
        Some("2026-12-14")
    );
}
