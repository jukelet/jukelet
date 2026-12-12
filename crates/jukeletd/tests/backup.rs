//! `jukeletd backup` and `jukeletd restore` (F-CFG-7, F-CFG-10, ADR 0006, ADR 0028): a copy of the state database
//! taken while another connection writes it is whole and of one moment; the identity data are copied apart from it,
//! readable by their owner only; a restore is refused while a node runs on the folder, and puts both back once none
//! does, also after the node was killed.

use jukelet_core::storage::{Store, Write};
use jukelet_host::identity::Identity;
use jukelet_host::storage::SqliteStore;
use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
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

/// A made-up secret, planted in the identity data so that a test can look for it where it must not be.
const PLANTED: &str = "planted-made-up-secret-7f3a";

/// A fresh folder of this test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("backup")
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
    serving(file, state).0
}

/// [`start`], with the address the node serves at.
fn serving(file: &Path, state: &Path) -> (Running, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0", "--state"])
        .arg(state)
        .arg(file)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    let program = Running(program);
    output.read_line(&mut line).unwrap();
    let address = (line.trim().strip_prefix("Jukelet is running at http://"))
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    (program, address)
}

fn put(collection: &str, key: &str, value: &[u8]) -> Write {
    Write::Put {
        collection: collection.into(),
        key: key.into(),
        value: value.into(),
    }
}

/// How many records fill the database between the two that a batch changes together, so that copying it takes long
/// enough for batches to be written meanwhile.
const FILLER: u64 = 20_000;

/// The batch of round `round`: the round goes into the record that comes first in the database and into the one that
/// comes last, and some records between change and one entry is appended. A copy of one moment has both records of one
/// round, and an entry for each round up to it; a copy of the file as it changes would have them of different rounds.
fn round(round: u64) -> Vec<Write> {
    let value = round.to_string().into_bytes();
    let mut batch = vec![put("a-first", "round", &value)];
    for key in 0..20 {
        let key = format!("{:06}", (round * 20 + key) % FILLER);
        batch.push(put("m-between", &key, &[round as u8; 200]));
    }
    batch.push(Write::Append {
        journal: "rounds".into(),
        entry: value.clone(),
    });
    batch.push(put("z-last", "round", &value));
    batch
}

/// The round a copy holds, after checking that it is whole and of one moment.
fn round_of(copy: &Path) -> u64 {
    let connection =
        rusqlite::Connection::open_with_flags(copy, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let checked: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(checked, "ok", "the copy {} is whole", copy.display());
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1, "the copy keeps the schema's version");
    drop(connection);
    let store = SqliteStore::open(copy).unwrap();
    let number = |collection: &str| -> u64 {
        let value = store.get(collection, "round").unwrap().unwrap();
        String::from_utf8(value).unwrap().parse().unwrap()
    };
    let (first, last) = (number("a-first"), number("z-last"));
    assert_eq!(
        first,
        last,
        "both records of a round are in {}",
        copy.display()
    );
    let entries = store.read("rounds", 0, usize::MAX).unwrap();
    assert_eq!(entries.len() as u64, first, "an entry for each round");
    assert_eq!(entries.last().map(|entry| entry.position), Some(first));
    first
}

/// The copy is SQLite's `VACUUM INTO`, which reads in one transaction: checked here with the SQLite this program is
/// built with, while another connection commits batch after batch.
#[test]
fn a_copy_of_the_state_taken_while_it_is_written_is_whole_and_of_one_moment() {
    let folder = folder("while-written");
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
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

    let mut overlapped = 0;
    let mut rounds = Vec::new();
    for copy in 0..8 {
        let to = folder.join(format!("copy-{copy}.db"));
        let before = committed.load(Ordering::Acquire);
        if copy % 2 == 0 {
            let backup = jukeletd(
                &[
                    "backup".as_ref(),
                    "--state".as_ref(),
                    state.as_os_str(),
                    "--to".as_ref(),
                    to.as_os_str(),
                ],
                "",
            );
            assert!(backup.status.success(), "{}", said(&backup));
            assert!(!folder.join(format!("copy-{copy}.db.partial")).exists());
        } else {
            // The copy alone, without the start of a program around it: batches committed meanwhile were committed
            // while SQLite read the database.
            jukelet_host::storage::copy(&state.join("state.db"), &to).unwrap();
        }
        let after = committed.load(Ordering::Acquire);
        let held = round_of(&to);
        // The round the writer committed last may not be counted yet when the copy began.
        assert!(
            before <= held && held <= after + 1,
            "{before} <= {held} <= {after} + 1"
        );
        if copy % 2 == 1 && after >= before + 2 {
            overlapped += 1;
        }
        rounds.push((before, held, after));
    }
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    eprintln!("committed before, held by the copy, committed after: {rounds:?}");
    assert!(
        overlapped >= 1,
        "batches were committed while SQLite copied the database"
    );
}

/// The identity data go into a file of their own, readable by its owner only; a backup never replaces a file.
#[test]
fn the_identity_data_are_copied_apart_readable_by_their_owner_only() {
    let folder = folder("identity");
    let state = folder.join("state");
    let secret = jukeletd(
        &[
            "secret".as_ref(),
            "ha-token".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
        ],
        &format!("{PLANTED}\n"),
    );
    assert!(secret.status.success(), "{}", said(&secret));
    let copy = folder.join("identity-copy.json");
    let backup = |arguments: &[&std::ffi::OsStr]| {
        let mut line = vec!["backup".as_ref(), "--state".as_ref(), state.as_os_str()];
        line.extend_from_slice(arguments);
        jukeletd(&line, "")
    };

    let copied = backup(&["--identity".as_ref(), copy.as_os_str()]);
    assert!(copied.status.success(), "{}", said(&copied));
    assert!(said(&copied).contains("readable only by the user"));
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(state.join("identity.json")).unwrap()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // A file that is there is not replaced, and nothing is written when one of the two cannot be.
    let again = backup(&["--identity".as_ref(), copy.as_os_str()]);
    assert_eq!(again.status.code(), Some(1), "{}", said(&again));
    assert!(
        said(&again).contains("is there already"),
        "{}",
        said(&again)
    );
    let database = folder.join("state.copy.db");
    let without = backup(&[
        "--to".as_ref(),
        database.as_os_str(),
        "--identity".as_ref(),
        folder.join("other.json").as_os_str(),
    ]);
    assert_eq!(without.status.code(), Some(1));
    assert!(
        said(&without).contains("there is no state database"),
        "{}",
        said(&without)
    );
    assert!(!database.exists() && !folder.join("other.json").exists());

    let empty = folder.join("empty");
    let nothing = jukeletd(
        &[
            "backup".as_ref(),
            "--state".as_ref(),
            empty.as_os_str(),
            "--identity".as_ref(),
            folder.join("none.json").as_os_str(),
        ],
        "",
    );
    assert_eq!(nothing.status.code(), Some(1));
    assert!(
        said(&nothing).contains("no identity data"),
        "{}",
        said(&nothing)
    );

    let neither = backup(&[]);
    assert_eq!(neither.status.code(), Some(2));
    assert!(
        said(&neither).contains("backup needs --to <file>, --identity <file> or both"),
        "{}",
        said(&neither)
    );
    // Two names of one file, written otherwise, or one the other is first written to, are refused before anything is
    // written. The database is there now, so that only the names refuse.
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    (store.apply(vec![put("backup-test", "marker", b"there")])).unwrap();
    drop(store);
    let one = folder.join("one-file");
    let partial = folder.join("one-file.partial");
    let upper = folder.join("ONE-FILE");
    let through = folder.join("empty").join("..").join("one-file");
    std::fs::create_dir_all(folder.join("empty")).unwrap();
    // An accented letter as one character, and as a letter followed by its accent.
    let composed = folder.join("caf\u{e9}");
    let decomposed = folder.join("cafe\u{301}");
    for (database, identity) in [
        (&one, &one),
        (&one, &through),
        (&partial, &one),
        (&one, &partial),
        (&upper, &one),
        (&composed, &decomposed),
    ] {
        let both = backup(&[
            "--to".as_ref(),
            database.as_os_str(),
            "--identity".as_ref(),
            identity.as_os_str(),
        ]);
        assert_eq!(both.status.code(), Some(1), "{}", said(&both));
        assert!(said(&both).contains("into two files"), "{}", said(&both));
        assert!(!one.exists() && !partial.exists() && !upper.exists());
        assert!(!composed.exists() && !decomposed.exists());
    }

    // A file left where a copy is written first is not taken away.
    std::fs::write(&partial, "left by a backup that stopped").unwrap();
    let left = backup(&["--to".as_ref(), one.as_os_str()]);
    assert_eq!(left.status.code(), Some(1), "{}", said(&left));
    assert!(said(&left).contains("may have left it"), "{}", said(&left));
    assert_eq!(
        std::fs::read_to_string(&partial).unwrap(),
        "left by a backup that stopped"
    );
    assert!(!one.exists());
    std::fs::remove_file(&partial).unwrap();

    // When the identity data cannot be written after the state database was copied, the answer says that the database
    // was. Here the name of the identity data is as long as a file system takes one, so the name its copy is written
    // under first is too long for it: this holds for every user, the system's administrator too, while a folder that
    // may not be written to holds only for the others.
    #[cfg(unix)]
    {
        let long = folder.join("i".repeat(250));
        let half = backup(&[
            "--to".as_ref(),
            one.as_os_str(),
            "--identity".as_ref(),
            long.as_os_str(),
        ]);
        assert_eq!(half.status.code(), Some(1), "{}", said(&half));
        assert!(
            said(&half).contains("is copied to") && said(&half).contains(", but "),
            "{}",
            said(&half)
        );
        assert!(one.exists());
        assert!(!long.exists());
    }
}

/// What a store keeps under the marker of these tests.
fn marker(database: &Path) -> Option<Vec<u8>> {
    SqliteStore::open(database)
        .unwrap()
        .get("backup-test", "marker")
        .unwrap()
}

/// Waits up to ten seconds for a program to end by itself, and returns what it said.
fn ended(mut program: Child) -> Output {
    let waited = Instant::now();
    while program.try_wait().unwrap().is_none() {
        if waited.elapsed() > Duration::from_secs(10) {
            let _ = program.kill();
            panic!("the program did not end by itself");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    program.wait_with_output().unwrap()
}

/// A backup is taken while the node runs. While it runs, neither a second node nor a restore gets the state folder.
/// Once the node was killed, as a crash ends it, the restore puts back both copies, the state without what a log left
/// beside the database held, and a node starts on them.
#[test]
fn a_restore_is_refused_while_a_node_runs_and_puts_the_copies_back_after() {
    let folder = folder("restore");
    let state = folder.join("state");
    let file = folder.join("home.yaml");
    std::fs::write(&file, CONFIGURATION).unwrap();
    let secret = jukeletd(
        &[
            "secret".as_ref(),
            "ha-token".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
        ],
        &format!("{PLANTED}\n"),
    );
    assert!(secret.status.success(), "{}", said(&secret));
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    (store.apply(vec![put("backup-test", "marker", b"before")])).unwrap();
    drop(store);

    let node = start(&file, &state);
    let (copy, identity) = (
        folder.join("state-copy.db"),
        folder.join("identity-copy.json"),
    );
    let backup = jukeletd(
        &[
            "backup".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
            "--to".as_ref(),
            copy.as_os_str(),
            "--identity".as_ref(),
            identity.as_os_str(),
        ],
        "",
    );
    assert!(backup.status.success(), "{}", said(&backup));
    assert_eq!(marker(&copy).as_deref(), Some(&b"before"[..]));
    // The copy of the state holds nothing of the identity data (threat model, 4.9).
    let copied = std::fs::read(&copy).unwrap();
    assert!(
        !copied
            .windows(PLANTED.len())
            .any(|window| window == PLANTED.as_bytes())
    );

    let second = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0", "--state"])
        .arg(&state)
        .arg(&file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let second = ended(second);
    assert_eq!(second.status.code(), Some(1), "{}", said(&second));
    assert!(
        said(&second).contains("is held by another program"),
        "{}",
        said(&second)
    );

    let restore = |arguments: &[&std::ffi::OsStr]| {
        let mut line = vec!["restore".as_ref(), "--state".as_ref(), state.as_os_str()];
        line.extend_from_slice(arguments);
        jukeletd(&line, "")
    };
    let refused = restore(&["--from".as_ref(), copy.as_os_str()]);
    assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
    assert!(
        said(&refused).contains("stop the node first"),
        "{}",
        said(&refused)
    );

    // Killed, as a crash ends it: the system lets go of the lock.
    drop(node);
    // What changed after the backup: the state, in a log that is left beside the database, and the identity data, which
    // are left so that they cannot be read. No other connection opens the database before the restore, since the last
    // one to close would empty the log.
    {
        let connection = rusqlite::Connection::open(state.join("state.db")).unwrap();
        connection
            .set_db_config(
                rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
                true,
            )
            .unwrap();
        connection
            .execute(
                "UPDATE records SET value = ?1 WHERE collection = 'backup-test'",
                [&b"after"[..]],
            )
            .unwrap();
        let changed: Vec<u8> = connection
            .query_row(
                "SELECT value FROM records WHERE collection = 'backup-test'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(changed, b"after");
    }
    let log = std::fs::metadata(state.join("state.db-wal")).map_or(0, |log| log.len());
    assert!(log > 0, "a log is left beside the database");
    // Identity data that a node would refuse are replaced all the same.
    std::fs::write(state.join("identity.json"), "{ \"schema\": 1, \"pins\": ").unwrap();
    assert!(Identity::open(&state).is_err());

    let restored = restore(&[
        "--from".as_ref(),
        copy.as_os_str(),
        "--identity".as_ref(),
        identity.as_os_str(),
    ]);
    assert!(restored.status.success(), "{}", said(&restored));
    assert!(!state.join("state.db.restored").exists());
    assert_eq!(
        marker(&state.join("state.db")).as_deref(),
        Some(&b"before"[..])
    );
    assert_eq!(
        Identity::open(&state).unwrap().secret("ha-token"),
        Some(PLANTED)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(state.join("identity.json")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
    // The restore let go of the folder when it ended, and a node runs on what it put back.
    drop(start(&file, &state));
    assert_eq!(
        marker(&state.join("state.db")).as_deref(),
        Some(&b"before"[..])
    );
}

/// A copy is checked before anything is put back: a file that is not a state database, or that a newer Jukelet wrote,
/// or identity data that a node would refuse, leave the folder as it was, also the copy that was good.
#[test]
fn a_restore_refuses_a_copy_it_cannot_take_and_changes_nothing() {
    let folder = folder("refused");
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let mut store = SqliteStore::open(state.join("state.db")).unwrap();
    (store.apply(vec![put("backup-test", "marker", b"kept")])).unwrap();
    drop(store);
    let good = folder.join("good.db");
    let mut store = SqliteStore::open(&good).unwrap();
    (store.apply(vec![put("backup-test", "marker", b"good")])).unwrap();
    drop(store);

    let text = folder.join("text.db");
    std::fs::write(
        &text,
        "not a database, but a file that is long enough to be read",
    )
    .unwrap();
    let newer = folder.join("newer.db");
    let connection = rusqlite::Connection::open(&newer).unwrap();
    connection
        .execute_batch("CREATE TABLE records (key BLOB); PRAGMA user_version = 99;")
        .unwrap();
    drop(connection);
    let other = folder.join("other.db");
    let connection = rusqlite::Connection::open(&other).unwrap();
    connection
        .execute_batch("CREATE TABLE notes (text TEXT);")
        .unwrap();
    drop(connection);
    // An SQLite database of someone else's that says schema 1, and one whose schema is no version at all.
    let foreign = folder.join("foreign.db");
    let connection = rusqlite::Connection::open(&foreign).unwrap();
    connection
        .execute_batch("CREATE TABLE notes (text TEXT); PRAGMA user_version = 1;")
        .unwrap();
    drop(connection);
    let negative = folder.join("negative.db");
    let connection = rusqlite::Connection::open(&negative).unwrap();
    connection
        .execute_batch("CREATE TABLE records (key BLOB); PRAGMA user_version = -1;")
        .unwrap();
    drop(connection);
    let identity = folder.join("identity.json");
    std::fs::write(&identity, r#"{ "schema": 1, "pins": { "leo": "1234" } }"#).unwrap();

    for (arguments, expected) in [
        (
            vec!["--from".as_ref(), text.as_os_str()],
            "cannot be restored",
        ),
        (
            vec!["--from".as_ref(), newer.as_os_str()],
            "written by a newer version",
        ),
        (
            vec!["--from".as_ref(), other.as_os_str()],
            "it is not a state database",
        ),
        (
            vec!["--from".as_ref(), foreign.as_os_str()],
            "it is not a state database of schema 1: no such table: records",
        ),
        (
            vec!["--from".as_ref(), negative.as_os_str()],
            "its schema is -1",
        ),
        (
            vec!["--from".as_ref(), folder.join("none.db").as_os_str()],
            "cannot be restored",
        ),
        (
            vec![
                "--from".as_ref(),
                good.as_os_str(),
                "--identity".as_ref(),
                identity.as_os_str(),
            ],
            "is not a hash this program can check",
        ),
    ] {
        let mut line = vec!["restore".as_ref(), "--state".as_ref(), state.as_os_str()];
        line.extend(arguments);
        let refused = jukeletd(&line, "");
        assert_eq!(refused.status.code(), Some(1), "{}", said(&refused));
        assert!(said(&refused).contains(expected), "{}", said(&refused));
        assert_eq!(
            marker(&state.join("state.db")).as_deref(),
            Some(&b"kept"[..])
        );
        assert!(!state.join("identity.json").exists());
    }

    // When the identity data cannot be put back after the database was, the answer says that the database was.
    std::fs::create_dir(state.join("identity.json.lock")).unwrap();
    let whole = folder.join("whole.json");
    std::fs::write(&whole, r#"{ "schema": 1 }"#).unwrap();
    let half = jukeletd(
        &[
            "restore".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
            "--from".as_ref(),
            good.as_os_str(),
            "--identity".as_ref(),
            whole.as_os_str(),
        ],
        "",
    );
    assert_eq!(half.status.code(), Some(1), "{}", said(&half));
    let told = said(&half);
    assert!(
        told.contains("is now that of")
            && told.contains(". The identity data cannot be put back: "),
        "{told}"
    );
    assert_eq!(
        marker(&state.join("state.db")).as_deref(),
        Some(&b"good"[..])
    );
}

/// Asks the node at `address` the command `name` with `body`, and returns its answer, which must be a success.
fn command(address: &str, name: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).expect("the node accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "POST /api/v1/commands/{name} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 2"), "{answer}");
    answer
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or_default()
        .to_owned()
}

/// The household date, in UTC, `days` days before the present one, as `2026-12-03`, and a time in milliseconds on it.
fn day(days: i64) -> (String, i64) {
    let at = jiff::Timestamp::now().as_millisecond() - days * 24 * 60 * 60 * 1000;
    let date = jiff::Timestamp::from_millisecond(at)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    (date.to_string(), at)
}

/// The writes of `count` plays of `profile` on the household date `days` days before the present one, each a start and
/// an end, their sessions numbered from `first` on.
fn plays(profile: &str, days: i64, count: usize, first: usize) -> Vec<Write> {
    let (date, at) = day(days);
    (0..count)
        .flat_map(|play| {
            let session = format!("ses_{:0>26}", first + play);
            let at = at + play as i64 * 1_000;
            let started = serde_json::json!({
                "version": 1, "session": session, "at": at, "confidence": "trusted", "date": date,
                "entry": "started", "item": "itm_00000000000000000000000002", "title": "A made-up song",
                "owner": profile, "output": "browser", "station": "study", "origin": "device",
            });
            let ended = serde_json::json!({
                "version": 1, "session": session, "at": at + 500, "confidence": "trusted",
                "entry": "ended", "heard-ms": 500, "finished": true,
            });
            [started, ended].map(|entry| Write::Append {
                journal: format!("history/{profile}"),
                entry: serde_json::to_vec(&entry).unwrap(),
            })
        })
        .collect()
}

/// The copies that the tests of deletions put back, and the state the node ended with, made once for them all by a node
/// that ran on a made-up household: mia and sam each played two songs on each of the three days before the present one.
/// Once the node had folded their histories into totals, `before` was taken; then the plays of mia on the second day
/// before the present one were deleted, `between` was taken, the whole history of sam was deleted, and `after` was
/// taken, which is the state the node ended with.
struct Deletions {
    /// The state folder of the node, which was killed: one test alone puts a copy back into it.
    state: PathBuf,
    before: PathBuf,
    between: PathBuf,
    after: PathBuf,
    /// The day whose plays of mia were deleted.
    deleted_day: String,
}

/// The copies of [`Deletions`], made by the first test that asks.
fn deletions() -> &'static Deletions {
    static MADE: OnceLock<Deletions> = OnceLock::new();
    MADE.get_or_init(|| {
        let folder = folder("deletions");
        let state = folder.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let file = folder.join("home.yaml");
        let configuration = CONFIGURATION
            .replace(
                "schema: 1\n",
                "schema: 1\nhousehold: { history: true, timezone: UTC }\n",
            )
            .replace(
                "profiles:\n",
                "profiles:\n  mia:\n    name: Mia\n    home: tunes\n  sam:\n    name: Sam\n    home: tunes\n",
            );
        std::fs::write(&file, configuration).unwrap();
        let mut store = SqliteStore::open(state.join("state.db")).unwrap();
        let mut batch = Vec::new();
        for (number, profile) in ["mia", "sam"].into_iter().enumerate() {
            batch.push(put("history-profiles", profile, b""));
            for days in (1..=3).rev() {
                batch.extend(plays(profile, days, 2, number * 100 + days as usize * 10));
            }
        }
        store.apply(batch).unwrap();
        drop(store);

        let (node, address) = serving(&file, &state);
        // The node folds the histories into their totals as it starts, one history at a tick: the copies are taken
        // once it has folded both, so that each holds the totals of the plays it holds.
        let totals = || -> i64 {
            let connection = rusqlite::Connection::open_with_flags(
                state.join("state.db"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            connection
                .query_row(
                    "SELECT count(*) FROM records WHERE collection IN ('history-totals/mia', 'history-totals/sam')",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let started = Instant::now();
        while totals() < 6 {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the node folds the histories as it starts"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let back_up = |name: &str| {
            let to = folder.join(name);
            let taken = jukeletd(
                &[
                    "backup".as_ref(),
                    "--state".as_ref(),
                    state.as_os_str(),
                    "--to".as_ref(),
                    to.as_os_str(),
                ],
                "",
            );
            assert!(taken.status.success(), "{}", said(&taken));
            to
        };
        let before = back_up("before.db");
        let (deleted_day, _) = day(2);
        let deleted = command(
            &address,
            "history.delete",
            &format!(r#"{{"profile":"mia","from":"{deleted_day}","to":"{deleted_day}"}}"#),
        );
        assert_eq!(deleted, r#"{"days":1,"entries":4}"#);
        let between = back_up("between.db");
        let deleted = command(&address, "history.delete", r#"{"profile":"sam"}"#);
        assert_eq!(deleted, r#"{"days":3,"entries":12}"#);
        let after = back_up("after.db");
        drop(node);
        Deletions {
            state,
            before,
            between,
            after,
            deleted_day,
        }
    })
}

/// A state folder of one test whose state database is a copy of `database`, as a node left it.
fn state_of(name: &str, database: &Path) -> PathBuf {
    let state = folder(name).join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::copy(database, state.join("state.db")).unwrap();
    state
}

/// Puts the copy `from` back into the state folder `state`, which must succeed, and returns what the program said.
fn restored(state: &Path, from: &Path) -> String {
    let restore = jukeletd(
        &[
            "restore".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
            "--from".as_ref(),
            from.as_os_str(),
        ],
        "",
    );
    assert!(restore.status.success(), "{}", said(&restore));
    said(&restore)
}

/// The household dates of the plays that the history of `profile` in the state database at `database` holds, one for
/// each start, in order.
fn played(database: &Path, profile: &str) -> Vec<String> {
    let store = SqliteStore::open(database).unwrap();
    (store.read(&format!("history/{profile}"), 0, 1_000).unwrap())
        .into_iter()
        .filter_map(|entry| {
            let entry: serde_json::Value = serde_json::from_slice(&entry.entry).unwrap();
            Some(entry["date"].as_str()?.to_owned())
        })
        .collect()
}

/// The entries `history-deleted` of the audit trail of the state database at `database`, in their order.
fn deletions_audited(database: &Path) -> Vec<serde_json::Value> {
    let store = SqliteStore::open(database).unwrap();
    (store.read("audit", 0, 1_000).unwrap())
        .into_iter()
        .map(|entry| serde_json::from_slice::<serde_json::Value>(&entry.entry).unwrap())
        .filter(|entry| entry["what"]["kind"] == "history-deleted")
        .collect()
}

/// Notes in the audit trail of the state database at `database` that this machine deleted the history of `profile`
/// in the period from `from` to `to`, at the present moment, and nothing more.
fn note_deletion(database: &Path, profile: &str, from: Option<&str>, to: Option<&str>) -> u64 {
    let mut store = SqliteStore::open(database).unwrap();
    jukelet_host::audit::write_local(
        &mut store,
        jukelet_api::audit::Audited::HistoryDeleted {
            profile: profile.parse().unwrap(),
            from: from.map(str::to_owned),
            to: to.map(str::to_owned),
        },
    )
    .unwrap()
}

/// A copy of [`Deletions::after`] in the folder `folder`, with two plays of sam recorded today, after his whole history
/// was deleted.
fn after_and_two_plays(folder: &Path) -> PathBuf {
    let newer = folder.join("newer.db");
    std::fs::copy(&deletions().after, &newer).unwrap();
    let mut store = SqliteStore::open(&newer).unwrap();
    let mut batch = plays("sam", 0, 2, 900);
    batch.push(put("history-profiles", "sam", b""));
    store.apply(batch).unwrap();
    newer
}

/// A copy taken before a history was deleted is put back with the deletion made again in it (F-STAT-5, NF-PRIV-1): of a
/// day and of a whole history, with the totals and the day index of their days (ADR 0017), each with its entry of the
/// audit trail as it was, with the moment of the deletion and who asked, and with the records that have the node wipe
/// the database and replace its snapshots. Put back once more, the copy has the deletions made again in turn, as the
/// restore before put their entries into the trail.
#[test]
fn a_restore_makes_again_the_deletions_made_after_the_copy() {
    let made = deletions();
    let state = &made.state;
    let database = state.join("state.db");
    let three_days = |left_out: Option<&str>| -> Vec<String> {
        (1..=3)
            .rev()
            .map(|days| day(days).0)
            .filter(|date| Some(date.as_str()) != left_out)
            .flat_map(|date| [date.clone(), date])
            .collect()
    };
    assert_eq!(played(&made.before, "mia"), three_days(None));
    assert_eq!(played(&made.before, "sam"), three_days(None));
    assert!(deletions_audited(&made.before).is_empty());
    let entries = deletions_audited(&made.after);
    assert_eq!(entries.len(), 2);
    let mia = format!(
        "The history of mia from {0} to {0}, deleted after the copy was taken, is deleted again: 4 entries, and the \
         totals of 1 day.",
        made.deleted_day
    );
    let sam = "The whole history of sam, deleted after the copy was taken, is deleted again: 12 entries, and the \
               totals of 3 days.";

    for round in ["first", "second"] {
        let told = restored(state, &made.before);
        assert!(told.contains(&mia), "{round}: {told}");
        assert!(told.contains(sam), "{round}: {told}");
        assert!(
            told.contains("The node wipes what was deleted"),
            "{round}: {told}"
        );
        assert_eq!(
            played(&database, "mia"),
            three_days(Some(&made.deleted_day)),
            "{round}"
        );
        assert!(played(&database, "sam").is_empty(), "{round}");
        let store = SqliteStore::open(&database).unwrap();
        assert!(store.get("history-profiles", "mia").unwrap().is_some());
        assert!(store.get("history-profiles", "sam").unwrap().is_none());
        // The totals of the days deleted go with their plays, and so do their records in the day index; the whole
        // history of sam goes with the record of its fold.
        let keys = |collection: &str| -> Vec<String> {
            (store.scan(collection, "", 100).unwrap())
                .into_iter()
                .map(|record| record.key)
                .collect()
        };
        let days_left: Vec<String> = three_days(Some(&made.deleted_day))
            .into_iter()
            .step_by(2)
            .collect();
        assert_eq!(keys("history-totals/mia"), days_left, "{round}");
        assert_eq!(keys("history-days/mia"), days_left, "{round}");
        assert!(keys("history-totals/sam").is_empty(), "{round}");
        assert!(keys("history-days/sam").is_empty(), "{round}");
        assert!(store.get("history-folded", "sam").unwrap().is_none());
        assert!(store.get("purge-owed", "history").unwrap().is_some());
        assert!(!store.scan("snapshots-owed", "", 10).unwrap().is_empty());
        drop(store);
        assert_eq!(
            deletions_audited(&database),
            entries,
            "{round}: the copy's trail holds the entries of the deletions made again as they were, and nothing more"
        );
    }
}

/// A deletion made before the copy was taken is not made again: the copy holds it, with its entry in the audit trail.
#[test]
fn a_restore_does_not_make_again_a_deletion_the_copy_holds() {
    let made = deletions();
    let state = state_of("deletions-between", &made.after);
    let database = state.join("state.db");
    assert_eq!(
        deletions_audited(&made.between).len(),
        1,
        "the copy notes the deletion of mia's day"
    );

    let told = restored(&state, &made.between);
    assert!(
        told.contains(
            "The whole history of sam, deleted after the copy was taken, is deleted again: 12 entries, and the \
             totals of 3 days."
        ),
        "{told}"
    );
    assert!(!told.contains("history of mia"), "{told}");
    assert_eq!(played(&database, "mia"), played(&made.between, "mia"));
    assert!(played(&database, "sam").is_empty());
    assert_eq!(deletions_audited(&database), deletions_audited(&made.after));
}

/// A copy put back after an older one was keeps the plays recorded after a deletion that the restore of the older one
/// made again: the newer copy's trail holds the entry of the deletion, which that restore put into the older copy as
/// it was, whatever its position there.
#[test]
fn a_newer_copy_put_back_after_an_older_one_keeps_the_plays_after_a_deletion() {
    let made = deletions();
    let copies = folder("deletions-newer-copy");
    let newer = after_and_two_plays(&copies);
    let state = state_of("deletions-older-then-newer", &newer);
    let database = state.join("state.db");
    // The older copy's trail has more entries than it had when the deletions were made, so that the restore puts their
    // entries at other positions than those they have in the newer copy.
    let older = copies.join("older.db");
    std::fs::copy(&made.before, &older).unwrap();
    let mut store = SqliteStore::open(&older).unwrap();
    for _ in 0..3 {
        jukelet_host::audit::write_local(&mut store, jukelet_api::audit::Audited::SetupCodeMade)
            .unwrap();
    }
    drop(store);

    let told = restored(&state, &older);
    assert!(
        told.contains(
            "The whole history of sam, deleted after the copy was taken, is deleted again: 12 entries, and the \
             totals of 3 days."
        ),
        "{told}"
    );
    assert!(played(&database, "sam").is_empty());
    let positions = |database: &Path| -> Vec<u64> {
        let store = SqliteStore::open(database).unwrap();
        (store.read("audit", 0, 1_000).unwrap())
            .into_iter()
            .filter(|entry| {
                let entry: serde_json::Value = serde_json::from_slice(&entry.entry).unwrap();
                entry["what"]["kind"] == "history-deleted"
            })
            .map(|entry| entry.position)
            .collect()
    };
    assert_eq!(deletions_audited(&database), deletions_audited(&newer));
    assert!(
        positions(&database)
            .iter()
            .all(|position| !positions(&newer).contains(position)),
        "{:?} {:?}",
        positions(&database),
        positions(&newer)
    );

    let told = restored(&state, &newer);
    assert!(
        told.contains("No history was deleted after the copy was taken"),
        "{told}"
    );
    assert!(!told.contains("deleted again"), "{told}");
    let today = day(0).0;
    assert_eq!(played(&database, "sam"), [today.clone(), today]);
    assert_eq!(played(&database, "mia"), played(&made.after, "mia"));
}

/// A history deleted again, of the same days as a deletion that the copy holds, is deleted again in the copy: each
/// deletion has an entry of its own, with its moment.
#[test]
fn a_second_deletion_of_the_same_history_is_made_again() {
    let made = deletions();
    let newer = after_and_two_plays(&folder("deletions-second-copy"));
    let state = state_of("deletions-second", &newer);
    let database = state.join("state.db");
    note_deletion(&database, "sam", None, None);

    let told = restored(&state, &newer);
    assert!(
        told.contains(
            "The whole history of sam, deleted after the copy was taken, is deleted again: 4 entries."
        ),
        "{told}"
    );
    assert!(!told.contains("history of mia"), "{told}");
    assert!(played(&database, "sam").is_empty());
    assert_eq!(played(&database, "mia"), played(&made.after, "mia"));
}

/// After a copy was put back, the audit trail gives positions anew from the copy's, so a database that descends from
/// an older copy may note a deletion at a position where the copy put back holds another entry: the deletion is made
/// again all the same, as the copy does not hold its entry.
#[test]
fn a_deletion_at_a_position_where_the_copy_has_another_entry_is_made_again() {
    let made = deletions();
    // The state as it was after `before` was put back and the whole history of sam was then deleted.
    let state = state_of("deletions-anew", &made.before);
    let database = state.join("state.db");
    let position = note_deletion(&database, "sam", None, None);
    let between = SqliteStore::open(&made.between).unwrap();
    let there = between.read("audit", position, 1).unwrap();
    assert_eq!(there.first().map(|entry| entry.position), Some(position));
    drop(between);
    assert!(
        String::from_utf8_lossy(&there[0].entry).contains(r#""profile":"mia""#),
        "the copy holds the deletion of mia's day at that position"
    );

    let told = restored(&state, &made.between);
    assert!(
        told.contains(
            "The whole history of sam, deleted after the copy was taken, is deleted again: 12 entries, and the \
             totals of 3 days."
        ),
        "{told}"
    );
    assert!(!told.contains("history of mia"), "{told}");
    assert!(played(&database, "sam").is_empty());
}

/// A copy of another node is put back with no deletion made again in it, which the restore says.
#[test]
fn a_restore_makes_no_deletion_again_in_a_copy_of_another_node() {
    let made = deletions();
    let state = state_of("deletions-another-node", &made.after);
    let another = state.with_file_name("another.db");
    std::fs::copy(&made.before, &another).unwrap();
    let mut store = SqliteStore::open(&another).unwrap();
    store
        .apply(vec![put("node", "identifier", br#""nod_0000000000001""#)])
        .unwrap();
    drop(store);

    let told = restored(&state, &another);
    assert!(
        told.contains(
            "The copy was taken of another node than the state database it replaced, so the 2 deletions of history \
             noted in that database's audit trail were not made again in it."
        ),
        "{told}"
    );
    assert!(!told.contains("which node"), "{told}");
    let database = state.join("state.db");
    assert_eq!(played(&database, "mia").len(), 6);
    assert_eq!(played(&database, "sam").len(), 6);
    assert!(deletions_audited(&database).is_empty());
}

/// A copy that does not say which node it is of, as one taken before nodes were named, is put back with no deletion
/// made again in it either, which the restore says otherwise than for a copy of another node.
#[test]
fn a_restore_makes_no_deletion_again_in_a_copy_that_names_no_node() {
    let made = deletions();
    let state = state_of("deletions-no-node", &made.after);
    let unnamed = state.with_file_name("unnamed.db");
    std::fs::copy(&made.before, &unnamed).unwrap();
    let mut store = SqliteStore::open(&unnamed).unwrap();
    store
        .apply(vec![Write::Delete {
            collection: "node".into(),
            key: "identifier".into(),
        }])
        .unwrap();
    drop(store);

    let told = restored(&state, &unnamed);
    assert!(
        told.contains(
            "The copy, or the state database it replaced, does not say which node it is of, as one taken before \
             nodes were named does not, so the 2 deletions of history noted in that database's audit trail were not \
             made again in it. Delete again any history deleted since the copy was taken."
        ),
        "{told}"
    );
    assert!(!told.contains("another node"), "{told}");
    let database = state.join("state.db");
    assert_eq!(played(&database, "mia").len(), 6);
    assert_eq!(played(&database, "sam").len(), 6);
}

/// Writes at `path` a state database of the made-up node `nod_0000000000002` whose histories a deletion erases in more
/// than one part: sam's of 1500 plays three days ago, mia's of 600 plays two days ago and one the day after. Returns
/// the date of mia's 600 plays.
fn large(path: &Path) -> String {
    let mut store = SqliteStore::open(path).unwrap();
    let mut batch = vec![
        put("node", "identifier", br#""nod_0000000000002""#),
        put("history-profiles", "mia", b""),
        put("history-profiles", "sam", b""),
    ];
    batch.extend(plays("sam", 3, 1500, 0));
    batch.extend(plays("mia", 2, 600, 2000));
    batch.extend(plays("mia", 1, 1, 3000));
    store.apply(batch).unwrap();
    day(2).0
}

/// How many entries the history of `profile` in the state database at `database` holds.
fn entries_of(database: &Path, profile: &str) -> usize {
    let store = SqliteStore::open(database).unwrap();
    (store
        .read(&format!("history/{profile}"), 0, 10_000)
        .unwrap())
    .len()
}

/// A deletion of more entries than one part of it reads is made again part after part to its end: of a whole history,
/// and of a day.
#[test]
fn a_large_deletion_is_made_again_in_parts() {
    let folder = folder("deletions-in-parts");
    let copy = folder.join("copy.db");
    let day_of_mia = large(&copy);
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let database = state.join("state.db");
    std::fs::copy(&copy, &database).unwrap();
    note_deletion(&database, "sam", None, None);
    note_deletion(&database, "mia", Some(&day_of_mia), Some(&day_of_mia));

    let told = restored(&state, &copy);
    assert!(
        told.contains(
            "The whole history of sam, deleted after the copy was taken, is deleted again: 3000 entries."
        ),
        "{told}"
    );
    assert!(
        told.contains(&format!(
            "The history of mia from {day_of_mia} to {day_of_mia}, deleted after the copy was taken, is deleted \
             again: 1200 entries."
        )),
        "{told}"
    );
    assert_eq!(entries_of(&database, "sam"), 0);
    let day_after = day(1).0;
    assert_eq!(played(&database, "mia"), [day_after]);
}

/// A deletion that fails half-way, as a part of it that the database refuses, leaves the state database as it was and
/// no copy beside it: nothing is put back.
#[test]
fn a_restore_whose_deletion_fails_half_way_puts_nothing_back() {
    let folder = folder("deletions-half-way");
    let copy = folder.join("copy.db");
    large(&copy);
    let state = folder.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let database = state.join("state.db");
    std::fs::copy(&copy, &database).unwrap();
    note_deletion(&database, "sam", None, None);
    // The copy refuses the erasure of the second thousand of sam's entries, which the second part of the deletion
    // makes; the copy that the restore makes of it has the trigger too.
    rusqlite::Connection::open(&copy)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refused BEFORE DELETE ON entries
             WHEN OLD.journal = 'history/sam' AND OLD.position > 1000
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END;",
        )
        .unwrap();

    let restore = jukeletd(
        &[
            "restore".as_ref(),
            "--state".as_ref(),
            state.as_os_str(),
            "--from".as_ref(),
            copy.as_os_str(),
        ],
        "",
    );
    assert_eq!(restore.status.code(), Some(1), "{}", said(&restore));
    let told = said(&restore);
    assert!(
        told.contains(
            "cannot be put back: the deletions of history made after the copy was taken cannot be made again in it:"
        ) && told.contains("refused by the test"),
        "{told}"
    );
    assert_eq!(entries_of(&database, "sam"), 3000);
    assert_eq!(deletions_audited(&database).len(), 1);
    let left: Vec<String> = (std::fs::read_dir(&state).unwrap())
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("state.db.restored"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A state database that cannot be read, as one that is not there or one of a schema this program does not know, does
/// not keep the copy from being put back; the restore says that deletions could not be looked for.
#[test]
fn a_restore_goes_on_where_the_database_it_replaces_cannot_be_read() {
    let made = deletions();
    let missing = folder("deletions-missing").join("state");
    std::fs::create_dir_all(&missing).unwrap();
    let told = restored(&missing, &made.before);
    assert!(
        told.contains(
            "Deletions of history made after the copy was taken could not be looked for: there was no state \
             database in the folder. Delete again any history deleted since."
        ),
        "{told}"
    );
    assert_eq!(played(&missing.join("state.db"), "mia").len(), 6);

    let newer = state_of("deletions-newer", &made.after);
    let connection = rusqlite::Connection::open(newer.join("state.db")).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    drop(connection);
    let told = restored(&newer, &made.before);
    assert!(
        told.contains(
            "Deletions of history made after the copy was taken could not be looked for: the state database it \
             replaced could not be read:"
        ) && told.contains("newer version"),
        "{told}"
    );
    assert_eq!(played(&newer.join("state.db"), "sam").len(), 6);
}

/// The audit trail keeps the entries of the last 90 days, and older ones only while it has no more than a thousand: a
/// deletion whose entry it no longer holds is not found, and its history comes back with the copy.
#[test]
fn a_deletion_the_audit_trail_no_longer_holds_is_not_made_again() {
    let made = deletions();
    let state = state_of("deletions-dropped", &made.after);
    let database = state.join("state.db");
    let mut store = SqliteStore::open(&database).unwrap();
    let last = store.last("audit").unwrap();
    store
        .apply(vec![Write::Truncate {
            journal: "audit".into(),
            before: last + 1,
        }])
        .unwrap();
    drop(store);

    let told = restored(&state, &made.before);
    assert!(
        told.contains(
            "No history was deleted after the copy was taken, as far as the audit trail of the state database it \
             replaced tells; the trail keeps the last 90 days."
        ),
        "{told}"
    );
    assert_eq!(played(&database, "mia").len(), 6);
    assert_eq!(played(&database, "sam").len(), 6);
}
