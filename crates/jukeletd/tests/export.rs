//! `jukeletd export` (F-CFG-7, F-CFG-6, ADR 0006, threat model 4.9): every collection and journal of the state
//! database as JSON with the versions of the schema and of the format, taken while a node runs and as it was at one
//! moment, and no identity data or secret in it.

use jukelet_core::rule_log;
use jukelet_core::storage::{Store, StoreError, Write};
use jukelet_host::node;
use jukelet_host::storage::{Snapshot, SqliteStore};
use jukelet_plugin_api::log;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const CONFIGURATION: &str = r#"
schema: 1

outputs:
  demo:
    plugin: simulated-output

stations:
  study:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }
    output: demo/browser
    default-profile: everyone

profiles:
  everyone:
    name: Everyone
    home: tunes

screens:
  tunes:
    name: Tunes
    placements:
      first: { order: 10, label: First }
"#;

/// Made-up secrets, planted where an export must not take them from.
const PLANTED_SECRET: &str = "planted-made-up-secret-5d1c";
const PLANTED_PASSWORD: &str = "planted-made-up-password-91e0";
const PLANTED_KEY: &str = "planted-made-up-key-0b7a";

/// A fresh folder of this test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("export")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Runs `jukeletd` with these arguments and this standard input, and waits for it to end.
fn jukeletd(arguments: &[&std::ffi::OsStr], input: &str) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    match (program.stdin.take().unwrap()).write_all(input.as_bytes()) {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
        written => written.unwrap(),
    }
    program.wait_with_output().unwrap()
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Runs `jukeletd export` of the state folder `state` into `to`.
fn export(state: &Path, to: &Path) -> Output {
    jukeletd(
        &[
            "export".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
            "--to".as_ref(),
            to.as_os_str(),
        ],
        "",
    )
}

/// The running program; it is killed when the test ends, also when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `jukeletd run` with the configuration `file` and the state folder `state`, and waits until it serves.
fn start(file: &Path, state: &Path) -> Running {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0", "--state"])
        .arg(state)
        .arg(file)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    let program = Running(program);
    output.read_line(&mut line).unwrap();
    assert!(line.starts_with("Jukelet is running at"), "{line:?}");
    program
}

fn put(collection: &str, key: &str, value: &[u8]) -> Write {
    Write::Put {
        collection: collection.into(),
        key: key.into(),
        value: value.into(),
    }
}

fn append(journal: &str, entry: &[u8]) -> Write {
    Write::Append {
        journal: journal.into(),
        entry: entry.into(),
    }
}

/// The bytes a record or an entry of an export gives, and whether they were given as JSON.
fn bytes_of(given: &Value) -> (Vec<u8>, bool) {
    if let Some(json) = given.get("json") {
        return (serde_json::to_vec(json).unwrap(), true);
    }
    if let Some(text) = given.get("text") {
        return (text.as_str().unwrap().as_bytes().to_vec(), false);
    }
    let hex = given["bytes"].as_str().unwrap();
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    (bytes, false)
}

/// Checks that `given`, the bytes of the export, gives `stored`: the same JSON, standing in the export as it is stored,
/// or the same bytes.
fn gives(text: &str, given: &Value, stored: &[u8]) {
    let (bytes, json) = bytes_of(given);
    if json {
        let stored_text = std::str::from_utf8(stored).unwrap();
        assert!(
            text.contains(stored_text),
            "{stored_text} stands in the export as it is stored"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            serde_json::from_slice::<Value>(stored).unwrap()
        );
    } else {
        assert_eq!(bytes, stored);
    }
}

/// Every collection and journal is in the export, read while a node runs, and nothing of the identity data, nor what
/// grants access to an address in the rule log.
#[test]
fn an_export_holds_every_collection_and_journal_and_no_secret() {
    let folder = folder("whole");
    let state = folder.join("state");
    let file = folder.join("home.yaml");
    std::fs::write(&file, CONFIGURATION).unwrap();

    // Identity data of every kind, made as a household makes them.
    let secret = jukeletd(
        &[
            "secret".as_ref(),
            "lamp-token".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
        ],
        &format!("{PLANTED_SECRET}\n"),
    );
    assert!(secret.status.success(), "{}", said(&secret));
    let pin = jukeletd(
        &[
            "pin".as_ref(),
            "everyone".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
        ],
        "4071\n",
    );
    assert!(pin.status.success(), "{}", said(&pin));
    let hook = jukeletd(
        &[
            "hook".as_ref(),
            "doorbell".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
        ],
        "",
    );
    assert!(hook.status.success(), "{}", said(&hook));
    let identity = std::fs::read_to_string(state.join("identity.json")).unwrap();
    // Every text of the identity data that is long enough to be a secret, a hash or a token.
    let mut kept = Vec::new();
    let mut texts = vec![serde_json::from_str::<Value>(&identity).unwrap()];
    while let Some(value) = texts.pop() {
        match value {
            Value::String(text) if text.len() >= 16 => kept.push(text),
            Value::Array(values) => texts.extend(values),
            Value::Object(members) => texts.extend(members.into_values()),
            _ => {}
        }
    }
    assert!(kept.iter().any(|text| text == PLANTED_SECRET), "{identity}");
    assert!(kept.len() >= 3, "{identity}");

    let _node = start(&file, &state);
    // Written beside the node, as the node writes: values of every form, a journal whose first entries were dropped,
    // a collection and a journal that this version never writes, as a later one may, and an HTTP request of a rule
    // that failed at an address with a name, a password and a key in it, as this version and another write it.
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    let address = format!("http://made-up:{PLANTED_PASSWORD}@lamp.example/hook?key={PLANTED_KEY}");
    let other_version = format!(
        r#"{{"at": 1796753455000, "confidence": "made-up", "what": {{"kind": "made-up-kind", "tried": "{address}"}}}}"#
    );
    let not_json = format!("failed: {address}");
    let failed = rule_log::Entry {
        at: Some(1_796_753_454_000),
        confidence: None,
        what: rule_log::What::RequestDone {
            rule: "lights".parse().unwrap(),
            station: "study".parse().unwrap(),
            request: "lamp".parse().unwrap(),
            outcome: jukelet_core::RequestOutcome::Failed {
                reason: format!(
                    "http://made-up:{PLANTED_PASSWORD}@lamp.example/hook?key={PLANTED_KEY} refused"
                ),
            },
        },
    };
    store
        .apply(vec![
            put(
                "progress",
                "everyone/made-up:item",
                br#"{"position-ms":61000}"#,
            ),
            put(
                "progress",
                "everyone/made-up:other",
                br#"{"position-ms":5}"#,
            ),
            put("service-waits", "radio", b"radio 1796753454"),
            put("made-up-bytes", "\u{e9}t\u{e9}", &[0, 0xff, 0x80]),
            append("blocked", br#"{"at":1}"#),
            append("blocked", br#"{"at":2}"#),
            append("blocked", br#"{"at":3}"#),
            Write::Truncate {
                journal: "blocked".into(),
                before: 3,
            },
            put("made-up-later", "node/made-up", br#""made-up-node-7""#),
            append("made-up-later", br#"{"made-up":1}"#),
            append(rule_log::JOURNAL, &serde_json::to_vec(&failed).unwrap()),
            append(rule_log::JOURNAL, other_version.as_bytes()),
            append(rule_log::JOURNAL, not_json.as_bytes()),
        ])
        .unwrap();

    let to = folder.join("state.json");
    let exported = export(&state, &to);
    assert!(exported.status.success(), "{}", said(&exported));
    assert!(
        said(&exported).contains("no identity data")
            && said(&exported).contains("given as \"left-out\"")
            && said(&exported).contains(": 1 of them."),
        "{}",
        said(&exported)
    );
    assert!(!folder.join("state.json.partial").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&to).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let text = std::fs::read_to_string(&to).unwrap();
    for secret in kept
        .iter()
        .map(String::as_str)
        .chain([PLANTED_PASSWORD, PLANTED_KEY])
    {
        assert!(!text.contains(secret), "the export holds '{secret}'");
    }
    let whole: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(whole["format"], "jukelet-state");
    assert_eq!(whole["version"], 1);
    assert_eq!(whole["schema"], 1);

    // The collections in the order of their names; every record of those written here, in order, and nothing else.
    // The node may write its own meanwhile.
    let collections = whole["collections"].as_object().unwrap();
    let mut names: Vec<&String> = collections.keys().collect();
    names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let at: Vec<usize> = (names.iter())
        .map(|name| text.find(&format!("\n    \"{name}\": [")).unwrap())
        .collect();
    assert!(at.is_sorted(), "{names:?} stand at {at:?}");
    for name in [
        "progress",
        "service-waits",
        "made-up-bytes",
        "made-up-later",
    ] {
        let stored = store.scan(name, "", usize::MAX).unwrap();
        let records = collections[name].as_array().unwrap();
        assert_eq!(records.len(), stored.len(), "the records of {name}");
        for (given, stored) in records.iter().zip(&stored) {
            assert_eq!(given["key"], stored.key.as_str());
            gives(&text, given, &stored.value);
        }
    }
    assert!(collections["service-waits"][0]["text"] == "radio 1796753454");
    assert!(collections["made-up-bytes"][0]["bytes"] == "00ff80");

    // The node's identifier, which the node made at its first start, is there: it names the node and grants nothing,
    // and an import needs it.
    let identifier =
        (store.get(node::NODE, node::IDENTIFIER).unwrap()).expect("the node keeps its identifier");
    let given = (collections[node::NODE].as_array().unwrap().iter())
        .find(|record| record["key"] == node::IDENTIFIER)
        .expect("the export gives the node's identifier");
    gives(&text, given, &identifier);
    assert!(
        given["json"].as_str().unwrap().starts_with("nod_"),
        "{given}"
    );

    // Every journal with its last position and its entries.
    let journals = whole["journals"].as_object().unwrap();
    assert_eq!(journals["blocked"]["last"], 3);
    let blocked = journals["blocked"]["entries"].as_array().unwrap();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0]["position"], 3);
    gives(&text, &blocked[0], br#"{"at":3}"#);
    let made_up = journals["made-up-later"]["entries"].as_array().unwrap();
    assert_eq!(made_up.len(), 1);
    gives(&text, &made_up[0], br#"{"made-up":1}"#);
    // The rule log's entries with every address cut, and every other part as it is stored; one that is not JSON is
    // left out.
    let rules = journals[rule_log::JOURNAL]["entries"].as_array().unwrap();
    let [.., written, other, left_out] = &rules[..] else {
        panic!("{rules:?}");
    };
    assert_eq!(
        other["json"],
        serde_json::from_str::<Value>(&other_version.replace(&address, &log::text(&address)))
            .unwrap()
    );
    assert!(
        left_out.get("json").is_none() && left_out.get("text").is_none(),
        "{left_out}"
    );
    assert!(
        left_out["left-out"].as_str().unwrap().contains("not JSON"),
        "{left_out}"
    );
    let logged: rule_log::Entry = serde_json::from_value(written["json"].clone()).unwrap();
    let rule_log::What::RequestDone {
        outcome: jukelet_core::RequestOutcome::Failed { reason },
        ..
    } = logged.what
    else {
        panic!("{logged:?}");
    };
    assert!(
        reason.contains("lamp.example") && reason.ends_with("refused"),
        "{reason}"
    );

    // An export never replaces a file, and needs a state database.
    let again = export(&state, &to);
    assert_eq!(again.status.code(), Some(1), "{}", said(&again));
    assert!(
        said(&again).contains("is there already"),
        "{}",
        said(&again)
    );
    let none = export(&folder.join("empty"), &folder.join("none.json"));
    assert_eq!(none.status.code(), Some(1), "{}", said(&none));
    assert!(
        said(&none).contains("there is no state database"),
        "{}",
        said(&none)
    );
    assert!(!folder.join("none.json").exists());
}

/// A database of a schema this program does not know is not exported, and nothing is written.
#[test]
fn an_export_of_a_database_of_a_newer_schema_is_refused() {
    let folder = folder("newer");
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    drop(SqliteStore::open(state.join("state.db")).unwrap());
    let connection = rusqlite::Connection::open(state.join("state.db")).unwrap();
    connection
        .execute_batch("PRAGMA user_version = 99")
        .unwrap();
    drop(connection);
    let to = folder.join("state.json");
    let refused = export(&state, &to);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains("written by a newer version"),
        "{}",
        said(&refused)
    );
    assert!(!to.exists() && !folder.join("state.json.partial").exists());
}

/// How many records fill the database between the two that a batch changes together.
const FILLER: u64 = 20_000;

/// The batch of round `round`: the round goes into the record that comes first and into the one that comes last, some
/// records between change, and one entry is appended. A read of one moment has both records of one round and an entry
/// for each round up to it.
fn round(round: u64) -> Vec<Write> {
    let value = round.to_string().into_bytes();
    let mut batch = vec![put("a-first", "round", &value)];
    for key in 0..20 {
        let key = format!("{:06}", (round * 20 + key) % FILLER);
        batch.push(put("m-between", &key, &[round as u8; 200]));
    }
    batch.push(append("rounds", &value));
    batch.push(put("z-last", "round", &value));
    batch
}

/// The round an export holds, after checking that it is of one moment.
fn round_of(whole: &Value) -> u64 {
    let number = |collection: &str| -> u64 {
        let record = &whole["collections"][collection][0];
        assert_eq!(record["key"], "round");
        record["json"].as_u64().unwrap()
    };
    let (first, last) = (number("a-first"), number("z-last"));
    assert_eq!(first, last, "both records of a round are in the export");
    let rounds = &whole["journals"]["rounds"];
    assert_eq!(rounds["last"], first, "the journal is of the same moment");
    assert_eq!(rounds["entries"].as_array().unwrap().len() as u64, first);
    assert_eq!(
        whole["collections"]["m-between"].as_array().unwrap().len() as u64,
        FILLER
    );
    first
}

/// The export reads in one transaction: checked here through the program, with the SQLite it is built with, while another
/// connection commits batch after batch. That the reading holds its moment while batches are committed is checked
/// apart, in the host's tests of the snapshot.
#[test]
fn an_export_taken_while_the_state_is_written_is_of_one_moment() {
    let folder = folder("while-written");
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let database = state.join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    let filler = (0..FILLER)
        .map(|key| put("m-between", &format!("{key:06}"), &[0; 200]))
        .collect();
    store.apply(filler).unwrap();
    store.apply(round(1)).unwrap();

    let committed = Arc::new(AtomicU64::new(1));
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (committed, stop) = (committed.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut next = 2;
            while !stop.load(Ordering::Relaxed) {
                store.apply(round(next)).unwrap();
                committed.store(next, Ordering::Release);
                next += 1;
            }
        })
    };

    let mut held = Vec::new();
    for export_number in 0..3 {
        let to = folder.join(format!("state-{export_number}.json"));
        let before = committed.load(Ordering::Acquire);
        let exported = export(&state, &to);
        assert!(exported.status.success(), "{}", said(&exported));
        let after = committed.load(Ordering::Acquire);
        let whole: Value = serde_json::from_slice(&std::fs::read(&to).unwrap()).unwrap();
        let round = round_of(&whole);
        assert!(
            before <= round && round <= after + 1,
            "{before} <= {round} <= {after} + 1"
        );
        held.push((before, round, after));
    }
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    eprintln!("committed before, held by the export, committed after: {held:?}");
}

/// The value of the marker of this test in the snapshot `snapshot`.
fn marked(snapshot: &Snapshot) -> Vec<u8> {
    let mut marker = Vec::new();
    snapshot
        .records::<StoreError>(|collection, _, value| {
            if collection == "made-up-marker" {
                marker = value.to_vec();
            }
            Ok(())
        })
        .unwrap();
    marker
}

/// An export does not keep a restore from starting. A restore that starts while an export reads waits for it only
/// when the export reads commits from the write-ahead log, and then stops with nothing changed; otherwise it puts the
/// database back, and the export goes on giving the database as it was when it began.
#[test]
fn a_restore_while_an_export_reads_waits_for_it_or_leaves_it_its_moment() {
    let folder = folder("restore");
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let database = state.join("state.db");
    let copy = folder.join("copy.db");
    let mark = |path: &Path, value: &[u8]| {
        SqliteStore::open(path)
            .unwrap()
            .apply(vec![put("made-up-marker", "marker", value)])
            .unwrap();
    };
    mark(&copy, b"put back");
    let restore = || {
        jukeletd(
            &[
                "restore".as_ref(),
                "--state".as_ref(),
                state.as_os_str(),
                "--from".as_ref(),
                copy.as_os_str(),
            ],
            "",
        )
    };

    // The store closed, its log emptied into the database: an export that begins now reads the database file alone.
    mark(&database, b"before");
    let snapshot = Snapshot::open(&database).unwrap();
    let restored = restore();
    assert!(restored.status.success(), "{}", said(&restored));
    assert_eq!(marked(&snapshot), b"before");
    drop(snapshot);
    assert_eq!(marked(&Snapshot::open(&database).unwrap()), b"put back");

    // A store that stays open keeps its commits in the log, and an export that begins then reads them from it.
    let mut store = SqliteStore::open(&database).unwrap();
    store
        .apply(vec![put("made-up-marker", "marker", b"logged")])
        .unwrap();
    let snapshot = Snapshot::open(&database).unwrap();
    assert_eq!(marked(&snapshot), b"logged");
    let refused = restore();
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains("nothing was changed"),
        "{}",
        said(&refused)
    );
    drop(snapshot);
    assert_eq!(
        store.get("made-up-marker", "marker").unwrap().unwrap(),
        b"logged"
    );
    drop(store);
    assert_eq!(marked(&Snapshot::open(&database).unwrap()), b"logged");
}
