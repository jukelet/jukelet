//! The totals of a profile's history (ADR 0017, F-STAT-3): the fold counts each play to the household date it started
//! on, with its item, artist and series, and its heard time when its end comes; it goes on from its record, so that a
//! history folded a part at a time gives what it gives folded at once.

use jukelet_core::history::{
    self, Count, Day, Entry, Folded, Folding, NAMED_A_DAY, Other, TOTALS_VERSION,
};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, ItemId};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn item(number: u64) -> ItemId {
    format!("itm_{number:0>26}").parse().unwrap()
}

fn session(number: u64) -> String {
    format!("ses_{number:0>26}")
}

/// The start of session `number` on `output`, of item `of`, inside artist 900 and of the series `sam` where `keyed`.
fn started(number: u64, output: &str, date: Option<&str>, of: u64, keyed: bool) -> Json {
    let mut entry = json!({
        "version": 1,
        "session": session(number),
        "at": 1_796_299_200_000_u64 + number * 1_000,
        "confidence": "trusted",
        "entry": "started",
        "item": item(of).to_string(),
        "title": format!("Song {number}"),
        "owner": "mia",
        "output": output,
        "origin": "device",
    });
    if let Some(date) = date {
        entry["date"] = json!(date);
    }
    if keyed {
        entry["artist"] = json!(item(900).to_string());
        entry["series"] = json!("sam");
    }
    entry
}

fn ended(number: u64, heard_ms: u64) -> Json {
    json!({
        "version": 1,
        "session": session(number),
        "entry": "ended",
        "heard-ms": heard_ms,
        "finished": true,
    })
}

/// The entries at positions from 1 on.
fn entries(written: &[Json]) -> Vec<(u64, Entry)> {
    (written.iter().enumerate())
        .map(|(at, entry)| {
            (
                at as u64 + 1,
                serde_json::from_value(entry.clone()).unwrap(),
            )
        })
        .collect()
}

/// Folds `entries` in one go from no record.
fn folded_at_once(entries: &[(u64, Entry)]) -> (Folded, BTreeMap<Date, Day>, Folding) {
    let mut folded = Folded::default();
    let mut days = BTreeMap::new();
    let through = entries.last().map_or(0, |(position, _)| *position);
    let folding = history::fold(&mut folded, &mut days, entries, through);
    (folded, days, folding)
}

fn count(plays: u64, heard_ms: u64) -> Count {
    Count { plays, heard_ms }
}

/// A play counts to the date it started on, with its item, artist and series, and its heard time when its end comes,
/// also on a later date; the day index has the first position of each date's starts.
#[test]
fn a_play_counts_to_the_date_it_started_on() {
    let written = [
        started(1, "tab", Some("2026-12-03"), 1, true),
        ended(1, 60_000),
        started(2, "tab", Some("2026-12-03"), 1, true),
        started(3, "kitchen", Some("2026-12-04"), 2, false),
        // The end of the play of 2026-12-03 comes after a start of the next day.
        ended(2, 30_000),
        ended(3, 10_000),
    ];
    let (folded, days, folding) = folded_at_once(&entries(&written));
    assert_eq!(
        days[&date("2026-12-03")],
        Day {
            version: TOTALS_VERSION,
            all: count(2, 90_000),
            items: BTreeMap::from([(item(1), count(2, 90_000))]),
            artists: BTreeMap::from([(item(900), count(2, 90_000))]),
            series: BTreeMap::from([(key("sam"), count(2, 90_000))]),
            other: Other::default(),
            ..Day::default()
        }
    );
    assert_eq!(
        days[&date("2026-12-04")],
        Day {
            version: TOTALS_VERSION,
            all: count(1, 10_000),
            items: BTreeMap::from([(item(2), count(1, 10_000))]),
            ..Day::default()
        }
    );
    assert_eq!(
        (folded.version, folded.position, folded.open.len()),
        (TOTALS_VERSION, 6, 0)
    );
    assert_eq!(
        folding.first,
        BTreeMap::from([(date("2026-12-03"), 1), (date("2026-12-04"), 4)])
    );
    assert_eq!(
        folding.changed,
        BTreeSet::from([date("2026-12-03"), date("2026-12-04")])
    );
    // The record of a day, as JSON.
    assert_eq!(
        serde_json::to_value(&days[&date("2026-12-04")]).unwrap(),
        json!({
            "version": 1,
            "plays": 1,
            "heard-ms": 10_000,
            "items": { item(2).to_string(): { "plays": 1, "heard-ms": 10_000 } },
            "other": {
                "items": { "plays": 0, "heard-ms": 0 },
                "artists": { "plays": 0, "heard-ms": 0 },
                "series": { "plays": 0, "heard-ms": 0 }
            }
        })
    );
}

/// A history folded a part at a time, wherever the parts end, gives what it gives folded at once: a play whose start is
/// in one part and whose end is in a later one is kept open in the record between them.
#[test]
fn a_history_folded_in_parts_gives_what_it_gives_at_once() {
    let mut written = Vec::new();
    for number in 1..=40 {
        let output = if number % 2 == 0 { "kitchen" } else { "tab" };
        let day = if number <= 20 {
            "2026-12-03"
        } else {
            "2026-12-04"
        };
        written.push(started(
            number,
            output,
            Some(day),
            number % 7,
            number % 3 == 0,
        ));
        if number % 2 == 0 {
            // The kitchen's play ends after the next start on the tab.
            written.push(started(number + 100, "tab", Some(day), 8, false));
            written.push(ended(number + 100, 1_000));
        }
        written.push(ended(number, number * 1_000));
    }
    let all = entries(&written);
    let (whole, days, folding) = folded_at_once(&all);
    for parts in [1, 2, 3, 5, 13] {
        let mut folded = Folded::default();
        let mut kept: BTreeMap<Date, Day> = BTreeMap::new();
        let mut first: BTreeMap<Date, u64> = BTreeMap::new();
        for part in all.chunks(parts) {
            // As the host does: the days the part changes are read, folded, and kept with the record.
            let mut read: BTreeMap<Date, Day> = (history::dates(&folded, part).into_iter())
                .filter_map(|date| Some((date, kept.get(&date)?.clone())))
                .collect();
            let through = part.last().unwrap().0;
            let folding = history::fold(&mut folded, &mut read, part, through);
            for date in folding.changed {
                kept.insert(date, read[&date].clone());
            }
            for (date, position) in folding.first {
                first.entry(date).or_insert(position);
            }
        }
        assert_eq!(kept, days, "in parts of {parts}");
        assert_eq!(folded, whole, "in parts of {parts}");
        assert_eq!(first, folding.first, "in parts of {parts}");
    }
    assert!(whole.open.is_empty());
    assert_eq!(days[&date("2026-12-03")].all.plays, 30);
}

/// A play whose end was lost, as after a power cut, counts with no heard time once a later start on the same speaker
/// shows its end lost; an end whose start was never folded counts nothing; a play without a date counts to no day,
/// and the day index has its position.
#[test]
fn plays_without_their_pair_or_a_date_count_as_they_are() {
    let written = [
        ended(9, 500),
        started(1, "tab", Some("2026-12-03"), 1, false),
        started(2, "tab", Some("2026-12-03"), 2, false),
        // The end of the first, after the second started on its speaker: lost, and not counted.
        ended(1, 7_000),
        ended(2, 2_000),
        started(3, "tab", None, 3, false),
        ended(3, 3_000),
        started(4, "kitchen", Some("2026-12-03"), 4, false),
    ];
    let (folded, days, folding) = folded_at_once(&entries(&written));
    let day = &days[&date("2026-12-03")];
    assert_eq!(day.all, count(3, 2_000));
    assert_eq!(day.items[&item(1)], count(1, 0));
    assert_eq!(day.items[&item(2)], count(1, 2_000));
    assert!(!day.items.contains_key(&item(3)));
    assert_eq!(days.len(), 1);
    assert_eq!(folding.undated, [6]);
    // The kitchen's play is open: its end may come in the next part.
    assert_eq!(
        (folded.open.iter())
            .map(|open| (open.output.to_string(), open.date.clone(), open.item))
            .collect::<Vec<_>>(),
        [("kitchen".into(), "2026-12-03".into(), item(4))]
    );
    assert_eq!(
        history::dates(&folded, &[]),
        BTreeSet::from([date("2026-12-03")])
    );
}

/// A day names at most so many items, artists and series each: a play of one more counts to the day's other plays of
/// its kind, with its end, while a play of one named counts to its row as before.
#[test]
fn a_day_names_so_many_and_counts_the_rest_as_other() {
    let mut written = Vec::new();
    let many = NAMED_A_DAY as u64 + 2;
    for number in 1..=many {
        written.push(started(number, "tab", Some("2026-12-03"), number, false));
        written.push(ended(number, 1_000));
    }
    // A play of the first item again, after the limit.
    written.push(started(many + 1, "tab", Some("2026-12-03"), 1, false));
    written.push(ended(many + 1, 5_000));
    let (_, days, _) = folded_at_once(&entries(&written));
    let day = &days[&date("2026-12-03")];
    assert_eq!(day.items.len(), NAMED_A_DAY);
    assert_eq!(day.other.items, count(2, 2_000));
    assert_eq!(day.items[&item(1)], count(2, 6_000));
    assert_eq!(day.all, count(many + 1, many * 1_000 + 5_000));
    // The next day names its own.
    let next = [
        started(500, "tab", Some("2026-12-04"), many, false),
        ended(500, 1_000),
    ];
    let mut folded = Folded::default();
    let mut both = days.clone();
    let next: Vec<(u64, Entry)> = (entries(&next).into_iter())
        .map(|(position, entry)| (position + 1_000, entry))
        .collect();
    history::fold(&mut folded, &mut both, &next, 1_002);
    assert_eq!(
        both[&date("2026-12-04")].items[&item(many)],
        count(1, 1_000)
    );
}
