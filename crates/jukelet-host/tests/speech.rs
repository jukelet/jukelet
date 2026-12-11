//! Speech through a node (F-ACT-11, row D3 of the plan for 0.3, D109): a message said on a station is formatted in
//! the language of its active profile, made by the profile's voice, an engine the configuration names as a command,
//! kept, and announced on the station's output; one whose sound cannot be made, or said to a profile without a voice,
//! is said in the log. A recording of the configuration is said instead of its text, and the texts said without values
//! are made ahead of time when the configuration changes.
#![cfg(unix)]

mod common;

use common::*;
use jukelet_core::Event;
use jukelet_core::announce::Unspoken;
use jukelet_core::message::{Message, Value};
use jukelet_host::config::parse;
use jukelet_plugin_api::types::PlayableForm;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEVICE: &str = "tab";

/// The household of the other tests, speaking Polish in the voice `fake`, whose engine is the shell `script`; its
/// output plays the node's own files, and an announcement only while nothing plays.
fn document(script: &str, voice: bool) -> String {
    let household = match voice {
        true => "household: { language: pl, voice: fake }\n",
        false => "household: { language: pl }\n",
    };
    let script = script.replace('\'', "''");
    HOUSEHOLD.replace(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { local-files: true, plays: [wav, pcm], announce: [when-silent] } }",
    ) + household
        + &format!(
            "speech:\n  voices:\n    fake: {{ command: [sh, -c, '{script}', engine, '{{output}}', '{{language}}'] }}\n"
        )
}

/// Writes a WAV header, then the language and the text the engine was given.
const WRITES: &str = r#"{ printf 'RIFF\0\0\0\0WAVE'; printf '%s:' "$2"; cat; } > "$1""#;

fn scratch(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("jukelet-host-speech-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn say(home: &mut Household) {
    home.node.say(
        "demo".parse().unwrap(),
        Message::new("now-playing").with("title", Value::Text("Kołysanka".into())),
        "now-playing".into(),
        1,
        Duration::from_secs(10),
        None,
    );
    home.node.wait_for_speech(Duration::from_secs(10));
}

fn sound(home: &Household) -> Option<(String, PathBuf)> {
    let output = home.output.borrow();
    let taken = output.taken(DEVICE)?;
    match &taken.form {
        PlayableForm::LocalFile(file) => Some((taken.title.clone(), PathBuf::from(&file.path))),
        _ => None,
    }
}

fn in_folder(path: &Path, folder: &Path) -> bool {
    path.parent() == Some(folder)
}

#[test]
fn a_message_is_said_in_the_profile_s_language_and_voice_and_its_sound_is_kept() {
    let folder = scratch("said");
    let mut home = household(&document(WRITES, true));
    home.node.use_speech_folder(folder.clone());
    home.node.take_events();

    say(&mut home);
    let events = home.node.take_events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Announcing { .. })),
        "{events:?}"
    );
    let (title, path) = sound(&home).expect("the output was handed the sound");
    assert_eq!(title, "Teraz gra: Kołysanka.");
    assert!(in_folder(&path, &folder), "{path:?}");
    assert_eq!(
        &std::fs::read(&path).unwrap()[12..],
        "pl:Teraz gra: Kołysanka.".as_bytes()
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_sound_that_cannot_be_made_or_a_profile_without_a_voice_is_said_in_the_log() {
    let folder = scratch("unsaid");
    let mut home = household(&document("echo 'no such model' >&2; exit 2", true));
    home.node.use_speech_folder(folder.clone());
    home.node.take_log();
    say(&mut home);
    let said = home.node.take_log();
    assert!(
        said.iter().any(|line| line.starts_with(
            "cannot speak now on the output 'browser/tab': its sound cannot be made: the voice's engine 'sh' ended with"
        ) && line.ends_with("no such model")),
        "{said:?}"
    );
    assert!(sound(&home).is_none());

    let mut home = household(&document(WRITES, false));
    home.node.use_speech_folder(folder.clone());
    home.node.take_log();
    say(&mut home);
    let said = home.node.take_log();
    assert!(
        said.contains(
            &"cannot speak now on the output 'browser/tab': the profile has no voice, nor has the household, \
              and the text no recording"
                .to_owned()
        ),
        "{said:?}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

fn ask(home: &mut Household, title: &str, within: Duration) {
    home.node.say(
        "demo".parse().unwrap(),
        Message::new("now-playing").with("title", Value::Text(title.into())),
        "now-playing".into(),
        1,
        within,
        None,
    );
}

#[test]
fn the_time_a_sound_takes_to_make_is_time_it_waited_and_a_newer_one_of_its_kind_is_said_instead() {
    let folder = scratch("late");
    // The engine makes nothing until the test opens the gate, so that a sound is still being made when the test says
    // so, however slowly a busy machine runs the test (the second reading of row D4 of 0.4 suspected the 0.2 s that
    // it slept before). It waits a thousand rounds at most, so that a test that failed before it opened the gate
    // leaves no engine waiting behind it.
    let gate = folder.join("gate");
    let engine = format!(
        "n=0; while [ ! -e '{}' ] && [ $n -lt 1000 ]; do sleep 0.01; n=$((n + 1)); done; {WRITES}",
        gate.display()
    );
    let mut home = household(&document(&engine, true));
    home.node.use_speech_folder(folder.join("sounds"));
    home.node.take_log();
    ask(&mut home, "Kołysanka", Duration::from_millis(100));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(&gate, b"").unwrap();
    home.node.wait_for_speech(Duration::from_secs(10));
    let said = home.node.take_log();
    assert!(
        said.iter()
            .any(|line| line.contains("it waited longer than it may")),
        "{said:?}"
    );
    assert!(sound(&home).is_none());

    home.node.take_events();
    std::fs::remove_file(&gate).unwrap();
    ask(&mut home, "Pierwsza", Duration::from_secs(10));
    ask(&mut home, "Druga", Duration::from_secs(10));
    std::fs::write(&gate, b"").unwrap();
    home.node.wait_for_speech(Duration::from_secs(10));
    let (title, _) = sound(&home).expect("the output was handed a sound");
    assert_eq!(title, "Teraz gra: Druga.");
    let events = home.node.take_events();
    assert!(
        events.iter().any(|event| matches!(
            event,
            Event::NotSpoken {
                reason: Unspoken::Replaced,
                ..
            }
        )),
        "{events:?}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

fn says(home: &mut Household, message: Message) {
    home.node.say(
        "demo".parse().unwrap(),
        message,
        "said".into(),
        1,
        Duration::from_secs(10),
        None,
    );
    home.node.wait_for_speech(Duration::from_secs(10));
}

#[test]
fn a_recording_is_said_instead_of_its_text_also_to_a_profile_without_a_voice() {
    let folder = scratch("recorded");
    std::fs::create_dir_all(folder.join("recordings")).unwrap();
    std::fs::write(folder.join("recordings/teraz.wav"), b"RIFF\0\0\0\0WAVE").unwrap();
    let recorded = |file: &str| {
        format!(
            "  recorded:\n    - {{ language: pl, text: 'Teraz gra: Kołysanka. ', file: {file} }}\n"
        )
    };
    let written = document(WRITES, false) + &recorded("recordings/teraz.wav");
    let mut home = household_in(&written, &folder, Simulators::default());
    say(&mut home);
    let (title, path) = sound(&home).expect("the output was handed the recording");
    assert_eq!(title, "Teraz gra: Kołysanka.");
    assert_eq!(
        path,
        folder.canonicalize().unwrap().join("recordings/teraz.wav")
    );

    // A recording whose file is not there is said in the log, and the voice says its text instead.
    let written = document(WRITES, true) + &recorded("recordings/missing.wav");
    let mut home = household_in(&written, &folder, Simulators::default());
    home.node.use_speech_folder(folder.join("speech"));
    home.node.take_log();
    say(&mut home);
    let said = home.node.take_log();
    let missing = "the recording of 'Teraz gra: Kołysanka.' in 'pl', 'recordings/missing.wav', cannot be played: \
                   there is no such file";
    assert!(said.iter().any(|line| line == missing), "{said:?}");
    let (_, path) = sound(&home).expect("the output was handed the voice's sound");
    assert!(in_folder(&path, &folder.join("speech")), "{path:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The texts of the sounds kept in `folder`.
fn kept(folder: &Path) -> Vec<String> {
    let mut texts: Vec<String> = (std::fs::read_dir(folder).into_iter().flatten())
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "txt")
        })
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|made_of| made_of.rsplit('\n').next().map(str::to_owned))
        .collect();
    texts.sort();
    texts
}

#[test]
fn the_texts_said_without_values_are_made_ahead_of_time_when_the_configuration_changes() {
    let here = scratch("ahead");
    let sounds = here.join("speech");
    let runs = here.join("runs");
    let script = format!("echo >> '{}'; {WRITES}", runs.display());
    let count = || std::fs::read_to_string(&runs).map_or(0, |runs| runs.lines().count());
    let mut home = household(&document(&script, true));
    home.node.use_speech_folder(sounds.clone());
    home.node.pump();
    home.node.wait_for_speech(Duration::from_secs(10));
    assert_eq!(
        kept(&sounds),
        [
            "Nie wiem, która jest godzina.",
            "Słucha profil prywatny.",
            "Ta stacja nie mówi, co gra."
        ]
    );
    assert_eq!(count(), 3);

    // Said now, it is not made again.
    says(&mut home, Message::new("station-does-not-say"));
    let (title, path) = sound(&home).expect("the output was handed the sound");
    assert_eq!(title, "Ta stacja nie mówi, co gra.");
    assert!(in_folder(&path, &sounds), "{path:?}");
    assert_eq!(count(), 3);

    // A household that speaks English has its English sound made.
    let english = document(&script, true).replace("language: pl", "language: en");
    let config = parse(&english, "home.yaml").unwrap();
    home.node.apply(&config, &home.plugins).unwrap();
    home.node.pump();
    home.node.wait_for_speech(Duration::from_secs(10));
    assert_eq!(
        kept(&sounds),
        [
            "A private profile is listening.",
            "I don't know what time it is.",
            "Nie wiem, która jest godzina.",
            "Słucha profil prywatny.",
            "Ta stacja nie mówi, co gra.",
            "This station does not say what it plays."
        ]
    );
    assert_eq!(count(), 6);

    // A text whose recording cannot be played is said by the voice, so its sound is made ahead as well; the log says
    // so once, not at each change.
    std::fs::remove_dir_all(&sounds).unwrap();
    let recorded = english.replace("language: en", "language: pl")
        + "  recorded:\n    - { language: pl, text: 'Ta stacja nie mówi, co gra.', file: a.wav }\n";
    let config = parse(&recorded, "home.yaml").unwrap();
    let unplayable = |log: Vec<String>| {
        (log.iter())
            .filter(|line| line.contains("cannot be played"))
            .count()
    };
    home.node.take_log();
    for told in [1, 0] {
        home.node.apply(&config, &home.plugins).unwrap();
        home.node.pump();
        home.node.wait_for_speech(Duration::from_secs(10));
        assert_eq!(unplayable(home.node.take_log()), told);
    }
    assert_eq!(
        kept(&sounds),
        [
            "Nie wiem, która jest godzina.",
            "Słucha profil prywatny.",
            "Ta stacja nie mówi, co gra."
        ]
    );
    assert_eq!(count(), 9);

    // One whose recording can be played has none made; a text without a recording still has.
    let folder = here.join("config");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.wav"), b"RIFF\0\0\0\0WAVE").unwrap();
    let mut home = household_in(&recorded, &folder, Simulators::default());
    let other = here.join("speech-recorded");
    home.node.use_speech_folder(other.clone());
    home.node.pump();
    home.node.wait_for_speech(Duration::from_secs(10));
    assert_eq!(
        kept(&other),
        ["Nie wiem, która jest godzina.", "Słucha profil prywatny."]
    );
    assert_eq!(count(), 11);
    let _ = std::fs::remove_dir_all(&here);
}

#[test]
fn a_press_that_a_rule_refuses_hears_the_words_given_to_its_template_made_ahead_of_time() {
    let here = scratch("refused");
    let sounds = here.join("speech");
    let runs = here.join("runs");
    let script = format!("echo >> '{}'; {WRITES}", runs.display());
    let count = || std::fs::read_to_string(&runs).map_or(0, |runs| runs.lines().count());
    let written = document(&script, true)
        + r#"rules:
  sam-a-day:
    scope: { profile: family }
    template: daily-count-limit
    with: { limit: 0, items: [ { source: catalogue, path: sam/1 } ], say: { pl: "Na dziś to już wszystko." } }
"#;
    let mut home = household(&written);
    home.node.use_speech_folder(sounds.clone());
    home.node.pump();
    home.node.wait_for_speech(Duration::from_secs(10));
    assert!(
        kept(&sounds).contains(&"Na dziś to już wszystko.".to_owned()),
        "{:?}",
        kept(&sounds)
    );
    let made = count();

    home.surface.borrow_mut().press("deck", 0, 0).unwrap();
    home.node.pump();
    home.node.wait_for_speech(Duration::from_secs(10));
    let (title, path) = sound(&home).expect("the output was handed the words");
    assert_eq!(title, "Na dziś to już wszystko.");
    assert!(in_folder(&path, &sounds), "{path:?}");
    assert_eq!(count(), made, "the words were made ahead of time");
    let _ = std::fs::remove_dir_all(&here);
}
