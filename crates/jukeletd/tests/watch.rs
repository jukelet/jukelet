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
    start_with(folder, &[])
}

/// Starts `jukeletd run` on a folder with more arguments.
fn start_with(folder: &Path, arguments: &[&std::ffi::OsStr]) -> Running {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["run", "--loopback", "--port", "0"])
        .arg(folder)
        .args(arguments)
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
    /// One HTTP request that must succeed; returns the answer.
    fn request(&self, method: &str, path: &str, body: &str) -> String {
        let answer = self.ask(method, path, body);
        assert!(answer.starts_with("HTTP/1.1 200"), "{path}: {answer}");
        answer
    }

    /// One HTTP request; returns the answer, whatever its status.
    fn ask(&self, method: &str, path: &str, body: &str) -> String {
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
        .replace("plugin: simulated-output", "plugin: chromecast")
        .replace("label: Second", "label: Never");
    std::fs::write(&file, &unknown).unwrap();
    until("the refused change is reported", || {
        node.log()
            .contains("output 'demo': the plugin 'chromecast' is not available")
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

/// A household in a folder: its file, with the sound kept outside what the layer of files reads.
fn household(name: &str) -> (std::path::PathBuf, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join(".media")).unwrap();
    std::fs::write(folder.join(".media/tune.wav"), b"RIFF").unwrap();
    let media = folder.join(".media").display().to_string();
    let media = media.replace('\\', "\\\\").replace('"', "\\\"");
    let configuration = CONFIGURATION.replace("{media}", &media);
    std::fs::write(folder.join("home.yaml"), &configuration).unwrap();
    (folder, configuration)
}

/// S-25, third point, as ADR 0044 has it: a change from the panel is written into the household's document that says
/// the value, keeping the rest of it, and is a step of the history beside it; the watcher, told what the node wrote,
/// finds nothing new, and a person's later edit of the file is applied and recorded as a step of its own.
#[test]
fn a_change_through_the_api_is_written_into_the_household_s_document() {
    let (folder, configuration) = household("change-run");
    let state = folder.join(".state");
    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    assert!(node.screen().contains(r#""label":"First""#));

    let label = r#"["screens","tunes","placements","first","label"]"#;
    node.request(
        "POST",
        "/api/v1/commands/config.change",
        &format!(r#"{{"edits":[{{"set":{{"path":{label},"value":"From the panel"}}}}]}}"#),
    );
    // The change is applied when the command answers, not when a watcher notices a file.
    assert!(node.screen().contains(r#""label":"From the panel""#));
    let written = std::fs::read_to_string(folder.join("home.yaml")).unwrap();
    assert_eq!(
        written,
        configuration.replace("label: First", "label: From the panel")
    );
    // The household's own value overrides no pack and no default.
    let overrides = node.request("GET", "/api/v1/queries/config.overrides", "");
    assert!(overrides.contains(r#""overrides":[]"#), "{overrides}");
    let history = node.request("GET", "/api/v1/queries/config.history", "");
    assert!(
        history.contains(r#""how":"start""#) && history.contains(r#""how":"change""#),
        "{history}"
    );
    assert!(folder.join(".jukelet/last/home.yaml").is_file());

    // The program wrote the file itself: the watcher finds no change in it.
    std::thread::sleep(Duration::from_millis(2500));
    let log = node.log();
    assert!(log.contains("changed through the API and applied"), "{log}");
    assert!(
        !log.contains("the configuration changed and was applied"),
        "{log}"
    );
    assert!(!log.contains("the one that runs"), "{log}");

    // A change that is not valid is refused and nothing is written.
    let refused = node.ask(
        "POST",
        "/api/v1/commands/config.change",
        r#"{"edits":[{"set":{"path":["profiles","everyone","home"],"value":"nowhere"}}]}"#,
    );
    assert!(refused.starts_with("HTTP/1.1 400"), "{refused}");
    assert!(
        refused.contains("there is no screen 'nowhere'"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        written
    );

    // After a restart the node runs the file as it was written.
    drop(node);
    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    assert!(node.screen().contains(r#""label":"From the panel""#));

    // The maker's next edit to the file is applied, and recorded in the history.
    let edited = written.replace("name: Tunes", "name: Melodies");
    std::fs::write(folder.join("home.yaml"), edited).unwrap();
    until("the maker's edit is applied and recorded", || {
        let log = node.log();
        log.contains("the configuration changed and was applied")
            && log.contains("an edit of the configuration's documents was recorded as the step")
    });
    assert!(node.screen().contains(r#""label":"From the panel""#));
    let history = node.request("GET", "/api/v1/queries/config.history", "");
    assert!(history.contains(r#""how":"file""#), "{history}");
}

/// A node started without a state folder changes its documents all the same: the history is beside them.
#[test]
fn a_node_started_without_a_state_folder_changes_its_documents() {
    let (folder, _) = household("change-no-state");
    let node = start(&folder);
    let answer = node.ask(
        "POST",
        "/api/v1/commands/config.change",
        r#"{"edits":[{"set":{"path":["screens","tunes","name"],"value":"Melodies"}}]}"#,
    );
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let written = std::fs::read_to_string(folder.join("home.yaml")).unwrap();
    assert!(written.contains("name: Melodies"), "{written}");
}

/// A configuration folder the node may not write, as one an earlier installation made, still runs: the node says why
/// it keeps no history, refuses a change through the API, and keeps the managed file of an earlier version until it
/// can bring it in.
#[cfg(unix)]
#[test]
fn a_folder_the_node_may_not_write_still_runs() {
    use std::os::unix::fs::PermissionsExt;
    let (folder, configuration) = household("read-only");
    let state = folder.with_file_name("read-only-state");
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).unwrap();
    let managed = state.join("managed.yaml");
    let earlier =
        "schema: 1\nscreens:\n  tunes:\n    placements:\n      first: { label: Renamed }\n";
    std::fs::write(&managed, earlier).unwrap();
    struct Writable<'a>(&'a Path);
    impl Drop for Writable<'_> {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(self.0, std::fs::Permissions::from_mode(0o755));
        }
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    let _writable = Writable(&folder);
    // Whoever may write any folder, as root, is not held by this.
    if std::fs::write(folder.join("probe.yaml"), "").is_ok() {
        return;
    }
    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    until("the node says what it cannot do", || {
        let log = node.log();
        log.contains("the history of the configuration cannot be kept")
            && log.contains("of an earlier version is not brought into the configuration")
    });
    assert!(node.screen().contains(r#""label":"First""#));
    let refused = node.ask(
        "POST",
        "/api/v1/commands/config.change",
        r#"{"edits":[{"set":{"path":["screens","tunes","name"],"value":"Melodies"}}]}"#,
    );
    assert!(refused.starts_with("HTTP/1.1 503"), "{refused}");
    assert_eq!(std::fs::read_to_string(&managed).unwrap(), earlier);
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        configuration
    );
}

/// The packs the household imported are read from the folder `packs` in the node's state folder, each in its
/// namespace, and a pack that changes is applied as an edited file is.
#[test]
fn the_packs_in_the_state_folder_are_read_and_watched() {
    let (folder, configuration) = household("packs-run");
    let state = folder.join(".state");
    let pack = state.join("packs/classic-tales");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(
        pack.join("pack.yaml"),
        "schema: 1\nid: classic-tales\nname: { en: Classic fairy tales }\nversion: 1.0.0\n",
    )
    .unwrap();
    let screens = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf }\n";
    std::fs::write(pack.join("stories.yaml"), screens).unwrap();
    std::fs::write(
        folder.join("home.yaml"),
        configuration.replace("home: tunes", "home: classic-tales/stories"),
    )
    .unwrap();

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    assert!(node.screen().contains(r#""label":"The wolf""#));

    std::fs::write(
        pack.join("stories.yaml"),
        screens.replace("The wolf", "The fox"),
    )
    .unwrap();
    until("the pack's renamed tile shows", || {
        node.screen().contains(r#""label":"The fox""#)
    });
}

/// A pack that fails its checks is left out, whole, and the node runs the rest: it starts, and it applies a change of
/// the files, with the household's own configuration and the packs that pass. The log says which pack is left out.
#[test]
fn a_pack_that_fails_its_checks_is_left_out_at_the_start_and_on_a_change() {
    let (folder, configuration) = household("packs-left-out");
    let state = folder.join(".state");
    let manifest =
        |id: &str| format!("schema: 1\nid: {id}\nname: {{ en: A pack }}\nversion: 1.0.0\n");
    let put = |id: &str, document: &str| {
        let pack = state.join("packs").join(id);
        std::fs::create_dir_all(&pack).unwrap();
        std::fs::write(pack.join("pack.yaml"), manifest(id)).unwrap();
        std::fs::write(pack.join("screens.yaml"), document).unwrap();
    };
    let screens = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf }\n";
    // It names the household's screen, which a pack may not.
    let broken = "schema: 1\nscreens:\n  outward:\n    name: Outward\n    placements:\n      \
                  tunes: { order: 10, screen: tunes }\n";
    put("classic-tales", screens);
    put("broken", broken);
    std::fs::write(
        folder.join("home.yaml"),
        configuration.replace("home: tunes", "home: classic-tales/stories"),
    )
    .unwrap();

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    assert!(node.screen().contains(r#""label":"The wolf""#));
    let left_out = |id: &str| {
        format!(
            "{} is left out of the configuration, as it fails the checks of a pack:",
            state.join("packs").join(id).display()
        )
    };
    until("the log names the pack left out", || {
        node.log().contains(&left_out("broken"))
            && node.log().contains("there is no screen 'tunes'")
    });

    // A change of the pack that passes is applied, while another that fails comes.
    put("worse", broken);
    std::fs::write(
        state.join("packs/classic-tales/screens.yaml"),
        screens.replace("The wolf", "The fox"),
    )
    .unwrap();
    until("the pack's renamed tile shows", || {
        node.screen().contains(r#""label":"The fox""#)
    });
    until("the log names the other pack left out", || {
        node.log().contains(&left_out("worse"))
    });
    let overview = node.request("GET", "/api/v1/queries/node.overview", "");
    assert!(overview.contains(r#""study""#), "{overview}");
}

/// A change through the API says what the node then says of its packs, as a change of the files does: a pack left out
/// for want of a source plays from the one chosen through the API, and the log says so once, as the watcher, told what
/// the node wrote, finds nothing new in the files, and a change that leaves the pack as it was says nothing of it.
#[test]
fn what_a_change_through_the_api_makes_of_a_pack_is_said_once() {
    let (folder, configuration) = household("packs-noted-api");
    // A second source of the plugin, so that the household names the one the pack plays from.
    let second = configuration.replace(
        "\noutputs:",
        "  old-files:\n    plugin: local-files\n    settings: { roots: [\"/media/old\"] }\n\noutputs:",
    );
    std::fs::write(folder.join("home.yaml"), &second).unwrap();
    let state = folder.join(".state");
    let pack = state.join("packs/classic-tales");
    std::fs::create_dir_all(&pack).unwrap();
    let manifest = "schema: 1\nid: classic-tales\nname: { en: A pack }\nversion: 1.0.0\n\
                    requires: { plugins: [{ id: local-files }] }\n";
    std::fs::write(pack.join("pack.yaml"), manifest).unwrap();
    let screens = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf, item: { source: local-files, path: tune.wav } }\n";
    std::fs::write(pack.join("stories.yaml"), screens).unwrap();

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    let place = pack.display();
    until("the log says the pack is left out", || {
        node.log()
            .contains(&format!("{place} is left out of the configuration"))
    });
    node.request(
        "POST",
        "/api/v1/commands/config.change",
        r#"{"edits":[{"set":{"path":["packs","classic-tales","sources","local-files"],"value":"files"}}]}"#,
    );
    let noted = format!(
        "{place} plays from the household's source 'files' of the plugin 'local-files', and names there 'tune.wav'"
    );
    until("the log says what the pack plays from", || {
        node.log().contains(&noted)
    });
    node.request(
        "POST",
        "/api/v1/commands/config.change",
        r#"{"edits":[{"set":{"path":["screens","tunes","placements","first","label"],"value":"From the panel"}}]}"#,
    );
    assert!(node.screen().contains(r#""label":"From the panel""#));
    // Longer than the watcher takes to look at the files.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(node.log().matches(&noted).count(), 1, "{}", node.log());
}

/// The node says which of the household's sources a pack plays from, and what it names there, when it starts; a change
/// of the files says it again only where it changed.
#[test]
fn what_a_pack_plays_from_is_said_once_until_it_changes() {
    let (folder, configuration) = household("packs-noted");
    let state = folder.join(".state");
    let pack = state.join("packs/classic-tales");
    std::fs::create_dir_all(&pack).unwrap();
    let manifest = "schema: 1\nid: classic-tales\nname: { en: A pack }\nversion: 1.0.0\n\
                    requires: { plugins: [{ id: local-files }] }\n";
    std::fs::write(pack.join("pack.yaml"), manifest).unwrap();
    let screens = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf, item: { source: local-files, path: tune.wav } }\n";
    std::fs::write(pack.join("stories.yaml"), screens).unwrap();
    let noted = |names: &str| {
        format!(
            "{} plays from the household's source 'files' of the plugin 'local-files', and names there {names}",
            pack.display()
        )
    };
    let count = |node: &Running, line: &str| node.log().matches(line).count();

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    until("the log says what the pack plays from", || {
        count(&node, &noted("'tune.wav'")) == 1
    });
    // A change that leaves the pack as it was, applied, and one that leaves the configuration as it runs.
    std::fs::write(
        folder.join("home.yaml"),
        configuration.replace("label: First", "label: Second"),
    )
    .unwrap();
    until("the change is applied", || {
        node.screen().contains(r#""label":"Second""#)
    });
    std::fs::write(
        folder.join("home.yaml"),
        configuration.replace("label: First", "label: Second") + "# the same\n",
    )
    .unwrap();
    until(
        "the log says the configuration is the one that runs",
        || {
            node.log()
                .contains("the configuration is the one that runs")
        },
    );
    assert_eq!(count(&node, &noted("'tune.wav'")), 1, "{}", node.log());
    // The pack names another file: that is said.
    std::fs::write(
        pack.join("stories.yaml"),
        screens.replace("path: tune.wav", "path: other.wav"),
    )
    .unwrap();
    until("the log says what the pack names now", || {
        count(&node, &noted("'other.wav'")) == 1
    });
}

/// What an import does while a node runs on the state folder: the pack, copied into the folder of packs beside its
/// place and then put there in one step, is read by the node within its watch, without a restart, and left out while
/// the household has not chosen the source it plays from; the household's choice of a source and a profile's screens
/// with the pack's, which name what is in the pack, go to the node in one change, which it checks with the pack in
/// place, writes into the household's document, and whose outcome for the pack it says once.
#[test]
fn an_imported_pack_is_read_by_the_node_that_runs() {
    let (folder, configuration) = household("packs-imported");
    // A second source of the plugin, so that the household names the one the pack plays from.
    let second = configuration.replace(
        "\noutputs:",
        "  old-files:\n    plugin: local-files\n    settings: { roots: [\"/media/old\"] }\n\noutputs:",
    );
    // A profile that lists the screens it shows.
    let second = second.replace(
        "\nscreens:",
        "  guests: { name: Guests, home: tunes, screens: [tunes] }\n\nscreens:",
    );
    std::fs::write(folder.join("home.yaml"), &second).unwrap();
    let handed = folder.join(".downloads/classic-tales-1.0.0");
    std::fs::create_dir_all(&handed).unwrap();
    let manifest = "schema: 1\nid: classic-tales\nname: { en: A pack }\nversion: 1.0.0\n\
                    requires: { plugins: [{ id: local-files }] }\n";
    std::fs::write(handed.join("pack.yaml"), manifest).unwrap();
    let screens = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf, item: { source: local-files, path: tune.wav } }\n";
    std::fs::write(handed.join("stories.yaml"), screens).unwrap();
    let state = folder.join(".state");
    let packs = state.join("packs");

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    // The node holds its state folder, which is how an import knows that it runs.
    assert!(matches!(
        jukelet_host::storage::lock::hold(&state),
        Err(jukelet_host::storage::lock::NotHeld::Taken)
    ));
    let checked = jukelet_host::config::pack::check(&handed).unwrap();
    jukelet_host::config::pack::install(&handed, &packs, &checked).unwrap();
    let place = packs.join("classic-tales").display().to_string();
    until("the node reads the imported pack and leaves it out", || {
        let log = node.log();
        log.contains(&format!("{place} is left out of the configuration"))
            && log.contains("has several")
    });
    node.request(
        "POST",
        "/api/v1/commands/config.change",
        concat!(
            r#"{"edits":[{"set":{"path":["packs","classic-tales","sources","local-files"],"value":"files"}},"#,
            r#"{"set":{"path":["profiles","guests","screens"],"value":["tunes","classic-tales/stories"]}}]}"#
        ),
    );
    let written = std::fs::read_to_string(folder.join("home.yaml")).unwrap();
    assert!(written.contains("classic-tales/stories"), "{written}");
    let noted = format!(
        "{place} plays from the household's source 'files' of the plugin 'local-files', and names there 'tune.wav'"
    );
    until("the node says what the imported pack plays from", || {
        node.log().contains(&noted)
    });
    // The watcher, told what the node wrote, says nothing of it again.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(node.log().matches(&noted).count(), 1, "{}", node.log());
}

/// What the household's documents say of a pack that fails its checks, as the panel writes it, is left out with the
/// pack: the node starts without both, says so, leaves the document as it is, and applies it again once the pack
/// passes its checks.
#[test]
fn what_the_panel_changed_of_a_pack_left_out_comes_back_with_the_pack() {
    let (folder, _) = household("packs-managed-left-out");
    let state = folder.join(".state");
    let pack = state.join("packs/broken");
    std::fs::create_dir_all(&pack).unwrap();
    let manifest = "schema: 1\nid: broken\nname: { en: A pack }\nversion: 1.0.0\n";
    std::fs::write(pack.join("pack.yaml"), manifest).unwrap();
    let stories = "schema: 1\nscreens:\n  stories:\n    name: Stories\n    placements:\n      \
                   wolf: { order: 10, label: The wolf }\n";
    std::fs::write(pack.join("stories.yaml"), stories).unwrap();
    // It names the household's screen, which a pack may not.
    let outward = "schema: 1\nscreens:\n  outward:\n    name: Outward\n    placements:\n      \
                   tunes: { order: 10, screen: tunes }\n";
    std::fs::write(pack.join("outward.yaml"), outward).unwrap();
    // What renaming the pack's tile in the panel writes, in a document of the household's own.
    let renamed =
        "schema: 1\nscreens:\n  broken/stories:\n    placements:\n      wolf: { label: The fox }\n";
    std::fs::write(folder.join("renamed.yaml"), renamed).unwrap();

    let node = start_with(&folder, &["--state".as_ref(), state.as_os_str()]);
    assert!(node.screen().contains(r#""label":"First""#));
    until(
        "the log names the pack and what the household's documents say of it",
        || {
            let log = node.log();
            log.contains(&format!(
                "{} is left out of the configuration",
                pack.display()
            )) && log.contains(
                "screens.broken/stories: the pack 'broken' is left out, and what the household's documents say of \
                 it is not applied until it is back",
            )
        },
    );
    let overrides = |node: &Running| node.request("GET", "/api/v1/queries/config.overrides", "");
    assert!(!overrides(&node).contains("broken/stories"));

    std::fs::remove_file(pack.join("outward.yaml")).unwrap();
    until("what the panel changed comes back with the pack", || {
        overrides(&node).contains(r#""broken/stories","placements","wolf","label""#)
    });
    assert_eq!(
        std::fs::read_to_string(folder.join("renamed.yaml")).unwrap(),
        renamed
    );
}
