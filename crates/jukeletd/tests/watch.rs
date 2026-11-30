//! S-25 with the built program: a configuration file that is edited while the node runs is applied without a
//! restart, and a broken one is reported and changes nothing. No device is needed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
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

stations:
  study:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 1, columns: 3, size: 72 } }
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
      first: { order: 10, label: First, item: { source: files, path: tune.wav } }
"#;

/// The running program and what it wrote to its log; it is stopped when the test ends.
struct Running {
    program: Child,
    address: String,
    log: Arc<Mutex<String>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

fn start(folder: &Path) -> Running {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--port", "0"])
        .arg(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut line = String::new();
    BufReader::new(program.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let address = line
        .trim()
        .strip_prefix("Jukelet is running at http://")
        .unwrap_or_else(|| panic!("unexpected first line: {line:?}"))
        .to_owned();
    // The log is read as it is written, so that the program never waits for a reader.
    let log = Arc::new(Mutex::new(String::new()));
    let (written, mut errors) = (log.clone(), program.stderr.take().unwrap());
    std::thread::spawn(move || {
        let mut piece = [0; 1024];
        while let Ok(count @ 1..) = errors.read(&mut piece) {
            let text = String::from_utf8_lossy(&piece[..count]).into_owned();
            written.lock().unwrap().push_str(&text);
        }
    });
    Running {
        program,
        address,
        log,
    }
}

impl Running {
    /// One HTTP request; returns the body.
    fn request(&self, method: &str, path: &str, body: &str) -> String {
        let address = &self.address;
        let mut stream = TcpStream::connect(address).expect("the node accepts connections");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream
            .write_all(format!("{head}{body}").as_bytes())
            .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{path}: {answer}");
        answer
    }

    fn screen(&self) -> String {
        self.request("GET", "/api/v1/queries/surface.screen?surface=deck", "")
    }

    fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

/// Waits until something is so; a watcher looks twice a second, and a slow machine may need longer.
fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let patience = Instant::now() + Duration::from_secs(20);
    while !is_so() {
        assert!(Instant::now() < patience, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_edited_file_is_applied_without_a_restart_and_a_broken_one_is_not() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("watch-run");
    let _ = std::fs::remove_dir_all(&folder);
    // The sound is kept outside what the layer of files reads.
    std::fs::create_dir_all(folder.join(".media")).unwrap();
    std::fs::write(folder.join(".media/tune.wav"), b"RIFF").unwrap();
    let media = folder.join(".media").display().to_string();
    let media = media.replace('\\', "\\\\").replace('"', "\\\"");
    let configuration = CONFIGURATION.replace("{media}", &media);
    let file = folder.join("home.yaml");
    std::fs::write(&file, &configuration).unwrap();

    let node = start(&folder);
    assert!(node.screen().contains(r#""label":"First""#));

    // The maker renames a tile and saves.
    let renamed = configuration.replace("label: First", "label: Second");
    std::fs::write(&file, &renamed).unwrap();
    until("the renamed tile shows", || {
        node.screen().contains(r#""label":"Second""#)
    });
    // The log is read on a thread of its own, so its lines are waited for as well.
    until("the log says that it was applied", || {
        node.log()
            .contains("the configuration changed and was applied")
    });

    // The maker saves a profile that starts on a screen which is not there, and renames the tile again.
    let broken = renamed
        .replace("home: tunes", "home: nowhere")
        .replace("label: Second", "label: Never");
    std::fs::write(&file, &broken).unwrap();
    until("the broken file is reported", || {
        node.log().contains("there is no screen 'nowhere'")
    });
    until("the log says where", || {
        node.log()
            .contains("home.yaml:23:11: profiles.everyone.home")
    });
    let log = node.log();
    assert!(
        log.contains("was not applied; the node runs as before"),
        "{log}"
    );
    assert!(
        node.screen().contains(r#""label":"Second""#),
        "nothing of it shows"
    );

    // A valid document that names a plugin this program does not have: the node refuses it, with the
    // instance and the reason, and what the node shows stays.
    let unknown = renamed
        .replace("plugin: simulated-output", "plugin: sonos")
        .replace("label: Second", "label: Never");
    std::fs::write(&file, &unknown).unwrap();
    until("the refused change is reported", || {
        node.log()
            .contains("output 'demo': the plugin 'sonos' is not available")
    });
    assert!(
        node.log().contains("the node could not apply it"),
        "{}",
        node.log()
    );
    assert!(node.screen().contains(r#""label":"Second""#));

    // The maker takes the edit back: the files say what runs, and nothing happens.
    std::fs::write(&file, &renamed).unwrap();
    until("the way back is noticed", || {
        node.log()
            .contains("the configuration is the one that runs")
    });

    // The fix also gives the output another name: the plugin instance behind it is a new one, and the program
    // lets its time pass as it did for the first.
    let fixed = broken
        .replace("home: nowhere", "home: tunes")
        .replace("label: Never", "label: Third")
        .replace(
            "  demo:\n    plugin: simulated-output",
            "  kitchen:\n    plugin: simulated-output",
        )
        .replace("output: demo/browser", "output: kitchen/browser");
    std::fs::write(&file, &fixed).unwrap();
    until("the fixed file shows", || {
        node.screen().contains(r#""label":"Third""#)
    });

    node.request(
        "POST",
        "/api/v1/commands/surface.press",
        r#"{"surface":"deck","key":0}"#,
    );
    until("the new output plays", || {
        node.request(
            "GET",
            "/api/v1/queries/playback.now-playing?output=kitchen/browser",
            "",
        )
        .contains(r#""state":"playing""#)
    });
}
