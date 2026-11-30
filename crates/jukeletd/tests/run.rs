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
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0"])
        .arg(file)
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

#[test]
fn a_configuration_that_is_missing_or_wrong_is_reported_and_nothing_runs() {
    let run = |file: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--port", "0"])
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
    assert!(said.contains("cannot read"), "{said}");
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
        .args(["run", "--port", "0"])
        .arg(&file)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("can be a surface only once"), "{said}");
}

#[test]
fn a_brightness_that_is_no_per_cent_and_an_unknown_setting_are_refused() {
    let with = |settings: &str| {
        let surface = format!("- {{ plugin: streamdeck, settings: {settings} }}");
        let configuration = CONFIGURATION.replace(
            "- { plugin: virtual-surface, settings: { rows: 3, columns: 5, size: 72 } }",
            &surface,
        );
        let (_, file) = folder("run-brightness", &configuration);
        let output = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
            .args(["run", "--port", "0"])
            .arg(&file)
            .output()
            .expect("the program starts");
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, said) = with("{ brightness: 140 }");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("from 0 to 100; found 140"), "{said}");
    let (code, said) = with("{ brightness: dim }");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("from 0 to 100; found 'dim'"), "{said}");
    let (code, said) = with("{ glow: 3 }");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("no setting 'glow'"), "{said}");
}
