//! `jukeletd run`: the built program with a configuration file. No device is needed: the configurations here
//! use the simulators.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// A folder of this test with a configuration file in it.
fn folder(name: &str, configuration: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    std::fs::write(&file, configuration.replace("{media}", &media)).unwrap();
    (folder, file)
}

#[test]
fn a_node_runs_from_a_configuration_file() {
    let (_, file) = folder("run-node", CONFIGURATION);
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0"])
        .arg(&file)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    output.read_line(&mut line).unwrap();
    let address = line
        .trim()
        .strip_prefix("Jukelet is running at http://")
        .map(str::to_owned);

    let answer = address.as_ref().map(|address| {
        let mut stream = TcpStream::connect(address).expect("the node accepts connections");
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
        answer
    });
    let _ = program.kill();
    let _ = program.wait();

    let answer = answer.unwrap_or_else(|| panic!("unexpected first line: {line:?}"));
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
