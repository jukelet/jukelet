//! The voices of the household's speech (ADR 0021, F-ACT-11, D41, D109). A voice is a speech engine that the node
//! runs as an external program: a command whose arguments say where the sound goes and, if the engine takes it so,
//! the text and its language. Jukelet bundles no engine and no weights: the household installs the engine it chooses
//! and names its command here. The core reads the voices so that a profile's and the household's `voice` can be
//! checked; the host runs them.
//!
//! In an argument, [`OUTPUT`] stands for the WAV file the engine writes, [`TEXT`] for the text to say and
//! [`LANGUAGE`] for the language it is said in, the tag of a catalogue such as `pl`; each may stand inside a longer
//! argument, as in `--output-filename={output}`. A command without [`TEXT`] is given the text on its standard input.
//!
//! A **recording** is a sound file of the configuration that is said instead of a text in a language, in whichever
//! voice the text would be said, also to a profile without one: the household's own voice, or a sound made
//! elsewhere. The host matches it to the text it formats, since only a host formats messages (ADR 0034).

use crate::message::Language;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use jukelet_domain::playback::Encoding;
use serde::Deserialize;

/// What stands in an argument for the file the engine writes.
pub const OUTPUT: &str = "{output}";
/// What stands in an argument for the text to say.
pub const TEXT: &str = "{text}";
/// What stands in an argument for the language of the text, as the tag of a catalogue (`pl`, `en`).
pub const LANGUAGE: &str = "{language}";

/// The section `speech` as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SpeechDocument {
    /// The voices, by their keys, which a profile's and the household's `voice` name.
    #[serde(default)]
    pub voices: BTreeMap<ConfigKey, VoiceDocument>,
    /// The recordings, each said instead of a text in a language.
    #[serde(default)]
    pub recorded: Vec<RecordingDocument>,
}

/// A recording as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RecordingDocument {
    /// The language of the text, as a tag of a language the node's messages are written in (`pl`, `pl-PL`, `en`).
    pub language: String,
    /// The text the recording says, as the node would say it.
    pub text: String,
    /// The sound file, by its path relative to the folder of the configuration.
    pub file: String,
}

/// A voice as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct VoiceDocument {
    /// The program and its arguments, run without a shell.
    pub command: Vec<String>,
}

/// A voice: the command of its engine, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    /// The program, then its arguments, with the placeholders as written.
    pub command: Vec<String>,
}

impl Voice {
    /// Whether the engine is given the text in an argument; otherwise on its standard input.
    pub fn takes_text_as_argument(&self) -> bool {
        (self.command.iter().skip(1)).any(|argument| argument.contains(TEXT))
    }
}

/// A recording: a sound file said instead of a text in a language, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// The file, by its path relative to the folder of the configuration, without `.` folders.
    pub file: String,
    /// How the file is stored, as its extension tells.
    pub encoding: Encoding,
}

/// The extensions of the sound files a recording may be, and how each is stored: an Ogg file holds Vorbis or Opus and
/// a WAV file may hold more than plain samples, so their codec is not named.
const SOUND_FILES: [(&str, &str, Option<&str>); 6] = [
    ("aac", "adts", Some("aac")),
    ("flac", "flac", Some("flac")),
    ("mp3", "mp3", Some("mp3")),
    ("ogg", "ogg", None),
    ("opus", "ogg", Some("opus")),
    ("wav", "wav", None),
];

/// The language of the node's messages a tag of the configuration names, by its primary subtag; a problem at `at` if
/// it is no tag or names another language, which `what` is not said in: a profile of another language is spoken to in
/// English (D119).
pub(crate) fn spoken_language(
    at: &str,
    tag: &str,
    what: &str,
    problem: &mut impl FnMut(String, String),
) -> Option<Language> {
    if !crate::config::language(at, tag, problem) {
        return None;
    }
    let language = Language::of(Some(tag));
    let primary = tag.split('-').next().unwrap_or_default();
    if !language.tag().eq_ignore_ascii_case(primary) {
        let tags: Vec<&str> = (Language::ALL.iter())
            .map(|language| language.tag())
            .collect();
        problem(
            at.into(),
            format!(
                "{what} in a language of the node's messages, {}; found '{tag}'",
                tags.join(", ")
            ),
        );
        return None;
    }
    Some(language)
}

/// The recordings of the section, by the language and the text they are said instead of, the text without the
/// spaces around it; one with a problem is left out. `file` checks a path as the configuration's files are checked.
pub fn recordings(
    written: Option<&SpeechDocument>,
    file: impl Fn(&str, &str) -> Result<String, String>,
    problem: &mut impl FnMut(String, String),
) -> BTreeMap<(Language, String), Recording> {
    let mut recordings = BTreeMap::new();
    let Some(written) = written else {
        return recordings;
    };
    for (at, recording) in written.recorded.iter().enumerate() {
        let at = format!("speech.recorded[{at}]");
        let Some(language) = spoken_language(
            &format!("{at}.language"),
            &recording.language,
            "a recording is said instead of a text",
            problem,
        ) else {
            continue;
        };
        let text = recording.text.trim();
        if text.is_empty() {
            problem(
                format!("{at}.text"),
                "a recording names the text it is said instead of".into(),
            );
            continue;
        }
        let checked = file(&recording.file, "a recording").and_then(|path| {
            let extension = path
                .rsplit_once('.')
                .map(|(_, extension)| extension.to_ascii_lowercase());
            let stored = SOUND_FILES
                .iter()
                .find(|(known, _, _)| Some(*known) == extension.as_deref());
            match stored {
                Some((_, container, codec)) => Ok(Recording {
                    file: path,
                    encoding: Encoding {
                        container: container.parse().ok(),
                        codec: codec.and_then(|codec| codec.parse().ok()),
                    },
                }),
                None => {
                    let known: Vec<String> = SOUND_FILES
                        .iter()
                        .map(|(known, _, _)| format!("`.{known}`"))
                        .collect();
                    Err(format!(
                        "a recording is a sound file named {}",
                        known.join(", ")
                    ))
                }
            }
        });
        let recording = match checked {
            Ok(recording) => recording,
            Err(reason) => {
                problem(format!("{at}.file"), reason);
                continue;
            }
        };
        let key = (language, String::from(text));
        if recordings.contains_key(&key) {
            problem(
                format!("{at}.text"),
                format!("'{text}' in '{language}' has a recording already"),
            );
            continue;
        }
        recordings.insert(key, recording);
    }
    recordings
}

/// The voices of the section, each checked; one with a problem is left out.
pub fn voices(
    written: Option<&SpeechDocument>,
    problem: &mut impl FnMut(String, String),
) -> BTreeMap<ConfigKey, Voice> {
    let Some(written) = written else {
        return BTreeMap::new();
    };
    (written.voices.iter())
        .filter_map(|(key, voice)| {
            let at = format!("speech.voices.{key}.command");
            let command = &voice.command;
            let Some(program) = command.first() else {
                problem(at, "a voice's command names its program and its arguments".into());
                return None;
            };
            if program.is_empty() || program.contains('{') {
                problem(
                    at,
                    format!("a voice's command starts with its program; found '{program}'"),
                );
                return None;
            }
            if !command[1..].iter().any(|argument| argument.contains(OUTPUT)) {
                problem(
                    at,
                    format!("a voice's command says where the engine writes the sound, with '{OUTPUT}' in an argument"),
                );
                return None;
            }
            let voice = Voice {
                command: command.clone(),
            };
            Some((key.clone(), voice))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn checked(command: &[&str]) -> Result<Voice, Vec<(String, String)>> {
        let key: ConfigKey = "gosia".parse().unwrap();
        let written = SpeechDocument {
            voices: BTreeMap::from([(
                key.clone(),
                VoiceDocument {
                    command: command.iter().map(|argument| (*argument).into()).collect(),
                },
            )]),
            recorded: Vec::new(),
        };
        let mut problems = Vec::new();
        let mut voices = voices(Some(&written), &mut |at, what| problems.push((at, what)));
        voices.remove(&key).ok_or(problems)
    }

    #[test]
    fn a_voice_s_command_names_its_program_and_where_the_sound_goes() {
        let piper = checked(&["piper", "-m", "pl_PL-gosia-medium.onnx", "-f", "{output}"]).unwrap();
        assert!(!piper.takes_text_as_argument());
        let supertonic = checked(&[
            "sherpa-onnx-offline-tts",
            "--lang={language}",
            "--output-filename={output}",
            "{text}",
        ])
        .unwrap();
        assert!(supertonic.takes_text_as_argument());

        for (command, said) in [
            (vec![], "names its program"),
            (vec!["{output}"], "starts with its program"),
            (vec!["piper", "-m", "gosia.onnx"], "'{output}'"),
        ] {
            let problems = checked(&command).unwrap_err();
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert_eq!(problems[0].0, "speech.voices.gosia.command");
            assert!(problems[0].1.contains(said), "{problems:?}");
        }
    }
}
