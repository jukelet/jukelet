//! The host's speech service (ADR 0021, F-ACT-11, D109): the sound of a text, said in a voice of the configuration,
//! made by the voice's engine as an external program and kept in a folder, so that a text said again in the same
//! voice and language is not made again.
//!
//! The engines run one at a time, on a thread of their own, so that the node goes on while one works and a slow board
//! is not given several at once. An engine that has not finished within [`TIMEOUT`] is stopped, with every process it
//! started.
//!
//! A sound is kept under a name derived from what makes it (the voice's command, the language and the text), as a WAV
//! file with a text file beside it that holds all three, which is compared before a kept sound is used: two texts
//! that share a name do not share a sound. At most [`KEPT`] sounds are kept; the one used longest ago goes first.
//!
//! Sounds may be asked for ahead of time ([`Speech::ahead`]): those of the texts the node says without values, as the
//! words of a rule's feedback, made when the configuration changes so that they are there when they are said, also
//! offline (ADR 0021, NF-OFF-1). They are made after every sound asked for to be said: one asked for while a sound is
//! made ahead stops its engine, and that sound is made again after it. They are kept beside the [`KEPT`] others.

use jukelet_core::message::Language;
use jukelet_core::speech::{LANGUAGE, OUTPUT, TEXT, Voice};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// How long an engine may take for one text before it is stopped: long enough for a sentence on a board on which the
/// engine is slower than real time.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// How many sounds are kept at most, apart from those made ahead of time. A sound of a sentence is some hundred
/// kilobytes.
pub const KEPT: usize = 200;

/// Why a sound made ahead of time was stopped: a sound to be said was asked for, and it is made again after it.
const GAVE_WAY: &str = "it gave way to a sound to be said";

/// How often a running engine is looked at.
const LOOK: Duration = Duration::from_millis(20);

/// How much of what an engine writes on its standard error is kept, for the reason it failed.
const STDERR: usize = 4096;

/// How long the reason an engine gives is waited for once it has ended: a process it left behind may hold its
/// standard error open.
const STDERR_WAIT: Duration = Duration::from_secs(1);

/// What to make: the text, in a language and a voice, and what it is for, which comes back with the sound.
pub struct Job<T> {
    pub voice: Voice,
    pub language: Language,
    pub text: String,
    pub then: T,
    /// Whether the sound is still wanted: one that no longer is when its turn comes is not made.
    pub wanted: Arc<AtomicBool>,
}

/// What came of a [`Job`]: the WAV file, or why there is none.
pub struct Made<T> {
    pub result: Result<PathBuf, String>,
    pub then: T,
    /// Whether it was not made because it was no longer wanted.
    pub skipped: bool,
}

/// A job for the engines' thread: the folder its sound is kept in, whether the folder may be made, and whether the
/// sound is made ahead of time, after those asked for to be said.
struct Sent<T> {
    folder: PathBuf,
    create: bool,
    ahead: bool,
    job: Job<T>,
}

/// The engines' thread and the sounds it made that the node has not taken yet.
pub struct Speech<T> {
    /// Where the sounds are kept; none until the first sound, when a private temporary folder is made if the node was
    /// given no folder.
    folder: Option<PathBuf>,
    /// Whether the folder is the private temporary one, which is removed with the service.
    temporary: bool,
    /// The jobs for the thread, each with the folder its sound is kept in: one thread for the service's life, so that
    /// a new folder does not start a second engine beside the first.
    /// The private temporary folder is not made again once it was removed, so that it never outlives the node with
    /// the permissions of an ordinary folder.
    jobs: Option<mpsc::Sender<Sent<T>>>,
    made: (mpsc::Sender<Made<T>>, mpsc::Receiver<Made<T>>),
    /// The names of the sounds of the last jobs asked for ahead of time, which are kept beside the [`KEPT`] others.
    pinned: Arc<Mutex<BTreeSet<String>>>,
    /// How many jobs asked for with [`Speech::ask`] the thread has not begun: while there is one, an engine making a
    /// sound ahead of time is stopped, so that a sound to be said waits for no such sound.
    to_say: Arc<AtomicUsize>,
    /// How many jobs were asked for whose sound the node has not taken yet.
    waiting: usize,
}

impl<T: Send + 'static> Default for Speech<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for Speech<T> {
    fn drop(&mut self) {
        if let (true, Some(folder)) = (self.temporary, &self.folder) {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

impl<T: Send + 'static> Speech<T> {
    /// A speech service that keeps its sounds in a temporary folder of its own until it is given one.
    pub fn new() -> Self {
        Self {
            folder: None,
            temporary: false,
            jobs: None,
            made: mpsc::channel(),
            pinned: Arc::default(),
            to_say: Arc::default(),
            waiting: 0,
        }
    }

    /// Keeps the sounds made from now on in `folder`, which is made when it is first needed.
    pub fn keep_in(&mut self, folder: PathBuf) {
        if let (true, Some(old)) = (self.temporary, &self.folder) {
            let _ = std::fs::remove_dir_all(old);
        }
        self.temporary = false;
        self.folder = Some(folder);
    }

    /// Asks for the sound of a job; what came of it is among what [`Speech::take`] gives, now or later.
    pub fn ask(&mut self, job: Job<T>) {
        self.send(job, false);
    }

    /// Asks for the sounds of jobs ahead of time, after every job asked for with [`Speech::ask`], even one asked for
    /// later, which stops the engine of one being made and has it made again afterwards; what came of them is among
    /// what [`Speech::take`] gives. Their sounds, and no longer those of the jobs asked for ahead of time before, are
    /// kept beside the [`KEPT`] others.
    pub fn ahead(&mut self, jobs: Vec<Job<T>>) {
        let names = (jobs.iter())
            .map(|job| name(&made_of(&job.voice, job.language, &job.text)))
            .collect();
        *self
            .pinned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = names;
        for job in jobs {
            self.send(job, true);
        }
    }

    fn send(&mut self, job: Job<T>, ahead: bool) {
        self.waiting += 1;
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => match private_folder() {
                Ok(folder) => {
                    self.temporary = true;
                    self.folder.insert(folder).clone()
                }
                Err(reason) => return self.failed(job, reason),
            },
        };
        if !ahead {
            self.to_say.fetch_add(1, Ordering::AcqRel);
        }
        let sent = Sent {
            folder,
            create: !self.temporary,
            ahead,
            job,
        };
        let sent = match &self.jobs {
            Some(jobs) => match jobs.send(sent) {
                Ok(()) => return,
                Err(mpsc::SendError(sent)) => sent,
            },
            None => sent,
        };
        // The thread is started at the first job, and again if it ended.
        let (jobs, taken) = mpsc::channel::<Sent<T>>();
        let made = self.made.0.clone();
        let pinned = self.pinned.clone();
        let to_say = self.to_say.clone();
        let started = std::thread::Builder::new()
            .name("jukelet-speech".into())
            .spawn(move || work(&taken, &made, &pinned, &to_say));
        match started {
            Ok(_) => {
                let _ = jobs.send(sent);
                self.jobs = Some(jobs);
            }
            Err(error) => {
                if !sent.ahead {
                    self.to_say.fetch_sub(1, Ordering::AcqRel);
                }
                self.failed(
                    sent.job,
                    format!("the thread of the speech engines did not start: {error}"),
                );
            }
        }
    }

    fn failed(&mut self, job: Job<T>, reason: String) {
        let _ = self.made.0.send(Made {
            result: Err(reason),
            then: job.then,
            skipped: false,
        });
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
            let left = until.saturating_duration_since(Instant::now());
            match self.made.1.recv_timeout(left) {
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

/// The path of a recording's `file`, relative to `folder`, the folder of the configuration: a file there, which a
/// link may lead to only if it stays inside the folder; or why it cannot be played.
pub fn recording(folder: &Path, file: &str) -> Result<PathBuf, String> {
    let folder = folder
        .canonicalize()
        .map_err(|error| format!("the folder of the configuration cannot be read: {error}"))?;
    let path = match folder.join(file).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("there is no such file".into());
        }
        Err(error) => return Err(format!("the file cannot be read: {error}")),
    };
    if !path.starts_with(&folder) {
        return Err(format!(
            "the file is outside the folder of the configuration ({}), through a link",
            folder.display()
        ));
    }
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(path),
        Ok(_) => Err("it is not a file".into()),
        Err(error) => Err(format!("the file cannot be read: {error}")),
    }
}

/// The engines' thread: makes the sounds of the jobs one at a time, those asked for to be said first, until the
/// service is gone.
fn work<T>(
    taken: &mpsc::Receiver<Sent<T>>,
    made: &mpsc::Sender<Made<T>>,
    pinned: &Mutex<BTreeSet<String>>,
    to_say: &AtomicUsize,
) {
    let mut said = VecDeque::new();
    let mut ahead = VecDeque::new();
    loop {
        if said.is_empty() && ahead.is_empty() {
            match taken.recv() {
                Ok(sent) => ahead_or_said(sent, &mut said, &mut ahead),
                Err(_) => return,
            }
        }
        for sent in taken.try_iter() {
            ahead_or_said(sent, &mut said, &mut ahead);
        }
        let Some(sent) = said.pop_front().or_else(|| ahead.pop_front()) else {
            continue;
        };
        if !sent.ahead {
            to_say.fetch_sub(1, Ordering::AcqRel);
        }
        let give_way = || sent.ahead && to_say.load(Ordering::Acquire) > 0;
        let Sent {
            folder,
            create,
            job,
            ..
        } = &sent;
        let skipped = !job.wanted.load(Ordering::Acquire);
        let result = match skipped {
            true => Err("it was no longer wanted".into()),
            false => {
                let pinned = pinned
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let making = || {
                    make_in(
                        folder,
                        *create,
                        &job.voice,
                        job.language,
                        &job.text,
                        TIMEOUT,
                        &pinned,
                        &give_way,
                    )
                };
                // A job that fails in an unforeseen way is still answered, so that the node is not left waiting.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(making))
                    .unwrap_or_else(|_| Err("making the sound failed unexpectedly".into()))
            }
        };
        if result.as_ref().is_err_and(|reason| reason == GAVE_WAY) {
            ahead.push_front(sent);
            // The sound to be said is counted before it is sent: it is waited for, so that the engine of the one
            // made ahead is not started again and stopped until it comes.
            while said.is_empty() {
                match taken.recv() {
                    Ok(sent) => ahead_or_said(sent, &mut said, &mut ahead),
                    Err(_) => return,
                }
            }
            continue;
        }
        let then = sent.job.then;
        if made
            .send(Made {
                result,
                then,
                skipped,
            })
            .is_err()
        {
            return;
        }
    }
}

fn ahead_or_said<T>(sent: Sent<T>, said: &mut VecDeque<Sent<T>>, ahead: &mut VecDeque<Sent<T>>) {
    match sent.ahead {
        true => ahead.push_back(sent),
        false => said.push_back(sent),
    }
}

/// A new folder of the system's temporary folder, under a name no one can guess, that only this user may enter.
fn private_folder() -> Result<PathBuf, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|error| format!("no random name for the folder of the sounds: {error}"))?;
    let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    // A web browser has no file system, where the standard library's temporary folder panics.
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        return Err("a web browser has no folder for the sounds".into());
    }
    let folder = std::env::temp_dir().join(format!("jukelet-speech-{name}"));
    // Only Unix sets who may enter it.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    // Not `recursive`: a folder that is there already, someone else's, is not used.
    builder.create(&folder).map_err(|error| {
        format!(
            "the folder of the sounds, {}, cannot be made: {error}",
            folder.display()
        )
    })?;
    Ok(folder)
}

/// A file the engine writes, removed when it is dropped unless it was kept.
struct Partial(Option<PathBuf>);

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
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
    make_in(
        folder,
        true,
        voice,
        language,
        text,
        timeout,
        &BTreeSet::new(),
        &|| false,
    )
}

/// As [`make`], making `folder` only where `create` says so, otherwise a folder that is not there is a failure,
/// keeping the sounds named in `pinned` beside the [`KEPT`] others, and stopping the engine with [`GAVE_WAY`] once
/// `give_way` says so.
#[allow(clippy::too_many_arguments)]
fn make_in(
    folder: &Path,
    create: bool,
    voice: &Voice,
    language: Language,
    text: &str,
    timeout: Duration,
    pinned: &BTreeSet<String>,
    give_way: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let made_of = made_of(voice, language, text);
    let name = name(&made_of);
    let sound = folder.join(format!("{name}.wav"));
    let said = folder.join(format!("{name}.txt"));
    if is_wav(&sound) && std::fs::read_to_string(&said).is_ok_and(|kept| kept == made_of) {
        // Used now: the sounds used longest ago go first.
        let _ = std::fs::File::options()
            .append(true)
            .open(&sound)
            .and_then(|file| file.set_modified(SystemTime::now()));
        return Ok(sound);
    }
    if !create && !folder.is_dir() {
        return Err(format!(
            "the folder of the sounds, {}, is gone",
            folder.display()
        ));
    }
    std::fs::create_dir_all(folder).map_err(|error| {
        format!(
            "the folder of the sounds of speech, {}, cannot be made: {error}",
            folder.display()
        )
    })?;
    let partial = Partial(Some(folder.join(format!("{name}.partial.wav"))));
    let path = partial.0.as_deref().unwrap_or(folder);
    let _ = std::fs::remove_file(path);
    run(voice, language, text, path, timeout, give_way)?;
    if !is_wav(path) {
        return Err("the voice's engine wrote no WAV file where it was asked to".into());
    }
    // On the disk before it has its name, so that a sound cut short by a loss of power is never taken for one.
    let kept = std::fs::File::open(path)
        .and_then(|file| file.sync_all())
        .and_then(|()| std::fs::write(&said, &made_of))
        .and_then(|()| std::fs::rename(path, &sound));
    kept.map_err(|error| format!("the sound cannot be kept in {}: {error}", folder.display()))?;
    let mut partial = partial;
    partial.0 = None;
    prune(folder, KEPT, pinned);
    Ok(sound)
}

/// What a sound is made of, which names it and is kept beside it: the voice's command, the language and the text.
fn made_of(voice: &Voice, language: Language, text: &str) -> String {
    format!("{}\n{language}\n{text}", voice.command.join("\u{0}"))
}

/// Whether the file at `path` begins as a WAV file does.
fn is_wav(path: &Path) -> bool {
    let mut header = [0; 12];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok_and(|()| &header[..4] == b"RIFF" && &header[8..] == b"WAVE")
}

/// Removes the sounds used longest ago, with their texts, until at most `kept` are left beside those named in
/// `pinned`, and what an engine wrote that was never finished: an engine still running when the node ended finishes by
/// itself and leaves its file.
fn prune(folder: &Path, kept: usize, pinned: &BTreeSet<String>) {
    let Ok(listed) = std::fs::read_dir(folder) else {
        return;
    };
    let paths: Vec<PathBuf> = listed
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    for path in &paths {
        let partial = path.to_string_lossy().ends_with(".partial.wav");
        let old = std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > TIMEOUT * 2));
        if partial && old {
            let _ = std::fs::remove_file(path);
        }
    }
    let mut sounds: Vec<(SystemTime, PathBuf)> = (paths.into_iter())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "wav")
                && !path.to_string_lossy().ends_with(".partial.wav")
                && !(path.file_stem())
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| pinned.contains(stem))
        })
        .filter_map(|path| {
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()?;
            Some((modified, path))
        })
        .collect();
    if sounds.len() <= kept {
        return;
    }
    sounds.sort();
    for (_, path) in &sounds[..sounds.len() - kept] {
        let _ = std::fs::remove_file(path.with_extension("txt"));
        let _ = std::fs::remove_file(path);
    }
}

/// The name a sound is kept under: the first 128 bits of the SHA-256 of what it is made of, in hex.
fn name(made_of: &str) -> String {
    let digest = Sha256::digest(made_of.as_bytes());
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The arguments of the voice's command with what stands for the output, the language and the text filled in. A text
/// that would begin an argument with `-` is given a space before it, so that the engine does not take it for an option.
fn filled(voice: &Voice, language: Language, text: &str, output: &str) -> Vec<String> {
    let values = [(OUTPUT, output), (LANGUAGE, language.tag()), (TEXT, text)];
    (voice.command.iter())
        .map(|argument| {
            // In one pass over the argument as written, so that what is filled in is never read for placeholders.
            let mut filled = String::new();
            let mut rest = argument.as_str();
            while !rest.is_empty() {
                match values
                    .iter()
                    .find(|(placeholder, _)| rest.starts_with(placeholder))
                {
                    Some((placeholder, value)) => {
                        filled.push_str(value);
                        rest = &rest[placeholder.len()..];
                    }
                    None => {
                        let next = rest.chars().next().map_or(1, char::len_utf8);
                        filled.push_str(&rest[..next]);
                        rest = &rest[next..];
                    }
                }
            }
            match argument.starts_with(TEXT) && filled.starts_with('-') {
                true => format!(" {filled}"),
                false => filled,
            }
        })
        .collect()
}

/// Runs the voice's engine to write the sound of `text` to `output`, stopping it once `give_way` says so.
fn run(
    voice: &Voice,
    language: Language,
    text: &str,
    output: &Path,
    timeout: Duration,
    give_way: &dyn Fn() -> bool,
) -> Result<(), String> {
    let filled = filled(voice, language, text, &output.to_string_lossy());
    let Some((program, arguments)) = filled.split_first() else {
        return Err("the voice has no command".into());
    };
    let on_stdin = !voice.takes_text_as_argument();
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(match on_stdin {
            true => Stdio::piped(),
            false => Stdio::null(),
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // A group of its own, so that what the engine starts is stopped with it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("the voice's engine '{program}' cannot be started: {error}"))?;
    let stop = |child: &mut std::process::Child| {
        #[cfg(unix)]
        if let Ok(id) = i32::try_from(child.id()) {
            use nix::sys::signal::{Signal, killpg};
            let _ = killpg(nix::unistd::Pid::from_raw(id), Signal::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    };
    // Read from the start, so that an engine that says much is not stopped by a full pipe; the end of what it said is
    // kept, where an engine says why it failed. A process the engine leaves behind that holds its error output keeps
    // this thread until it ends: it is not stopped, as its group's number may be another's once the engine is reaped.
    let (told, reason) = mpsc::channel();
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let mut chunk = [0; 1024];
            while let Ok(read) = stderr.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                said.extend_from_slice(&chunk[..read]);
                if said.len() > STDERR {
                    said.drain(..said.len() - STDERR);
                }
            }
            let _ = told.send(String::from_utf8_lossy(&said).into_owned());
        });
    }
    // Written on a thread of its own, so that an engine that reads none of it does not keep the timeout from counting.
    if let Some(mut stdin) = child.stdin.take() {
        let text = text.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let until = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if give_way() => {
                stop(&mut child);
                return Err(GAVE_WAY.into());
            }
            Ok(None) if Instant::now() < until => std::thread::sleep(LOOK),
            Ok(None) => {
                stop(&mut child);
                return Err(format!(
                    "the voice's engine '{program}' did not finish within {} s and was stopped",
                    timeout.as_secs()
                ));
            }
            Err(error) => {
                stop(&mut child);
                return Err(format!("the voice's engine '{program}' was lost: {error}"));
            }
        }
    };
    // The group is stopped only while its first process is not reaped, so that its number cannot have been given to
    // another: what an engine leaves running after it ends is left alone.
    if status.success() {
        return Ok(());
    }
    let said = reason.recv_timeout(STDERR_WAIT).ok().and_then(|said| {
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

        // An engine that says much says why it failed at the end.
        let talkative = voice(
            &here,
            "i=0; while [ $i -lt 200 ]; do echo 'config: a line of the engine s settings' >&2; i=$((i+1)); done; \
             echo 'cannot open voice.bin' >&2; exit 1",
        );
        let said = make(&sounds, &talkative, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        assert!(said.ends_with("cannot open voice.bin"), "{said}");

        // Nothing an engine wrote is left behind when it fails.
        let half = voice(&here, r#"printf 'RIFF' > "$1"; exit 1"#);
        make(&sounds, &half, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        let left: Vec<_> = std::fs::read_dir(&sounds)
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(left.is_empty(), "{left:?}");

        // An engine that exits and leaves a process behind that holds its standard error is not waited for.
        let leaving = voice(&here, "sleep 30 & echo 'out of memory' >&2; exit 1");
        let started = Instant::now();
        let said = make(&sounds, &leaving, Language::Pl, "Tekst.", TIMEOUT).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10), "{said}");
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_kept_sound_that_is_no_wav_file_is_made_again() {
        let here = scratch("damaged");
        let voice = voice(&here, WRITES);
        let sounds = here.join("sounds");
        let made = make(&sounds, &voice, Language::Pl, "Tekst.", TIMEOUT).unwrap();
        std::fs::write(&made, b"").unwrap();
        assert_eq!(
            make(&sounds, &voice, Language::Pl, "Tekst.", TIMEOUT).unwrap(),
            made
        );
        assert_eq!(runs(&here), 2);
        assert!(is_wav(&made));
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn the_sounds_used_longest_ago_go_first() {
        let here = scratch("pruned");
        for (n, age) in [(1, 30), (2, 10), (3, 20)] {
            let sound = here.join(format!("{n}.wav"));
            std::fs::write(&sound, b"RIFF\0\0\0\0WAVE").unwrap();
            std::fs::write(here.join(format!("{n}.txt")), b"said").unwrap();
            let file = std::fs::File::options().append(true).open(&sound).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .unwrap();
        }
        let stale = here.join("4.partial.wav");
        std::fs::write(&stale, b"RIFF").unwrap();
        let file = std::fs::File::options().append(true).open(&stale).unwrap();
        file.set_modified(SystemTime::now() - TIMEOUT * 3).unwrap();
        std::fs::write(here.join("5.partial.wav"), b"RIFF").unwrap();
        let left = || {
            let mut left: Vec<_> = (std::fs::read_dir(&here).unwrap())
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            left.sort();
            left
        };
        // A sound made ahead of time is kept beside the others, however long ago it was used.
        prune(&here, 2, &BTreeSet::from(["1".to_owned()]));
        assert_eq!(
            left(),
            [
                "1.txt",
                "1.wav",
                "2.txt",
                "2.wav",
                "3.txt",
                "3.wav",
                "5.partial.wav"
            ]
        );
        prune(&here, 2, &BTreeSet::new());
        assert_eq!(
            left(),
            ["2.txt", "2.wav", "3.txt", "3.wav", "5.partial.wav"]
        );
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_text_given_as_an_argument_is_not_taken_for_an_option() {
        let voice = Voice {
            command: vec!["engine".into(), format!("--out={OUTPUT}"), TEXT.into()],
        };
        assert_eq!(
            filled(
                &voice,
                Language::En,
                "--output-filename=/etc/passwd",
                "a.wav"
            ),
            ["engine", "--out=a.wav", " --output-filename=/etc/passwd"]
        );
        assert_eq!(
            filled(&voice, Language::En, "Now playing.", "a.wav"),
            ["engine", "--out=a.wav", "Now playing."]
        );
        // What is filled in is not read for placeholders again.
        assert_eq!(
            filled(
                &voice,
                Language::En,
                "Say {language}.",
                "/var/lib/jukelet-{text}/a.wav"
            ),
            [
                "engine",
                "--out=/var/lib/jukelet-{text}/a.wav",
                "Say {language}."
            ]
        );
        let empty = Voice { command: vec![] };
        assert!(!empty.takes_text_as_argument());
        let said = make(&scratch("empty"), &empty, Language::En, "Text.", TIMEOUT).unwrap_err();
        assert_eq!(said, "the voice has no command");
    }

    #[test]
    fn without_a_folder_the_sounds_are_kept_in_a_private_one() {
        let here = scratch("private");
        let mut speech = Speech::new();
        speech.ask(Job {
            voice: voice(&here, WRITES),
            language: Language::Pl,
            text: "Tekst.".into(),
            then: (),
            wanted: Arc::new(AtomicBool::new(true)),
        });
        let made = speech
            .wait(Duration::from_secs(10))
            .pop()
            .unwrap()
            .result
            .unwrap();
        let folder = made.parent().unwrap().to_path_buf();
        assert!(folder.starts_with(std::env::temp_dir()), "{folder:?}");
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        drop(speech);
        assert!(!folder.exists(), "the private folder goes with the service");
        let said = make_in(
            &folder,
            false,
            &voice(&here, WRITES),
            Language::Pl,
            "Inny.",
            TIMEOUT,
            &BTreeSet::new(),
            &|| false,
        );
        assert!(said.unwrap_err().ends_with("is gone"));
        assert!(
            !folder.exists(),
            "a private folder that is gone is not made again"
        );
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn the_engines_run_on_a_thread_and_their_sounds_come_back_with_what_they_were_for() {
        let here = scratch("thread");
        let mut speech = Speech::new();
        speech.keep_in(here.join("sounds"));
        let voice = voice(&here, WRITES);
        for (n, text) in ["Jeden.", "Dwa.", "Trzy."].into_iter().enumerate() {
            speech.ask(Job {
                voice: voice.clone(),
                language: Language::Pl,
                text: text.into(),
                then: n,
                wanted: Arc::new(AtomicBool::new(n < 2)),
            });
        }
        let made = speech.wait(Duration::from_secs(10));
        assert_eq!(
            made.iter().map(|made| made.then).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(
            made[..2]
                .iter()
                .all(|made| made.result.is_ok() && !made.skipped)
        );
        assert!(made[2].skipped && made[2].result.is_err());
        assert_eq!(runs(&here), 2, "the sound no longer wanted is not made");
        assert!(speech.take().is_empty());
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn sounds_asked_for_ahead_of_time_are_made_after_those_to_be_said() {
        let here = scratch("ahead");
        let mut speech = Speech::new();
        speech.keep_in(here.join("sounds"));
        // The first job keeps the thread busy, the first time far longer than the test waits, while the others are
        // asked for: the sound to be said stops it, and it is made again after that sound.
        let slept = here.join("slept");
        let slow = voice(
            &here,
            &format!(
                "if [ ! -e '{}' ]; then : > '{0}'; sleep 30; fi; {WRITES}",
                slept.display()
            ),
        );
        let voice = voice(&here, WRITES);
        let job = |voice: &Voice, text: &str, then: &'static str| Job {
            voice: voice.clone(),
            language: Language::Pl,
            text: text.into(),
            then,
            wanted: Arc::new(AtomicBool::new(true)),
        };
        speech.ahead(vec![job(&slow, "Pierwszy.", "ahead 1")]);
        let until = Instant::now() + Duration::from_secs(10);
        while runs(&here) == 0 && Instant::now() < until {
            std::thread::sleep(LOOK);
        }
        speech.ahead(vec![
            job(&voice, "Drugi.", "ahead 2"),
            job(&voice, "Trzeci.", "ahead 3"),
        ]);
        speech.ask(job(&voice, "Teraz.", "said"));
        let made = speech.wait(Duration::from_secs(10));
        assert_eq!(
            made.iter().map(|made| made.then).collect::<Vec<_>>(),
            ["said", "ahead 1", "ahead 2", "ahead 3"]
        );
        assert_eq!(runs(&here), 5, "the first one was made twice");
        assert!(made.iter().all(|made| made.result.is_ok()));
        // Those asked for ahead last are kept beside the others; the first no longer is.
        let pinned = speech.pinned.lock().unwrap().clone();
        let named = |voice: &Voice, text: &str| name(&made_of(voice, Language::Pl, text));
        assert_eq!(
            pinned,
            BTreeSet::from([named(&voice, "Drugi."), named(&voice, "Trzeci.")])
        );
        let _ = std::fs::remove_dir_all(&here);
    }

    #[test]
    fn a_recording_is_a_file_inside_the_folder_of_the_configuration() {
        let here = scratch("recording");
        let folder = here.join("config");
        std::fs::create_dir_all(folder.join("recordings")).unwrap();
        std::fs::write(folder.join("recordings/dobranoc.wav"), b"RIFF").unwrap();
        std::fs::write(here.join("outside.wav"), b"RIFF").unwrap();
        std::os::unix::fs::symlink(here.join("outside.wav"), folder.join("link.wav")).unwrap();
        std::os::unix::fs::symlink(
            folder.join("recordings/dobranoc.wav"),
            folder.join("inside.wav"),
        )
        .unwrap();

        let found = recording(&folder, "recordings/dobranoc.wav").unwrap();
        assert_eq!(
            found,
            folder
                .canonicalize()
                .unwrap()
                .join("recordings/dobranoc.wav")
        );
        assert_eq!(recording(&folder, "inside.wav").unwrap(), found);
        let said = recording(&folder, "link.wav").unwrap_err();
        assert!(said.contains("outside the folder"), "{said}");
        assert_eq!(
            recording(&folder, "missing.wav").unwrap_err(),
            "there is no such file"
        );
        assert_eq!(
            recording(&folder, "recordings").unwrap_err(),
            "it is not a file"
        );
        let _ = std::fs::remove_dir_all(&here);
    }
}
