//! `jukeletd run`: the built program with a configuration file. No device is needed: the configurations here
//! use the simulators.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const CONFIGURATION: &str = r#"
schema: 1

sources:
  files:
    plugin: local-files
    settings: { roots: ["{media}"] }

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

/// The running program; it is stopped when the test ends, also when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `jukeletd run` on a free port and returns it with the address its first line names.
fn start(file: &Path) -> (Running, String) {
    start_with(&[file.as_os_str()])
}

/// Starts `jukeletd run` with these arguments on a free port.
fn start_with(arguments: &[&std::ffi::OsStr]) -> (Running, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .args(arguments)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    let program = Running(program);
    output.read_line(&mut line).unwrap();
    let address = line
        .trim()
        .strip_prefix("Jukelet is running at http://")
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    (program, address)
}

/// A folder of this test with a configuration file in it.
fn folder(name: &str, configuration: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    // The folder goes into a YAML string in double quotes.
    let media = folder.join("media").display().to_string();
    let media = media.replace('\\', "\\\\").replace('"', "\\\"");
    let file = folder.join("home.yaml");
    std::fs::write(&file, configuration.replace("{media}", &media)).unwrap();
    (folder, file)
}

#[test]
fn a_node_runs_from_a_configuration_file() {
    let (_, file) = folder("run-node", CONFIGURATION);
    let (_program, address) = start(&file);
    let mut stream = TcpStream::connect(&address).expect("the node accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "GET /api/v1/queries/surface.screen?surface=deck HTTP/1.1\r\nHost: {address}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();

    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains(r#""label":"First""#), "{answer}");
    // Fifteen keys, as the configuration's surface has.
    assert_eq!(answer.matches(r#""tile":"#).count(), 15, "{answer}");
}

/// The documents of a folder, and the file in which an earlier version kept what was changed through the API: what
/// it says is written into the document that says the value, at the start, and the file is removed (ADR 0044).
#[test]
fn a_node_runs_from_a_folder_of_documents_and_brings_in_an_earlier_managed_file() {
    let (folder, file) = folder("run-layers", CONFIGURATION);
    // The one file becomes two documents: the devices, and the screens.
    let written = std::fs::read_to_string(&file).unwrap();
    let (devices, screens) = written
        .split_once("screens:")
        .expect("the configuration has screens");
    std::fs::write(&file, devices).unwrap();
    std::fs::write(
        folder.join("screens.yml"),
        format!("schema: 1\nscreens:{screens}"),
    )
    .unwrap();
    // Outside what the layer of files reads: a folder whose name starts with a dot.
    std::fs::create_dir(folder.join(".state")).unwrap();
    let managed = folder.join(".state/managed.yaml");
    std::fs::write(
        &managed,
        "schema: 1\nscreens:\n  tunes:\n    placements:\n      first: { label: Renamed }\n",
    )
    .unwrap();

    let (_program, address) = start_with(&[
        folder.as_os_str(),
        "--managed".as_ref(),
        managed.as_os_str(),
    ]);
    let mut stream = TcpStream::connect(&address).expect("the node accepts connections");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let request = format!(
        "GET /api/v1/queries/surface.screen?surface=deck HTTP/1.1\r\nHost: {address}\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains(r#""label":"Renamed""#), "{answer}");
    assert!(!answer.contains(r#""label":"First""#), "{answer}");
    assert!(!managed.exists());
    let screens = std::fs::read_to_string(folder.join("screens.yml")).unwrap();
    assert!(screens.contains("label: Renamed"), "{screens}");
}

#[test]
fn a_configuration_that_is_missing_or_wrong_is_reported_and_nothing_runs() {
    let run = |file: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--loopback", "--port", "0"])
            .arg(file)
            .output()
            .expect("the program starts");
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };

    let (folder, file) = folder(
        "run-wrong",
        &CONFIGURATION.replace("schema: 1", "schema: 7"),
    );
    let (code, said) = run(&file);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("home.yaml"), "names the file: {said}");

    let (code, said) = run(&folder.join("absent.yaml"));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("cannot be read"), "{said}");
    assert!(said.contains("absent.yaml"), "{said}");

    // A surface plugin the program does not have.
    let unknown = CONFIGURATION.replace("virtual-surface", "touch-wall");
    std::fs::write(&file, unknown.replace("{media}", "/nowhere")).unwrap();
    let (code, said) = run(&file);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("touch-wall"), "{said}");
}

/// A program that is asked to end stops its node, which is when plugins hand their devices back, and says
/// that all went well.
#[cfg(unix)]
#[test]
fn a_program_asked_to_end_stops_its_node_and_succeeds() {
    let (_, file) = folder("run-end", CONFIGURATION);
    let (mut program, _) = start(&file);
    let asked = Command::new("kill")
        .args(["-TERM", &program.0.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(asked.success());
    let ended = program.0.wait().expect("the program ends");
    assert_eq!(
        ended.code(),
        Some(0),
        "ended by its own return, not by the signal"
    );
}

#[test]
fn every_stream_deck_is_one_surface() {
    // The second instance is refused before it looks for a device; the first finds none or some.
    let twice = CONFIGURATION.replace(
        "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }",
        "- { plugin: streamdeck }\n      - { plugin: streamdeck }",
    );
    let (_, file) = folder("run-twice", &twice);
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(&file)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("can be a surface only once"), "{said}");
}

#[test]
fn the_stream_deck_plugin_takes_no_settings() {
    let surface = "- { plugin: streamdeck, settings: { brightness: 60 } }";
    let configuration = CONFIGURATION.replace(
        "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }",
        surface,
    );
    let (_, file) = folder("run-settings", &configuration);
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(&file)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(
        said.contains("has no settings; found 'brightness'"),
        "{said}"
    );
}

/// The radio source checks the stations of its settings when the node starts, and says which is wrong.
#[test]
fn the_radio_source_checks_its_stations() {
    let with = |stations: &str| {
        let source = format!(
            "sources:\n  radio:\n    plugin: radio\n    settings: {{ directory: false, stations: {stations} }}\n"
        );
        let configuration = CONFIGURATION.replacen("sources:\n", &source, 1);
        let (_, file) = folder("run-radio", &configuration);
        let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--loopback", "--port", "0"])
            .arg(&file)
            .output()
            .expect("the program starts");
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, said) = with(r#"[{ key: Trojka, name: Trójka, url: "http://a.test/x" }]"#);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("'Trojka' is not a key"), "{said}");
    let (code, said) = with(r#"[{ key: trojka, name: Trójka, url: "ftp://a.test/x" }]"#);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("no http or https address"), "{said}");
    let (code, said) = with(r#"[{ key: trojka, url: "http://a.test/x" }]"#);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("'stations[0]': missing field `name`"),
        "{said}"
    );
    let twice = r#"[{ key: a, name: A, url: "http://a.test/a" }, { key: a, name: B, url: "http://a.test/b" }]"#;
    let (code, said) = with(twice);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("given twice"), "{said}");
    let source =
        "sources:\n  radio:\n    plugin: radio\n    settings: { directory: \"https://\" }\n";
    let (_, file) = folder(
        "run-radio-directory",
        &CONFIGURATION.replacen("sources:\n", source, 1),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(&file)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("'directory' is true, false"), "{said}");
}

#[test]
fn the_podcast_source_checks_its_feeds() {
    let with = |settings: &str| {
        let source =
            format!("sources:\n  podcasts:\n    plugin: podcasts\n    settings: {settings}\n");
        let configuration = CONFIGURATION.replacen("sources:\n", &source, 1);
        let (_, file) = folder("run-podcasts", &configuration);
        let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--loopback", "--port", "0"])
            .arg(&file)
            .output()
            .expect("the program starts");
        let said = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(1), "{said}");
        said
    };
    let said = with("{}");
    assert!(said.contains("the setting 'feeds' is missing"), "{said}");
    let said = with(r#"{ feeds: [{ key: Stories, url: "https://a.test/f.xml" }] }"#);
    assert!(said.contains("'Stories' is not a key"), "{said}");
    let said = with(r#"{ feeds: [{ key: stories }] }"#);
    assert!(said.contains("'feeds[0]': missing field `url`"), "{said}");
    let said = with(r#"{ feeds: [{ key: stories, url: "https://a.test/f.xml", name: 7 }] }"#);
    assert!(said.contains("'feeds[0].name': invalid type"), "{said}");
    let twice =
        r#"{ feeds: [{ key: a, url: "https://a.test/a" }, { key: a, url: "https://a.test/b" }] }"#;
    assert!(with(twice).contains("given twice"));
    let said = with(r#"{ feeds: [], every: 1m }"#);
    assert!(said.contains("'every': '1m' is not an interval"), "{said}");
}

/// The state database of ADR 0006 in the node's state folder (ADR 0028): created with the folder when there is none,
/// with the cache beside it; kept aside and replaced when the file is not a database; and refused, with a reason and
/// left as it is, when it is a database of a newer schema.
#[test]
fn a_node_keeps_its_state_in_a_database_in_its_state_folder() {
    let (folder, file) = folder("run-state", CONFIGURATION);
    let state = folder.join(".state/node");

    let (program, _) = start_with(&[file.as_os_str(), "--state".as_ref(), state.as_os_str()]);
    assert!(state.join("state.db").is_file(), "the database is created");
    // The cache of what the sources said of their items, beside it (D43).
    assert!(state.join("cache/items").is_dir(), "the cache is made");
    drop(program);
    // Started again on the database it made.
    let (program, _) = start_with(&[file.as_os_str(), "--state".as_ref(), state.as_os_str()]);
    drop(program);

    let text = "not a database, but a file of the same name";
    std::fs::write(state.join("state.db"), text).unwrap();
    for leftover in ["state.db-wal", "state.db-shm"] {
        let _ = std::fs::remove_file(state.join(leftover));
    }
    // From a snapshot, if the node took one before it was stopped, or else from a new state.
    let (program, _) = start_with(&[file.as_os_str(), "--state".as_ref(), state.as_os_str()]);
    drop(program);
    let kept: Vec<_> = std::fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| (path.file_name().unwrap().to_string_lossy()).starts_with("state-damaged-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), text);

    let newer = rusqlite::Connection::open(state.join("state.db")).unwrap();
    newer.pragma_update(None, "user_version", 99).unwrap();
    drop(newer);
    let refused = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(&file)
        .arg("--state")
        .arg(&state)
        .output()
        .expect("the program runs");
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("the state database") && said.contains("cannot be opened"),
        "{said}"
    );
    assert!(said.contains("schema 99"), "{said}");
    let schema: i64 = rusqlite::Connection::open(state.join("state.db"))
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(schema, 99);
}

/// A node without users says its setup code where whoever started it reads: on standard output, after what the
/// program says when it runs, and in its log on standard error. A node with a user says none.
#[test]
fn a_node_without_users_says_its_setup_code() {
    let (folder, file) = folder("run-setup", CONFIGURATION);
    let state = folder.join(".state/node");
    // Without --loopback, as a household runs it: the local network reaches it too.
    let run = || {
        let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--port", "0"])
            .arg(&file)
            .arg("--state")
            .arg(&state)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let mut stdout = BufReader::new(program.stdout.take().unwrap());
        // What the program says when it runs is written at once, ending with how to stop it, and the code with it.
        let mut said = String::new();
        while !said.contains("Stop it with Ctrl-C.") {
            assert_ne!(stdout.read_line(&mut said).unwrap(), 0, "{said}");
        }
        let _ = program.kill();
        let _ = program.wait();
        stdout.read_to_string(&mut said).unwrap();
        let mut log = String::new();
        program
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut log)
            .unwrap();
        (said, log)
    };

    let (said, log) = run();
    assert!(
        said.contains("\n  The local network reaches it at "),
        "{said}"
    );
    let line = (said.lines())
        .find(|line| line.starts_with("No one is set up yet."))
        .unwrap_or_else(|| panic!("{said}"));
    let code = line
        .strip_prefix("No one is set up yet. Open Jukelet's web page and enter the setup code ")
        .and_then(|code| code.strip_suffix('.'))
        .unwrap_or_else(|| panic!("{line}"));
    assert_eq!((code.len(), &code[4..5]), (9, "-"), "{code}");
    assert!(log.contains(line), "{log}");

    // Each start without a user makes a new code; one with a user makes none.
    let (again, _) = run();
    assert!(!again.contains(code), "{again}");
    jukelet_host::users::Users::in_folder(&state)
        .create_first("ada", "made-up password")
        .unwrap();
    let (set_up, log) = run();
    assert!(!set_up.contains("No one is set up yet"), "{set_up}");
    assert!(!log.contains("No one is set up yet"), "{log}");

    // Each code is in the audit trail, with the time the node's clock gave it, and not the code.
    let store = jukelet_host::storage::SqliteStore::open(state.join("state.db")).unwrap();
    let entries = jukelet_core::storage::Store::read(&store, "audit", 1, 10).unwrap();
    assert_eq!(entries.len(), 2);
    for entry in entries {
        let written: serde_json::Value = serde_json::from_slice(&entry.entry).unwrap();
        assert_eq!(written["what"]["kind"], "setup-code-made", "{written}");
        assert_eq!(written["who"]["kind"], "local", "{written}");
        assert!(written["confidence"].is_string(), "{written}");
        assert!(!written.to_string().contains(code), "{written}");
    }
}

/// `jukeletd query` asks a running node's API a query and prints its answer as JSON; a query the node refuses, or a
/// node that is not there, ends the program with the reason (D82 of the plan of 0.2).
#[test]
fn a_query_is_asked_from_the_command_line() {
    let (_, file) = folder("run-query", CONFIGURATION);
    let (_program, address) = start(&file);
    let query = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .arg("query")
            .args(arguments)
            .output()
            .expect("the program runs")
    };

    let asked = query(&["station.blocked", "station=study", "--node", &address]);
    assert!(asked.status.success(), "{asked:?}");
    let answer: serde_json::Value = serde_json::from_slice(&asked.stdout).unwrap();
    assert_eq!(
        answer,
        serde_json::json!({ "station": "study", "blocked": [] })
    );

    let refused = query(&["station.blocked", "station=elsewhere", "--node", &address]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("there is no station 'elsewhere'"), "{said}");
    assert!(said.contains("(validation, no-such-station)"), "{said}");

    let users = query(&["screen.users", "screen=tunes", "--node", &address]);
    assert!(users.status.success(), "{users:?}");
    let answer: serde_json::Value = serde_json::from_slice(&users.stdout).unwrap();
    assert_eq!(
        answer,
        serde_json::json!({ "screen": "tunes", "profiles": ["everyone"] })
    );

    let nobody = query(&["node.overview", "--node", "127.0.0.1:1"]);
    assert!(!nobody.status.success());
    let said = String::from_utf8_lossy(&nobody.stderr);
    assert!(said.contains("did not answer"), "{said}");

    let scheme = query(&["node.overview", "--node", &format!("http://{address}")]);
    assert!(!scheme.status.success());
    let said = String::from_utf8_lossy(&scheme.stderr);
    assert!(said.contains("without a scheme"), "{said}");
}

/// A virtual surface is named by its setting `id`, so that two of a node are told apart, and a name that is not a key
/// is refused when the node starts.
#[test]
fn a_virtual_surface_is_named_by_its_id() {
    let surface = "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }";
    let named = CONFIGURATION.replace(
        surface,
        "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72, id: kitchen-deck } }",
    );
    let (_, file) = folder("run-surface-id", &named);
    let (_program, address) = start(&file);
    let overview = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["query", "node.overview", "--node", &address])
        .output()
        .expect("the program runs");
    let answer: serde_json::Value = serde_json::from_slice(&overview.stdout).unwrap();
    assert_eq!(answer["surfaces"], serde_json::json!(["kitchen-deck"]));

    let wrong = CONFIGURATION.replace(
        surface,
        "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72, id: Kitchen } }",
    );
    let (_, file) = folder("run-surface-id-wrong", &wrong);
    let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(&file)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(
        said.contains("'id' is a name of lower-case letters"),
        "{said}"
    );
}
