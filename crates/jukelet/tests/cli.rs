//! The built `jukelet` program on configurations on disk, and against something that answers like a node.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

const HOUSEHOLD: &str = "\
schema: 1
sources:
  files: { plugin: local-files, settings: { roots: [/media/stories] } }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    output: browser/tab
    default-profile: family
    brightness: 70
profiles:
  family: { name: Family, home: stories }
screens:
  stories:
    name: Stories
    placements:
      sam: { order: 10, label: Sam, item: { source: files, path: sam.mp3 } }
  music:
    name: Music
";

/// A folder of a test with the household's document `home.yaml` in it, and an empty state folder `.state`.
fn folder(name: &str, household: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join(".state")).unwrap();
    std::fs::write(folder.join("home.yaml"), household).unwrap();
    folder
}

/// As [`jukelet`], with what a person types.
fn jukelet_typing(arguments: &[&str], typed: &str) -> (Option<i32>, String, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukelet"))
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut stdin = program.stdin.take().unwrap();
    // The program may stop before it has read all that was typed.
    let _ = stdin.write_all(typed.as_bytes());
    drop(stdin);
    let output = program.wait_with_output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

/// Runs the program with what is typed made from what it shows: `typing` is given each line of its standard output
/// and answers with what is typed then, if anything; standard input is closed once it has answered, so the program
/// reads the end there. Returns its exit code, standard output and standard error.
fn jukelet_answering(
    arguments: &[&str],
    typing: impl Fn(&str) -> Option<String>,
) -> (Option<i32>, String, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukelet"))
        .args(arguments)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut stdin = program.stdin.take();
    let stderr = program.stderr.take().unwrap();
    let problems = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut BufReader::new(stderr), &mut text);
        text
    });
    let mut stdout = BufReader::new(program.stdout.take().unwrap());
    let (mut out, mut line) = (String::new(), String::new());
    while stdout.read_line(&mut line).unwrap_or(0) > 0 {
        if let Some(typed) = typing(line.trim_end())
            && let Some(mut input) = stdin.take()
        {
            // The program may stop before it has read all that was typed.
            let _ = input.write_all(typed.as_bytes());
        }
        out.push_str(&line);
        line.clear();
    }
    drop(stdin);
    let status = program.wait().unwrap();
    (status.code(), out, problems.join().unwrap())
}

/// Runs the program in a folder; returns its exit code, standard output and standard error.
fn jukelet(folder: &Path, arguments: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_jukelet"))
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("the program starts");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

#[test]
fn check_says_whether_a_node_would_apply_the_configuration() {
    let valid = folder("check", HOUSEHOLD);
    assert_eq!(
        jukelet(&valid, &["config", "check", "."]),
        (
            Some(0),
            "The configuration is valid: 1 source, 1 output, 2 screens with 1 item.\n".into(),
            String::new()
        )
    );
    // One file is a configuration as well as a folder.
    assert_eq!(
        jukelet(&valid, &["config", "check", "home.yaml"]).0,
        Some(0)
    );

    // S-25: the CLI shows the file, the line and the reason, for everything that is wrong at once.
    let broken = HOUSEHOLD
        .replace("home: stories", "home: lullabies")
        .replace("output: browser/tab", "output: kitchen/tab");
    let broken = folder("check-broken", &broken);
    assert_eq!(
        jukelet(&broken, &["config", "check", "home.yaml"]),
        (
            Some(1),
            String::new(),
            "home.yaml:12:33: profiles.family.home: there is no screen 'lullabies'\n\
             home.yaml:8:13: stations.demo.output: there is no output 'kitchen'\n\
             2 problems; a node would not apply this configuration\n"
                .into()
        )
    );
    let (code, _, said) = jukelet(&broken, &["config", "check", "absent.yaml"]);
    assert_eq!(code, Some(1));
    assert!(
        said.contains("absent.yaml: the file cannot be read") && said.contains("1 problem;"),
        "{said}"
    );
}

/// An icon file that a node could not show does not make a configuration invalid, since its tiles show what stands
/// in for it; `check` says so, as a node would, so that it is found before a node runs.
#[test]
fn check_says_which_icon_files_cannot_be_shown() {
    let household = HOUSEHOLD.replace(
        "item: { source: files, path: sam.mp3 } }",
        "item: { source: files, path: sam.mp3 }, icon: { file: tiles/sam.png } }\n      \
         radio: { order: 20, label: Radio, icon: { file: tiles/radio.jpg, emoji: \"📻\" } }",
    );
    let folder = folder("check-pictures", &household);
    std::fs::create_dir_all(folder.join("tiles")).unwrap();
    std::fs::write(folder.join("tiles/radio.jpg"), "not a picture").unwrap();
    let (code, out, said) = jukelet(&folder, &["config", "check", "home.yaml"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(out.starts_with("The configuration is valid"), "{out}");
    assert_eq!(
        said,
        "jukelet: the icon file 'tiles/radio.jpg': the picture cannot be shown, and its tiles show what stands in \
         for it: it is neither a PNG nor a JPEG picture\n\
         jukelet: the icon file 'tiles/sam.png': the picture cannot be shown, and its tiles show what stands in for \
         it: there is no such file\n"
    );
}

/// Nor does a recording that cannot be played, since a profile's voice says its text instead.
#[test]
fn check_says_which_recordings_cannot_be_played() {
    let household = format!(
        "{HOUSEHOLD}speech:\n  recorded:\n    \
         - {{ language: pl, text: Dobranoc., file: recordings/dobranoc.wav }}\n    \
         - {{ language: en, text: Good night., file: recordings/good-night.wav }}\n"
    );
    let folder = folder("check-recordings", &household);
    std::fs::create_dir_all(folder.join("recordings")).unwrap();
    std::fs::write(folder.join("recordings/dobranoc.wav"), "RIFF").unwrap();
    let (code, out, said) = jukelet(&folder, &["config", "check", "home.yaml"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(out.starts_with("The configuration is valid"), "{out}");
    assert_eq!(
        said,
        "jukelet: the recording of 'Good night.' in 'en', 'recordings/good-night.wav', cannot be played, and its \
         text is said in the profile's voice instead, if it has one: there is no such file\n"
    );
}

/// What the household's document says, after [`HOUSEHOLD`], of the screens of the pack `classic-tales`: it renames
/// one, says again a label the pack has, takes one placement away and another that the pack does not have, and adds a
/// placement of its own to another screen. Its first line starts on the line of the quote, as a `\` at the end of a
/// line would take the indentation of the next away.
const OVERRIDES: &str = "  classic-tales/stories:
    name: Bajki
    placements:
      grimm: { label: Grimm }
      tales: { $remove: true }
      gone: { $remove: true }
  classic-tales/grimm:
    placements:
      own: { order: 40, label: Own, item: { source: files, path: own.mp3 } }
";

/// A folder of a test with the household's document, [`HOUSEHOLD`] and then `overrides` below its screens, and the
/// pack `classic-tales` imported into `.state/packs`.
fn over_the_pack(name: &str, overrides: &str) -> PathBuf {
    let folder = folder(name, &format!("{HOUSEHOLD}{overrides}"));
    import_the_pack(&folder);
    folder
}

/// S-25: what the household's documents say merges over the packs, and each value is shown with the document and the
/// line that says it.
#[test]
fn show_prints_what_the_layers_merge_to_and_where_each_value_is_written() {
    let folder = over_the_pack("show", OVERRIDES);
    let arguments = ["config", "show", ".", "--packs", ".state/packs"];
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    // ADR 0005 writes the command as `config show --effective`.
    let as_written = [
        "config",
        "show",
        "--effective",
        ".",
        "--packs",
        ".state/packs",
    ];
    assert_eq!(jukelet(&folder, &as_written).1, out);
    // JSON is YAML too: what is printed is a document of the configuration.
    let effective: serde_json::Value = serde_json::from_str(&out).expect("the output is JSON");
    let stories = &effective["screens"]["classic-tales/stories"];
    assert_eq!(stories["name"], "Bajki");
    assert_eq!(stories["placements"]["grimm"]["order"], 10);
    assert!(stories["placements"].get("tales").is_none(), "{out}");
    assert_eq!(
        effective["screens"]["classic-tales/grimm"]["placements"]["own"]["label"],
        "Own"
    );
    assert_eq!(
        effective["screens"]["stories"]["placements"]["sam"]["label"],
        "Sam"
    );

    let (code, out, _) = jukelet(&folder, &[&arguments[..], &["--origins"]].concat());
    assert_eq!(code, Some(0));
    let lines: Vec<&str> = out.lines().collect();
    for line in [
        "screens.classic-tales/stories.name: \"Bajki\"  # files: ./home.yaml:21:11",
        "screens.classic-tales/stories.placements.grimm.label: \"Grimm\"  # files: ./home.yaml:23:23",
        "screens.classic-tales/stories.placements.grimm.order: 10  \
         # packs: .state/packs/classic-tales/screens/stories.yaml:6:23",
        "screens.stories.placements.sam.order: 10  # files: ./home.yaml:17:21",
        "sources.files.settings.roots: [\"/media/stories\"]  # files: ./home.yaml:3:45",
        "schema: 1",
    ] {
        assert!(lines.contains(&line), "{line} is not in:\n{out}");
    }

    // A merge that is not valid is shown, with what is wrong with it.
    let broken = format!("{HOUSEHOLD}{OVERRIDES}").replace("home: stories", "home: gone");
    std::fs::write(folder.join("home.yaml"), broken).unwrap();
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!(code, Some(1));
    assert!(out.contains("\"home\": \"gone\""), "{out}");
    assert_eq!(
        problems,
        "./home.yaml:12:33: profiles.family.home: there is no screen 'gone'\n\
         1 problem; a node would not apply this configuration\n"
    );
}

/// S-25, third point, as far as reading goes: `jukelet config diff` lists what the household's documents override of
/// the packs. What only the household says is no override and is not listed.
#[test]
fn diff_lists_what_the_household_overrides_of_the_packs() {
    let folder = over_the_pack("diff", OVERRIDES);
    let arguments = ["config", "diff", ".", "--packs", ".state/packs"];
    assert_eq!(
        jukelet(&folder, &arguments),
        (
            Some(0),
            "./home.yaml:21:11: screens.classic-tales/stories.name: \"Stories\" \
             (.state/packs/classic-tales/screens/stories.yaml:4:11) -> \"Bajki\"\n\
             ./home.yaml:25:7: screens.classic-tales/stories.placements.gone: removes nothing; there is no such value\n\
             ./home.yaml:23:23: screens.classic-tales/stories.placements.grimm.label: \"Grimm\" is what the \
             configuration says already (.state/packs/classic-tales/screens/stories.yaml:6:34)\n\
             ./home.yaml:24:7: screens.classic-tales/stories.placements.tales: removes \
             {\"explore\":\"classic-tales/tales\",\"label\":\"All tales\",\"ord... \
             (.state/packs/classic-tales/screens/stories.yaml:7:7)\n\
             4 overrides in .; 2 of them change nothing.\n"
                .into(),
            String::new()
        )
    );
    // Without the packs, nothing is below what the household says of them but its removals.
    assert_eq!(
        jukelet(&folder, &["config", "diff", "."]).1,
        "./home.yaml:25:7: screens.classic-tales/stories.placements.gone: removes nothing; there is no such value\n\
         ./home.yaml:24:7: screens.classic-tales/stories.placements.tales: removes nothing; there is no such value\n\
         2 overrides in .; 2 of them change nothing.\n"
    );

    // A household that says nothing of a pack overrides nothing.
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    assert_eq!(
        jukelet(
            &folder,
            &["config", "diff", "home.yaml", "--packs", ".state/packs"]
        ),
        (
            Some(0),
            "No overrides: home.yaml overrides nothing.\n".into(),
            String::new()
        )
    );

    // One override that changes nothing.
    let household = |overrides: &str| format!("{HOUSEHOLD}{overrides}");
    std::fs::write(
        folder.join("home.yaml"),
        household("  classic-tales/stories: { name: Stories }\n"),
    )
    .unwrap();
    assert_eq!(
        jukelet(&folder, &arguments).1,
        "./home.yaml:20:34: screens.classic-tales/stories.name: \"Stories\" is what the configuration says already \
         (.state/packs/classic-tales/screens/stories.yaml:4:11)\n\
         1 override in .; it changes nothing.\n"
    );

    // An override of a screen that the pack does not have: the merge makes a screen of it, which a node refuses,
    // and that is said too.
    std::fs::write(
        folder.join("home.yaml"),
        household("  classic-tales/lost:\n    placements:\n      wolf: { $remove: true }\n"),
    )
    .unwrap();
    assert_eq!(
        jukelet(&folder, &arguments),
        (
            Some(1),
            "./home.yaml:22:7: screens.classic-tales/lost.placements.wolf: removes nothing; there is no such value\n\
             1 override in .; it changes nothing.\n"
                .into(),
            "./home.yaml:20:3: screens.classic-tales/lost: missing field `name`\n\
             1 problem; a node would not apply this configuration\n"
                .into()
        )
    );

    // A marker that is written wrongly is no override, and is not left out in silence.
    std::fs::write(
        folder.join("home.yaml"),
        household(
            "  classic-tales/grimm: { $remove: 1 }\n  classic-tales/stories: { name: Tales }\n",
        ),
    )
    .unwrap();
    let file = ["config", "diff", "home.yaml", "--packs", ".state/packs"];
    let (code, out, problems) = jukelet(&folder, &file);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        "home.yaml:21:34: screens.classic-tales/stories.name: \"Stories\" \
         (.state/packs/classic-tales/screens/stories.yaml:4:11) -> \"Tales\"\n\
         1 override in home.yaml.\n"
    );
    assert!(
        problems.contains(
            "screens.classic-tales/grimm.$remove: '$remove' is written with 'true' and nothing else; found 1"
        ),
        "{problems}"
    );

    // A document that is not YAML cannot be listed.
    std::fs::write(folder.join("home.yaml"), "screens: [\n").unwrap();
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        problems.contains("the overrides cannot be listed"),
        "{problems}"
    );
}

/// The program's own layer of managed values is gone (ADR 0044): what the node changes it writes into the household's
/// documents, which these commands read. A command line that still names a managed file is refused, and not read as
/// another configuration than a node runs.
#[test]
fn the_commands_have_no_managed_file() {
    let folder = folder("no-managed", HOUSEHOLD);
    for command in [
        &["config", "check", "."][..],
        &["config", "show", "."],
        &["config", "diff", "."],
        &["pack", "import", "handed", ".", "--state", ".state"],
    ] {
        let arguments = [command, &["--managed", ".state/managed.yaml"]].concat();
        let (code, out, said) = jukelet(&folder, &arguments);
        assert_eq!((code, out.as_str()), (Some(2), ""), "{said}");
        let named = command[..2].join(" ");
        assert!(
            said.starts_with(&format!(
                "jukelet: {named} has no option '--managed'\n\nUsage: "
            )),
            "{said}"
        );
    }
}

#[test]
fn a_wrong_command_line_shows_the_usage() {
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (code, out, said) = jukelet(here, &["config", "undo"]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        said.starts_with(
            "jukelet: there is no command 'config undo'\n\nUsage: jukelet config check"
        )
    );
    let (code, out, _) = jukelet(here, &["--help"]);
    assert!(code == Some(0) && out.starts_with("Usage: jukelet config check"));
}

/// A file name on Unix need not be Unicode; such an argument is refused in words.
#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let odd = std::ffi::OsStr::from_bytes(b"caf\xe9.d");
    let output = Command::new(env!("CARGO_BIN_EXE_jukelet"))
        .args(["config", "check"])
        .arg(odd)
        .output()
        .expect("the program starts");
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(said.contains("is not Unicode text"), "{said}");
}

/// Something that answers the three queries `status` makes as a node does, on a port of this machine. The
/// node's own side of these queries is tested with the server; this is the program's reading of the answers.
fn answering(answers: &'static [(&'static str, &'static str, &'static str)]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut first = String::new();
            BufReader::new(&stream).read_line(&mut first).unwrap();
            let path = first.split(' ').nth(1).unwrap_or_default();
            let (status, body) = (answers.iter())
                .find(|(asked, _, _)| *asked == path)
                .map_or(
                    ("404 Not Found", "{\"message\":\"unknown\"}"),
                    |(_, status, body)| (*status, *body),
                );
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    address
}

#[test]
fn status_says_what_a_running_node_has_and_does() {
    let node = answering(&[
        (
            "/api/v1/queries/node.overview",
            "200 OK",
            r#"{"surfaces":["deck"],"outputs":["speaker/kitchen","speaker/speaker-a"],"default-output":"speaker/kitchen","station-details":[{"station":"kitchen","output":"speaker/kitchen","surfaces":["deck"]},{"station":"speaker-a","output":"local/speaker","surfaces":[]}],"requests":[{"source":"files","requests":0},{"source":"radio","requests":1},{"source":"stream","requests":1204,"wait-s":30}]}"#,
        ),
        (
            "/api/v1/queries/surface.screen?surface=deck",
            "200 OK",
            r#"{"screen":"stories","name":"Bajki","rows":4,"columns":8,"page":1,"pages":3,"keys":[],"long-press-ms":600,"double-press-ms":300}"#,
        ),
        (
            "/api/v1/queries/playback.now-playing?output=speaker/kitchen",
            "200 OK",
            r#"{"output":"speaker/kitchen","now":{"item":"itm_01hq3v8k2m9x7c4t6b5n0d1f2g","title":"Kind of Blue","state":"paused"}}"#,
        ),
        (
            "/api/v1/queries/playback.now-playing?output=speaker/speaker-a",
            "503 Service Unavailable",
            r#"{"kind":"unavailable","message":"there is no output 'speaker/speaker-a'"}"#,
        ),
    ]);
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (code, out, problems) = jukelet(here, &["status", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        format!(
            "A Jukelet node answers at {node}.\n\n\
             Surfaces:\n  deck: the screen \"Bajki\" (stories), page 2 of 3, on 32 keys in 4 rows\n\n\
             Outputs:\n  speaker/kitchen: paused, \"Kind of Blue\"\n  \
             speaker/speaker-a: the node refused playback.now-playing: there is no output 'speaker/speaker-a'\n\n\
             Sources:\n  files: 0 requests of its service\n  radio: 1 request of its service\n  \
             stream: 1204 requests of its service, which asks to wait 30 s more; the source is not asked until \
             then\n\n\
             A press on a surface of the station kitchen plays on speaker/kitchen.\n\
             A press on a surface of the station speaker-a plays on local/speaker, which is not attached.\n\
             The node keeps no changes of its configuration: it was started without a place for them.\n"
        )
    );

    // Nothing listens, or what listens is no node.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let (code, out, problems) = jukelet(here, &["status", "--node", &closed]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        problems.starts_with(&format!("jukelet: no node answers at {closed}: ")),
        "{problems}"
    );
    // Something that takes the connection and never answers is waited for five seconds, not for ever.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = silent.local_addr().unwrap().to_string();
    let asked = std::time::Instant::now();
    let (code, _, problems) = jukelet(here, &["status", "--node", &at]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        format!("jukelet: the node at {at} did not answer node.overview within 5s\n")
    );
    assert!(asked.elapsed() < std::time::Duration::from_secs(15));
    drop(silent);
    let (_, _, problems) = jukelet(here, &["status", "--node", "nowhere"]);
    assert!(
        problems.starts_with("jukelet: no node answers at nowhere: "),
        "{problems}"
    );

    let other = answering(&[(
        "/api/v1/queries/node.overview",
        "200 OK",
        "<html>hello</html>",
    )]);
    let (code, _, problems) = jukelet(here, &["status", "--node", &other]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        format!("jukelet: what answers at {other} is not a Jukelet node\n")
    );
}

/// A folder below the configuration folder that the program may not read is passed over, and every command
/// that reads the configuration says so: a document in it is not part of what is checked, shown or compared.
#[cfg(unix)]
#[test]
fn a_folder_that_was_passed_over_is_named() {
    use std::os::unix::fs::PermissionsExt;

    let folder = folder("passed-over", HOUSEHOLD);
    let below = folder.join("lost+found");
    std::fs::create_dir(&below).unwrap();
    std::fs::set_permissions(&below, std::fs::Permissions::from_mode(0o000)).unwrap();
    let may_read = std::fs::read_dir(&below).is_ok();
    let said: Vec<(Option<i32>, String, String)> = ["check", "show", "diff"]
        .iter()
        .map(|action| jukelet(&folder, &["config", action, "."]))
        .collect();
    std::fs::set_permissions(&below, std::fs::Permissions::from_mode(0o755)).unwrap();
    if may_read {
        // Whoever runs this test may read everything, as root does; there is nothing to try then.
        return;
    }
    for (code, _, notes) in said {
        assert_eq!(code, Some(0), "{notes}");
        assert!(
            notes.starts_with(
                "jukelet: ./lost+found: the folder cannot be read and is passed over: "
            ),
            "{notes}"
        );
    }
}

/// The manifest of a made-up pack.
const PACK_MANIFEST: &str = "\
schema: 1
id: classic-tales
name: { en: Classic fairy tales, pl: Klasyczne bajki }
version: 1.2.0
licence: CC0-1.0
requires:
  plugins:
    - { id: podcasts, version: \">=0.4\" }
provides:
  screens: [stories]
";

/// A document of the made-up pack: screens that refer to each other, to a collection and a tree of the pack, and to
/// items by their identifiers.
const PACK_SCREENS: &str = "\
schema: 1
screens:
  stories:
    name: Stories
    placements:
      grimm: { order: 10, label: Grimm, screen: grimm }
      tales: { order: 20, label: All tales, explore: tales }
  grimm:
    name: Grimm
    placements:
      wolf: { order: 10, label: The wolf, item: itm_0000000000000000000000000a }
      ours: { order: 20, label: Ours, collection: ours }
      back: { order: 30, action: nav.back }
";

const PACK_MORE: &str = "\
schema: 1
collections:
  ours: { name: Ours, static: [itm_0000000000000000000000000a, itm_0000000000000000000000000b] }
trees:
  tales:
    roots:
      - { key: grimm, name: Grimm, items: [itm_0000000000000000000000000a] }
";

/// A folder of a test with a pack in it, `classic-tales`, made of these files.
fn pack(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-packs")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    for (file, text) in files {
        let path = folder.join("classic-tales").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

/// Puts the made-up pack into the folder of packs of the state folder `.state` of a test's folder, as an import does.
fn import_the_pack(folder: &Path) {
    for (file, text) in [
        ("pack.yaml", PACK_MANIFEST),
        ("screens/stories.yaml", PACK_SCREENS),
        ("more.yml", PACK_MORE),
    ] {
        let path = folder.join(".state/packs/classic-tales").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn pack_check_says_whether_a_pack_may_be_imported() {
    let folder = pack(
        "valid",
        &[
            ("pack.yaml", PACK_MANIFEST),
            ("screens/stories.yaml", PACK_SCREENS),
            ("more.yml", PACK_MORE),
            // Series of feeds, which the household's source of the plugin plays.
            (
                "series.yaml",
                "\
schema: 1
series:
  grimm: { name: Grimm, recipe: { from: { source: podcasts, uri: \"https://feeds.example/grimm.xml\" } } }
  andersen: { name: Andersen, recipe: { from: { source: podcasts, uri: \"https://feeds.example/andersen.xml\" } } }
",
            ),
            // A name that starts with a dot is passed over, as in a household's configuration.
            (".draft.yaml", "not: [a document"),
        ],
    );
    assert_eq!(
        jukelet(&folder, &["pack", "check", "classic-tales"]),
        (
            Some(0),
            "\
The pack classic-tales 1.2.0 is valid: 2 screens, 2 series, 1 collection, 1 tree.
It plays from the household's source of the plugin 'podcasts' what it names there: \
'https://feeds.example/andersen.xml' and 'https://feeds.example/grimm.xml'.
"
            .into(),
            String::new()
        )
    );
}

#[test]
fn the_config_commands_read_the_packs_imported_in_their_namespaces() {
    let folder = folder("packs", HOUSEHOLD);
    import_the_pack(&folder);
    let arguments = ["config", "check", ".", "--packs", ".state/packs"];
    let (code, _, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    // What the household says of a pack that is not there is noted, and is no problem.
    let settings = folder.join("packs.yaml");
    std::fs::write(
        &settings,
        "schema: 1\npacks:\n  classic-tale: { sources: {} }\n",
    )
    .unwrap();
    let (code, _, notes) = jukelet(&folder, &arguments);
    assert_eq!(
        (code, notes.as_str()),
        (
            Some(0),
            "jukelet: `packs.classic-tale` is said of the pack 'classic-tale', and there is no such pack: nothing reads \
             it until there is\n"
        )
    );
    std::fs::remove_file(settings).unwrap();

    let arguments = [
        "config",
        "show",
        ".",
        "--packs",
        ".state/packs",
        "--origins",
    ];
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    let lines: Vec<&str> = out.lines().collect();
    assert!(
        lines.contains(
            &"screens.classic-tales/stories.placements.grimm.screen: \"classic-tales/grimm\"  \
              # packs: .state/packs/classic-tales/screens/stories.yaml:6:49"
        ),
        "{out}"
    );
    assert!(
        lines.contains(
            &"screens.classic-tales/stories.placements.tales.explore: \"classic-tales/tales\"  \
              # packs: .state/packs/classic-tales/screens/stories.yaml:7:54"
        ),
        "{out}"
    );

    // A pack that says what a pack may not is refused where it says it; a node would leave it out.
    std::fs::write(
        folder.join(".state/packs/classic-tales/more.yml"),
        PACK_MORE.replace("ours: { name", "ours: { $remove: true, name"),
    )
    .unwrap();
    let arguments = ["config", "check", ".", "--packs", ".state/packs"];
    let (code, _, problems) = jukelet(&folder, &arguments);
    assert_eq!(code, Some(1));
    assert!(
        problems.starts_with(".state/packs/classic-tales/more.yml:3:"),
        "{problems}"
    );
    assert!(
        problems.ends_with("; a node would leave out the pack 'classic-tales' and run the rest\n"),
        "{problems}"
    );

    // What is no pack is not said to be one.
    std::fs::write(folder.join(".state/packs/notes.txt"), "not a pack").unwrap();
    let (code, _, problems) = jukelet(&folder, &arguments);
    assert_eq!(code, Some(1));
    assert!(
        problems.ends_with(
            "; a node would leave out the pack 'classic-tales', read no pack from '.state/packs/notes.txt' and \
             run the rest\n"
        ),
        "{problems}"
    );
}

#[test]
fn pack_check_refuses_what_a_pack_may_not_say() {
    let check = |name: &str, extra: &[(&str, &str)]| {
        let mut files = vec![
            ("pack.yaml", PACK_MANIFEST),
            ("screens/stories.yaml", PACK_SCREENS),
            ("more.yml", PACK_MORE),
        ];
        files.extend_from_slice(extra);
        let folder = pack(name, &files);
        let (code, out, said) = jukelet(&folder, &["pack", "check", "classic-tales"]);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{said}");
        said
    };

    // A kind of entity that a pack may not have: the household's own.
    let kinds = "\
schema: 1
profiles:
  kids: { name: Kids, home: stories }
http-requests:
  ping: { url: \"http://example.invalid/\" }
";
    assert_eq!(
        check("kinds", &[("kinds.yaml", kinds)]),
        "\
classic-tales/kinds.yaml:4:1: http-requests: a pack cannot have 'http-requests': it sends nothing over the network
classic-tales/kinds.yaml:2:1: profiles: a pack cannot have 'profiles': the household attaches what a pack provides to \
its own profiles
2 problems; the pack cannot be imported
"
    );

    // An entity outside the pack's namespace.
    let outside = "\
schema: 1
screens:
  other-pack/music: { name: Music }
";
    assert_eq!(
        check("outside", &[("outside.yaml", outside)]),
        "\
classic-tales/outside.yaml:3:3: screens.other-pack/music: a pack writes its keys without a namespace, as 'music': the \
node puts them in the pack's own
1 problem; the pack cannot be imported
"
    );

    // A reference to an entity of the household's, and to a plugin the pack does not require: it names the plugin of
    // the source it plays from, one it requires.
    let household = "\
schema: 1
screens:
  extra:
    name: Extra
    placements:
      home: { order: 10, screen: home }
      radio: { order: 20, item: { source: radio, uri: \"radio:station/1\" } }
      grimm: { order: 30, item: { source: podcasts, uri: \"https://feeds.example/grimm.xml\" } }
";
    assert_eq!(
        check("household", &[("extra.yaml", household)]),
        "\
classic-tales/extra.yaml:7:43: screens.extra.placements.radio.item.source: the pack requires no plugin 'radio': a pack \
names the plugin of an item's source, one that its manifest requires (`requires.plugins`), and the node plays the item \
from the household's source of it
classic-tales/extra.yaml:6:34: screens.extra.placements.home.screen: there is no screen 'home'
2 problems; the pack cannot be imported
"
    );

    // A rule template that names what the household defines, which a rule of the household would then do.
    let template = "\
schema: 1
rule-templates:
  bedtime:
    parameters: { at: { type: time } }
    rule:
      when: { time: $at }
      then:
        - { do: http.request, with: { request: front-door } }
        - { do: volume.set, with: { percent: 100 } }
        - { do: mode.start, with: { mode: household-mode } }
";
    assert_eq!(
        check("template", &[("bedtime.yaml", template)]),
        "\
classic-tales/bedtime.yaml:8:17: rule-templates.bedtime.rule.then.0.do: a pack's template cannot send an HTTP \
request: a pack sends nothing over the network, and the requests are the household's
classic-tales/bedtime.yaml:10:43: rule-templates.bedtime.rule.then.2.with.mode: there is no mode 'household-mode' in \
modes
2 problems; the pack cannot be imported
"
    );

    // A template that cannot be made into a rule, whatever its hole holds: the pack cannot be read whole into the
    // model, and what else is wrong with it is still said.
    let cover = "\
schema: 1
rule-templates:
  cover:
    parameters: { n: { type: number, min: 1 } }
    rule: { if: { at-least: { count: $n } }, then: [{ restrict: { play: deny } }] }
scenes:
  bad:
    steps:
      - { do: http.request, with: { request: front-door } }
      - { do: profile.switch, with: { profile: parent } }
screens:
  extra:
    name: Extra
    placements:
      home: { order: 10, screen: home }
      music: { order: 20, explore: files/Music }
";
    assert_eq!(
        check("cover", &[("cover.yaml", cover)]),
        "\
classic-tales/cover.yaml:5:19: rule-templates.cover.rule.if.at-least: invalid type: map, expected i64 (checked with 1, \
a number, in `$n`)
classic-tales/cover.yaml:7:3: scenes.bad.steps[0].with.request: there is no request 'front-door' in http-requests
classic-tales/cover.yaml:7:3: scenes.bad.steps[1].with.profile: there is no profile 'parent'
classic-tales/cover.yaml:15:34: screens.extra.placements.home.screen: there is no screen 'home'
classic-tales/cover.yaml:16:36: screens.extra.placements.music.explore: there is no tree 'files' in the pack: a pack \
explores only its own trees, as a source's tree is the household's library
5 problems; the pack cannot be imported
"
    );

    // A key that the schema does not know, in the manifest and in a document.
    let folder = pack(
        "unknown",
        &[
            (
                "pack.yaml",
                &format!("{PACK_MANIFEST}attach-suggestion: {{ profile-template: child }}\n"),
            ),
            (
                "screens/stories.yaml",
                &PACK_SCREENS.replace("label: Grimm,", "label: Grimm, colour: red,"),
            ),
            ("more.yml", PACK_MORE),
        ],
    );
    let (code, out, said) = jukelet(&folder, &["pack", "check", "classic-tales"]);
    assert_eq!((code, out.as_str()), (Some(1), ""), "{said}");
    let said: Vec<&str> = said.lines().collect();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[0].starts_with(
            "classic-tales/pack.yaml:11:1: attach-suggestion: unknown field `attach-suggestion`, expected one of"
        ),
        "{said:?}"
    );
    assert!(
        said[1].starts_with(
            "classic-tales/screens/stories.yaml:6:41: screens.stories.placements.grimm.colour: unknown field `colour`"
        ),
        "{said:?}"
    );
    assert_eq!(said[2], "2 problems; the pack cannot be imported");

    // What the manifest says the pack provides is in it.
    let missing = PACK_MANIFEST.replace("screens: [stories]", "screens: [stories, music]");
    let folder = pack(
        "provides",
        &[
            ("pack.yaml", &missing),
            ("screens/stories.yaml", PACK_SCREENS),
            ("more.yml", PACK_MORE),
        ],
    );
    assert_eq!(
        jukelet(&folder, &["pack", "check", "classic-tales"]),
        (
            Some(1),
            String::new(),
            "\
classic-tales/pack.yaml:10:22: provides.screens.1: the pack defines no screen 'music'
1 problem; the pack cannot be imported
"
            .into()
        )
    );
}

#[test]
fn pack_check_needs_a_folder_with_a_manifest() {
    let folder = pack(
        "no-manifest",
        &[
            ("screens/stories.yaml", PACK_SCREENS),
            ("more.yml", PACK_MORE),
        ],
    );
    assert_eq!(
        jukelet(&folder, &["pack", "check", "classic-tales"]),
        (
            Some(1),
            String::new(),
            "\
classic-tales: the pack has no manifest: pack.yaml at the top of its folder
1 problem; the pack cannot be imported
"
            .into()
        )
    );
    let folder = pack("only-a-manifest", &[("pack.yaml", PACK_MANIFEST)]);
    let (code, _, said) = jukelet(&folder, &["pack", "check", "classic-tales"]);
    assert_eq!(code, Some(1));
    assert!(
        said.starts_with(
            "classic-tales: the pack has no configuration document (*.yaml, *.yml) besides its manifest, pack.yaml\n"
        ),
        "{said}"
    );
    // A document that is not YAML is said alone: what it defines would be missed by the rest.
    let folder = pack(
        "not-yaml",
        &[
            ("pack.yaml", PACK_MANIFEST),
            ("screens/stories.yaml", PACK_SCREENS),
            ("more.yml", "schema: 1\ncollections: [ours\n"),
        ],
    );
    let (code, _, said) = jukelet(&folder, &["pack", "check", "classic-tales"]);
    assert_eq!(code, Some(1));
    assert!(said.starts_with("classic-tales/more.yml:"), "{said}");
    assert!(
        said.ends_with("\n1 problem; the pack cannot be imported\n"),
        "{said}"
    );
    let (code, _, said) = jukelet(&folder, &["pack", "check", "classic-tales/pack.yaml"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        said,
        "\
classic-tales/pack.yaml: a pack is a folder with its manifest, pack.yaml, at the top
1 problem; the pack cannot be imported
"
    );
}

#[cfg(unix)]
#[test]
fn pack_check_reads_only_the_files_inside_the_pack() {
    let files = [
        ("pack.yaml", PACK_MANIFEST),
        ("screens/stories.yaml", PACK_SCREENS),
        ("more.yml", PACK_MORE),
    ];
    let check = |folder: &Path| {
        let (code, out, said) = jukelet(folder, &["pack", "check", "classic-tales"]);
        assert_eq!((code, out.as_str()), (Some(1), ""), "{said}");
        said
    };

    // Links to a document and to a folder outside the pack, which are not read.
    let folder = pack("links", &files);
    let outside = folder.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(
        outside.join("b.yaml"),
        "schema: 1\nscreens:\n  b: { name: B }\n",
    )
    .unwrap();
    let pack_at = folder.join("classic-tales");
    std::os::unix::fs::symlink(outside.join("b.yaml"), pack_at.join("b.yaml")).unwrap();
    std::os::unix::fs::symlink(&outside, pack_at.join("more")).unwrap();
    assert_eq!(
        check(&folder),
        "\
classic-tales/b.yaml: a link, which a pack does not have: everything of a pack is in its folder
classic-tales/more: a link, which a pack does not have: everything of a pack is in its folder
2 problems; the pack cannot be imported
"
    );

    // A hard link to a document outside the pack, and one to a recording: a file with another name, which may be
    // outside, is not read.
    let folder = pack("hard-links", &files);
    let outside = folder.join("outside.yaml");
    std::fs::write(&outside, "schema: 1\nscreens:\n  b: { name: B }\n").unwrap();
    std::fs::hard_link(&outside, folder.join("classic-tales/b.yaml")).unwrap();
    std::fs::write(folder.join("tale.ogg"), "OggS").unwrap();
    std::fs::hard_link(
        folder.join("tale.ogg"),
        folder.join("classic-tales/tale.ogg"),
    )
    .unwrap();
    assert_eq!(
        check(&folder),
        "\
classic-tales/b.yaml: a file with another name too (a hard link), which may be outside the pack: everything of a pack \
is in its folder
classic-tales/tale.ogg: a file with another name too (a hard link), which may be outside the pack: everything of a \
pack is in its folder
2 problems; the pack cannot be imported
"
    );

    // A named pipe in the place of the manifest, which is not waited on.
    let folder = pack("pipe", &files[1..]);
    let made = std::process::Command::new("mkfifo")
        .arg(folder.join("classic-tales/pack.yaml"))
        .status()
        .unwrap();
    assert!(made.success());
    assert_eq!(
        check(&folder),
        "\
classic-tales/pack.yaml: neither a file nor a folder, which is all a pack has
1 problem; the pack cannot be imported
"
    );

    // A document larger than a pack's documents may be, and files larger together than a pack may be: a file of 256
    // MiB that takes no room on the disk, as nothing is written in it.
    let folder = pack("large", &files);
    let large = format!("{PACK_MORE}#{}\n", "x".repeat(1 << 20));
    std::fs::write(folder.join("classic-tales/more.yml"), &large).unwrap();
    let recording = std::fs::File::create(folder.join("classic-tales/tale.ogg")).unwrap();
    recording.set_len(256 << 20).unwrap();
    let together = PACK_MANIFEST.len() + PACK_SCREENS.len() + large.len() + (256 << 20);
    assert_eq!(
        check(&folder),
        format!(
            "\
classic-tales/more.yml: the document has {} bytes, more than the 1048576 a document of a pack may have
classic-tales: the pack's files have {together} bytes together, more than the 268435456 a pack may have
2 problems; the pack cannot be imported
",
            large.len()
        )
    );
}

/// `config schema` prints this program's schema without asking a node, whole as the generated file writes it or one
/// section; with `--node` it prints what that node answers, which may be of another build.
#[test]
fn config_schema_prints_this_programs_schema_or_a_nodes() {
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/config.json");
    let (code, out, problems) = jukelet(here, &["config", "schema"]);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    assert_eq!(out, std::fs::read_to_string(file).unwrap());

    let (code, out, problems) = jukelet(here, &["config", "schema", "--section", "rules"]);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    let rules: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        rules,
        jukelet_host::config::schema::section("rules").unwrap()
    );

    let (code, out, problems) = jukelet(here, &["config", "schema", "--section", "cards"]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        problems.starts_with("jukelet: a configuration has no section 'cards'; its sections are "),
        "{problems}"
    );
    assert!(problems.contains("rules"), "{problems}");

    // A node whose schema differs from this program's: the whole of another version, and a section of this program's
    // version, which a node never answers beside the other but which shows when the note is left out.
    let ours = env!("CARGO_PKG_VERSION");
    let node = answering(&[
        (
            "/api/v1/queries/config.schema",
            "200 OK",
            r#"{"title":"the node's whole","x-jukelet-version":"0.0.1-other"}"#,
        ),
        (
            "/api/v1/queries/config.schema?section=rules",
            "200 OK",
            concat!(
                r#"{"description":"the node's rules","x-jukelet-version":""#,
                env!("CARGO_PKG_VERSION"),
                r#""}"#
            ),
        ),
        (
            "/api/v1/queries/config.schema?section=cards",
            "400 Bad Request",
            r#"{"kind":"validation","message":"a configuration has no section 'cards'","reason":"no-such-section"}"#,
        ),
    ]);
    let (code, out, problems) = jukelet(here, &["config", "schema", "--node", &node]);
    assert_eq!(code, Some(0));
    assert_eq!(
        problems,
        format!(
            "jukelet: the node runs Jukelet 0.0.1-other and this program is of {ours}; the schema is the node's\n"
        )
    );
    let whole: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(whole["title"], "the node's whole");
    let arguments = ["config", "schema", "--section", "rules", "--node", &node];
    let (code, out, problems) = jukelet(here, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    let rules: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(rules["description"], "the node's rules");
    let arguments = ["config", "schema", "--node", &node, "--section", "cards"];
    let (code, out, problems) = jukelet(here, &arguments);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        problems,
        "jukelet: the node refused config.schema: a configuration has no section 'cards'\n"
    );
}

#[test]
fn counters_reset_asks_the_node_and_says_what_it_answered() {
    let node = answering(&[("/api/v1/commands/counters.reset", "200 OK", "null")]);
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let arguments = [
        "counters",
        "reset",
        "stories-today",
        "--profile",
        "mia",
        "--node",
        &node,
    ];
    let (code, out, problems) = jukelet(here, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(out, "The count of stories-today for mia is 0 for today.\n");

    let refusing = answering(&[(
        "/api/v1/commands/counters.reset",
        "400 Bad Request",
        r#"{"kind":"validation","message":"the household has no counter 'stories-today'","reason":"no-such-counter"}"#,
    )]);
    let arguments = [
        "counters",
        "reset",
        "stories-today",
        "--profile",
        "mia",
        "--node",
        &refusing,
    ];
    let (code, _, problems) = jukelet(here, &arguments);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node refused counters.reset: the household has no counter 'stories-today'\n"
    );
}

#[test]
fn audit_log_prints_the_trail_page_by_page_and_says_a_refusal() {
    let node = answering(&[
        (
            "/api/v1/queries/audit.log",
            "200 OK",
            r#"{"entries":[{"position":1,"at":"2026-12-11T19:00:00Z","confidence":"trusted","who":{"kind":"local"},"what":{"kind":"config-changed","edits":[{"set":{"path":["screens","stories","name"]}}]}}],"more-after":1}"#,
        ),
        (
            "/api/v1/queries/audit.log?after=1",
            "200 OK",
            r#"{"entries":[{"position":2,"at":"2026-12-11T19:05:00Z","who":{"kind":"user","name":"mum"},"what":{"kind":"signed-in","source":"spotify","account":"family"}}]}"#,
        ),
    ]);
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (code, out, problems) = jukelet(here, &["audit", "log", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        "1  2026-12-11T19:00:00Z  this machine: changed the configuration: set screens.stories.name\n\
         2  2026-12-11T19:05:00Z  the user mum: signed in the account family of the source spotify\n"
    );

    // A node whose answer does not read on is not asked the same for ever.
    let stuck = answering(&[
        (
            "/api/v1/queries/audit.log",
            "200 OK",
            r#"{"entries":[],"more-after":1}"#,
        ),
        (
            "/api/v1/queries/audit.log?after=1",
            "200 OK",
            r#"{"entries":[],"more-after":1}"#,
        ),
    ]);
    let (code, _, problems) = jukelet(here, &["audit", "log", "--node", &stuck]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node answered audit.log after 1 with more after 1, which does not read on\n"
    );

    let empty = answering(&[("/api/v1/queries/audit.log", "200 OK", r#"{"entries":[]}"#)]);
    let (code, out, _) = jukelet(here, &["audit", "log", "--node", &empty]);
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "The audit trail has nothing yet.\n")
    );

    let refusing = answering(&[(
        "/api/v1/queries/audit.log",
        "403 Forbidden",
        r#"{"kind":"permission","message":"'audit.log' needs the permission to administer the node","reason":"administration-needed"}"#,
    )]);
    let (code, _, problems) = jukelet(here, &["audit", "log", "--node", &refusing]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node refused audit.log: 'audit.log' needs the permission to administer the node\n"
    );
}

/// Two pages of Mia's history as `history.list` answers them, the second after the first's last play.
const HISTORY: &[(&str, &str, &str)] = &[
    (
        "/api/v1/queries/history.list?profile=mia&from=2026-12-01&to=2026-12-03",
        "200 OK",
        r#"{"state":"recorded","plays":[{"position":1,"session":"ses_00000000000000000000000001","item":"itm_00000000000000000000000002","title":"Sam, the fireman","output":"living-room","station":"hall","origin":{"kind":"device"},"started":"2026-12-03T17:00:00Z","confidence":"trusted","date":"2026-12-03","end":{"at":"2026-12-03T17:03:07Z","heard-ms":187000,"finished":true}}],"more-after":2}"#,
    ),
    (
        "/api/v1/queries/history.list?profile=mia&from=2026-12-01&to=2026-12-03&after=2",
        "200 OK",
        r#"{"state":"recorded","plays":[{"position":3,"session":"ses_00000000000000000000000003","item":"itm_00000000000000000000000004","title":"Lullaby","output":"living-room","origin":{"kind":"rule","rule":"bedtime"},"started":"2026-12-03T19:00:00Z","confidence":"uncertain","date":"2026-12-03"}]}"#,
    ),
];

/// `history list` prints a profile's plays page by page, a line a play; `history export` writes the same plays as CSV
/// or JSON, and a refusal of the node is said.
#[test]
fn history_lists_and_exports_a_profiles_plays_page_by_page() {
    let node = answering(HISTORY);
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let period = [
        "--profile",
        "mia",
        "--from",
        "2026-12-01",
        "--to",
        "2026-12-03",
    ];
    let list: Vec<&str> = ["history", "list"].iter().chain(&period).copied().collect();
    let (code, out, problems) = jukelet(here, &[&list[..], &["--node", &node]].concat());
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        "1  2026-12-03T17:00:00Z  Sam, the fireman on living-room at hall, pressed on the device; heard 3:07, finished\n\
         3  2026-12-03T19:00:00Z (time uncertain)  Lullaby on living-room, played by the rule bedtime; no end recorded\n"
    );

    let export: Vec<&str> = ["history", "export"]
        .iter()
        .chain(&period)
        .copied()
        .collect();
    let csv = [&export[..], &["--format", "csv", "--node", &node]].concat();
    let (code, out, problems) = jukelet(here, &csv);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        "position,session,started,confidence,date,item,title,output,station,origin,rule,ended,heard-ms,finished\r\n\
         1,ses_00000000000000000000000001,2026-12-03T17:00:00Z,trusted,2026-12-03,itm_00000000000000000000000002,\
         \"Sam, the fireman\",living-room,hall,device,,2026-12-03T17:03:07Z,187000,true\r\n\
         3,ses_00000000000000000000000003,2026-12-03T19:00:00Z,uncertain,2026-12-03,itm_00000000000000000000000004,\
         Lullaby,living-room,,rule,bedtime,,,\r\n"
    );

    let json = [&export[..], &["--format", "json", "--node", &node]].concat();
    let (code, out, problems) = jukelet(here, &json);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    let plays: Vec<jukelet_api::history::Play> = serde_json::from_str(&out).unwrap();
    let positions: Vec<u64> = plays.iter().map(|play| play.position).collect();
    assert_eq!(positions, [1, 3]);

    let (code, _, problems) = jukelet(
        here,
        &["history", "export", "--profile", "mia", "--node", &node],
    );
    assert_eq!(code, Some(2));
    assert!(
        problems.contains("history export needs --format csv or --format json"),
        "{problems}"
    );

    let refusing = answering(&[(
        "/api/v1/queries/history.list?profile=dad",
        "400 Bad Request",
        r#"{"kind":"validation","message":"the household has no profile 'dad'","reason":"no-such-profile"}"#,
    )]);
    let (code, _, problems) = jukelet(
        here,
        &["history", "list", "--profile", "dad", "--node", &refusing],
    );
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node refused history.list: the household has no profile 'dad'\n"
    );

    // Plays without a date that the period left out are said: after the plays by `list`, and beside the file by
    // `export`, which writes the plays alone.
    let undated = answering(&[(
        "/api/v1/queries/history.list?profile=mia&from=2026-12-01",
        "200 OK",
        r#"{"state":"recorded","plays":[],"undated":2}"#,
    )]);
    let asked = [
        "--profile",
        "mia",
        "--from",
        "2026-12-01",
        "--node",
        &undated,
    ];
    let (code, out, problems) = jukelet(here, &[&["history", "list"][..], &asked].concat());
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        "The history of mia has no plays.\n2 plays from before the node read the clock have no date and are left out \
         of the period; without --from and --to they are listed.\n"
    );
    let csv = [&["history", "export", "--format", "csv"][..], &asked].concat();
    let (code, out, said) = jukelet(here, &csv);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(
        out,
        "position,session,started,confidence,date,item,title,output,station,origin,rule,ended,heard-ms,finished\r\n"
    );
    assert!(
        said.contains("2 plays from before the node read the clock"),
        "{said}"
    );

    let empty = answering(&[(
        "/api/v1/queries/history.list?profile=dad",
        "200 OK",
        r#"{"state":"not-recorded","plays":[]}"#,
    )]);
    let (code, out, _) = jukelet(
        here,
        &["history", "list", "--profile", "dad", "--node", &empty],
    );
    assert_eq!(
        (code, out.as_str()),
        (
            Some(0),
            "The history of dad is not recorded now.\nThe history of dad has no plays.\n"
        )
    );
}

/// `history delete` needs --yes before it asks the node; it says how much the node deleted, of the plays and of their
/// totals, and what still holds it, stops at a node that does not read on, and says a refusal.
#[test]
fn history_delete_needs_yes_and_says_what_was_deleted_and_what_was_not() {
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (code, out, problems) = jukelet(
        here,
        &[
            "history",
            "delete",
            "--profile",
            "mia",
            "--node",
            "127.0.0.1:9",
        ],
    );
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        problems.contains(
            "history delete deletes the history of mia for good, and needs --yes to say so"
        ),
        "{problems}"
    );

    let node = answering(&[(
        "/api/v1/commands/history.delete",
        "200 OK",
        r#"{"entries":4,"days":3}"#,
    )]);
    let asked = [
        "history",
        "delete",
        "--profile",
        "mia",
        "--from",
        "2026-12-01",
        "--to",
        "2026-12-03",
        "--yes",
        "--node",
        &node,
    ];
    let (code, out, notes) = jukelet(here, &asked);
    assert_eq!(code, Some(0), "{notes}");
    assert_eq!(
        out,
        "The history of mia from 2026-12-01 to 2026-12-03 is deleted: 4 entries, a start and an end of each play, and \
         the totals of 3 days.\n"
    );
    assert!(
        notes.contains("- the backups made with jukeletd backup and the exports")
            && notes.contains("the log of the rules")
            && notes.contains("how many entries the history ever had"),
        "{notes}"
    );

    // A period whose plays the household's retention erased has only its totals left.
    let totals = answering(&[(
        "/api/v1/commands/history.delete",
        "200 OK",
        r#"{"entries":0,"days":1}"#,
    )]);
    let (code, out, notes) = jukelet(
        here,
        &[
            "history",
            "delete",
            "--profile",
            "mia",
            "--from",
            "2025-12-01",
            "--to",
            "2025-12-01",
            "--yes",
            "--node",
            &totals,
        ],
    );
    assert_eq!(code, Some(0), "{notes}");
    assert_eq!(
        out,
        "The history of mia from 2025-12-01 to 2025-12-01 is deleted: it had no plays left, and the totals of 1 day \
         were deleted.\n"
    );

    let stuck = answering(&[(
        "/api/v1/commands/history.delete",
        "200 OK",
        r#"{"entries":1000,"more-after":1000}"#,
    )]);
    let (code, _, problems) = jukelet(
        here,
        &[
            "history",
            "delete",
            "--profile",
            "mia",
            "--yes",
            "--node",
            &stuck,
        ],
    );
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node answered history.delete after 1000 with more after 1000, which does not read on\n"
    );

    let refusing = answering(&[(
        "/api/v1/commands/history.delete",
        "400 Bad Request",
        r#"{"kind":"validation","message":"the household has no profile 'dad'","reason":"no-such-profile"}"#,
    )]);
    let (code, _, problems) = jukelet(
        here,
        &[
            "history",
            "delete",
            "--profile",
            "dad",
            "--yes",
            "--node",
            &refusing,
        ],
    );
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node refused history.delete: the household has no profile 'dad'\n"
    );
}

/// What a node with two outputs and three sources answers `node.compatibility`.
const MATRIX: &str = r#"{"sources":[{"source":"files","items":5,"undescribed":0,"forms":["local-file"]},{"source":"stream","items":3,"undescribed":2,"forms":["http-stream/https","service-uri/songs"]},{"source":"radio","items":0,"undescribed":0,"forms":[]},{"source":"shelf","items":0,"undescribed":1,"forms":[]}],"outputs":[{"output":"speaker/kitchen","services":[],"schemes":["http"],"local-files":false,"containers":["mp3"],"codecs":["mp3"]},{"output":"local/jack","services":["songs"],"schemes":["http","https"],"local-files":true,"containers":[],"codecs":[]}],"transformers":["file-server","stream-proxy"],"cells":[{"source":"files","output":"speaker/kitchen","plays":"some","playable":3,"opened":1,"through":["file-server"],"unplayable":[{"because":"encoding-not-supported","reason":"the output does not play the container ogg","items":1}]},{"source":"files","output":"local/jack","plays":"all","playable":5,"opened":0,"through":[],"unplayable":[]},{"source":"stream","output":"speaker/kitchen","plays":"none","playable":0,"opened":0,"through":[],"unplayable":[{"because":"service-not-supported","reason":"the output cannot play content of the service 'songs'","items":3}]},{"source":"stream","output":"local/jack","plays":"all","playable":3,"opened":0,"through":[],"unplayable":[]},{"source":"radio","output":"speaker/kitchen","plays":"unknown","playable":0,"opened":0,"through":[],"unplayable":[]},{"source":"radio","output":"local/jack","plays":"unknown","playable":0,"opened":0,"through":[],"unplayable":[]},{"source":"shelf","output":"speaker/kitchen","plays":"unknown","playable":0,"opened":0,"through":[],"unplayable":[]},{"source":"shelf","output":"local/jack","plays":"unknown","playable":0,"opened":0,"through":[],"unplayable":[]}]}"#;

/// What every printed matrix starts with.
fn matrix_head(node: &str) -> String {
    format!(
        "What the outputs of the node at {node} play of the items it knows of its sources.\n\
         An output's line is what its plugin declares. A source's line is what the node knows of it now:\n\
         the items its screens name and those listed lately, not all the source has.\n\n"
    )
}

/// `matrix` prints what `node.compatibility` answers: the sources, the outputs, the grid, and why not. The answer
/// printed here is one the API's types write, field for field.
#[test]
fn matrix_says_what_each_output_plays_of_each_source() {
    let read: jukelet_api::node::Compatible = serde_json::from_str(MATRIX).unwrap();
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        serde_json::from_str::<serde_json::Value>(MATRIX).unwrap(),
        "the answer of the test is what a node writes"
    );
    let node = answering(&[("/api/v1/queries/node.compatibility", "200 OK", MATRIX)]);
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (code, out, problems) = jukelet(here, &["matrix", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        matrix_head(&node)
            + "Sources:\n  \
             files: 5 items known, as local-file\n  \
             stream: 3 items known, as http-stream/https, service-uri/songs; 2 more placed, which the \
             source has not described\n  \
             radio: nothing of it is placed or listed\n  \
             shelf: 1 item placed, which the source has not described\n\n\
             Outputs:\n  \
             speaker/kitchen: fetches http; services: none; reads no files of the node; containers: mp3; \
             codecs: mp3\n  \
             local/jack: fetches http, https; services: songs; reads files of the node; containers: none named; \
             codecs: none named\n\n\
             Transformers: file-server, stream-proxy\n\n\
             \x20         speaker/kitchen  local/jack\n  \
             files   3 of 4           all 5\n  \
             stream  none of 3        all 3\n  \
             radio   ?                ?\n  \
             shelf   ?                ?\n\n  \
             files on speaker/kitchen: through file-server\n  \
             files on speaker/kitchen: 1 item opened and not played whole: a press plays or lists what is in it\n  \
             files on speaker/kitchen: 1 item not played: the output does not play the container ogg\n  \
             stream on speaker/kitchen: 3 items not played: the output cannot play content of the service \
             'songs'\n\n\
             ?: the node knows no item of the source that a press plays or refuses, so nothing can be said.\n"
    );

    // What a running node answers for the household of the host's tests, which the host's test of the server holds
    // it to: the command line prints the answer of a real node.
    let node = answering(&[(
        "/api/v1/queries/node.compatibility",
        "200 OK",
        include_str!("../../jukelet-host/tests/fixtures/compatibility.json"),
    )]);
    let (code, out, problems) = jukelet(here, &["matrix", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        matrix_head(&node)
            + "Sources:\n  \
             catalogue: 3 items known, as http-stream/http, http-stream/https, service-uri/spotify; 1 more \
             placed, which the source has not described\n\n\
             Outputs:\n  \
             browser/tab: fetches http, https; services: none; reads no files of the node; containers: none \
             named; codecs: none named\n\n\
             Transformers: none\n\n\
             \x20            browser/tab\n  \
             catalogue  2 of 3\n\n  \
             catalogue on browser/tab: 1 item not played: the output cannot play content of the service \
             'spotify'\n"
    );

    // A node that does not answer is said, and the program ends with 1.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let (code, out, problems) = jukelet(here, &["matrix", "--node", &closed]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(
        problems.starts_with("jukelet: no node answers at"),
        "{problems}"
    );
}

/// A household with a streaming service of two accounts, as a simulated source that asks for sign-ins.
const STREAMING: &str = "\
schema: 1
sources:
  streaming:
    plugin: simulated-source
    accounts:
      family: { label: \"The family's plan\" }
      kids: {}
    default-account: family
outputs:
  browser: { plugin: simulated-output }
stations:
  demo: { output: browser/tab, default-profile: family }
profiles:
  family: { name: Family, home: stories }
screens:
  stories: { name: Stories }
";

/// The plugins of a node whose one source is a simulated service; none of its accounts is signed in.
struct Service;

impl jukelet_host::node::Plugins for Service {
    fn source(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
    ) -> Result<Box<dyn jukelet_plugin_api::source::Source>, String> {
        let accounts = jukelet_plugin_simulators::Accounts::signed_in(&["family", "kids"]);
        accounts.run_out("family");
        accounts.run_out("kids");
        Ok(Box::new(
            jukelet_plugin_simulators::SimulatedSource::new(Vec::new()).with_accounts(accounts),
        ))
    }
    fn output(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
        host: Box<dyn jukelet_plugin_api::host_events::HostEvents>,
    ) -> Result<Box<dyn jukelet_plugin_api::output::Output>, String> {
        Ok(Box::new(jukelet_plugin_simulators::SimulatedOutput::new(
            Vec::new(),
            host,
        )))
    }
    fn surface(
        &self,
        _: &jukelet_domain::id::Slug,
        _: &jukelet_host::node::Settings,
        _: Box<dyn jukelet_plugin_api::host_events::HostEvents>,
    ) -> Result<Box<dyn jukelet_plugin_api::surface::Surface>, String> {
        Err("this node has no surfaces".into())
    }
}

/// The program against a node: an account is signed in with what a person brings back from the service, typed and
/// not given on the command line, and the notices say what is left to do.
#[test]
fn accounts_are_signed_in_through_a_running_node() {
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), |_| {
        let config = jukelet_host::config::parse(STREAMING, "home.yaml").expect("valid");
        let node = jukelet_host::node::Node::start(&config, &Service, None)?;
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let here = Path::new(env!("CARGO_TARGET_TMPDIR"));

    let (code, out, problems) = jukelet(here, &["accounts", "notices", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        out,
        "the account 'family' of the source 'streaming' is not signed in: its tiles play nothing until someone \
         signs in again\n  \
         sign in again: jukelet accounts sign-in streaming family\n\
         the account 'kids' of the source 'streaming' is not signed in: its tiles play nothing until someone signs \
         in again\n  \
         sign in again: jukelet accounts sign-in streaming kids\n"
    );

    // What is not the answer is said, and asked for again; the answer signs the account in. The answer has the state
    // of the sign-in, which the address to open shows.
    let opened = "https://sign-in.example/authorize?account=";
    let answering = |line: &str| {
        (line.starts_with(opened)).then(|| {
            let answer = jukelet_plugin_simulators::Accounts::answer(line);
            format!("something else\n  {answer}  \n")
        })
    };
    let arguments = [
        "accounts",
        "sign-in",
        "streaming",
        "family",
        "--node",
        &node,
    ];
    let (code, out, problems) = jukelet_answering(&arguments, answering);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.contains("\nhttps://sign-in.example/authorize?account=family&state="),
        "{out}"
    );
    assert!(
        out.contains(
            "The address: that is not what the sign-in waits for: it has no state of a sign-in"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "The account 'family' of the source 'streaming' is signed in as simulated family.\n"
        ),
        "{out}"
    );
    let (_, out, _) = jukelet(here, &["accounts", "notices", "--node", &node]);
    assert!(!out.contains("'family'") && out.contains("'kids'"), "{out}");

    // Signed out, the account waits for a sign-in again; signing out an account that is not signed in is no
    // failure, and one the household does not have is.
    let out = [
        "accounts",
        "sign-out",
        "streaming",
        "family",
        "--node",
        &node,
    ];
    for _ in 0..2 {
        let (code, said, problems) = jukelet(here, &out);
        assert_eq!((code, problems.as_str()), (Some(0), ""), "{said}");
        assert!(
            said.starts_with(
                "The account 'family' of the source 'streaming' is signed out on this node"
            ),
            "{said}"
        );
    }
    let (_, said, _) = jukelet(here, &["accounts", "notices", "--node", &node]);
    assert!(
        said.contains("'family'") && said.contains("'kids'"),
        "{said}"
    );
    let guests = [
        "accounts",
        "sign-out",
        "streaming",
        "guests",
        "--node",
        &node,
    ];
    let (code, _, problems) = jukelet(here, &guests);
    assert_eq!(code, Some(1));
    assert!(problems.contains("has no account 'guests'"), "{problems}");

    // An empty line gives up, and the service's refusal is said; either leaves the account as it was.
    let kids = ["accounts", "sign-in", "streaming", "kids", "--node", &node];
    let (code, _, problems) = jukelet_typing(&kids, "\n");
    assert_eq!(code, Some(1));
    assert!(
        problems.contains("the sign-in was not finished"),
        "{problems}"
    );
    let refusal = |line: &str| {
        (line.starts_with(opened))
            .then(|| format!("{}\n", jukelet_plugin_simulators::Accounts::refusal(line)))
    };
    let (code, _, problems) = jukelet_answering(&kids, refusal);
    assert_eq!(code, Some(1));
    // Wherever a sign-in is given up, the person is told that the next one has a new address.
    assert_eq!(
        problems,
        "jukelet: the node refused account.sign-in.finish: the sign-in was refused: the sign-in was not agreed to. \
         `jukelet accounts notices` says whether the account is signed in. To try again: jukelet accounts sign-in \
         streaming kids. It gives a new address to open: the one above, and what was pasted for it, no longer \
         count then\n"
    );
    let unknown = [
        "accounts",
        "sign-in",
        "streaming",
        "guests",
        "--node",
        &node,
    ];
    let (code, out, problems) = jukelet_typing(&unknown, "");
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        problems,
        "jukelet: the node refused account.sign-in.begin: the source 'streaming' has no account 'guests' in the \
         configuration\n"
    );

    // The walk through the registration of a Spotify app checks the client ID as it is typed. It begins no
    // sign-in unless the person asks for one: beginning would take the place of one that is under way.
    // Asked, it begins that of the first account that is not signed in, and checks on its address that the node
    // runs the source with that app: this source is not one of Spotify.
    let walk = [
        "accounts",
        "spotify-app",
        "--source",
        "streaming",
        "--node",
        &node,
    ];
    let typed = "not an id!\n0123456789abcdef0123456789abcdef\n\n";
    let (code, out, problems) = jukelet_typing(&walk, &format!("{typed}later\n"));
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.contains("The account 'family' is not signed in. Press Enter to sign it in now"),
        "{out}"
    );
    assert!(
        out.ends_with(
            "No sign-in was begun. To sign the accounts in:\n\n  \
             jukelet accounts sign-in streaming family    (not signed in)\n  \
             jukelet accounts sign-in streaming kids    (not signed in)\n"
        ),
        "{out}"
    );
    let (code, out, problems) = jukelet_typing(&walk, &format!("{typed}\n"));
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("Redirect URI      https://auth.jukelet.org/callback\n"),
        "{out}"
    );
    assert!(
        out.contains("Client ID: That is not a client ID: "),
        "{out}"
    );
    assert!(
        out.contains("      client-id: 0123456789abcdef0123456789abcdef\n"),
        "{out}"
    );
    assert!(
        problems.contains("does not run with the client ID given here"),
        "{problems}"
    );
    let (code, _, problems) = jukelet_typing(&walk[..2], "\n");
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: stopped before the app's client ID was given; nothing was changed\n"
    );
    drop(server);
}

/// What a program keeps of sign-ins, in memory; what is kept as `another-app` is of another app than its source's.
struct Keeping(jukelet_host::identity::SignIns);

impl jukelet_host::node::KeptSignIns for Keeping {
    fn kept(&self) -> Result<Vec<jukelet_host::node::KeptSignIn>, String> {
        Ok((self.0.kept()?.into_iter())
            .map(|(source, account)| jukelet_host::node::KeptSignIn {
                of_another_app: self.0.load(&source, &account)
                    == Ok(Some("another-app".to_owned())),
                source,
                account,
            })
            .collect())
    }

    fn forget(&self, source: &str, account: &str) -> Result<bool, String> {
        self.0.forget(source, account)
    }
}

/// D181 through the program: the notices list each kept sign-in that nothing uses, with the command that removes
/// it, and that command removes it.
#[test]
fn a_kept_sign_in_that_nothing_uses_is_listed_and_signed_out() {
    let kept = jukelet_host::identity::SignIns::in_memory();
    kept.save("streaming", "family", "made-up").unwrap();
    kept.save("streaming", "kids", "another-app").unwrap();
    kept.save("streaming", "guests", "made-up").unwrap();
    kept.save("music", "family", "made-up").unwrap();
    let at_node = kept.clone();
    let server = jukelet_host::server::Server::start("127.0.0.1:0".parse().unwrap(), move |_| {
        let config = jukelet_host::config::parse(STREAMING, "home.yaml").expect("valid");
        let mut node = jukelet_host::node::Node::start(&config, &Service, None)?;
        node.use_kept_sign_ins(Box::new(Keeping(at_node)));
        Ok((
            node,
            Box::new(|_: &mut jukelet_host::node::Node| {}) as jukelet_host::server::Tick,
        ))
    })
    .expect("the server starts");
    let node = server.address().to_string();
    let here = Path::new(".");
    let unused = |out: &str| -> Vec<String> {
        (out.lines())
            .filter(|line| line.contains("that nothing uses"))
            .map(str::to_owned)
            .collect()
    };
    let (code, out, problems) = jukelet(here, &["accounts", "notices", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert_eq!(
        unused(&out),
        [
            "the node keeps a sign-in of the account 'family' of the source 'music' that nothing uses: the \
             configuration has no source 'music'. It stays until it is removed: jukelet accounts sign-out music \
             family",
            "the node keeps a sign-in of the account 'guests' of the source 'streaming' that nothing uses: the \
             source 'streaming' has no account 'guests' in the configuration. It stays until it is removed: \
             jukelet accounts sign-out streaming guests",
            "the node keeps a sign-in of the account 'kids' of the source 'streaming' that nothing uses: it is of \
             another app at the service than the source 'streaming' runs with now, and the account is not signed \
             in with it. It stays until the account is signed in again or it is removed: jukelet accounts \
             sign-out streaming kids",
        ]
    );
    // Nothing that is kept is said, and the line of such a notice is followed by no advice to sign in.
    assert!(
        !out.contains("made-up") && !out.contains("another-app"),
        "{out}"
    );
    assert!(
        !out.contains("sign in again: jukelet accounts sign-in music family"),
        "{out}"
    );

    // The command of each notice removes what it names: the node itself where no source runs for it.
    for (source, account) in [("music", "family"), ("streaming", "guests")] {
        let out = ["accounts", "sign-out", source, account, "--node", &node];
        let (code, said, problems) = jukelet(here, &out);
        assert_eq!((code, problems.as_str()), (Some(0), ""), "{said}");
        assert_eq!(kept.load(source, account), Ok(None));
        // A second time there is nothing under these keys, and the configuration has no such account.
        let (code, _, problems) = jukelet(here, &out);
        assert_eq!(code, Some(1), "{problems}");
    }
    // The account the configuration names is signed out through its source.
    let out = ["accounts", "sign-out", "streaming", "kids", "--node", &node];
    let (code, said, problems) = jukelet(here, &out);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{said}");
    assert_eq!(kept.load("streaming", "family"), Ok(Some("made-up".into())));
    drop(server);
}

/// A pack as someone hands it over, in a folder of the test that the household's configuration does not read: it
/// plays feeds of the plugin `podcasts`, and has a scene and a mode's rule to look at before importing it.
fn handed_over(folder: &Path) -> PathBuf {
    let handed = folder.join(".downloads/classic-tales-1.2.0");
    let manifest = PACK_MANIFEST.replace(
        "provides:",
        "  capabilities: [render.colour-emoji]\nauthors: [Someone]\nprovides:",
    );
    let series = "\
schema: 1
series:
  grimm: { name: Grimm, recipe: { from: { source: podcasts, uri: \"https://feeds.example/grimm.xml\" } } }
  andersen: { name: Andersen, recipe: { from: { source: podcasts, uri: \"https://feeds.example/andersen.xml\" } } }
scenes:
  calm:
    steps:
      - { do: volume.set, with: { percent: 20 } }
modes:
  bedtime:
    name: Bedtime
    rules:
      lights-out: { scope: household, when: { time: \"19:30\" }, then: [{ do: playback.stop, with: { after: 20m } }] }
";
    for (file, text) in [
        ("pack.yaml", manifest.as_str()),
        ("screens/stories.yaml", PACK_SCREENS),
        ("more.yml", PACK_MORE),
        ("series.yaml", series),
        ("icons/wolf.png", "a picture"),
    ] {
        let path = handed.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    handed
}

/// What `pack import` shows of the handed-over pack, before what it shows of the household's profiles.
fn previewed(plays: &str) -> String {
    format!(
        "\
The pack classic-tales 1.2.0, Classic fairy tales, by Someone, licence CC0-1.0: 2 screens, 2 series, 1 collection, \
1 tree, 1 mode, 1 scene.
It requires the plugin 'podcasts' (>=0.4), and {plays} what it names there: 'https://feeds.example/andersen.xml' and \
'https://feeds.example/grimm.xml'.
It asks for the capabilities 'render.colour-emoji': a node does not yet say which it has, so they are not compared.
Look at these before importing, as they act at times of their own or change the volume:
  modes.bedtime.rules.lights-out: acts at a time of day, stops playback after a while
  scenes.calm: a scene, which a key or a rule runs, changes the volume
"
    )
}

/// What `pack import` shows of the profiles of a household whose profile 'guests' lists its screens, with what
/// `--attach` says, and of where the pack's screens open from.
fn shown(have: &str, lack: bool, attached: &str) -> String {
    let lack = match lack {
        true => {
            "They would not be shown to 'guests', which list the screens they show: --attach <profile> adds the \
                 pack's.\n"
        }
        false => "",
    };
    format!(
        "Its screens would be shown to {have}.\n{lack}{attached}A screen of the pack opens from a placement or a \
         profile's home of the household's, as `classic-tales/stories`.\n"
    )
}

/// The profile that lists its screens.
const GUESTS: &str = "  guests: { name: Guests, home: music, screens: [music] }\nscreens:";

#[test]
fn pack_import_shows_the_pack_and_imports_it_only_when_asked() {
    let household = HOUSEHOLD
        .replace("outputs:", "  feeds: { plugin: podcasts }\noutputs:")
        .replacen("screens:", GUESTS, 1);
    let folder = folder("pack-import", &household);
    let handed = handed_over(&folder);
    let handed = handed.to_str().unwrap();
    let import = |more: &[&str]| {
        let mut arguments = vec!["pack", "import", handed, ".", "--state", ".state"];
        arguments.extend(more);
        jukelet(&folder, &arguments)
    };
    let plays = "plays from the household's source 'feeds'";

    let (code, out, problems) = import(&["--dry-run"]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    let all = shown("'family'", true, "");
    assert_eq!(out, previewed(plays) + &all + "A node would run it.\n");
    assert!(!folder.join(".state/packs").exists());

    // What each --attach adds, and to which profile; a profile that has every screen keeps it so. Attached to a
    // profile, the screens are kept by the node that runs, and none runs here: a dry run says so as an import would.
    let (code, out, problems) = import(&["--dry-run", "--attach", "guests", "--attach", "family"]);
    let attached = shown(
        "'family' and 'guests'",
        false,
        "--attach guests: the profile 'guests' gets the screens 'classic-tales/grimm' and 'classic-tales/stories', \
         written into its list of screens in the household's documents.\n\
         --attach family: the profile 'family' has every screen, and is left so; nothing is attached to it.\n",
    );
    assert_eq!(out, previewed(plays) + &attached + "A node would run it.\n");
    let no_node = "jukelet: no node runs on .state, and the profiles attached are kept by the node that runs: start it \
                   and import again, or write them in the household's files and import without them; nothing is \
                   imported\n";
    assert_eq!((code, problems.as_str()), (Some(1), no_node));
    let (code, _, problems) = import(&["--dry-run", "--attach", "nobody"]);
    assert_eq!(
        (code, problems.as_str()),
        (
            Some(1),
            "jukelet: --attach names 'nobody', which is no profile of the household's\n"
        )
    );
    let (code, _, problems) = import(&["--yes", "--attach", "guests"]);
    assert_eq!((code, problems.as_str()), (Some(1), no_node));
    assert!(!folder.join(".state/packs").exists());
    assert!(!folder.join(".state/state.lock").exists());

    // It asks on a terminal, and there is none here.
    let (code, _, problems) = import(&[]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the import asks before it writes, and there is no terminal to ask on: run it with --yes to import \
         without asking, or with --dry-run to see only what it would import\n"
    );
    assert!(!folder.join(".state/packs").exists());

    // A profile that has every screen changes nothing, which needs no node.
    let (code, out, problems) = import(&["--yes", "--attach", "family"]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    let family = shown(
        "'family'",
        true,
        "--attach family: the profile 'family' has every screen, and is left so; nothing is attached to it.\n",
    );
    assert_eq!(
        out,
        previewed(plays)
            + &family
            + "A node would run it.\nThe pack classic-tales 1.2.0 is imported into .state/packs/classic-tales: a node \
               reads it when it starts.\n"
    );
    let at = folder.join(".state/packs/classic-tales");
    assert_eq!(
        std::fs::read_to_string(at.join("icons/wolf.png")).unwrap(),
        "a picture"
    );
    // The import writes none of the household's documents: what it asks to keep, the node writes there.
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        household
    );
    let arguments = ["config", "check", ".", "--packs", ".state/packs"];
    let (code, _, notes) = jukelet(&folder, &arguments);
    assert_eq!(
        (code, notes.as_str()),
        (
            Some(0),
            "jukelet: .state/packs/classic-tales plays from the household's source 'feeds' of the plugin 'podcasts', \
             and names there 'https://feeds.example/andersen.xml' and 'https://feeds.example/grimm.xml'\n"
        )
    );

    // An import makes no lock file in the state folder, where a node would meet it.
    assert!(!folder.join(".state/state.lock").exists());

    // The same pack again is in place already, file for file, and nothing is left to do; another is not replaced.
    let (code, out, problems) = import(&["--yes"]);
    assert_eq!((code, problems.as_str()), (Some(0), ""));
    assert!(
        out.ends_with(
            "It is in place already, at .state/packs/classic-tales, file for file, and is not copied again.\n\
             Nothing is left to import: the pack classic-tales is in place.\n"
        ),
        "{out}"
    );
    std::fs::write(Path::new(handed).join("icons/wolf.png"), "another picture").unwrap();
    let (code, out, problems) = import(&["--yes"]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        problems,
        format!(
            "jukelet: the household has the pack 'classic-tales' already, at .state/packs/classic-tales, and not as \
             it is in {handed}: an import does not replace it\n"
        )
    );

    // A state folder that is not there is mistyped, or no node has run on it: it is not made.
    let arguments = ["pack", "import", handed, ".", "--state", ".stat", "--yes"];
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert_eq!(
        problems,
        "jukelet: there is no state folder at .stat: name the one the node is started with, which it makes when it \
         first starts\n"
    );
    assert!(!folder.join(".stat").exists());
}

/// What a pack writes is shown with what steers a terminal escaped, by the import's preview and by `pack check`, and
/// the preview says so: a name that conceals what follows it, authors that clear the screen, a licence that turns the
/// direction of the text, a carriage return in an address, and a file named to conceal.
#[test]
fn pack_import_shows_what_steers_a_terminal_escaped() {
    let household = HOUSEHOLD.replace("outputs:", "  feeds: { plugin: podcasts }\noutputs:");
    let folder = folder("pack-import-steering", &household);
    let handed = handed_over(&folder);
    let manifest = PACK_MANIFEST
        .replace("Classic fairy tales,", "\"Classic tales\\e[8m, read on\",")
        .replace(
            "licence: CC0-1.0",
            "licence: \"CC0-1.0\\u202Etxt.exe\"\nauthors: [\"Someone\\e[2J\\e[H\"]",
        );
    std::fs::write(handed.join("pack.yaml"), manifest).unwrap();
    let series = std::fs::read_to_string(handed.join("series.yaml")).unwrap();
    std::fs::write(
        handed.join("series.yaml"),
        series.replace(
            "\"https://feeds.example/grimm.xml\"",
            "\"https://feeds.example/grimm.xml\\rA node would run it.\"",
        ),
    )
    .unwrap();
    let handed = handed.to_str().unwrap();
    let raw = |text: &str| text.contains(['\u{1b}', '\r', '\u{202e}']);

    let arguments = [
        "pack",
        "import",
        handed,
        ".",
        "--state",
        ".state",
        "--dry-run",
    ];
    let (code, out, problems) = jukelet(&folder, &arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(!raw(&out), "{out:?}");
    assert!(
        out.starts_with(
            "The pack classic-tales 1.2.0, Classic tales\\u{1b}[8m, read on, by Someone\\u{1b}[2J\\u{1b}[H, licence \
             CC0-1.0\\u{202e}txt.exe:"
        ),
        "{out}"
    );
    assert!(
        out.contains("'https://feeds.example/grimm.xml\\u{d}A node would run it.'"),
        "{out}"
    );
    assert!(
        out.contains(
            "Some of what the pack writes has characters that steer a terminal or the direction of text: they are \
             shown here escaped, as \\u{1b}. Look at the pack with care.\n"
        ),
        "{out}"
    );

    let (code, out, problems) = jukelet(&folder, &["pack", "check", handed]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(!raw(&out), "{out:?}");
    assert!(
        out.contains("'https://feeds.example/grimm.xml\\u{d}A node would run it.'"),
        "{out}"
    );
    assert!(out.ends_with("Look at the pack with care.\n"), "{out}");

    // The name of a file is someone else's text too.
    std::fs::write(
        Path::new(handed).join("hidden\u{1b}[8m.yaml"),
        "schema: 1\nscreens: [",
    )
    .unwrap();
    let (code, out, problems) = jukelet(&folder, &["pack", "check", handed]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(!raw(&problems), "{problems:?}");
    assert!(problems.contains("hidden\\u{1b}[8m.yaml"), "{problems}");
}

/// Something that answers `config.change` as a node does, with `status` and `body`, and keeps each request it is sent;
/// with `keeps`, it writes a household's document as a node that takes a change does, before it answers a command.
fn changing(
    status: &'static str,
    body: &'static str,
    keeps: Option<(PathBuf, String)>,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut sent = vec![0; length];
            std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
            kept.lock().unwrap().push(format!(
                "{}{}",
                first.trim(),
                String::from_utf8_lossy(&sent)
            ));
            if let Some((file, text)) = keeps.as_ref().filter(|_| first.starts_with("POST")) {
                std::fs::write(file, text).unwrap();
            }
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    (address, asked)
}

/// Something that answers a query as a node does and breaks off a command without an answer, as a node that stops
/// while it changes its configuration.
fn silent_on_change() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            if first.starts_with("GET") {
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .unwrap();
            }
        }
    });
    address
}

#[test]
fn pack_import_leaves_the_choice_of_a_source_to_the_node_that_runs() {
    let household = HOUSEHOLD
        .replace(
            "outputs:",
            "  feeds: { plugin: podcasts }\n  old-feeds: { plugin: podcasts }\noutputs:",
        )
        .replacen("screens:", GUESTS, 1);
    let folder = folder("pack-import-source", &household);
    let handed = handed_over(&folder);
    let handed = handed.to_str().unwrap();
    let import = |more: &[&str]| {
        let mut arguments = vec!["pack", "import", handed, ".", "--state", ".state"];
        arguments.extend(more);
        jukelet(&folder, &arguments)
    };

    // With two sources of the plugin, a node would leave the pack out until the household names one.
    let (code, out, problems) = import(&["--dry-run"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        out,
        previewed("would play from a source of it")
            + &shown("'family'", true, "")
            + "A node would leave it out:\n  the pack plays 'https://feeds.example/andersen.xml' and \
               'https://feeds.example/grimm.xml' from a source of the plugin 'podcasts', and the household has \
               several, 'feeds' and 'old-feeds': name the one in `packs.classic-tales.sources.podcasts`\n"
    );
    assert_eq!(
        problems,
        "jukelet: a node would leave the pack out; nothing is imported\n"
    );
    // Where no node runs, nothing keeps the choice, and nothing is imported: a dry run says so as an import would.
    let no_node = "jukelet: no node runs on .state, and the sources chosen are kept by the node that runs: start it \
                   and import again, or write them in the household's files and import without them; nothing is \
                   imported\n";
    let (code, out, problems) = import(&["--dry-run", "--source", "podcasts=feeds"]);
    assert_eq!((code, problems.as_str()), (Some(1), no_node));
    assert!(out.ends_with("A node would run it.\n"), "{out}");
    let (code, _, problems) = import(&["--dry-run", "--source", "spotify=feeds"]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: --source names the plugin 'spotify', which the pack does not require: it requires 'podcasts'\n"
    );

    let (code, _, problems) = import(&["--yes", "--source", "podcasts=feeds"]);
    assert_eq!((code, problems.as_str()), (Some(1), no_node));
    assert!(!folder.join(".state/packs").exists());

    // A node runs and holds the state folder: the choice goes to it, and the pack is copied only once it took it.
    let _held = jukelet_host::storage::lock::hold(&folder.join(".state"))
        .ok()
        .unwrap();
    // A program that holds the state folder where no node answers may be a restore: nothing is imported.
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = nobody.local_addr().unwrap().to_string();
    drop(nobody);
    let (code, _, problems) = import(&[
        "--dry-run",
        "--source",
        "podcasts=feeds",
        "--node",
        &nowhere,
    ]);
    assert_eq!(code, Some(1));
    assert!(
        problems.starts_with(&format!(
            "jukelet: a program holds the state folder .state, and no node answers at {nowhere}: "
        )) && problems.ends_with(
            ": a restore of a backup may be putting files back, or the node listens where --node does not say; \
             nothing is imported\n"
        ),
        "{problems}"
    );
    let (refusing, _) = changing(
        "400 Bad Request",
        r#"{"kind":"validation","message":"not today"}"#,
        None,
    );
    let (code, _, problems) = import(&["--yes", "--source", "podcasts=feeds", "--node", &refusing]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        "jukelet: the node refused config.change: not today; the node that runs on .state did not take the sources \
         chosen, so the pack is taken out again and nothing is imported\n"
    );
    let pack = folder.join(".state/packs/classic-tales");
    assert!(!pack.exists() && !folder.join(".state/packs/.import-classic-tales").exists());
    // A node that does not answer the change may have taken it before the answer was lost: the pack stays.
    let silent = silent_on_change();
    let (code, _, problems) = import(&["--yes", "--source", "podcasts=feeds", "--node", &silent]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        format!(
            "jukelet: what answers at {silent} is not a Jukelet node; whether the node that runs on .state took the \
             sources chosen is not known, so the pack stays in place: the node's log says whether it runs it, and the \
             history of the configuration whether it took them\n"
        )
    );
    assert!(pack.join("pack.yaml").exists());
    // The pack in place is this one file for file: it is not copied again, and the change goes to the node. One that
    // the node refuses leaves it in place, as this import did not put it there.
    let (code, out, problems) =
        import(&["--yes", "--source", "podcasts=feeds", "--node", &refusing]);
    assert_eq!(code, Some(1));
    assert!(
        out.contains("It is in place already, at .state/packs/classic-tales, file for file, and is not copied again.\n"),
        "{out}"
    );
    assert_eq!(
        problems,
        "jukelet: the node refused config.change: not today; the node that runs on .state did not take the sources \
         chosen, and the pack stays in place, as it was before this import\n"
    );
    assert!(pack.join("pack.yaml").exists());
    std::fs::remove_dir_all(&pack).unwrap();
    // A node that takes the change and does not write it into the household's documents runs on others.
    let (elsewhere, _) = changing("200 OK", "null", None);
    let (code, _, problems) =
        import(&["--yes", "--source", "podcasts=feeds", "--node", &elsewhere]);
    assert_eq!(code, Some(1));
    assert_eq!(
        problems,
        format!(
            "jukelet: the node at {elsewhere} took the sources chosen, and . does not hold them: it is not the node \
             that runs on .state, and keeps them in documents of its own, so the pack is taken out again and nothing \
             is imported; name the node of .state with --node\n"
        )
    );
    assert!(!pack.exists());
    // The source chosen and the profile attached go to the node as one change, which it takes whole or not at all.
    // The node writes the change into the household's document, where the import then finds it.
    let written = household.replace(
        "screens: [music]",
        "screens: [music, classic-tales/grimm, classic-tales/stories]",
    ) + "packs:\n  classic-tales:\n    sources:\n      podcasts: feeds\n";
    let keeps = Some((folder.join("home.yaml"), written.clone()));
    let (node, asked) = changing("200 OK", "null", keeps);
    let arguments = [
        "--yes",
        "--source",
        "podcasts=feeds",
        "--attach",
        "guests",
        "--node",
        &node,
    ];
    let (code, out, problems) = import(&arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.ends_with(
            "The pack classic-tales 1.2.0 is imported into .state/packs/classic-tales: the node that runs reads it \
             within about ten seconds. The node wrote the sources chosen and the profiles attached into the \
             household's documents.\n"
        ),
        "{out}"
    );
    // Whether a node runs is asked before the question and again after it, as it may have stopped meanwhile.
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "GET /api/v1/queries/node.overview HTTP/1.1",
            "GET /api/v1/queries/node.overview HTTP/1.1",
            concat!(
                r#"POST /api/v1/commands/config.change HTTP/1.1"#,
                r#"{"description":"the pack 'classic-tales' imported","edits":["#,
                r#"{"set":{"path":["packs","classic-tales","sources","podcasts"],"value":"feeds"}},"#,
                r#"{"set":{"path":["profiles","guests","screens"],"#,
                r#""value":["music","classic-tales/grimm","classic-tales/stories"]}}]}"#
            ),
        ]
    );
    assert!(folder.join(".state/packs/classic-tales/pack.yaml").exists());
    assert_eq!(
        std::fs::read_to_string(folder.join("home.yaml")).unwrap(),
        written
    );
    // Run again, as after an answer that was lost, the import finds the pack in place and gives the node the change,
    // which the household's document holds already.
    let keeps = Some((folder.join("home.yaml"), written));
    let (node, _) = changing("200 OK", "null", keeps);
    let (code, out, problems) = import(&["--yes", "--source", "podcasts=feeds", "--node", &node]);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{out}");
    assert!(
        out.ends_with(
            "The pack classic-tales 1.2.0 is in place already, at .state/packs/classic-tales. The node wrote the \
             sources chosen into the household's documents.\n"
        ),
        "{out}"
    );
}
