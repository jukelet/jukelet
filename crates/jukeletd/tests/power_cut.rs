//! The power-cut test (row B2 of `plan-0.2.md`, NF-REL-2, D34): `jukeletd run` plays an item and is killed with
//! SIGKILL at a random moment, again and again. After each kill the state database must open whole, and the progress
//! kept in it may be behind where the item had got to by at most one interval of writing ([`WRITE_EVERY`]). The next
//! start must resume from there: the test cannot see where an output starts from outside the program, so it checks
//! that through what is written, which after a start from anywhere else would fall behind what was kept, or too far
//! behind where the item got.
//!
//! SIGKILL ends the program but leaves what the operating system holds and has not yet written to the disk; a power
//! cut loses that too. With `JUKELET_POWER_CUT_STATE`, `JUKELET_POWER_CUT_FIFO` and `JUKELET_POWER_CUT_DONE` the same
//! test keeps the state in a folder on LazyFS, a file system that holds what was written until it is synced, and after
//! each kill tells it to drop everything not synced (`lazyfs::clear-cache`), then waits for it to say it did. The job
//! `test` of `ci.yml` runs it so on Linux, and shows how LazyFS is built and mounted.
//!
//! The kills fall at random moments, from a seed that the test prints and that `JUKELET_POWER_CUT_SEED` sets again.
//!
//! A second test cuts the power between a deletion of history and the purge it owes (NF-PRIV-1): the deleted plays must
//! still be in the files after the cut, the deletion must be kept, the next start must purge, and the deleted plays
//! must then be in no file of the state folder. A third kills the node again and again while it folds a long history
//! into its totals and trims it (ADR 0017): after each kill the totals, the day index and the record of the fold must
//! be what a fold at once of the entries up to that record gives, and no entry after it may be erased; the interaction
//! records, which the fold erases as it counts them in the same batch, must be counted once each, those left in their
//! journal not at all. The tests take turns, as they share the folder on LazyFS.
#![cfg(unix)]

use jukelet_core::history::{self as recorded, Day, Entry, Folded};
use jukelet_core::progress::{COLLECTION, Progress, WRITE_EVERY};
use jukelet_core::storage::{Store, Write as Written};
use jukelet_core::time::Date;
use jukelet_host::storage::{self, SqliteStore};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// How many times faster than real time the simulated output plays: 30 s of position, one interval of writing, go by
/// in 3 s.
const SPEED: u64 = 10;

/// How many times the program is killed, unless `JUKELET_POWER_CUT_KILLS` says otherwise.
const KILLS: u32 = 4;

/// What the test cannot see from outside and allows besides one interval of writing. The node learns the position from
/// the output's reports, which come every second of position (the clock of `simulated-output`), so a write may come up
/// to a second later than the interval asks. And between the node saying that the item plays and the clock of the
/// output moving, and between a report and its write, the node takes a few turns of its loop (20 ms each): half a
/// second of real time is allowed for them. How long the item takes to start after the press is not part of it: the
/// test asks the node when the item plays.
const SLACK: u64 = 1_000 + 500 * SPEED;

/// How long the test waits for the node to say that the item plays.
const START: Duration = Duration::from_secs(20);

const CONFIGURATION: &str = r#"
schema: 1

sources:
  files:
    plugin: local-files
    settings: { roots: ["{media}"] }

outputs:
  demo:
    plugin: simulated-output
    settings: { speed: {speed} }

stations:
  study:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }
    output: demo/browser
    default-profile: everyone

profiles:
  everyone:
    name: Everyone
    home: stories

screens:
  stories:
    name: Stories
    behaviours: { core.resume: true }
    placements:
      story: { order: 10, item: { source: files, path: story.mp3 } }
"#;

/// Held by each test while it runs, so that the tests take turns with the state folder.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The running program; it is killed when the test ends, also when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Where the program keeps its state, and how a power cut is made there.
struct Disk {
    state: PathBuf,
    /// The FIFO of LazyFS that takes its commands, and the one where it says that a command is done.
    lazyfs: Option<(PathBuf, PathBuf)>,
}

impl Disk {
    fn from_environment(folder: &Path) -> Self {
        let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
        match variable("JUKELET_POWER_CUT_STATE") {
            Some(state) => {
                let fifo =
                    variable("JUKELET_POWER_CUT_FIFO").expect("JUKELET_POWER_CUT_FIFO is set");
                let done =
                    variable("JUKELET_POWER_CUT_DONE").expect("JUKELET_POWER_CUT_DONE is set");
                let _ = std::fs::remove_dir_all(&state);
                Disk {
                    state,
                    lazyfs: Some((fifo, done)),
                }
            }
            None => Disk {
                state: folder.join("state"),
                lazyfs: None,
            },
        }
    }

    /// What the power cut takes besides the program: whatever was written and not synced.
    fn cut(&self) {
        if let Some((fifo, done)) = &self.lazyfs {
            // Opening the FIFO of answers first, so that the answer is not missed; LazyFS opens it to write when it
            // has one.
            let answers = std::fs::File::open(done).expect("the FIFO of LazyFS's answers opens");
            std::fs::write(fifo, "lazyfs::clear-cache\n").expect("LazyFS takes the command");
            let mut answer = String::new();
            BufReader::new(answers).read_line(&mut answer).unwrap();
            assert!(answer.contains("clear-cache"), "LazyFS answered {answer:?}");
        }
    }

    /// The position kept in the state database, which must open whole: 0 if nothing is kept yet.
    fn kept(&self) -> u64 {
        let database = self.state.join("state.db");
        if !database.exists() {
            return 0;
        }
        let checked: String = rusqlite::Connection::open(&database)
            .and_then(|connection| {
                connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))
            })
            .expect("the state database can be checked");
        assert_eq!(checked, "ok", "the state database is whole");
        let store = SqliteStore::open(&database).expect("the state database opens");
        let records = store
            .scan(COLLECTION, "", 10)
            .expect("the progress can be read");
        assert!(records.len() <= 1, "one item, one profile: {records:?}");
        (records.first()).map_or(0, |record| {
            let progress: Progress =
                serde_json::from_slice(&record.value).expect("a progress record");
            progress.position_ms
        })
    }
}

/// Starts `jukeletd run` on a free port with its state there, and returns it with its address.
fn start(file: &Path, state: &Path) -> (Running, String) {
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
    // The rest of what it says is not read; it must not block on a full pipe.
    std::thread::spawn(move || std::io::copy(&mut output, &mut std::io::sink()));
    (program, address)
}

/// Presses the story's key through the API.
fn press(address: &str) {
    let body = r#"{"surface":"deck","key":0}"#;
    let mut stream = TcpStream::connect(address).expect("the node accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "POST /api/v1/commands/surface.press HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 2"), "{answer}");
}

/// Whether the node says that the item plays on the output, through the API.
fn plays(address: &str) -> bool {
    let mut stream = TcpStream::connect(address).expect("the node accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "GET /api/v1/queries/playback.now-playing?output=demo/browser HTTP/1.1\r\nHost: {address}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    answer.contains(r#""state":"playing""#)
}

/// A small generator of the moments to kill at (xorshift), so that a seed gives the same run again. The seed is odd, as
/// xorshift stays at zero.
struct Moments(u64);

impl Moments {
    /// The next moment, from half a second to nine seconds after the press: before the first write, between writes
    /// and, now and then, while one is under way.
    fn next(&mut self) -> Duration {
        self.within(500, 8_500)
    }

    /// The next moment from `from` milliseconds on, within `span` more.
    fn within(&mut self, from: u64, span: u64) -> Duration {
        Duration::from_millis(self.number(from, span))
    }

    /// The next number from `from` on, within `span` more.
    fn number(&mut self, from: u64, span: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        from + self.0 % span
    }
}

/// The seed of the random moments: `JUKELET_POWER_CUT_SEED`, or the time, printed so that it can be set again.
fn seed() -> u64 {
    let seed = match std::env::var("JUKELET_POWER_CUT_SEED") {
        Ok(seed) => seed.parse::<u64>().expect("the seed is a number") | 1,
        Err(_) => {
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as u64
                | 1
        }
    };
    eprintln!("JUKELET_POWER_CUT_SEED={seed}");
    seed
}

#[test]
fn progress_survives_a_kill_at_any_moment_less_at_most_one_interval() {
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("power-cut");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    // Any file named as audio is an item of the local files; the simulated output plays nothing of it.
    std::fs::write(folder.join("media/story.mp3"), b"not really sound").unwrap();
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    let configuration = CONFIGURATION
        .replace("{media}", &media.replace('\\', "\\\\").replace('"', "\\\""))
        .replace("{speed}", &SPEED.to_string());
    std::fs::write(&file, configuration).unwrap();
    let disk = Disk::from_environment(&folder);

    let seed = seed();
    let kills =
        std::env::var("JUKELET_POWER_CUT_KILLS").map_or(KILLS, |kills| kills.parse().unwrap());
    let mut moments = Moments(seed);

    // A run that plays longer than this must write: one interval and the slack, in real time.
    let long = Duration::from_millis((WRITE_EVERY + SLACK).div_ceil(SPEED));
    let mut wrote = false;
    let mut kept = disk.kept();
    for kill in 1..=kills {
        let (mut program, address) = start(&file, &disk.state);
        let sent = Instant::now();
        press(&address);
        let pressed = Instant::now();
        let mut moment = moments.next();
        // The random moments may all fall before the first write; then the last run plays long enough to write, so
        // that writing is always tested.
        let must_write = kill == kills && !wrote;
        // When the node says the item plays, the item has started; until then it may still be starting.
        let playing = loop {
            if plays(&address) {
                break Some(Instant::now());
            }
            if !must_write && pressed.elapsed() >= moment {
                break None;
            }
            assert!(
                pressed.elapsed() < START,
                "the item plays within {START:?} of the press"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        if let (true, Some(playing)) = (must_write, playing) {
            moment = moment.max(playing - pressed + long + Duration::from_millis(500));
        }
        std::thread::sleep(moment.saturating_sub(pressed.elapsed()));
        let killed = Instant::now();
        program.0.kill().expect("the program is killed");
        program.0.wait().unwrap();
        // Where the item can have got to at most: from where it was kept, from the moment the press was sent until the
        // program was gone.
        let reached = kept + SPEED * sent.elapsed().as_millis() as u64;
        // How long it played at least: from the moment the node said it plays until the kill was sent.
        let played = playing.map_or(0, |playing| {
            SPEED * killed.duration_since(playing).as_millis() as u64
        });
        disk.cut();
        let now = disk.kept();
        let began = playing.map(|playing| playing - pressed);
        eprintln!(
            "kill {kill} after {moment:?}, playing {began:?} after the press: reached at least {} ms and at most \
             {reached} ms, kept {now} ms",
            kept + played
        );
        assert!(
            now <= reached,
            "kept {now} ms, further than the item got ({reached} ms)"
        );
        assert!(
            now + WRITE_EVERY + SLACK >= kept + played,
            "kept {now} ms of at least {} ms: more than one interval of writing ({WRITE_EVERY} ms) was lost",
            kept + played
        );
        assert!(
            now >= kept,
            "kept {now} ms, behind the {kept} ms kept before this run"
        );
        // A run that played longer than an interval and the slack wrote, and wrote past what it started from.
        if played > WRITE_EVERY + SLACK {
            assert!(
                now > kept,
                "a run that played {played} ms wrote nothing past the {kept} ms it started from"
            );
            wrote = true;
        }
        kept = now;
    }
    assert!(wrote && kept > 0, "the runs wrote progress at all");
}

/// Sends the command `name` with `body` through the API, and returns the answer's body; the answer must be a success.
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

/// The files in `folder` that hold `marker`.
fn holding(folder: &Path, marker: &[u8]) -> Vec<PathBuf> {
    (std::fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|file| file.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            let bytes = std::fs::read(path).unwrap_or_default();
            bytes.windows(marker.len()).any(|window| window == marker)
        })
        .collect()
}

/// Polls `done` for up to `seconds`.
fn within(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    done()
}

/// What a state folder holds of what SQLite writes, read as bytes, without opening the database: a connection that
/// closes copies the log into the database, which would make the test's own reading clean the files.
fn raw(state: &Path) -> Vec<PathBuf> {
    ["state.db", "state.db-wal"]
        .map(|name| state.join(name))
        .into_iter()
        .filter(|path| path.exists())
        .collect()
}

/// Whether one of `files` holds `marker`.
fn hold(files: &[PathBuf], marker: &[u8]) -> bool {
    files.iter().any(|path| {
        let bytes = std::fs::read(path).unwrap_or_default();
        bytes.windows(marker.len()).any(|window| window == marker)
    })
}

/// A connection that only reads, and so never copies the log into the database.
fn reading(state: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        state.join("state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("the state database opens to be read")
}

/// The plays of two profiles, written a few at a time, side by side, over six days, as a household's are: the entries
/// of the two journals take turns in the same pages, which SQLite splits as they grow. Those of `everyone` on 5 and 6
/// December hold `marker` in their titles, the others do not. Each title is long, so that the pages fill and split.
fn histories(marker: &[u8]) -> Vec<Vec<Written>> {
    let padding = "-".repeat(400);
    (1..=144u64)
        .map(|hour| {
            // 3 December 2026, 0:00 UTC, and an hour later for each play.
            let at = 1_796_256_000_000_u64 + hour * 3_600_000;
            let day = 3 + hour / 24;
            ["everyone", "gran"]
                .into_iter()
                .flat_map(|profile| {
                    let words = match (profile, day) {
                        ("everyone", 5 | 6) => String::from_utf8_lossy(marker).into_owned(),
                        _ => "A song anyone may hear".into(),
                    };
                    let session = format!("ses_{:0>22}{hour:0>4}", profile.len());
                    let started = serde_json::json!({
                        "version": 1, "session": session, "at": at, "confidence": "trusted",
                        "date": format!("2026-12-{day:0>2}"), "entry": "started",
                        "item": "itm_00000000000000000000000002", "title": format!("{words} {hour} {padding}"),
                        "owner": profile, "output": "browser", "station": "study", "origin": "device",
                    });
                    let ended = serde_json::json!({
                        "version": 1, "session": session, "at": at + 500, "confidence": "trusted",
                        "entry": "ended", "heard-ms": 500, "finished": true,
                    });
                    [started, ended].map(|entry| Written::Append {
                        journal: format!("history/{profile}"),
                        entry: serde_json::to_vec(&entry).unwrap(),
                    })
                })
                .collect()
        })
        .collect()
}

/// Two days of a history deleted, and the power cut before the half minute of quiet after which the node purges. The
/// histories of two profiles grew side by side, as a household's do, and the deletion takes plays from pages that stay
/// in use. After the cut the deleted plays are still in the files: in the pages of the database as they were before
/// the deletion, which only a copy of the log into the database writes over. The deletion is kept with the purge it
/// owes; the next start purges before the node takes presses, so that the files hold the plays no more when that node
/// is killed in turn, and the node replaces the snapshots taken before. The test reads the files as bytes, and the
/// database only with connections that read, until the end: a connection of its own that closes would copy the log
/// into the database and clean the files without a purge.
#[test]
fn a_deletion_cut_off_before_its_purge_is_purged_at_the_next_start() {
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("power-cut-deletion");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    std::fs::write(folder.join("media/story.mp3"), b"not really sound").unwrap();
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    let configuration = CONFIGURATION
        .replace(
            "schema: 1\n",
            "schema: 1\nhousehold: { history: true, timezone: UTC }\n",
        )
        .replace(
            "profiles:\n",
            "profiles:\n  gran:\n    name: Gran\n    home: stories\n",
        )
        .replace("{media}", &media.replace('\\', "\\\\").replace('"', "\\\""))
        .replace("{speed}", &SPEED.to_string());
    std::fs::write(&file, configuration).unwrap();
    let disk = Disk::from_environment(&folder);
    let state = disk.state.clone();
    std::fs::create_dir_all(&state).unwrap();
    let marker = b"A story only the family knew";
    {
        let mut store =
            SqliteStore::open(state.join("state.db")).expect("the state database opens");
        for batch in histories(marker) {
            store.apply(batch).expect("the histories are kept");
        }
    }

    let (mut program, address) = start(&file, &state);
    // The snapshot the node takes when there is none holds the history.
    assert!(
        within(20, || !holding(&state.join("backups"), marker).is_empty()),
        "a snapshot is taken"
    );
    let deleted = command(
        &address,
        "history.delete",
        r#"{"profile":"everyone","from":"2026-12-05","to":"2026-12-06"}"#,
    );
    assert_eq!(deleted, r#"{"days":2,"entries":96}"#);
    program.0.kill().expect("the program is killed");
    program.0.wait().unwrap();
    disk.cut();
    assert!(
        hold(&raw(&state), marker),
        "the deleted plays are still in the database or its log before a purge"
    );
    {
        let reader = reading(&state);
        let count = |sql: &str| -> i64 { reader.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!(
            count("SELECT last FROM journals WHERE journal = 'history/everyone'"),
            288,
            "the positions stay taken"
        );
        assert_eq!(
            count("SELECT count(*) FROM entries WHERE journal = 'history/everyone'"),
            288 - 96
        );
        assert_eq!(
            count("SELECT count(*) FROM entries WHERE journal = 'history/gran'"),
            288
        );
        assert_eq!(
            count(
                "SELECT count(*) FROM records WHERE collection = 'purge-owed' AND key = CAST('history' AS BLOB)"
            ),
            1,
            "the purge is owed"
        );
        assert_eq!(
            count(&format!(
                "SELECT count(*) FROM records WHERE collection = '{}'",
                storage::SNAPSHOTS_OWED
            )),
            1,
            "the snapshots are owed"
        );
    }
    assert!(
        hold(&raw(&state), marker),
        "reading the database left the deleted plays where they were"
    );

    let (mut program, _) = start(&file, &state);
    let replaced = within(30, || {
        reading(&state)
            .query_row(
                &format!(
                    "SELECT count(*) FROM records WHERE collection = '{}'",
                    storage::SNAPSHOTS_OWED
                ),
                [],
                |row| row.get::<_, i64>(0),
            )
            .is_ok_and(|owed| owed == 0)
    });
    assert!(replaced, "the snapshots taken before are replaced");
    program.0.kill().expect("the program is killed");
    program.0.wait().unwrap();
    // Before any connection of the test's own closes, and copies the log into the database: without the purge, the
    // database still holds the pages as they were before the deletion.
    assert!(
        !hold(&raw(&state), marker),
        "the purge took the deleted plays out of the database and its log"
    );
    let store = SqliteStore::open(state.join("state.db")).expect("the state database opens");
    assert!(
        store.get("purge-owed", "history").unwrap().is_none(),
        "the start purged"
    );
    assert_eq!(store.read("history/gran", 0, 1_000).unwrap().len(), 288);
    drop(store);
    assert_eq!(holding(&state, marker), Vec::<PathBuf>::new());
    assert_eq!(
        holding(&state.join("backups"), marker),
        Vec::<PathBuf>::new()
    );
}

/// How many days of history the test of the fold seeds, up to the present date, and how many plays each day has.
const DAYS: i32 = 400;
const PLAYS_A_DAY: u64 = 30;

/// How many days of detail the household of the test of the fold keeps.
const DETAIL_DAYS: i32 = 30;

/// How many entries the fold, or the trim, has at least still to go when the test of the fold begins to kill the node:
/// four steps, each a tick of 20 ms at least, against the millisecond in which the test sees how far it got and the
/// moment of up to 15 ms that it waits after.
const LEFT: u64 = 4_000;

/// How many times the test of the fold kills the program, unless `JUKELET_POWER_CUT_KILLS` says otherwise: twice
/// while it folds the history, twice while it trims and twice while it folds the interaction records.
const FOLD_KILLS: u32 = 6;

/// How many interaction records of `everyone` the test of the fold seeds a day.
const PRESSES_A_DAY: u64 = 15;

/// Puts in the state folder `state` a new state database that holds `history` as the history of `everyone`, and
/// `records` as its interaction records, and nothing else: each round of the test of the fold begins from it, so that
/// the fold and the trim are still ahead of the kill.
fn seed_history(state: &Path, history: &[serde_json::Value], records: &[serde_json::Value]) {
    let _ = std::fs::remove_dir_all(state);
    std::fs::create_dir_all(state).unwrap();
    let mut store = SqliteStore::open(state.join("state.db")).expect("the state database opens");
    let appended = |journal: &str, entries: &[serde_json::Value]| -> Vec<Written> {
        (entries.iter())
            .map(|entry| Written::Append {
                journal: journal.into(),
                entry: serde_json::to_vec(entry).unwrap(),
            })
            .collect()
    };
    let mut batch = appended("history/everyone", history);
    batch.extend(appended("interactions/everyone", records));
    store.apply(batch).expect("the history is kept");
}

/// Presses of `everyone` on the tiles of `study`, [`PRESSES_A_DAY`] on each of the [`DAYS`] days up to `today`.
fn presses(today: Date) -> Vec<serde_json::Value> {
    ((today.days() - DAYS + 1)..=today.days())
        .flat_map(|day| {
            (0..PRESSES_A_DAY).map(move |press| {
                serde_json::json!({
                    "version": 1, "at": (day as u64) * 86_400_000 + press * 60_000, "confidence": "trusted",
                    "date": Date::from_days(day).to_string(), "interaction": "pressed",
                    "station": "study", "screen": "home", "placement": format!("tile-{}", press % 4),
                })
            })
        })
        .collect()
}

/// The first position the journal of `everyone`'s interaction records holds in the state database of `state`, read
/// without writing; 0 where it holds none.
fn first_record(state: &Path) -> u64 {
    let first: Option<i64> = reading(state)
        .query_row(
            "SELECT min(position) FROM entries WHERE journal = 'interactions/everyone'",
            [],
            |row| row.get(0),
        )
        .ok()
        .flatten();
    first
        .and_then(|first| u64::try_from(first).ok())
        .unwrap_or(0)
}

/// How far the fold and the trim of `everyone`'s history have got in the state database of `state`, read without
/// writing while the node runs: the position of the fold's record, and the first position the journal holds; 0 for
/// either that cannot be read.
fn progress(state: &Path) -> (u64, u64) {
    let reader = reading(state);
    let folded: Option<Vec<u8>> = reader
        .query_row(
            "SELECT value FROM records WHERE collection = 'history-folded' AND key = CAST('everyone' AS BLOB)",
            [],
            |row| row.get(0),
        )
        .ok();
    let position = (folded.and_then(|folded| serde_json::from_slice::<Folded>(&folded).ok()))
        .map_or(0, |folded| folded.position);
    let first: Option<i64> = reader
        .query_row(
            "SELECT min(position) FROM entries WHERE journal = 'history/everyone'",
            [],
            |row| row.get(0),
        )
        .ok();
    let first = first.and_then(|first| u64::try_from(first).ok());
    (position, first.unwrap_or(0))
}

/// Polls `reached` every millisecond for up to a minute.
fn until_reached(mut reached: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        if reached() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    reached()
}

/// The present household date, in UTC, as the test's household has it. A run across midnight reads two dates, and the
/// node trims for the date it reads.
fn today() -> Date {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    Date::from_days(i32::try_from(now.as_secs() / 86_400).unwrap())
}

/// A history of `everyone` over [`DAYS`] days up to `today`, in the order of the journal: each play's end comes after
/// the start of the next, on the other output, so that a fold that stops anywhere has plays whose ends it waits for.
fn long_history(today: Date) -> Vec<serde_json::Value> {
    let mut entries = Vec::new();
    let mut waiting: Option<serde_json::Value> = None;
    for day in (today.days() - DAYS + 1)..=today.days() {
        let date = Date::from_days(day);
        for play in 0..PLAYS_A_DAY {
            let number = (day as u64) * PLAYS_A_DAY + play;
            let at = (day as u64) * 86_400_000 + play * 60_000;
            let session = format!("ses_{number:0>26}");
            let output = ["browser", "kitchen"][(play % 2) as usize];
            entries.push(serde_json::json!({
                "version": 1, "session": session, "at": at, "confidence": "trusted",
                "date": date.to_string(), "entry": "started",
                "item": format!("itm_{:0>26}", number % 7), "title": format!("Song {number}"),
                "owner": "everyone", "output": output,
                "station": "study", "origin": "device",
            }));
            entries.extend(waiting.take());
            waiting = Some(serde_json::json!({
                "version": 1, "session": session, "at": at + 30_000, "confidence": "trusted",
                "entry": "ended", "heard-ms": 30_000 + number % 1_000, "finished": number.is_multiple_of(3),
            }));
        }
    }
    entries.extend(waiting);
    entries
}

/// The position of the first start of `history` on a date the household keeps the detail of on `today`.
fn first_kept(history: &[serde_json::Value], today: Date) -> u64 {
    let first = Date::from_days(today.days() - DETAIL_DAYS + 1).to_string();
    let at = history.iter().position(|entry| {
        entry["entry"] == "started" && entry["date"].as_str().is_some_and(|date| *date >= *first)
    });
    at.map(|at| at as u64 + 1)
        .expect("the history has plays of the dates kept")
}

/// What a fold at once of the first `through` entries of `history` gives: the record of the fold, the totals of each
/// day, and the first position of each date's starts.
fn folded_at_once(
    history: &[serde_json::Value],
    through: u64,
) -> (Folded, BTreeMap<Date, Day>, BTreeMap<Date, u64>) {
    let entries: Vec<(u64, Entry)> = (history.iter().take(through as usize).enumerate())
        .map(|(at, entry)| {
            (
                at as u64 + 1,
                serde_json::from_value(entry.clone()).unwrap(),
            )
        })
        .collect();
    let mut folded = Folded::default();
    let mut days = BTreeMap::new();
    let folding = recorded::fold(&mut folded, &mut days, &entries, through);
    (folded, days, folding.first)
}

/// What the state database of the test of the fold holds of `everyone`'s history, checked whole: the position of the
/// fold, the positions in the journal, the totals of each day and the day index.
struct Kept {
    folded: Option<Folded>,
    positions: Vec<u64>,
    totals: BTreeMap<String, Day>,
    index: BTreeMap<String, String>,
    /// The positions of the interaction records left.
    records: Vec<u64>,
}

impl Disk {
    fn history(&self) -> Kept {
        let database = self.state.join("state.db");
        let checked: String = rusqlite::Connection::open(&database)
            .and_then(|connection| {
                connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))
            })
            .expect("the state database can be checked");
        assert_eq!(checked, "ok", "the state database is whole");
        let store = SqliteStore::open(&database).expect("the state database opens");
        let records = |collection: &str| store.scan(collection, "", 100_000).unwrap();
        let folded = (store.get("history-folded", "everyone").unwrap())
            .map(|record| serde_json::from_slice(&record).expect("a record of the fold"));
        let positions = (store.read("history/everyone", 0, 100_000).unwrap().iter())
            .map(|entry| entry.position)
            .collect();
        let totals = (records("history-totals/everyone").into_iter())
            .map(|record| {
                (
                    record.key,
                    serde_json::from_slice(&record.value).expect("a day's totals"),
                )
            })
            .collect();
        let index = (records("history-days/everyone").into_iter())
            .map(|record| (record.key, String::from_utf8(record.value).unwrap()))
            .collect();
        let interactions = (store
            .read("interactions/everyone", 0, 100_000)
            .unwrap()
            .iter())
        .map(|entry| entry.position)
        .collect();
        Kept {
            folded,
            positions,
            totals,
            index,
            records: interactions,
        }
    }
}

/// Checks what a kill left of `everyone`'s history, `history` as seeded: the totals, the index and the record of the
/// fold are those of a fold at once up to the record, every entry after it is still in the journal, and the trim took
/// only a beginning of it, none of the days kept on `today`, the latest date the node can have read. The position the
/// fold had got to.
fn check_history(
    kept: &Kept,
    history: &[serde_json::Value],
    records: &[serde_json::Value],
    today: Date,
) -> u64 {
    let last = history.len() as u64;
    // The interaction records: those before the first left are counted in the totals of their days, once, and none
    // after it; the fold erases a beginning of their journal.
    let all = records.len() as u64;
    let counted = kept.records.first().map_or(all, |first| first - 1);
    assert_eq!(
        kept.records,
        (counted + 1..=all).collect::<Vec<_>>(),
        "the fold erases a beginning of the interaction records"
    );
    let mut presses: BTreeMap<String, u64> = BTreeMap::new();
    for record in &records[..counted as usize] {
        *presses
            .entry(record["date"].as_str().unwrap().into())
            .or_default() += 1;
    }
    let kept_presses: BTreeMap<String, u64> = (kept.totals.iter())
        .map(|(date, day)| {
            (
                date.clone(),
                day.presses.values().flat_map(BTreeMap::values).sum::<u64>(),
            )
        })
        .filter(|(_, presses)| *presses > 0)
        .collect();
    assert_eq!(
        kept_presses, presses,
        "each record counted is counted once, at {counted}"
    );
    // The rest of the totals is the history's.
    let totals: BTreeMap<String, Day> = (kept.totals.iter())
        .map(|(date, day)| {
            let mut day = day.clone();
            day.take_interactions(Day::default());
            (date.clone(), day)
        })
        .collect();
    let kept = &Kept {
        folded: kept.folded.clone(),
        positions: kept.positions.clone(),
        totals,
        index: kept.index.clone(),
        records: kept.records.clone(),
    };
    let through = kept.folded.as_ref().map_or(0, |folded| folded.position);
    let (folded, totals, first) = folded_at_once(history, through);
    if let Some(record) = &kept.folded {
        assert_eq!(
            record.open, folded.open,
            "the plays the fold waits for, at {through}"
        );
    }
    let expected: BTreeMap<String, Day> = (totals.into_iter())
        .map(|(date, day)| (date.to_string(), day))
        .collect();
    assert_eq!(
        kept.totals.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>(),
        "the days with totals, at {through}"
    );
    assert!(
        kept.totals == expected,
        "the totals are a fold at once, at {through}"
    );
    let index: BTreeMap<String, String> = (first.into_iter())
        .map(|(date, position)| (date.to_string(), position.to_string()))
        .collect();
    assert_eq!(kept.index, index, "the day index, at {through}");

    let first_of_kept = first_kept(history, today);
    let begins = kept.positions.first().copied().unwrap_or(last + 1);
    assert_eq!(
        kept.positions,
        (begins..=last).collect::<Vec<_>>(),
        "the trim erases a beginning of the journal"
    );
    assert!(
        begins <= through + 1,
        "no entry after the fold's record is erased: {begins} > {through}"
    );
    assert!(begins <= first_of_kept, "no play of a date kept is erased");
    through
}

/// A long history, folded into its totals and trimmed to a month while the node is killed again and again, each time
/// from the history as seeded, by turns while it folds and while it trims: what the fold made is kept with its record
/// in each batch, so the totals hold each entry up to the record once, whatever the moment; the trim erases nothing the
/// fold has not read; a last run brings both to their end.
#[test]
fn a_kill_while_the_node_folds_and_trims_loses_no_play_from_the_totals() {
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("power-cut-totals");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    std::fs::write(folder.join("media/story.mp3"), b"not really sound").unwrap();
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    let configuration = CONFIGURATION
        .replace(
            "schema: 1\n",
            &format!(
                "schema: 1\nhousehold: {{ history: true, timezone: UTC, retention: {{ detail: {DETAIL_DAYS}d }} }}\n"
            ),
        )
        .replace("{media}", &media.replace('\\', "\\\\").replace('"', "\\\""))
        .replace("{speed}", &SPEED.to_string());
    std::fs::write(&file, configuration).unwrap();
    let disk = Disk::from_environment(&folder);
    let state = disk.state.clone();
    let seeded = today();
    let history = long_history(seeded);
    let records = presses(seeded);
    let last = history.len() as u64;
    let trimmed_by = first_kept(&history, seeded);

    let mut moments = Moments(seed());
    let kills =
        std::env::var("JUKELET_POWER_CUT_KILLS").map_or(FOLD_KILLS, |kills| kills.parse().unwrap());
    for kill in 1..=kills {
        seed_history(&state, &history, &records);
        let (mut program, _) = start(&file, &state);
        // The kills come by turns while the node folds the history, while it trims, and while it folds the interaction
        // records: once the fold, or the trim, has gone past a position picked at random that leaves it some steps
        // more, and a moment after that.
        let (folding, counting) = (kill % 3 == 1, kill % 3 == 0);
        let point = match (folding, counting) {
            (true, _) => moments.number(1, last - LEFT),
            (_, true) => moments.number(2, records.len() as u64 - LEFT),
            _ => moments.number(2, trimmed_by - LEFT - 2),
        };
        let reached = until_reached(|| {
            let (folded, begins) = progress(&state);
            match (folding, counting) {
                (true, _) => folded >= point,
                (_, true) => first_record(&state) >= point,
                _ => begins >= point,
            }
        });
        assert!(reached, "the node gets past {point}");
        let moment = moments.within(0, 15);
        std::thread::sleep(moment);
        program.0.kill().expect("the program is killed");
        program.0.wait().unwrap();
        disk.cut();
        let kept = disk.history();
        let now = check_history(&kept, &history, &records, today());
        let begins = kept.positions.first().copied();
        let left = kept.records.len();
        eprintln!(
            "kill {kill}, {moment:?} after {} reached {point}: folded to {now} of {last}, the journal begins at \
             {begins:?}, {left} interaction records left",
            match (folding, counting) {
                (true, _) => "the fold",
                (_, true) => "the fold of the interaction records",
                _ => "the trim",
            }
        );
        match (folding, counting) {
            (true, _) => assert!(now < last, "the kill came while the node folded"),
            (_, true) => assert!(
                left > 0,
                "the kill came while the node counted the interaction records"
            ),
            _ => assert!(
                begins.is_some_and(|begins| begins < trimmed_by),
                "the kill came while the node trimmed"
            ),
        }
    }

    let (program, _) = start(&file, &state);
    // The first play kept on the date the history was seeded up to, or on the next where the run went past midnight.
    let trimmed_to = |first: u64| {
        [seeded, today()]
            .into_iter()
            .any(|date| first == first_kept(&history, date))
    };
    let done = within(60, || {
        let (position, first) = progress(&state);
        position == last && trimmed_to(first)
    });
    drop(program);
    assert!(done, "the last run folds the whole history and trims it");
    let kept = disk.history();
    assert_eq!(check_history(&kept, &history, &records, today()), last);
    assert!(
        kept.records.is_empty(),
        "every interaction record is counted"
    );
    assert!(
        kept.positions.first().copied().is_some_and(trimmed_to),
        "the journal begins with the first play of the month kept: {:?}",
        kept.positions.first()
    );
    assert_eq!(
        kept.totals.len() as i32,
        DAYS,
        "the totals of every day are kept after their detail"
    );
}
