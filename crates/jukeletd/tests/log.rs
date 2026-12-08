//! The program's log (NF-OBS-2): `jukeletd run` with the simulators follows a press from its key to what the output
//! said of it, a line for each step, each line starting with its time; the times parse and do not go back.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const CONFIGURATION: &str = r#"
schema: 1

sources:
  files:
    plugin: local-files
    settings: { roots: ["{media}"] }

outputs:
  demo:
    plugin: simulated-output
    # Ten seconds of position go by in a second, and each second of it is reported.
    settings: { speed: 10 }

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
    placements:
      first: { order: 10, label: First story, item: { source: files, path: first.mp3 } }
      second: { order: 20, label: Second story, item: { source: files, path: second.mp3 } }
"#;

/// The running program; it is stopped when the test ends, also when the test fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `jukeletd run` with these arguments besides the configuration, and returns it with its address and the
/// lines of its log as they come.
fn start(file: &Path, arguments: &[&str]) -> (Running, String, Receiver<String>) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0"])
        .args(arguments)
        .arg(file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut output = BufReader::new(program.stdout.take().unwrap());
    let log = BufReader::new(program.stderr.take().unwrap());
    let program = Running(program);
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let address = (line.trim().strip_prefix("Jukelet is running at http://"))
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    std::thread::spawn(move || std::io::copy(&mut output, &mut std::io::sink()));
    let (lines, taken) = channel();
    std::thread::spawn(move || {
        for line in log.lines() {
            let Ok(line) = line else { break };
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    (program, address, taken)
}

/// Presses a key of the surface through the API.
fn press(address: &str, key: usize) {
    let body = format!(r#"{{"surface":"deck","key":{key}}}"#);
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

/// Takes lines of the log into `lines` until one holds `needle`.
fn until(log: &Receiver<String>, lines: &mut Vec<String>, needle: &str) {
    let start = Instant::now();
    while !lines.iter().any(|line| line.contains(needle)) {
        let left = Duration::from_secs(10).saturating_sub(start.elapsed());
        match log.recv_timeout(left) {
            Ok(line) => lines.push(line),
            Err(_) => panic!("no line with {needle:?} in {lines:#?}"),
        }
    }
}

/// The time each line starts with, as an instant: the whole time where a line has it, otherwise the time of day on
/// the date and at the offset of the last line that had the whole time.
fn times(lines: &[String]) -> Vec<jiff::Timestamp> {
    let mut whole: Option<(String, String)> = None;
    (lines.iter())
        .map(|line| {
            let (stamp, rest) = line.split_once(' ').expect("a time and a line");
            assert!(rest.starts_with("jukeletd: "), "{line}");
            let full = match stamp.split_once('T') {
                Some((date, time)) => {
                    let at = time.find(['+', '-']).expect("an offset");
                    whole = Some((date.to_owned(), time[at..].to_owned()));
                    stamp.to_owned()
                }
                None => {
                    let (date, offset) = whole.as_ref().expect("the first line has the whole time");
                    assert_eq!(stamp.len(), "14:03:07.412".len(), "{line}");
                    format!("{date}T{stamp}{offset}")
                }
            };
            full.parse()
                .unwrap_or_else(|error| panic!("{line}: {error}"))
        })
        .collect()
}

/// The lines in the order the needles are given, each the first after the one before that holds its needle.
fn in_order(lines: &[String], needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        let Some(at) = (lines[from..].iter()).position(|line| line.contains(needle)) else {
            panic!("no line with {needle:?} after line {from} of {lines:#?}");
        };
        from += at + 1;
    }
}

#[test]
fn a_press_and_a_second_one_are_followed_with_times_that_do_not_go_back() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("log-presses");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    // Any file named as audio is an item of the local files; the simulated output plays nothing of it.
    for name in ["first.mp3", "second.mp3"] {
        std::fs::write(folder.join("media").join(name), b"not really sound").unwrap();
    }
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    let media = media.replace('\\', "\\\\").replace('"', "\\\"");
    std::fs::write(&file, CONFIGURATION.replace("{media}", &media)).unwrap();

    let (_program, address, log) = start(&file, &["--log-time", "on"]);
    let mut lines = Vec::new();
    press(&address, 0);
    until(&log, &mut lines, "says request 1 is playing");
    press(&address, 1);
    until(&log, &mut lines, "says request 2 is playing");

    in_order(
        &lines,
        &[
            "jukeletd: press on key 0 (row 1, column 1) of the surface 'deck'; it showed 'First story' 'first' (itm_",
            "jukeletd: the core: play 'first' (itm_",
            "jukeletd: the output 'demo/browser' took request 1: the stream http://127.0.0.1:",
            "jukeletd: the output 'demo/browser' says request 1 is playing",
            "jukeletd: press on key 1 (row 1, column 2) of the surface 'deck'; it showed 'Second story' 'second' (itm_",
            "jukeletd: the output 'demo/browser' took request 2: the stream http://127.0.0.1:",
            "jukeletd: the output 'demo/browser' says request 1 is stopped, which is not its request now (2)",
            "jukeletd: the output 'demo/browser' says request 2 is playing",
        ],
    );
    let times = times(&lines);
    assert!(
        times.windows(2).all(|pair| pair[0] <= pair[1]),
        "{lines:#?}"
    );
    // The detailed level is not asked for: of the positions of request 1 as it went, only the first.
    let positions = (lines.iter()).filter(|line| line.contains("says request 1 is at "));
    assert!(positions.count() <= 1, "{lines:#?}");
}

#[test]
fn the_detailed_level_and_no_times_are_asked_for_on_the_command_line() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("log-detailed");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("media")).unwrap();
    for name in ["first.mp3", "second.mp3"] {
        std::fs::write(folder.join("media").join(name), b"not really sound").unwrap();
    }
    let media = folder.join("media").display().to_string();
    let file = folder.join("home.yaml");
    let media = media.replace('\\', "\\\\").replace('"', "\\\"");
    std::fs::write(&file, CONFIGURATION.replace("{media}", &media)).unwrap();

    let (_program, address, log) = start(&file, &["--log-time", "off", "--detailed-log"]);
    let mut lines = Vec::new();
    press(&address, 0);
    until(&log, &mut lines, "says request 1 is playing");
    // Each position the output reports, as it goes: three of them, a second of position apart.
    let start = Instant::now();
    let positions = |lines: &[String]| {
        (lines.iter())
            .filter(|line| line.contains("says request 1 is at "))
            .count()
    };
    while positions(&lines) < 3 {
        let left = Duration::from_secs(10).saturating_sub(start.elapsed());
        match log.recv_timeout(left) {
            Ok(line) => lines.push(line),
            Err(_) => panic!("fewer than three positions in {lines:#?}"),
        }
    }
    assert!(
        lines.iter().all(|line| line.starts_with("jukeletd: ")),
        "{lines:#?}"
    );
}
