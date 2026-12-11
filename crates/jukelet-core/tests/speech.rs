//! Speech (F-ACT-11, row D3 of the plan for 0.3, D109): the configuration's voices, each the command of an engine the
//! household installs; a profile's voice or the household's; and a message said on a station, which the core asks the
//! host to make in the language and the voice of the station's active profile; and the recordings said instead of
//! texts, which the host finds by the text it formats.

use jukelet_core::announce::Unspoken;
use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::message::{Language, Message, Value};
use jukelet_core::speech::{Recording, Voice};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::playback::{Accepts, Encoding, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn gosia() -> Json {
    json!({ "command": ["piper", "-m", "/opt/voices/pl_PL-gosia-medium.onnx", "-f", "{output}"] })
}

/// A station whose default profile is Mia, with Leo beside her; the household, the profiles and the voices as given.
fn document(household: Json, mia: Json, voices: Json) -> Json {
    let mut mia_written = json!({ "name": "Mia", "home": "home" });
    mia_written
        .as_object_mut()
        .unwrap()
        .extend(mia.as_object().unwrap().clone());
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": { "output": "speaker/one", "default-profile": "mia", "selectable-profiles": ["mia", "leo"] }
        },
        "household": household,
        "profiles": { "mia": mia_written, "leo": { "name": "Leo", "home": "home", "language": "en" } },
        "screens": { "home": { "name": "Home", "placements": {} } },
        "speech": { "voices": voices }
    })
}

fn config(household: Json, mia: Json, voices: Json) -> Config {
    validate(&serde_json::from_value(document(household, mia, voices)).unwrap())
        .expect("the document is valid")
}

fn problems(household: Json, mia: Json, voices: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document(household, mia, voices)) {
        Err(error) => vec![(String::new(), error.to_string())],
        Ok(document) => match validate(&document) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|Problem { path, message }| (path, message))
                .collect(),
        },
    }
}

fn profile<'a>(config: &'a Config, name: &str) -> &'a jukelet_core::profile::Profile {
    (config.stations[0].profiles.selectable())
        .iter()
        .find(|profile| profile.key == key(name))
        .unwrap()
}

fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: key("hall"),
            profiles: config.stations[0].profiles.clone(),
            output: key("speaker/one"),
            light: None,
        }],
        screens: config.screens.clone(),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker/one"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core
}

fn now_playing() -> Message {
    Message::new("now-playing").with("title", Value::Text("Kołysanka".into()))
}

fn say(core: &mut Core) -> Vec<Output> {
    core.step(Input::Say {
        station: key("hall"),
        message: now_playing(),
        kind: "now-playing".into(),
        priority: 2,
        within_ms: 10_000,
        surface: Some(DECK),
    })
}

#[test]
fn a_voice_is_its_engine_s_command_and_a_profile_has_its_own_or_the_household_s() {
    let voices = json!({ "gosia": gosia(), "lessac": { "command": ["piper", "-f", "{output}"] } });
    let config = config(json!({ "voice": "gosia" }), json!({}), voices.clone());
    assert_eq!(
        config.voices.get(&key("gosia")),
        Some(&Voice {
            command: vec![
                "piper".into(),
                "-m".into(),
                "/opt/voices/pl_PL-gosia-medium.onnx".into(),
                "-f".into(),
                "{output}".into()
            ]
        })
    );
    assert_eq!(profile(&config, "mia").voice, Some(key("gosia")));
    assert_eq!(profile(&config, "leo").voice, Some(key("gosia")));

    let config = self::config(
        json!({ "voice": "gosia" }),
        json!({ "voice": "lessac" }),
        voices.clone(),
    );
    assert_eq!(profile(&config, "mia").voice, Some(key("lessac")));
    assert_eq!(profile(&config, "leo").voice, Some(key("gosia")));

    let config = self::config(json!({}), json!({}), voices);
    assert_eq!(profile(&config, "mia").voice, None);
}

#[test]
fn a_voice_that_is_not_there_or_a_command_without_its_output_is_a_problem_where_it_is_written() {
    assert_eq!(
        problems(
            json!({ "voice": "anna" }),
            json!({ "voice": "ewa" }),
            json!({ "gosia": gosia() })
        ),
        [
            (
                "household.voice".to_owned(),
                "there is no voice 'anna' in speech.voices".to_owned()
            ),
            (
                "profiles.mia.voice".to_owned(),
                "there is no voice 'ewa' in speech.voices".to_owned()
            ),
        ]
    );
    let found = problems(
        json!({}),
        json!({}),
        json!({ "gosia": { "command": ["piper", "-m", "gosia.onnx"] } }),
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "speech.voices.gosia.command");
    assert!(found[0].1.contains("'{output}'"), "{found:?}");
}

#[test]
fn a_message_is_made_in_the_language_and_the_voice_of_the_station_s_active_profile() {
    let config = config(
        json!({ "voice": "gosia" }),
        json!({ "language": "pl-PL" }),
        json!({ "gosia": gosia() }),
    );
    let mut core = start(&config);
    assert_eq!(
        say(&mut core),
        [Output::Effect(Effect::Speak {
            output: key("speaker/one"),
            message: now_playing(),
            language: Language::Pl,
            voice: Some(key("gosia")),
            kind: "now-playing".into(),
            priority: 2,
            within_ms: 10_000,
            surface: Some(DECK),
        })]
    );

    // A station that is not there says nothing.
    let outputs = core.step(Input::Say {
        station: key("attic"),
        message: now_playing(),
        kind: "now-playing".into(),
        priority: 2,
        within_ms: 10_000,
        surface: None,
    });
    assert!(outputs.is_empty(), "{outputs:?}");
}

#[test]
fn without_a_voice_or_when_its_sound_cannot_be_made_the_node_cannot_speak_now() {
    let config = config(json!({}), json!({}), json!({ "gosia": gosia() }));
    let mut core = start(&config);
    // Without a voice the host is still asked: the text may have a recording, which only the host can tell.
    assert_eq!(
        say(&mut core),
        [Output::Effect(Effect::Speak {
            output: key("speaker/one"),
            message: now_playing(),
            language: Language::En,
            voice: None,
            kind: "now-playing".into(),
            priority: 2,
            within_ms: 10_000,
            surface: Some(DECK),
        })]
    );
    for reason in [
        Unspoken::NoVoice,
        Unspoken::NotMade("the voice's engine 'piper' cannot be started".into()),
    ] {
        let outputs = core.step(Input::NotSaid {
            output: key("speaker/one"),
            surface: Some(DECK),
            reason: reason.clone(),
        });
        assert_eq!(
            outputs,
            [Output::Event(Event::NotSpoken {
                output: key("speaker/one"),
                surface: Some(DECK),
                reason,
            })]
        );
    }
}

fn recorded(recorded: Json) -> Result<Config, Vec<(String, String)>> {
    let mut document = document(json!({}), json!({}), json!({}));
    document["speech"]["recorded"] = recorded;
    let document = serde_json::from_value(document)
        .map_err(|error| vec![(String::new(), error.to_string())])?;
    validate(&document).map_err(|problems| {
        (problems.into_iter())
            .map(|Problem { path, message }| (path, message))
            .collect()
    })
}

fn stored(container: &str, codec: Option<&str>) -> Encoding {
    Encoding {
        container: container.parse().ok(),
        codec: codec.and_then(|codec| codec.parse().ok()),
    }
}

#[test]
fn a_recording_is_a_sound_file_of_the_configuration_said_instead_of_a_text_in_a_language() {
    let config = recorded(json!([
        { "language": "pl", "text": " Dobranoc. ", "file": "./recordings/dobranoc.wav" },
        { "language": "en-GB", "text": "Good night.", "file": "recordings/good-night.OPUS" },
        { "language": "en", "text": "Dobranoc.", "file": "recordings/dobranoc.mp3" },
    ]))
    .expect("the recordings are valid");
    assert_eq!(
        config.recordings.into_iter().collect::<Vec<_>>(),
        [
            (
                (Language::En, "Dobranoc.".to_owned()),
                Recording {
                    file: "recordings/dobranoc.mp3".into(),
                    encoding: stored("mp3", Some("mp3")),
                }
            ),
            (
                (Language::En, "Good night.".to_owned()),
                Recording {
                    file: "recordings/good-night.OPUS".into(),
                    encoding: stored("ogg", Some("opus")),
                }
            ),
            (
                (Language::Pl, "Dobranoc.".to_owned()),
                Recording {
                    file: "recordings/dobranoc.wav".into(),
                    encoding: stored("wav", None),
                }
            ),
        ]
    );

    let found = recorded(json!([
        { "language": "de", "text": "Gute Nacht.", "file": "a.wav" },
        { "language": "p!", "text": "Dobranoc.", "file": "a.wav" },
        { "language": "pl", "text": "  ", "file": "a.wav" },
        { "language": "pl", "text": "Dobranoc.", "file": "/home/a.wav" },
        { "language": "pl", "text": "Dobranoc.", "file": "../a.wav" },
        { "language": "pl", "text": "Dobranoc.", "file": "a.txt" },
        { "language": "pl", "text": "Dobranoc.", "file": "a.wav" },
        { "language": "pl", "text": "Dobranoc. ", "file": "b.wav" },
    ]))
    .unwrap_err();
    let at: Vec<&str> = found.iter().map(|(at, _)| at.as_str()).collect();
    assert_eq!(
        at,
        [
            "speech.recorded[0].language",
            "speech.recorded[1].language",
            "speech.recorded[2].text",
            "speech.recorded[3].file",
            "speech.recorded[4].file",
            "speech.recorded[5].file",
            "speech.recorded[7].text",
        ],
        "{found:?}"
    );
    assert!(found[0].1.contains("en, pl"), "{found:?}");
    assert!(
        found[3]
            .1
            .contains("relative to the folder of the configuration"),
        "{found:?}"
    );
    assert!(found[4].1.contains("no `..`"), "{found:?}");
    assert!(found[5].1.contains("`.wav`"), "{found:?}");
    assert!(found[6].1.contains("has a recording already"), "{found:?}");
}
