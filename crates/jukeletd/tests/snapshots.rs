//! The automatic snapshots of a running node's state (ADR 0006): one when there is none, a replacement of those taken
//! before a deletion that owes one (NF-PRIV-1), and a damaged state database replaced at the start.

use jukelet_core::storage::{Store, Write};
use jukelet_host::storage::{self, SqliteStore};
use serde_json::Value;
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// A fresh folder of this test, with the configuration in `home.yaml` and an empty state folder `state`.
fn folder(name: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("snapshots")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("state")).unwrap();
    std::fs::write(folder.join("home.yaml"), CONFIGURATION).unwrap();
    (folder.join("home.yaml"), folder.join("state"))
}

/// The running program; it is killed when the test ends, also when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `jukeletd run` with the configuration `file` and the state folder `state`, and waits until it serves and has
/// said in its log that no one is set up yet, which it says once it looked at its state. Returns the program, the
/// address it serves at, and what it said in its log until then.
fn start(file: &Path, state: &Path) -> (Running, String, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0", "--state"])
        .arg(state)
        .arg(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut output = BufReader::new(program.stdout.take().unwrap());
    // The log is read on a thread of its own as it is written, so that the program never waits for it.
    let log = BufReader::new(program.stderr.take().unwrap());
    let said = Arc::new(Mutex::new(String::new()));
    let saying = said.clone();
    std::thread::spawn(move || {
        for line in log.lines().map_while(Result::ok) {
            let mut said = saying.lock().unwrap();
            said.push_str(&line);
            said.push('\n');
        }
    });
    let program = Running(program);
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let address = (line.trim().strip_prefix("Jukelet is running at http://"))
        .unwrap_or_else(|| panic!("{line:?}"))
        .to_owned();
    let set_up = || said.lock().unwrap().contains("No one is set up yet.");
    assert!(within(20, set_up), "{}", said.lock().unwrap());
    let said = said.lock().unwrap().clone();
    (program, address, said)
}

/// The answer of the running node at `address` to `node.overview`.
fn overview(address: &str) -> Value {
    query(address, "node.overview")
}

/// The answer of the running node at `address` to the query `name` without its fields.
fn query(address: &str, name: &str) -> Value {
    let asked = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["query", name, "--node", address])
        .output()
        .expect("the program runs");
    assert!(asked.status.success(), "{asked:?}");
    serde_json::from_slice(&asked.stdout).unwrap()
}

/// The snapshots in the state folder `state`, by name: not a snapshot still being written, nor what SQLite leaves
/// beside one that was read.
fn snapshots(state: &Path) -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(state.join("backups")) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("state-") && name.ends_with(".db"))
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    names
}

/// Waits up to `seconds` for `done`, and says whether it came.
fn within(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let waited = Instant::now();
    while !done() {
        if waited.elapsed() > Duration::from_secs(seconds) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

fn marker(value: &[u8]) -> Write {
    Write::Put {
        collection: "made-up".into(),
        key: "marker".into(),
        value: value.into(),
    }
}

/// The marker of these tests in the state database at `path`.
fn marked(path: &Path) -> Option<Vec<u8>> {
    SqliteStore::open(path)
        .unwrap()
        .get("made-up", "marker")
        .unwrap()
}

/// A node takes a snapshot when there is none, and a deletion that owes a replacement has the snapshots taken before it
/// replaced with one taken after it.
#[test]
fn a_running_node_takes_a_snapshot_and_replaces_those_a_deletion_owes() {
    let (file, state) = folder("taken");
    let (_node, _, _) = start(&file, &state);
    assert!(
        within(20, || snapshots(&state).len() == 1),
        "{:?}",
        snapshots(&state)
    );
    let first = state.join("backups").join(&snapshots(&state)[0]);
    storage::check(&first).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&first).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Snapshots of earlier days, as a node that ran then took them, with lower numbers.
    for name in [
        "state-2026-11-01T03-00-00Z.db",
        "state-000000-2026-11-02T03-00-00Z.db",
    ] {
        std::fs::copy(&first, state.join("backups").join(name)).unwrap();
    }
    assert_eq!(snapshots(&state).len(), 3);

    // A deletion beside the node, which owes a replacement in its batch.
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    store
        .apply(vec![
            marker(b"after the deletion"),
            Write::Put {
                collection: storage::SNAPSHOTS_OWED.into(),
                key: "made-up-deletion".into(),
                value: Vec::new(),
            },
        ])
        .unwrap();
    assert!(
        within(30, || store
            .scan(storage::SNAPSHOTS_OWED, "", 10)
            .unwrap()
            .is_empty()),
        "the replacement is made and the record deleted"
    );
    let left = snapshots(&state);
    assert_eq!(left.len(), 1, "{left:?}");
    let new = state.join("backups").join(&left[0]);
    assert_ne!(new, first);
    assert_eq!(marked(&new).as_deref(), Some(&b"after the deletion"[..]));
}

/// A snapshot that a running node cannot take is said in `node.overview`, besides the log: why, and since when.
#[test]
fn a_snapshot_a_running_node_cannot_take_is_said_in_its_overview() {
    let (file, state) = folder("failed");
    // A file where the folder of the snapshots would be.
    std::fs::write(state.join("backups"), "in the way").unwrap();
    let (_node, address, _) = start(&file, &state);
    let failed = || overview(&address)["snapshots-failed"].clone();
    assert!(within(20, || failed().is_array()), "{}", overview(&address));
    let failed = failed();
    assert_eq!(failed[0]["kind"], "daily", "{failed}");
    let reason = failed[0]["reason"].as_str().unwrap();
    assert!(reason.contains("backups"), "{reason}");
    assert!(
        failed[0]["since"]
            .as_str()
            .is_some_and(|since| since.ends_with('Z'))
    );
}

/// A state database of many pages with the marker `value`, closed, and the size of its pages.
fn with_pages(path: &Path, value: &[u8]) -> u64 {
    let mut store = SqliteStore::open(path).unwrap();
    store
        .apply(
            (0..400)
                .map(|number| Write::Put {
                    collection: "made-up-pages".into(),
                    key: format!("{number:04}"),
                    value: vec![b'x'; 900],
                })
                .chain([marker(value)])
                .collect(),
        )
        .unwrap();
    drop(store);
    let size: i64 = rusqlite::Connection::open(path)
        .unwrap()
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .unwrap();
    size.try_into().unwrap()
}

/// Writes over a page in the middle of the database at `path`, whose pages are of `size` bytes.
fn damage(path: &Path, size: u64) {
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(20 * size)).unwrap();
    file.write_all(&vec![0x5a; size as usize]).unwrap();
    file.sync_all().unwrap();
}

/// A state database that the check at the start finds damaged is kept aside and replaced with the newest snapshot that
/// passes the check, which the log and `node.overview` say. A newer snapshot that does not pass is passed over and left.
#[test]
fn a_damaged_state_database_is_replaced_with_the_newest_snapshot_that_passes() {
    let (file, state) = folder("damaged");
    let backups = state.join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let older = backups.join("state-000001-2026-12-01T03-00-00Z.db");
    with_pages(&older, b"the older snapshot");
    // The newest snapshot is damaged too, and named after an earlier moment, as by a clock that went back.
    let newest = backups.join("state-000002-2026-11-30T03-00-00Z.db");
    let size = with_pages(&newest, b"the newest snapshot");
    damage(&newest, size);
    let database = state.join("state.db");
    let size = with_pages(&database, b"the damaged state");
    damage(&database, size);

    let (_node, address, said) = start(&file, &state);
    assert!(said.contains("is damaged"), "{said}");
    assert!(said.contains("is passed over"), "{said}");
    assert!(
        said.contains("state-000001-2026-12-01T03-00-00Z.db"),
        "{said}"
    );
    let replaced = &overview(&address)["state-replaced"];
    assert_eq!(replaced["snapshot"], "state-000001-2026-12-01T03-00-00Z.db");
    assert!(
        !replaced["damage"].as_str().unwrap().is_empty(),
        "{replaced}"
    );
    let kept = state.join(replaced["kept-as"].as_str().unwrap());
    assert!(
        replaced["kept-as"]
            .as_str()
            .unwrap()
            .starts_with("state-damaged-000003-"),
        "{replaced}"
    );
    assert!(storage::damage(&kept).unwrap().is_some());
    assert_eq!(
        marked(&database).as_deref(),
        Some(&b"the older snapshot"[..])
    );
    // The damaged snapshot is left for the count of those kept, and the node takes a snapshot at once of what it
    // started from, numbered past the damaged database it kept.
    assert!(newest.exists() && older.exists());
    assert!(
        within(20, || snapshots(&state).len() == 3),
        "{:?}",
        snapshots(&state)
    );
    assert!(snapshots(&state)[2].starts_with("state-000004-"));

    // The node says so until someone deletes what says it, also after it starts again.
    let said_before = replaced.clone();
    drop(_node);
    let (node, address, said) = start(&file, &state);
    assert!(!said.contains("is damaged"), "{said}");
    assert_eq!(overview(&address)["state-replaced"], said_before);
    drop(node);
    std::fs::remove_file(state.join("state-replaced.json")).unwrap();
    let (_node, address, _) = start(&file, &state);
    assert!(overview(&address).get("state-replaced").is_none());
}

/// A damaged state database with no snapshot that passes the check is kept aside, and the node starts from a new state.
#[test]
fn a_damaged_state_database_without_a_snapshot_is_kept_and_a_new_state_begins() {
    let (file, state) = folder("no-snapshot");
    let database = state.join("state.db");
    let size = with_pages(&database, b"the damaged state");
    damage(&database, size);

    let (_node, address, said) = start(&file, &state);
    assert!(said.contains("starts from a new state"), "{said}");
    let replaced = &overview(&address)["state-replaced"];
    assert!(replaced.get("snapshot").is_none(), "{replaced}");
    let kept = state.join(replaced["kept-as"].as_str().unwrap());
    assert!(storage::damage(&kept).unwrap().is_some());
    assert_eq!(marked(&database), None);

    // Cleared through the API, the node no longer says it, and only the file that said it is gone: the damaged
    // database stays where it was kept, and the audit trail says who cleared it.
    assert_eq!(command(&address, "node.clear-state-replaced", "{}"), 200);
    assert!(!state.join("state-replaced.json").exists());
    assert!(overview(&address).get("state-replaced").is_none());
    assert!(storage::damage(&kept).unwrap().is_some());
    let trail = query(&address, "audit.log");
    let entries = trail["entries"].as_array().unwrap();
    assert!(
        (entries.iter()).any(|entry| entry["what"]["kind"] == "state-replaced-cleared"),
        "{trail}"
    );
    // Asked again, there is nothing to clear, and that is no error.
    assert_eq!(command(&address, "node.clear-state-replaced", "{}"), 200);
}

/// Sends the command `name` with the JSON `body` to the running node at `address`, as whoever uses its machine, and
/// returns the status of the answer.
fn command(address: &str, name: &str, body: &str) -> u16 {
    use std::io::Read as _;
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /api/v1/commands/{name} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    (answer
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok()))
    .unwrap_or_else(|| panic!("{answer}"))
}

/// A node killed while its log holds what it wrote starts again from that state: the check at the start reads the log as
/// SQLite does, and finds nothing damaged.
#[test]
fn a_killed_node_starts_again_from_its_state() {
    let (file, state) = folder("killed");
    let (node, _, _) = start(&file, &state);
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    store.apply(vec![marker(b"before the kill")]).unwrap();
    // Its connection stays open, as the node's does, so that neither empties the log as it closes.
    std::mem::forget(store);
    drop(node);
    assert!(state.join("state.db-wal").exists());

    let (_node, address, said) = start(&file, &state);
    assert!(!said.contains("damaged"), "{said}");
    assert!(overview(&address).get("state-replaced").is_none());
    assert_eq!(
        marked(&state.join("state.db")).as_deref(),
        Some(&b"before the kill"[..])
    );
}

/// A node that starts from a whole state database says nothing of a replacement.
#[test]
fn a_whole_state_database_is_not_replaced() {
    let (file, state) = folder("whole");
    with_pages(&state.join("state.db"), b"whole");
    let (_node, address, said) = start(&file, &state);
    assert!(!said.contains("damaged"), "{said}");
    assert!(overview(&address).get("state-replaced").is_none());
    assert_eq!(
        marked(&state.join("state.db")).as_deref(),
        Some(&b"whole"[..])
    );
}
