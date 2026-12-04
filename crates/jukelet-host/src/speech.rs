//! The host's speech service (ADR 0021, F-ACT-11, D109): the sound of a text, said in a voice of the configuration,
//! made by the voice's engine as an external program and kept in a folder, so that a text said again in the same
//! voice and language is not made again.
//!
//! The engines run one at a time, on a thread of their own, so that the node goes on while one works and a slow board
//! is not given several at once. An engine that has not finished within [`TIMEOUT`] is stopped.
//!
//! A sound is kept under a name derived from what makes it (the voice's command, the language and the text), as a WAV
//! file with a text file beside it that holds all three, which is compared before a kept sound is used: two texts
//! that share a name do not share a sound.

use jukelet_core::message::Language;
use jukelet_core::speech::{LANGUAGE, OUTPUT, TEXT, Voice};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long an engine may take for one text before it is stopped. A board slower than real time, as a Raspberry Pi 4
/// is with some engines, takes several seconds for a sentence.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// How often a running engine is looked at.
const LOOK: Duration = Duration::from_millis(20);

/// How much of what an engine writes on its standard error is kept, for the reason it failed.
const STDERR: usize = 4096;

/// What to make: the text, in a language and a voice, and what it is for, which comes back with the sound.
pub struct Job<T> {
    pub voice: Voice,
    pub language: Language,
    pub text: String,
    pub then: T,
}

/// What came of a [`Job`]: the WAV file, or why there is none.
pub struct Made<T> {
    pub result: Result<PathBuf, String>,
    pub then: T,
}

/// The engines' thread and the sounds it made that the node has not taken yet.
pub struct Speech<T> {
    folder: PathBuf,
    jobs: Option<mpsc::Sender<Job<T>>>,
    made: (mpsc::Sender<Made<T>>, mpsc::Receiver<Made<T>>),
    /// How many jobs were asked for whose sound the node has not taken yet.
    waiting: usize,
}

impl<T: Send + 'static> Speech<T> {
    /// A speech service that keeps its sounds in `folder`, which it makes when it first needs it.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            jobs: None,
            made: mpsc::channel(),
            waiting: 0,
        }
    }

    /// The folder the sounds are kept in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps the sounds made from now on in `folder`.
    pub fn keep_in(&mut self, folder: PathBuf) {
        self.jobs = None;
        self.folder = folder;
    }

    /// Asks for the sound of a job; what came of it is among what [`Speech::take`] gives, now or later.
    pub fn ask(&mut self, job: Job<T>) {
        let job = match &self.jobs {
            Some(jobs) => match jobs.send(job) {
                Ok(()) => {
                    self.waiting += 1;
                    return;
                }
                Err(mpsc::SendError(job)) => job,
            },
            None => job,
        };
        // The thread is started at the first job, and again if it ended.
        let (jobs, taken) = mpsc::channel::<Job<T>>();
        let folder = self.folder.clone();
        let made = self.made.0.clone();
        let started = std::thread::Builder::new()
            .name("jukelet-speech".into())
            .spawn(move || {
                for job in taken {
                    let result = make(&folder, &job.voice, job.language, &job.text, TIMEOUT);
                    let then = job.then;
                    if made.send(Made { result, then }).is_err() {
                        return;
                    }
                }
            });
        match started {
            Ok(_) => {
                let _ = jobs.send(job);
                self.jobs = Some(jobs);
                self.waiting += 1;
            }
            Err(error) => {
                let result = Err(format!(
                    "the thread of the speech engines did not start: {error}"
                ));
                let _ = self.made.0.send(Made {
                    result,
                    then: job.then,
                });
                self.waiting += 1;
            }
        }
    }

    /// What came of the jobs since the last call.
    pub fn take(&mut self) -> Vec<Made<T>> {
        let made: Vec<_> = self.made.1.try_iter().collect();
        self.waiting = self.waiting.saturating_sub(made.len());
        made
    }

    /// Waits until every job asked for has come back, at most `timeout`, and gives what came of them.
    pub fn wait(&mut self, timeout: Duration) -> Vec<Made<T>> {
        let until = Instant::now() + timeout;
        let mut made = Vec::new();
        while self.waiting > 0 {
            match self
                .made
                .1
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(one) => {
                    self.waiting -= 1;
                    made.push(one);
                }
                Err(_) => break,
            }
        }
        made
    }
}

/// The sound of `text` said in `voice` and `language`: the one kept in `folder`, or one the voice's engine makes
/// there now, within `timeout`.
pub fn make(
    folder: &Path,
    voice: &Voice,
    language: Language,
    text: &str,
    timeout: Duration,
) -> Result<PathBuf, String> {
    let made_of = format!("{}\n{language}\n{text}", voice.command.join("\u{0}"));
    let name = name(&made_of);
    let sound = folder.join(format!("{name}.wav"));
    let said = folder.join(format!("{name}.txt"));
    if sound.is_file() && std::fs::read_to_string(&said).is_ok_and(|kept| kept == made_of) {
        return Ok(sound);
    }
    std::fs::create_dir_all(folder).map_err(|error| {
        format!(
            "the folder of the sounds of speech, {}, cannot be made: {error}",
            folder.display()
        )
    })?;
    let partial = folder.join(format!("{name}.partial.wav"));
    let _ = std::fs::remove_file(&partial);
    run(voice, language, text, &partial, timeout)?;
    let header = std::fs::File::open(&partial)
        .and_then(|mut file| {
            let mut header = [0; 12];
            file.read_exact(&mut header).map(|()| header)
        })
        .ok();
    if !header.is_some_and(|header| &header[..4] == b"RIFF" && &header[8..] == b"WAVE") {
        let _ = std::fs::remove_file(&partial);
        return Err("the voice's engine wrote no WAV file where it was asked to".into());
    }
    let kept = std::fs::write(&said, &made_of).and_then(|()| std::fs::rename(&partial, &sound));
    kept.map_err(|error| {
        let _ = std::fs::remove_file(&partial);
        format!("the sound cannot be kept in {}: {error}", folder.display())
    })?;
    Ok(sound)
}

/// The name a sound is kept under: the first 128 bits of the SHA-256 of what it is made of, in hex.
fn name(made_of: &str) -> String {
    let digest = Sha256::digest(made_of.as_bytes());
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Runs the voice's engine to write the sound of `text` to `output`.
fn run(
    voice: &Voice,
    language: Language,
    text: &str,
    output: &Path,
    timeout: Duration,
) -> Result<(), String> {
    let output = output.to_string_lossy();
    let filled: Vec<String> = (voice.command.iter())
        .map(|argument| {
            argument
                .replace(OUTPUT, &output)
                .replace(LANGUAGE, language.tag())
                .replace(TEXT, text)
        })
        .collect();
    let program = &filled[0];
    let on_stdin = !voice.takes_text_as_argument();
    let mut child = Command::new(program)
        .args(&filled[1..])
        .stdin(match on_stdin {
            true => Stdio::piped(),
            false => Stdio::null(),
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("the voice's engine '{program}' cannot be started: {error}"))?;
    // Read from the start, so that an engine that says much before it reads its input is not stopped by a full pipe.
    let stderr = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = (&mut stderr).take(STDERR as u64).read_to_end(&mut said);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            String::from_utf8_lossy(&said).into_owned()
        })
    });
    if let Some(mut stdin) = child.stdin.take() {
        // A short text fits in the pipe; an engine that ends without reading it fails below by its status.
        let _ = stdin.write_all(text.as_bytes());
    }
    let until = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(LOOK),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "the voice's engine '{program}' did not finish within {} s and was stopped",
                    timeout.as_secs()
                ));
            }
            Err(error) => return Err(format!("the voice's engine '{program}' was lost: {error}")),
        }
    };
    if status.success() {
        return Ok(());
    }
    let said = stderr
        .and_then(|reading| reading.join().ok())
        .and_then(|said| {
            (said.lines().rev())
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| line.chars().take(200).collect::<String>())
        });
    Err(match said {
        Some(said) => format!("the voice's engine '{program}' ended with {status}: {said}"),
        None => format!("the voice's engine '{program}' ended with {status}"),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A voice whose engine is a shell that writes a WAV header and the text it was given to the output, and counts
    /// how often it ran in the file `runs` beside it.
    fn voice(folder: &Path, script: &str) -> Voice {
        let runs = folder.join("runs");
        Voice {
            command: vec![
                "sh".into(),
                "-c".into(),
                format!("echo >> '{}'; {script}", runs.display()),
                "engine".into(),
                OUTPUT.into(),
                LANGUAGE.into(),
            ],
        }
    }

    const WRITES: &str = r#"{ printf 'RIFF\0\0\0\0WAVE'; printf '%s:' "$2"; cat; } > "$1""#;

    fn runs(folder: &Path) -> usize {
        std::fs::read_to_string(folder.join("runs")).map_or(0, |runs| runs.lines().count())
    }

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("jukelet-speech-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_text_is_made_once_in_a_voice_and_a_language_and_kept() {
        let here = scratch("kept");
        let voice = voice(&here, WRITES);
        let sounds = here.join("sounds");
        let made = make(
            &sounds,
            &voice,
            Language::Pl,
            "Teraz gra: Kołysanka.",
            TIMEOUT,
        )
        .unwrap();
        assert_eq!(made.extension().unwrap(), "wav");
        let content = std::fs::read(&made).unwrap();
        assert_eq!(&content[12..], "pl:Teraz gra: Kołysanka.".as_bytes());
        assert_eq!(runs(&here), 1);

        assert_eq!(
            make(
                &sounds,
                &voice,
                Language::Pl,
                "Teraz gra: Kołysanka.",
                TIMEOUT
            )
            .unwrap(),
            made
        );
        assert_eq!(runs(&here), 1, "the kept sound is used");
        let english = make(
            &sounds,
            &voice,
            Language::En,
            "Teraz gra: Kołysanka.",
            TIMEOUT,
        )
        .unwrap();
        assert_ne!(english, made);
        assert_eq!(runs(&here), 2, "another language is another sound");

        // A kept sound whose text beside it says something else is made again.
        std::fs::write(made.with_extension("txt"), "something else").unwrap();
        make(
            &sounds,
            &voice,
            Language::Pl,
            "Teraz gra: Kołysanka.",
            TIMEOUT,
        )
        .unwrap();
        assert_eq!(runs(&here), 3);
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn the_text_is_given_as_an_argument_where_the_command_says_so() {
        let here = scratch("argument");
        let voice = Voice {
            command: vec![
                "sh".into(),
                "-c".into(),
                r#"{ printf 'RIFF\0\0\0\0WAVE'; printf '%s' "$2"; } > "${1#--output-filename=}""#
                    .into(),
                "engine".into(),
                format!("--output-filename={OUTPUT}"),
                TEXT.into(),
            ],
        };
        let made = make(
            &here,
            &voice,
            Language::En,
            "Now playing: Lullaby.",
            TIMEOUT,
        )
        .unwrap();
        assert_eq!(
            &std::fs::read(&made).unwrap()[12..],
            b"Now playing: Lullaby."
        );
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn an_engine_that_fails_writes_nothing_or_takes_too_long_is_said_as_such() {
        let here = scratch("fails");
        let sounds = here.join("sounds");
        let failing = voice(&here, "echo 'no such model: gosia.onnx' >&2; exit 3");
        let said = make(&sounds, &failing, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        assert!(
            said.contains("ended with") && said.ends_with("no such model: gosia.onnx"),
            "{said}"
        );

        let silent = voice(&here, "cat > /dev/null");
        let said = make(&sounds, &silent, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        assert_eq!(
            said,
            "the voice's engine wrote no WAV file where it was asked to"
        );

        let slow = voice(&here, "sleep 5");
        let said = make(
            &sounds,
            &slow,
            Language::Pl,
            "Tekst.",
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(said.contains("did not finish within"), "{said}");

        let missing = Voice {
            command: vec!["jukelet-no-such-engine".into(), OUTPUT.into()],
        };
        let said = make(&sounds, &missing, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        assert!(
            said.starts_with("the voice's engine 'jukelet-no-such-engine' cannot be started"),
            "{said}"
        );
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn the_engines_run_on_a_thread_and_their_sounds_come_back_with_what_they_were_for() {
        let here = scratch("thread");
        let mut speech = Speech::new(here.join("sounds"));
        let voice = voice(&here, WRITES);
        for (n, text) in ["Jeden.", "Dwa."].into_iter().enumerate() {
            speech.ask(Job {
                voice: voice.clone(),
                language: Language::Pl,
                text: text.into(),
                then: n,
            });
        }
        let made = speech.wait(Duration::from_secs(10));
        assert_eq!(
            made.iter().map(|made| made.then).collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(made.iter().all(|made| made.result.is_ok()));
        assert!(speech.take().is_empty());
        let _ = std::fs::remove_dir_all(&here);
    }
}
