//! `jukeletd history rebuild` (ADR 0017, F-STAT-3): it makes the totals of every profile's history again from the
//! history in a node's state folder, is refused while a node holds the folder, and changes nothing more when it is
//! made again.

use jukelet_core::history::{Day, Folded};
use jukelet_core::storage::{Store, Write};
use jukelet_host::storage::SqliteStore;
use jukelet_host::storage::lock::hold;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A fresh folder of this test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("history")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn rebuild(state: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["history", "rebuild", "--state"])
        .arg(state)
        .output()
        .expect("the program runs")
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn entry(value: serde_json::Value) -> Write {
    Write::Append {
        journal: "history/mia".into(),
        entry: serde_json::to_vec(&value).unwrap(),
    }
}

/// Three plays of Mia's on 2026-12-03, each a start and an end.
fn plays() -> Vec<Write> {
    plays_on("2026-12-03")
}

/// Three plays of Mia's on `date`, each a start and an end.
fn plays_on(date: &str) -> Vec<Write> {
    (1..=3_u64)
        .flat_map(|number| {
            let session = format!("ses_{number:0>26}");
            [
                entry(json!({
                    "version": 1, "session": session, "entry": "started", "item": "itm_00000000000000000000000001",
                    "title": "A song", "owner": "mia", "output": "tab", "origin": "device", "date": date,
                })),
                entry(json!({
                    "version": 1, "session": session, "entry": "ended", "heard-ms": 1_000, "finished": true,
                })),
            ]
        })
        .collect()
}

/// While the folder is held, as a node that runs on it holds it, the rebuild is refused and changes nothing; once it is
/// not, it makes the totals of a record that could not be read, names the profile as one with a history, so that the
/// node folds and trims it, writes nothing for a history deleted whole, and made again it says and makes the same.
#[test]
fn a_rebuild_is_refused_while_the_folder_is_held_and_makes_the_totals_after() {
    let folder = folder("rebuild");
    let state = folder.join("state");
    let database = state.join("state.db");
    std::fs::create_dir_all(&state).unwrap();
    let mut store = SqliteStore::open(&database).unwrap();
    let mut batch = plays();
    batch.push(Write::Put {
        collection: "history-folded".into(),
        key: "mia".into(),
        value: b"not a record".to_vec(),
    });
    // Leo's history, deleted whole: its journal is left with no entry.
    batch.push(Write::Append {
        journal: "history/leo".into(),
        entry: b"{}".to_vec(),
    });
    store.apply(batch).unwrap();
    store
        .apply(vec![Write::Erase {
            journal: "history/leo".into(),
            from: 0,
            before: 2,
        }])
        .unwrap();
    drop(store);

    let held = hold(&state).ok().expect("the test holds the folder");
    let refused = rebuild(&state);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains("stop the node first"),
        "{}",
        said(&refused)
    );
    let store = SqliteStore::open(&database).unwrap();
    assert_eq!(
        store.get("history-folded", "mia").unwrap().as_deref(),
        Some(&b"not a record"[..])
    );
    drop(store);
    drop(held);

    let made = rebuild(&state);
    assert!(made.status.success(), "{}", said(&made));
    assert_eq!(
        String::from_utf8_lossy(&made.stdout),
        "The history of leo holds nothing: there are no totals to make.\n\
         The totals of mia were made again from its history of 6 entries: 1 day from 2026-12-03 on.\n"
    );
    let totals = |database: &Path| {
        let store = SqliteStore::open(database).unwrap();
        let day: Day = serde_json::from_slice(
            &store
                .get("history-totals/mia", "2026-12-03")
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        let folded: Folded =
            serde_json::from_slice(&store.get("history-folded", "mia").unwrap().unwrap()).unwrap();
        (day, folded)
    };
    let (day, folded) = totals(&database);
    assert_eq!((day.all.plays, day.all.heard_ms), (3, 3_000));
    assert_eq!((folded.position, folded.open.len()), (6, 0));
    let store = SqliteStore::open(&database).unwrap();
    assert!(store.get("history-profiles", "mia").unwrap().is_some());
    assert_eq!(store.get("history-folded", "leo").unwrap(), None);
    assert_eq!(store.get("history-profiles", "leo").unwrap(), None);
    drop(store);

    let again = rebuild(&state);
    assert!(again.status.success(), "{}", said(&again));
    assert_eq!(again.stdout, made.stdout);
    assert_eq!(totals(&database), (day, folded));
}

/// A folder without a state database has no history to make totals of, and one that is not there is not made.
#[test]
fn a_rebuild_needs_a_state_database() {
    let folder = folder("none");
    let refused = rebuild(&folder);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains("has no state database"),
        "{}",
        said(&refused)
    );
    let missing = folder.join("missing");
    let refused = rebuild(&missing);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(!missing.exists(), "the folder is not made");
}

/// Where every play of a history is dated after the machine's date, as when its clock is set back before them all, the
/// rebuild is refused and writes nothing: a record of the fold at the history's end would keep the node from ever
/// counting those plays.
#[test]
fn a_rebuild_is_refused_where_the_clock_is_before_every_play() {
    let folder = folder("behind");
    let state = folder.join("state");
    let database = state.join("state.db");
    std::fs::create_dir_all(&state).unwrap();
    let mut store = SqliteStore::open(&database).unwrap();
    store.apply(plays_on("2099-12-03")).unwrap();
    drop(store);

    let refused = rebuild(&state);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains(
            "the totals of mia cannot be made again: the clock of this machine is before every play of its history, \
             the earliest of them dated 2099-12-03"
        ),
        "{}",
        said(&refused)
    );
    let store = SqliteStore::open(&database).unwrap();
    assert_eq!(store.get("history-folded", "mia").unwrap(), None);
    assert!(store.scan("history-totals/mia", "", 10).unwrap().is_empty());
}
