//! The voices of the household's speech (ADR 0021, F-ACT-11, D41, D109). A voice is a speech engine that the node
//! runs as an external program: a command whose arguments say where the sound goes and, if the engine takes it so,
//! the text and its language. Jukelet bundles no engine and no weights: the household installs the engine it chooses
//! and names its command here. The core reads the voices so that a profile's and the household's `voice` can be
//! checked; the host runs them.
//!
//! In an argument, [`OUTPUT`] stands for the WAV file the engine writes, [`TEXT`] for the text to say and
//! [`LANGUAGE`] for the language it is said in, the tag of a catalogue such as `pl`; each may stand inside a longer
//! argument, as in `--output-filename={output}`. A command without [`TEXT`] is given the text on its standard input.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use serde::Deserialize;

/// What stands in an argument for the file the engine writes.
pub const OUTPUT: &str = "{output}";
/// What stands in an argument for the text to say.
pub const TEXT: &str = "{text}";
/// What stands in an argument for the language of the text, as the tag of a catalogue (`pl`, `en`).
pub const LANGUAGE: &str = "{language}";

/// The section `speech` as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct SpeechDocument {
    /// The voices, by their keys, which a profile's and the household's `voice` name.
    #[serde(default)]
    pub voices: BTreeMap<ConfigKey, VoiceDocument>,
}

/// A voice as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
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
        self.command[1..]
            .iter()
            .any(|argument| argument.contains(TEXT))
    }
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
