//! The migration on a made-up configuration of the PoC: what it writes is what `jukelet config check` accepts,
//! and is the text the fixtures expect.

use jukelet_host::config::Layers;
use jukelet_poc_migration::{
    HOUSEHOLD, Migration, Options, PENDING, REPORT, SCREENS, Spotify, copy_pictures, migrate, write,
};
use std::path::{Path, PathBuf};
use std::process::Command;

const POC: &str = include_str!("fixtures/config.yaml");

/// The options of the made-up household: everything the PoC keeps outside its `config.yaml`.
fn options() -> Options {
    Options {
        sonos_hosts: vec!["192.0.2.10".to_owned()],
        media: Some("/srv/jukebox/media".to_owned()),
        max_volume: 60,
        volume_step: 5,
        story_limit: Some(2),
        story_grace: Some(180),
        story_say: Some("Na dziś wystarczy.".to_owned()),
        story_recording: Some("sounds/limit.mp3".to_owned()),
        language: Some("pl".to_owned()),
        timezone: Some("Europe/Warsaw".to_owned()),
        spotify_device: Some("Głośnik w kuchni".to_owned()),
        ..Options::new("pokoj-dzieci")
    }
}

/// An empty folder of a test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("migration")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Compares the files of a migration with the fixtures of that name, or writes the fixtures when
/// `JUKELET_UPDATE_EXPECTED` is set.
fn expect(migration: &Migration, name: &str) {
    let expected = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    for (file, text) in &migration.files {
        let path = expected.join(file);
        if std::env::var_os("JUKELET_UPDATE_EXPECTED").is_some() {
            std::fs::create_dir_all(&expected).unwrap();
            std::fs::write(&path, text).unwrap();
        }
        let wanted = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "{}: {error}; JUKELET_UPDATE_EXPECTED=1 writes it",
                path.display()
            )
        });
        assert_eq!(
            *text,
            wanted,
            "{}; JUKELET_UPDATE_EXPECTED=1 writes it",
            path.display()
        );
    }
}

/// Reads a folder as `jukelet config check` does, with the library it uses, and returns the configuration.
fn checked(folder: &Path) -> jukelet_host::config::Config {
    let layers = Layers::read(folder, None)
        .unwrap_or_else(|problems| panic!("the documents are not read: {}", lines(&problems)));
    layers
        .config()
        .unwrap_or_else(|problems| panic!("the configuration is not valid: {}", lines(&problems)))
}

fn lines(problems: &[jukelet_host::config::Diagnostic]) -> String {
    problems
        .iter()
        .map(|problem| format!("\n{problem}"))
        .collect()
}

#[test]
fn what_is_written_is_a_valid_configuration_and_the_expected_text() {
    let migration = migrate(POC, &options()).unwrap();
    expect(&migration, "expected");
    let folder = folder("pending");
    write(&migration, &folder, false).unwrap();

    let config = checked(&folder);
    // The two sources that exist, and no word of the one that does not.
    let sources: Vec<String> = config.sources.keys().map(ToString::to_string).collect();
    assert_eq!(sources, ["files", "radio"]);
    let screens: Vec<String> = config.screens.keys().map(ToString::to_string).collect();
    assert_eq!(
        screens,
        [
            "children",
            "fairy-tales",
            "fairy-tales-przygody-misia",
            "fairy-tales-przygody-misia-sezon-1",
            "fairy-tales-przygody-misia-sezon-2",
            "home",
            "home-2",
            "podcasts",
            "radio",
        ]
    );
    // The limit became a rule of the built-in template, with a counter of its own.
    assert_eq!(config.rules.iter().count(), 1);
}

#[test]
fn every_item_of_spotify_is_pending_with_what_it_waits_for() {
    let migration = migrate(POC, &options()).unwrap();
    let count = |kind: &str| {
        migration
            .pending
            .iter()
            .filter(|element| element.kind == kind)
            .count()
    };
    // Two episodes, three tracks (one entry is a track before it is a file), two artists and two shows.
    assert_eq!(count("spotify-item"), 9);
    // An artist and a show that the PoC searches for by name.
    assert_eq!(count("spotify-search"), 2);
    assert_eq!(count("item-overrides"), 3);
    assert_eq!(count("artist-settings"), 2);
    // Only `continue: album`: `group` and `artist` are written as `core.next`.
    assert_eq!(count("continue"), 1);
    assert_eq!(count("remote-picture"), 1);
    assert_eq!(count("picture"), 2);
    assert_eq!(count("limit-items"), 1);
    // The words of the limit were given, so they do not wait.
    assert_eq!(count("limit-message"), 0);
    assert_eq!(count("spotify-library"), 3);
    for element in &migration.pending {
        assert!(
            !element.reason.is_empty() && !element.waits_for.is_empty(),
            "{element:?}"
        );
    }
    let (documents, rest): (Vec<_>, Vec<_>) =
        (migration.files.iter()).partition(|(name, _)| [HOUSEHOLD, SCREENS].contains(name));
    // The commented output of the PoC's Connect device is no part of what a node reads.
    for (name, text) in documents {
        let read = (text.lines()).filter(|line| !line.trim_start().starts_with('#'));
        for line in read {
            assert!(!line.contains("spotify"), "{name} names Spotify: {line}");
        }
    }
    // Each identifier of the PoC's file is in the file of pending elements, so that nothing is lost.
    let pending = &rest.iter().find(|(name, _)| *name == PENDING).unwrap().1;
    for line in POC.lines() {
        if let Some(at) = line.find("00000000000000000") {
            let id = &line[at..at + 22];
            assert!(pending.contains(id), "{id} is not in {PENDING}");
        }
    }
    let report = &rest.iter().find(|(name, _)| *name == REPORT).unwrap().1;
    for element in &migration.pending {
        assert!(
            report.contains(&element.reason),
            "the report leaves out: {element:?}"
        );
    }
}

#[test]
fn items_of_spotify_written_into_the_documents_pass_the_check_too() {
    let migration = migrate(
        POC,
        &Options {
            spotify: Spotify::Write,
            ..options()
        },
    )
    .unwrap();
    expect(&migration, "expected-spotify");
    let folder = folder("write");
    write(&migration, &folder, false).unwrap();
    let config = checked(&folder);
    assert!(
        config
            .sources
            .keys()
            .any(|key| key.to_string() == "spotify")
    );
    assert!(
        !migration
            .pending
            .iter()
            .any(|element| element.kind == "spotify-item")
    );
    // What has no form yet still waits.
    assert!(
        migration
            .pending
            .iter()
            .any(|element| element.kind == "spotify-search")
    );
    assert!(
        migration
            .pending
            .iter()
            .any(|element| element.kind == "item-overrides")
    );
}

#[test]
fn without_a_limit_no_rule_is_written_and_the_report_says_so() {
    let migration = migrate(
        POC,
        &Options {
            story_limit: None,
            story_grace: None,
            story_say: None,
            story_recording: None,
            ..options()
        },
    )
    .unwrap();
    let household = &migration
        .files
        .iter()
        .find(|(name, _)| *name == HOUSEHOLD)
        .unwrap()
        .1;
    assert!(!household.contains("rules:"));
    let limit = migration
        .pending
        .iter()
        .find(|element| element.kind == "limit")
        .unwrap();
    assert!(limit.reason.contains("--story-limit"));
}

#[test]
fn the_words_of_the_limit_wait_until_they_are_given() {
    let unsaid = Options {
        story_say: None,
        story_recording: None,
        ..options()
    };
    let migration = migrate(POC, &unsaid).unwrap();
    let household = &migration
        .files
        .iter()
        .find(|(name, _)| *name == HOUSEHOLD)
        .unwrap()
        .1;
    assert!(
        !household.contains("say:") && !household.contains("speech:"),
        "{household}"
    );
    let message = (migration.pending.iter())
        .find(|element| element.kind == "limit-message")
        .unwrap();
    assert!(message.reason.contains("--story-say"));
    let folder = folder("unsaid");
    write(&migration, &folder, false).unwrap();
    checked(&folder);
}

#[test]
fn a_limit_whose_items_all_wait_is_not_written_as_a_limit_of_everything() {
    let poc = "\
main: { title: T, layout: { rows: 4, cols: 8 } }
genres:
  stories:
    daily_limit: true
    artists:
      - { name: One, episode_id: 0000000000000000000E01 }
";
    let migration = migrate(poc, &options()).unwrap();
    let household = &migration
        .files
        .iter()
        .find(|(name, _)| *name == HOUSEHOLD)
        .unwrap()
        .1;
    assert!(!household.contains("rules:"), "{household}");
    assert!(
        migration
            .pending
            .iter()
            .any(|element| element.kind == "limit")
    );
    let folder = folder("no-rule");
    write(&migration, &folder, false).unwrap();
    checked(&folder);
}

#[test]
fn files_of_an_earlier_run_are_kept_unless_told_otherwise() {
    let migration = migrate(POC, &options()).unwrap();
    let folder = folder("twice");
    std::fs::write(folder.join(SCREENS), "schema: 1\n# edited by hand\n").unwrap();
    let refused = write(&migration, &folder, false).unwrap_err();
    assert!(
        refused.contains(SCREENS) && refused.contains("--force"),
        "{refused}"
    );
    // Nothing was written, not even the files that were not there.
    assert!(!folder.join(HOUSEHOLD).exists());
    assert_eq!(
        std::fs::read_to_string(folder.join(SCREENS)).unwrap(),
        "schema: 1\n# edited by hand\n"
    );
    write(&migration, &folder, true).unwrap();
    checked(&folder);
}

#[test]
fn a_mistake_in_the_pocs_file_is_said_and_nothing_is_made() {
    let main = "main: { title: T, layout: { rows: 4, cols: 8 } }\n";
    let cases = [
        // An unknown key, with its line.
        (format!("{main}genres:\n  a:\n    colour: red\n"), "colour"),
        (
            format!("{main}genres:\n  a:\n    artists:\n      - {{ name: A, volume: 3 }}\n"),
            "volume",
        ),
        (format!("{main}extra: 1\n"), "extra"),
        // Not YAML, and not a map.
        ("main: [unclosed\n".to_owned(), "line"),
        ("- a list\n".to_owned(), "expected mapping"),
        (String::new(), "end of input"),
        // What the PoC's own loader refuses.
        // A text is not a truth, though it spells one.
        (
            format!("{main}genres:\n  a:\n    daily_limit: \"true\"\n"),
            "true or false, written without quotes",
        ),
        (
            format!("{main}genres:\n  a:\n    daily_limit: 1\n"),
            "true or false, written without quotes",
        ),
        ("genres: {}\n".to_owned(), "main"),
        (format!("{main}genres:\n  a:\n    type: film\n"), "film"),
        (
            format!("{main}genres:\n  a:\n    continue: forever\n"),
            "forever",
        ),
        (
            format!("{main}genres:\n  a:\n    artists:\n      - {{ icon: x }}\n"),
            "genres.a.artists[0]",
        ),
        (
            format!("{main}genres:\n  a:\n    artists:\n      - {{ name: A, file: ../a.mp3 }}\n"),
            "'..'",
        ),
        (
            format!(
                "{main}genres:\n  a:\n    artists:\n      - {{ name: A, stream: https://radio.example/a }}\n"
            ),
            "http://",
        ),
        (
            format!(
                "{main}genres:\n  a:\n    artists:\n      - {{ name: A, stream: http://radio.example/a, file: a.mp3 }}\n"
            ),
            "cannot be combined with file",
        ),
        (
            format!("{main}genres:\n  a:\n    artists:\n      - {{ name: A, items: [] }}\n"),
            "at least one",
        ),
        (
            format!(
                "{main}genres:\n  a:\n    artists:\n      - {{ spotify_id: x, track_id: y }}\n"
            ),
            "needs 'name'",
        ),
    ];
    for (text, said) in cases {
        let refused = migrate(&text, &options()).expect_err(&text);
        assert!(refused.contains(said), "{text}\nsays: {refused}");
    }
}

#[test]
fn what_the_pocs_file_does_not_hold_is_asked_for() {
    let files = "main: { title: T, layout: { rows: 4, cols: 8 } }\ngenres:\n  a:\n    daily_limit: true\n    artists:\n      - { name: A, file: a.mp3 }\n";
    let refused = migrate(
        files,
        &Options {
            media: None,
            ..options()
        },
    )
    .unwrap_err();
    assert!(refused.contains("--media"), "{refused}");
    for (options, said) in [
        (Options::new("Pokój Mii"), "pokoj-mii"),
        (
            Options {
                profile: "Mia".to_owned(),
                ..options()
            },
            "profile",
        ),
        (
            Options {
                max_volume: 101,
                ..options()
            },
            "100",
        ),
        (
            Options {
                spotify_device: Some("?!".to_owned()),
                ..options()
            },
            "'?!'",
        ),
        (
            Options {
                spotify_device: Some("Kitchen\n# plugin: other".to_owned()),
                ..options()
            },
            "control character",
        ),
        (
            Options {
                story_limit: Some(51),
                ..options()
            },
            "50",
        ),
        (
            Options {
                story_grace: Some(601),
                ..options()
            },
            "600",
        ),
        (
            Options {
                language: None,
                ..options()
            },
            "--language",
        ),
        // A half of a limit is not written: its grace period, its words and its recording need its number.
        (
            Options {
                story_limit: None,
                ..options()
            },
            "--story-limit",
        ),
        (
            Options {
                story_limit: None,
                story_say: None,
                story_recording: None,
                ..options()
            },
            "--story-grace",
        ),
        (
            Options {
                sonos_hosts: vec!["192.0.2.10:1400".to_owned()],
                ..options()
            },
            "--sonos-host",
        ),
        (
            Options {
                sonos_hosts: vec!["the speaker".to_owned()],
                ..options()
            },
            "--sonos-host",
        ),
        (
            Options {
                language: Some("de".to_owned()),
                ..options()
            },
            "--language",
        ),
        (
            Options {
                story_say: None,
                ..options()
            },
            "--story-say",
        ),
        (
            Options {
                story_recording: Some("../limit.mp3".to_owned()),
                ..options()
            },
            "recording",
        ),
        (
            Options {
                story_recording: Some("sounds/limit.txt".to_owned()),
                ..options()
            },
            "recording",
        ),
    ] {
        let refused = migrate(files, &options).unwrap_err();
        assert!(refused.contains(said), "{refused}");
    }
}

/// Runs the built program; returns its exit code, standard output and standard error.
fn program(arguments: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_jukelet-poc-migration"))
        .args(arguments)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.code(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

#[test]
fn the_program_writes_the_files_and_leaves_the_pocs_file_alone() {
    let folder = folder("program");
    let poc = folder.join("poc/config.yaml");
    std::fs::create_dir_all(poc.parent().unwrap()).unwrap();
    std::fs::write(&poc, POC).unwrap();
    let out = folder.join("out");
    let arguments = [
        poc.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--sonos",
        "pokoj-dzieci",
        "--media",
        "/srv/jukebox/media",
        "--story-limit",
        "2",
    ];
    let (code, said, problems) = program(&arguments);
    assert_eq!((code, problems.as_str()), (Some(0), ""), "{said}");
    assert!(
        said.contains("Not carried over yet") && said.contains(PENDING),
        "{said}"
    );
    checked(&out);
    assert_eq!(std::fs::read_to_string(&poc).unwrap(), POC);

    // The pictures the PoC has are copied under their paths; one it does not have is said.
    let tile = folder.join("poc/tiles/genres/bajki.png");
    std::fs::create_dir_all(tile.parent().unwrap()).unwrap();
    std::fs::write(&tile, b"not a picture, but a file").unwrap();
    let copying = [
        &arguments[..],
        &[
            "--force",
            "--pictures-from",
            poc.parent().unwrap().to_str().unwrap(),
        ],
    ]
    .concat();
    let (code, _, problems) = program(&copying);
    assert_eq!(code, Some(0), "{problems}");
    assert_eq!(
        std::fs::read(out.join("tiles/genres/bajki.png")).unwrap(),
        b"not a picture, but a file"
    );
    assert!(
        problems.contains("tiles/smok.jpg was not copied"),
        "{problems}"
    );
    assert!(!out.join("tiles/smok.jpg").exists());

    // A value is not an option.
    let (code, _, problems) = program(&[
        poc.to_str().unwrap(),
        "--out",
        "--force",
        "--sonos",
        "pokoj-dzieci",
    ]);
    assert_eq!(code, Some(2), "{problems}");
    assert!(
        problems.contains("--out needs a value, and '--force' is an option"),
        "{problems}"
    );

    // A second run replaces nothing.
    let (code, _, problems) = program(&arguments);
    assert_eq!(code, Some(1));
    assert!(problems.contains("--force"), "{problems}");
    let (code, ..) = program(&[&arguments[..], &["--force"]].concat());
    assert_eq!(code, Some(0));

    // A file that is not there, a mistake in it and a mistake in the arguments are said, each on standard error.
    let missing = folder.join("none.yaml");
    let (code, _, problems) = program(&[
        missing.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--sonos",
        "a",
    ]);
    assert_eq!(code, Some(1));
    assert!(problems.contains("none.yaml"), "{problems}");
    let broken = folder.join("broken.yaml");
    std::fs::write(
        &broken,
        "main: { title: T, layout: { rows: 4, cols: 8 } }\ncolour: red\n",
    )
    .unwrap();
    let (code, _, problems) = program(&[
        broken.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--sonos",
        "a",
    ]);
    assert_eq!(code, Some(1));
    assert!(
        problems.contains("broken.yaml") && problems.contains("colour"),
        "{problems}"
    );
    let (code, _, problems) = program(&[poc.to_str().unwrap(), "--out", out.to_str().unwrap()]);
    assert_eq!(code, Some(2));
    assert!(
        problems.contains("--sonos") && problems.contains("Usage"),
        "{problems}"
    );
}

/// The files of a folder and below it, each with its path and its content.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && !path.is_symlink() {
                folders.push(path);
            } else {
                let content = std::fs::read(&path).unwrap_or_default();
                found.push((path, content));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn documents_a_node_would_refuse_are_not_written_and_replace_nothing() {
    let folder = folder("refused");
    write(&migrate(POC, &options()).unwrap(), &folder, false).unwrap();
    let before = files(&folder);

    // A time zone that no database has: the node's reader refuses it, and only it knows.
    let nowhere = Options {
        timezone: Some("Mars/Nowhere".to_owned()),
        ..options()
    };
    let refused = write(&migrate(POC, &nowhere).unwrap(), &folder, true).unwrap_err();
    assert!(refused.contains("nothing was written"), "{refused}");
    assert!(refused.contains("household.timezone"), "{refused}");
    assert!(refused.contains("Mars/Nowhere"), "{refused}");
    // Every file of the earlier run is as it was, and nothing was left beside them.
    assert_eq!(files(&folder), before);
}

#[cfg(unix)]
#[test]
fn nothing_is_written_through_a_link() {
    let folder = folder("link");
    let out = folder.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let outside = folder.join("outside.yaml");
    std::fs::write(&outside, "a file of somebody else\n").unwrap();
    std::os::unix::fs::symlink(&outside, out.join(SCREENS)).unwrap();

    let migration = migrate(POC, &options()).unwrap();
    for replace in [false, true] {
        let refused = write(&migration, &out, replace).unwrap_err();
        assert!(refused.contains("is a link"), "{refused}");
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "a file of somebody else\n"
        );
        // No file was written beside the link either.
        assert!(!out.join(HOUSEHOLD).exists());
    }
}

#[test]
fn pictures_are_copied_and_a_file_of_the_poc_is_never_written() {
    let folder = folder("pictures");
    let (poc, out) = (folder.join("poc"), folder.join("out"));
    let migration = migrate(POC, &options()).unwrap();
    // Those the documents name and those that only pending elements name are copied alike.
    assert!(migration.pictures.len() >= 2, "{:?}", migration.pictures);
    assert!(!migration.pictures_pending.is_empty());
    let all = migration.pictures.len() + migration.pictures_pending.len();
    for picture in (migration.pictures.iter()).chain(&migration.pictures_pending) {
        let path = poc.join(picture);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("the picture {picture}")).unwrap();
    }
    let pictures = files(&poc);

    // Copied; then kept without `replace`, and replaced with it.
    assert_eq!(
        copy_pictures(&migration, &poc, &out, false).unwrap(),
        [""; 0]
    );
    let first = out.join(&migration.pictures[0]);
    std::fs::write(&first, "a picture of an earlier run").unwrap();
    let kept = copy_pictures(&migration, &poc, &out, false).unwrap();
    assert_eq!(kept.len(), all);
    assert!(kept[0].contains("already there"), "{kept:?}");
    assert_eq!(
        std::fs::read(&first).unwrap(),
        b"a picture of an earlier run"
    );
    assert_eq!(
        copy_pictures(&migration, &poc, &out, true).unwrap(),
        [""; 0]
    );
    assert_eq!(
        std::fs::read_to_string(&first).unwrap(),
        format!("the picture {}", migration.pictures[0])
    );

    // The PoC's folder as the folder of the documents: every picture is the PoC's own file, and is left.
    let own = copy_pictures(&migration, &poc, &poc, true).unwrap();
    assert_eq!(own.len(), all);
    assert!(
        own.iter().all(|line| line.contains("the PoC's own file")),
        "{own:?}"
    );
    assert_eq!(files(&poc), pictures);

    // A link from the folder of the documents to the PoC's file, and a folder that is such a link.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        std::fs::remove_file(&first).unwrap();
        symlink(poc.join(&migration.pictures[0]), &first).unwrap();
        let linked = copy_pictures(&migration, &poc, &out, true).unwrap();
        assert_eq!(linked.len(), 1, "{linked:?}");
        assert!(linked[0].contains("is a link"), "{linked:?}");
        assert_eq!(files(&poc), pictures);

        let through = folder.join("through");
        std::fs::create_dir_all(&through).unwrap();
        for entry in std::fs::read_dir(&poc).unwrap() {
            let entry = entry.unwrap();
            symlink(entry.path(), through.join(entry.file_name())).unwrap();
        }
        let led = copy_pictures(&migration, &poc, &through, true).unwrap();
        assert_eq!(led.len(), all, "{led:?}");
        assert_eq!(files(&poc), pictures);
    }
}

fn kinds(migration: &Migration, kind: &str) -> Vec<jukelet_poc_migration::Pending> {
    (migration.pending.iter())
        .filter(|element| element.kind == kind)
        .cloned()
        .collect()
}

fn file<'a>(migration: &'a Migration, name: &str) -> &'a str {
    &(migration.files.iter())
        .find(|(file, _)| *file == name)
        .unwrap()
        .1
}

#[test]
fn the_pocs_connect_device_is_a_commented_output_the_household_confirms() {
    for spotify in [Spotify::Pending, Spotify::Write] {
        let migration = migrate(
            POC,
            &Options {
                spotify,
                ..options()
            },
        )
        .unwrap();
        let household = file(&migration, HOUSEHOLD);
        let block = concat!(
            "  # spotify-connect:\n",
            "  #   plugin: spotify-connect\n",
            "  #   settings: { source: spotify }\n\nstations:",
        );
        assert!(household.contains(block), "{household}");
        assert!(household.contains("'Głośnik w kuchni'"), "{household}");
        assert!(
            household.contains("`spotify-connect/glosnik-w-kuchni`"),
            "{household}"
        );
        assert!(household.lines().all(|line| line.chars().count() <= 120));
        // A node reads the Sonos output alone.
        let folder = folder(&format!("connect-{spotify:?}"));
        write(&migration, &folder, false).unwrap();
        let outputs: Vec<String> = (checked(&folder).outputs.keys())
            .map(ToString::to_string)
            .collect();
        assert_eq!(outputs, ["sonos"]);
        let report = file(&migration, REPORT);
        assert!(
            report.contains("commented output `spotify-connect`"),
            "{report}"
        );
        assert_eq!(
            report.contains("which these documents do not have yet"),
            spotify == Spotify::Pending,
            "{report}"
        );
    }
    // Without the device's name the block says where the PoC keeps it.
    let migration = migrate(POC, &plain()).unwrap();
    let household = file(&migration, HOUSEHOLD);
    assert!(
        household.contains("SPOTIFY_PREFERRED_DEVICE")
            && household.contains("#   plugin: spotify-connect"),
        "{household}"
    );
}

/// The fewest options: a speaker and the folder of the files.
fn plain() -> Options {
    Options {
        media: Some("/srv/media".to_owned()),
        ..Options::new("room")
    }
}

const MAIN: &str = "main: { title: T, layout: { rows: 4, cols: 8 } }\n";

#[test]
fn what_follows_a_track_without_continue_in_the_poc_is_said() {
    let poc = format!(
        "{MAIN}genres:
  songs:
    artists:
      - {{ name: Alone, track_id: 0000000000000000000T01 }}
      - {{ name: Asked, track_id: 0000000000000000000T02, continue: none }}
      - {{ name: Episode, episode_id: 0000000000000000000E01 }}
      - {{ name: File, file: a.mp3, continue: album }}
      - {{ name: Artist, spotify_id: 0000000000000000000A01 }}
  quiet:
    continue: none
    artists:
      - {{ name: Handed, track_id: 0000000000000000000T03 }}
"
    );
    let migration = migrate(&poc, &plain()).unwrap();
    // Only the track that nothing speaks for: the PoC follows it with its album or its artist.
    let unasked = kinds(&migration, "continue-default");
    assert_eq!(unasked.len(), 1, "{unasked:?}");
    assert_eq!(unasked[0].from, "genres.songs.artists[0]");
    assert!(unasked[0].reason.contains("rest of its album"));
    assert!(unasked[0].waits_for.contains("D94"));
    assert_eq!(unasked[0].write, None);
    // A file is followed by nothing in the PoC whatever `continue: album` says: no continuation is promised.
    assert!(kinds(&migration, "continue").is_empty());
    let report = file(&migration, REPORT);
    assert!(
        report.contains("genres.songs.artists[3]: `continue: album` does nothing in the PoC"),
        "{report}"
    );
    assert!(report.contains("1 artists have no `continue`"), "{report}");
}

/// `continue: group` and `continue: artist` are written as the values of `core.next` of the same words, on the
/// screen and on the placement, and `jukelet config check` accepts them; the report says what `artist` goes on
/// with.
#[test]
fn continue_group_and_artist_are_written_as_core_next() {
    let poc = format!(
        "{MAIN}genres:
  songs:
    continue: group
    artists:
      - {{ name: File, file: a.mp3 }}
      - {{ name: Track, track_id: 0000000000000000000T01, continue: artist }}
"
    );
    let migration = migrate(
        &poc,
        &Options {
            spotify: Spotify::Write,
            ..plain()
        },
    )
    .unwrap();
    assert!(kinds(&migration, "continue").is_empty());
    let folder = folder("next");
    write(&migration, &folder, false).unwrap();
    checked(&folder);
    let screens = file(&migration, SCREENS);
    assert!(
        screens.contains("  songs:\n    name: songs\n    behaviours: { core.next: group }\n"),
        "{screens}"
    );
    assert!(
        screens.contains("        behaviours: { core.next: artist }\n"),
        "{screens}"
    );
    let report = file(&migration, REPORT);
    assert!(
        report.contains("`continue: artist` is written as `core.next: artist`"),
        "{report}"
    );
}

#[test]
fn a_picture_that_the_poc_never_shows_is_said() {
    let poc = format!(
        "{MAIN}genres:
  songs:
    artists:
      - {{ name: Both, file: a.mp3, icon: \"🐻\", image: tiles/unseen.png }}
      - name: Show
        show_id: 0000000000000000000S01
        episodes:
          0000000000000000000E01: {{ icon: \"🦊\", image: tiles/hidden.png }}
          0000000000000000000E02: {{ image: tiles/waits.png }}
"
    );
    let migration = migrate(&poc, &plain()).unwrap();
    let report = file(&migration, REPORT);
    assert!(
        report.contains(
            "genres.songs.artists[0]: the entry has an `icon` and an `image` (tiles/unseen.png)"
        ),
        "{report}"
    );
    assert!(
        report.contains(
            "the episode 0000000000000000000E01 has an `icon` and an `image` (tiles/hidden.png)"
        ),
        "{report}"
    );
    // A picture that only a pending element names is not counted among those of the documents.
    assert_eq!(migration.pictures, [""; 0]);
    assert_eq!(migration.pictures_pending, ["tiles/waits.png"]);
    assert!(
        migration
            .carried
            .contains(&("pictures the documents name", 0)),
        "{:?}",
        migration.carried
    );
    assert!(
        report.contains("1 more pictures are named only by elements that wait"),
        "{report}"
    );
}

#[test]
fn nothing_given_for_the_limit_is_dropped_and_no_half_of_it_is_written() {
    // No genre has the limit: the number has nothing to limit.
    let poc =
        format!("{MAIN}genres:\n  songs:\n    artists:\n      - {{ name: A, file: a.mp3 }}\n");
    let refused = migrate(&poc, &options()).unwrap_err();
    assert!(
        refused.contains("--story-limit") && refused.contains("daily_limit"),
        "{refused}"
    );

    // Every item of the limit waits: the rule waits whole, with its words, and so does the recording.
    let poc = format!(
        "{MAIN}genres:
  stories:
    daily_limit: true
    artists:
      - {{ name: One, episode_id: 0000000000000000000E01 }}
      - {{ name: Found by name }}
"
    );
    let migration = migrate(&poc, &options()).unwrap();
    let household = file(&migration, HOUSEHOLD);
    for half in ["rules:", "speech:", "say:", "limit.mp3"] {
        assert!(!household.contains(half), "{half} in {household}");
    }
    let report = file(&migration, REPORT);
    assert!(!report.contains("copy it from the PoC's media"), "{report}");
    let pending = file(&migration, PENDING);
    let limit = kinds(&migration, "limit");
    assert_eq!(limit.len(), 1);
    assert_eq!(limit[0].at, "rules.daily-limit");
    for part in [
        "limit: 2",
        "180s",
        "say:",
        "Na dziś wystarczy.",
        "spotify:episode:0000000000000000000E01",
    ] {
        assert!(pending.contains(part), "{part} is not in {pending}");
    }
    let recording = kinds(&migration, "limit-recording");
    assert_eq!(recording.len(), 1);
    assert_eq!(recording[0].at, "speech.recorded");
    assert!(pending.contains("file: sounds/limit.mp3"), "{pending}");

    // The entry written by name is named in the reason, and `write` holds items only.
    assert!(
        limit[0].reason.contains("genres.stories.artists[1]"),
        "{:?}",
        limit[0]
    );
    assert!(!pending.contains("found by the name"), "{pending}");
    assert!(
        limit[0]
            .reason
            .contains("covers the albums and tracks the Spotify source"),
        "{:?}",
        limit[0]
    );
}

#[test]
fn the_summary_counts_each_kind_by_what_its_elements_wait_for() {
    let migration = migrate(POC, &options()).unwrap();
    let report = file(&migration, REPORT);
    let summary = report.split("Each element").next().unwrap();
    let mut counted = 0;
    for element in &migration.pending {
        let same = (migration.pending.iter())
            .filter(|other| other.kind == element.kind && other.waits_for == element.waits_for)
            .count();
        let line = format!(
            "  {same:>4}  {}: waits for {}\n",
            element.kind, element.waits_for
        );
        assert!(summary.contains(&line), "{line} is not in {summary}");
        counted += 1;
    }
    assert!(summary.contains(&format!("{counted} in all")));
    // The account's favourites wait for another row than its lists.
    let waits = |kind: &str| {
        let mut waits: Vec<&str> = (migration.pending.iter())
            .filter(|element| element.kind == kind)
            .map(|element| element.waits_for)
            .collect();
        waits.sort_unstable();
        waits.dedup();
        waits.len()
    };
    assert_eq!(waits("spotify-library"), 2);
    assert_eq!(summary.matches("  spotify-library: waits for").count(), 2);
}

#[test]
fn the_limit_of_a_genre_is_true_or_false_or_not_there() {
    for (written, limited) in [
        ("true", true),
        ("false", false),
        ("null", false),
        ("~", false),
    ] {
        let poc = format!(
            "{MAIN}genres:\n  a:\n    daily_limit: {written}\n    artists:\n      - {{ name: A, file: a.mp3 }}\n"
        );
        let options = Options {
            story_limit: limited.then_some(1),
            ..plain()
        };
        let migration =
            migrate(&poc, &options).unwrap_or_else(|refused| panic!("{written}: {refused}"));
        assert_eq!(
            file(&migration, HOUSEHOLD).contains("rules:"),
            limited,
            "{written}"
        );
    }
}

#[test]
fn an_entry_with_nothing_to_find_has_no_key_as_in_the_poc() {
    // The PoC's loader lets a name pass that is there and empty; its screens then have nothing to search for.
    let poc = format!(
        "{MAIN}genres:\n  a:\n    artists:\n      - {{ name: \"\" }}\n      - {{ spotify_id: \"\" }}\n      - {{ name: A, file: a.mp3 }}\n"
    );
    let migration = migrate(&poc, &plain()).unwrap();
    assert!(kinds(&migration, "spotify-search").is_empty());
    let report = file(&migration, REPORT);
    for entry in ["genres.a.artists[0]", "genres.a.artists[1]"] {
        assert!(
            report.contains(&format!(
                "{entry}: the entry has neither an identifier nor a name"
            )),
            "{report}"
        );
    }
    let screens = file(&migration, SCREENS);
    assert_eq!(screens.matches("item:").count(), 1, "{screens}");
}
