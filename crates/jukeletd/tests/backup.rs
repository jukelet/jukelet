//! `jukeletd backup` and `jukeletd restore` (F-CFG-7, F-CFG-10, ADR 0006, ADR 0028): a copy of the state database
//! taken while another connection writes it is whole and of one moment; the identity data are copied apart from it,
//! readable by their owner only; a restore is refused while a node runs on the folder, and puts both back once none
//! does, also after the node was killed.

use jukelet_core::storage::{Store, Write};
use jukelet_host::identity::Identity;
use jukelet_host::storage::SqliteStore;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
        told.contains("is now that of") && told.contains("the identity data cannot be put back"),
        "{told}"
    );
    assert_eq!(
        marker(&state.join("state.db")).as_deref(),
        Some(&b"good"[..])
    );
}
