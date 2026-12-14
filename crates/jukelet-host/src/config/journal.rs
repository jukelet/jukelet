//! The history of the configuration: a journal of patches beside the household's documents (ADR 0044).
//!
//! The journal is the folder `.jukelet` of the configuration's folder, which the reader of the documents passes over
//! as it does every name that starts with a dot. Each step is a text file of its own in `history/`, named after the
//! step's identifier, which keeps the steps in their order: a few lines that say who made the step and how, a blank
//! line, then a unified diff of each document the step touched, with paths relative to the configuration's folder,
//! which `patch -p1` and `git apply` read. `last/` holds the documents as the last step left them, so that a person's
//! edit can be told from them, and so that a step cut off by a power cut can be finished or undone.
//!
//! A step is written as begun, then the documents are written, then `last/`, then the step is marked done:
//! [`Journal::recover`] finds a step begun and not done and finishes or undoes it.
//!
//! This module knows text, paths and files only, not YAML and not the node.

use jukelet_api::audit::Who;
use jukelet_api::config::{Step, StepKind};
use jukelet_domain::id::{NodeId, RecordId, RecordKind};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The folder of the journal in the configuration's folder.
pub const FOLDER: &str = ".jukelet";
const HISTORY: &str = "history";
const LAST: &str = "last";
const EXTENSION: &str = "patch";
/// What a file being written is called beside its place until it is whole.
const BESIDE: &str = ".new";

/// The household's documents, by their paths relative to the configuration's folder.
pub type Texts = BTreeMap<PathBuf, String>;

/// What a step makes of some documents: each one's text, or nothing for one that is not there after it.
pub type Outcome = BTreeMap<PathBuf, Option<String>>;

/// One step of the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    /// When, in UTC, to the second, as RFC 3339 writes it.
    pub at: String,
    pub who: Option<Who>,
    pub how: StepKind,
    pub session: Option<String>,
    pub description: Option<String>,
    pub takes_back: Vec<String>,
    pub paths: Vec<Vec<String>>,
    /// Of `paths`, those whose edits only take away a reference to what the step removes ([`crate::node::Author`]).
    pub references: Vec<Vec<String>>,
    /// The unified diffs of the documents the step touched.
    pub patch: String,
    /// Whether the documents were written and the step finished.
    pub done: bool,
}

impl Entry {
    /// The step as the API tells it.
    #[must_use]
    pub fn step(&self) -> Step {
        Step {
            id: self.id.clone(),
            at: self.at.clone(),
            who: self.who.clone(),
            how: self.how,
            session: self.session.clone(),
            description: self.description.clone(),
            takes_back: self.takes_back.clone(),
            paths: self.paths.clone(),
            patch: self.patch.clone(),
        }
    }

    /// The step as its file says it. The values that a person writes are written as JSON, on one line each.
    fn text(&self) -> String {
        fn json(value: &impl serde::Serialize) -> String {
            serde_json::to_string(value).expect("a value of a step is written as JSON")
        }
        let mut text = format!(
            "Step: {}\nAt: {}\nHow: {}\n",
            self.id,
            self.at,
            how_word(self.how)
        );
        if let Some(who) = &self.who {
            text += &format!("Who: {}\n", json(who));
        }
        if let Some(session) = &self.session {
            text += &format!("Session: {}\n", json(session));
        }
        if let Some(description) = &self.description {
            text += &format!("Description: {}\n", json(description));
        }
        if !self.takes_back.is_empty() {
            text += &format!("Takes-Back: {}\n", json(&self.takes_back));
        }
        if !self.paths.is_empty() {
            text += &format!("Paths: {}\n", json(&self.paths));
        }
        if !self.references.is_empty() {
            text += &format!("References: {}\n", json(&self.references));
        }
        text += match self.done {
            true => "State: done\n\n",
            false => "State: begun\n\n",
        };
        text + &self.patch
    }

    fn read(text: &str) -> Result<Self, String> {
        fn parsed<T: serde::de::DeserializeOwned>(
            fields: &BTreeMap<&str, &str>,
            name: &str,
        ) -> Result<Option<T>, String> {
            (fields.get(name).map(|value| serde_json::from_str(value)))
                .transpose()
                .map_err(|error| format!("the line '{name}' cannot be read: {error}"))
        }
        let (head, patch) = text.split_once("\n\n").unwrap_or((text, ""));
        let mut fields: BTreeMap<&str, &str> = BTreeMap::new();
        for line in head.lines() {
            let (name, value) = line
                .split_once(": ")
                .ok_or_else(|| format!("the line '{line}' is not 'Name: value'"))?;
            fields.insert(name, value);
        }
        let field = |name: &str| {
            (fields.get(name).copied()).ok_or_else(|| format!("the line '{name}' is missing"))
        };
        Ok(Entry {
            id: field("Step")?.into(),
            at: field("At")?.into(),
            how: word_how(field("How")?).ok_or("the line 'How' names no kind of step")?,
            who: parsed(&fields, "Who")?,
            session: parsed(&fields, "Session")?,
            description: parsed(&fields, "Description")?,
            takes_back: parsed(&fields, "Takes-Back")?.unwrap_or_default(),
            paths: parsed(&fields, "Paths")?.unwrap_or_default(),
            references: parsed(&fields, "References")?.unwrap_or_default(),
            patch: patch.into(),
            done: field("State")? == "done",
        })
    }
}

const KINDS: [StepKind; 7] = [
    StepKind::Start,
    StepKind::Change,
    StepKind::File,
    StepKind::Node,
    StepKind::Undo,
    StepKind::Revert,
    StepKind::Restore,
];

fn how_word(how: StepKind) -> &'static str {
    match how {
        StepKind::Start => "start",
        StepKind::Change => "change",
        StepKind::File => "file",
        StepKind::Node => "node",
        StepKind::Undo => "undo",
        StepKind::Revert => "revert",
        StepKind::Restore => "restore",
    }
}

fn word_how(word: &str) -> Option<StepKind> {
    KINDS.into_iter().find(|how| how_word(*how) == word)
}

/// The journal of a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    folder: PathBuf,
}

impl Journal {
    /// The journal of the configuration whose documents are in `folder`.
    #[must_use]
    pub fn of(folder: &Path) -> Self {
        Journal {
            folder: folder.join(FOLDER),
        }
    }

    fn history(&self) -> PathBuf {
        self.folder.join(HISTORY)
    }

    fn last_folder(&self) -> PathBuf {
        self.folder.join(LAST)
    }

    fn path_of(&self, id: &str) -> PathBuf {
        self.history().join(format!("{id}.{EXTENSION}"))
    }

    /// Every step, done or not, in their order.
    pub fn entries(&self) -> std::io::Result<Vec<Entry>> {
        let listed = match std::fs::read_dir(self.history()) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            listed => listed?,
        };
        let mut paths = Vec::new();
        for entry in listed {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == EXTENSION)
            {
                paths.push(path);
            }
        }
        paths.sort();
        let mut entries = Vec::new();
        for path in paths {
            let text = std::fs::read_to_string(&path)?;
            let entry = Entry::read(&text).map_err(|why| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} cannot be read as a step: {why}", path.display()),
                )
            })?;
            entries.push(entry);
        }
        Ok(entries)
    }

    /// An identifier for a new step at the time `now_ms`, or later than that of the last step if the clock went back or
    /// two steps come in one millisecond, so that the steps keep their order and no two share one. `after` is a step
    /// that is not in the journal, as one remembered while the history is off.
    pub fn next_id(&self, now_ms: u64, after: Option<&str>) -> std::io::Result<String> {
        let time_of = |id: &str| id.parse::<RecordId>().ok().map(RecordId::time_ms);
        let kept = (self.entries()?.last()).and_then(|entry| time_of(&entry.id));
        let last = kept.max(after.and_then(time_of));
        let time = last.map_or(now_ms, |last| now_ms.max(last + 1));
        Ok(RecordId::new(RecordKind::ChangeSet, time, 0, NodeId::new(0)).to_string())
    }

    /// Writes a step, so that it is never half written.
    pub fn write(&self, entry: &Entry) -> std::io::Result<()> {
        write_whole(&self.path_of(&entry.id), &entry.text())
    }

    /// Takes a step out, as if it had never been begun.
    pub fn remove(&self, id: &str) -> std::io::Result<()> {
        match std::fs::remove_file(self.path_of(id)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    /// The documents as the last step left them; nothing if the journal keeps none, as when the history is off.
    pub fn last(&self) -> std::io::Result<Option<Texts>> {
        let folder = self.last_folder();
        if !folder.is_dir() {
            return Ok(None);
        }
        let mut texts = Texts::new();
        let mut folders = vec![folder.clone()];
        while let Some(at) = folders.pop() {
            for entry in std::fs::read_dir(&at)? {
                let entry = entry?;
                let path = entry.path();
                if entry.file_type()?.is_dir() {
                    folders.push(path);
                } else if !path.to_string_lossy().ends_with(BESIDE) {
                    let relative = path.strip_prefix(&folder).expect("found inside the folder");
                    texts.insert(relative.to_path_buf(), std::fs::read_to_string(&path)?);
                }
            }
        }
        Ok(Some(texts))
    }

    /// Keeps the documents as the last step left them, in place of what was kept.
    pub fn set_last(&self, texts: &Texts) -> std::io::Result<()> {
        let folder = self.last_folder();
        std::fs::create_dir_all(&folder)?;
        let kept = self.last()?.unwrap_or_default();
        for (path, text) in texts {
            if kept.get(path) != Some(text) {
                write_whole(&folder.join(path), text)?;
            }
        }
        for path in kept.keys().filter(|path| !texts.contains_key(*path)) {
            std::fs::remove_file(folder.join(path))?;
        }
        Ok(())
    }

    /// Deletes every step and the documents as the last one left them.
    pub fn clear(&self) -> std::io::Result<()> {
        for folder in [self.history(), self.last_folder()] {
            match std::fs::remove_dir_all(folder) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                removed => removed?,
            }
        }
        Ok(())
    }

    /// Forgets the documents as the last step left them, and keeps the steps: the history is switched off.
    pub fn forget_last(&self) -> std::io::Result<()> {
        match std::fs::remove_dir_all(self.last_folder()) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    /// Finishes or undoes the steps that were begun and not done, given the documents as they are on disk. A document
    /// is written whole, so each one a step touched is as it was before the step or as the step leaves it, which its
    /// diff tells apart. A step whose documents are all as it leaves them is finished; any other is undone: its
    /// documents that were written already are to be written back as they were, and the step is taken out. Answers the
    /// documents to write back, and a line for the log of each step it found.
    pub fn recover(&self, current: &Texts) -> std::io::Result<(Outcome, Vec<String>)> {
        let mut back = Outcome::new();
        let mut said = Vec::new();
        for mut entry in self.entries()?.into_iter().filter(|entry| !entry.done) {
            let invalid = |why: String| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "the step {} of the configuration's history: {why}",
                        entry.id
                    ),
                )
            };
            let mut before = Outcome::new();
            let mut written = Outcome::new();
            for (path, side) in sides(&entry.patch, current).map_err(invalid)? {
                match side {
                    Side::Before => {
                        before.insert(path, None);
                    }
                    Side::After(back) => {
                        written.insert(path, back);
                    }
                }
            }
            if before.is_empty() {
                if let Some(mut last) = self.last()? {
                    let after = apply(&entry.patch, &last, false).map_err(invalid)?;
                    settle(&mut last, &after);
                    self.set_last(&last)?;
                }
                entry.done = true;
                self.write(&entry)?;
                said.push(format!(
                    "the step {} of the configuration's history, cut off, was finished",
                    entry.id
                ));
            } else {
                back.extend(written);
                self.remove(&entry.id)?;
                said.push(format!(
                    "the step {} of the configuration's history was cut off and is undone",
                    entry.id
                ));
            }
        }
        Ok((back, said))
    }
}

/// Where a document stands against one step.
enum Side {
    /// As it was before the step.
    Before,
    /// As the step leaves it, with what it was before: its text, or nothing where the step made it.
    After(Option<String>),
}

/// Where each document a step touched stands against it.
fn sides(patch: &str, current: &Texts) -> Result<Vec<(PathBuf, Side)>, String> {
    let mut found = Vec::new();
    for (path, file) in files(patch)? {
        let one = Texts::from_iter(current.get(&path).map(|text| (path.clone(), text.clone())));
        let side = match apply(&file, &one, true) {
            Ok(mut back) => Side::After(back.remove(&path).flatten()),
            Err(_) if apply(&file, &one, false).is_ok() => Side::Before,
            Err(why) => return Err(why),
        };
        found.push((path, side));
    }
    Ok(found)
}

/// The diffs of a step, one for each document, with its path.
fn files(patch: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    for line in patch.split_inclusive('\n') {
        if line.starts_with("--- ") || found.is_empty() {
            found.push((PathBuf::new(), String::new()));
        }
        let (path, text) = found.last_mut().expect("one was pushed");
        if let Some(name) = line.strip_prefix("--- a/") {
            *path = PathBuf::from(name.trim_end());
        } else if let Some(name) = line
            .strip_prefix("+++ b/")
            .filter(|_| path.as_os_str().is_empty())
        {
            *path = PathBuf::from(name.trim_end());
        }
        text.push_str(line);
    }
    found.retain(|(path, _)| !path.as_os_str().is_empty());
    Ok(found)
}

/// Puts what a step makes of some documents into all of them.
pub fn settle(texts: &mut Texts, outcome: &Outcome) {
    for (path, text) in outcome {
        match text {
            Some(text) => texts.insert(path.clone(), text.clone()),
            None => texts.remove(path),
        };
    }
}

/// The unified diffs that make `after` of `before`, one for each document that differs, with paths relative to the
/// configuration's folder.
#[must_use]
pub fn diff(before: &Texts, after: &Texts) -> String {
    diff_with_context(before, after, 3)
}

/// The same with `context` unchanged lines around each change: with none, the diff shows only the lines a change
/// makes and takes away.
pub fn diff_with_context(before: &Texts, after: &Texts, context: usize) -> String {
    let paths: BTreeSet<&PathBuf> = before.keys().chain(after.keys()).collect();
    let mut text = String::new();
    for path in paths {
        let (old, new) = (before.get(path), after.get(path));
        if old == new {
            continue;
        }
        let name = path.to_string_lossy().replace('\\', "/");
        let mut options = diffy::DiffOptions::new();
        options.set_context_len(context);
        options.set_original_filename(match old {
            Some(_) => format!("a/{name}"),
            None => "/dev/null".into(),
        });
        options.set_modified_filename(match new {
            Some(_) => format!("b/{name}"),
            None => "/dev/null".into(),
        });
        let (old, new) = (
            old.map_or("", String::as_str),
            new.map_or("", String::as_str),
        );
        text += &options.create_patch(old, new).to_string();
    }
    text
}

/// Applies the diffs of a step to the documents `current`, forwards or, with `reverse`, backwards to take the step
/// back. Answers what that makes of each document the step touched. A diff that does not apply, because a later
/// step or a person changed the same lines, is an error that names the document.
pub fn apply(patch: &str, current: &Texts, reverse: bool) -> Result<Outcome, String> {
    use diffy::patch_set::{FileOperation, ParseOptions, PatchSet};
    let mut outcome = Outcome::new();
    for file in PatchSet::parse(patch, ParseOptions::unidiff()) {
        let file = file.map_err(|error| format!("a diff cannot be read: {error}"))?;
        let operation = file.operation().strip_prefix(1);
        let (path, created, deleted) = match &operation {
            FileOperation::Create(path) => (path.to_string(), true, false),
            FileOperation::Delete(path) => (path.to_string(), false, true),
            FileOperation::Modify { original, .. } => (original.to_string(), false, false),
            _ => return Err("a diff renames or copies a document, which no step does".into()),
        };
        let path = PathBuf::from(path);
        let Some(text) = file.patch().as_text() else {
            return Err(format!("the diff of {} is not of text", path.display()));
        };
        // Taking back a step that made a document ends with no document; one that removed it starts from nothing.
        let (from_nothing, to_nothing) = match reverse {
            false => (created, deleted),
            true => (deleted, created),
        };
        let base = match (current.get(&path), from_nothing) {
            (Some(text), false) => text.as_str(),
            (None, true) => "",
            (Some(_), true) => return Err(format!("{} is there already", path.display())),
            (None, false) => return Err(format!("{} is not there", path.display())),
        };
        let patch = match reverse {
            false => text.clone(),
            true => text.reverse(),
        };
        let made = diffy::apply(base, &patch)
            .map_err(|_| format!("{} was changed since, on the same lines", path.display()))?;
        outcome.insert(path, (!to_nothing).then_some(made));
    }
    Ok(outcome)
}

/// Writes a file beside its place, makes it durable and gives it its name, so that it is never half written.
pub fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder)?;
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(BESIDE);
    let beside = PathBuf::from(beside);
    let mut file = std::fs::File::create(&beside)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    // The file that takes the place of another keeps who may read and write it, so that a document a person edits
    // stays theirs to edit after the node wrote it.
    if let Ok(before) = std::fs::metadata(path) {
        std::fs::set_permissions(&beside, before.permissions())?;
    }
    std::fs::rename(&beside, path)
}

#[cfg(test)]
mod tests {
    use super::{Entry, Journal, Outcome, Texts, apply, diff, settle};
    use jukelet_api::audit::Who;
    use jukelet_api::config::StepKind;
    use std::path::PathBuf;

    /// A folder of its own for a test, empty.
    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("jukelet-journal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn texts(documents: &[(&str, &str)]) -> Texts {
        (documents.iter())
            .map(|(path, text)| (PathBuf::from(path), (*text).to_string()))
            .collect()
    }

    fn entry(id: &str, patch: String, done: bool) -> Entry {
        Entry {
            id: id.into(),
            at: "2026-12-13T21:00:00Z".into(),
            who: Some(Who::User {
                name: "parent".into(),
                token: None,
            }),
            how: StepKind::Change,
            session: Some("panel-1".into()),
            description: Some("renamed \"the\" screen\nof stories".into()),
            takes_back: vec!["chg_one".into()],
            paths: vec![
                vec!["screens".into(), "stories".into(), "name".into()],
                vec!["profiles".into(), "leo".into(), "screens".into()],
            ],
            references: vec![vec!["profiles".into(), "leo".into(), "screens".into()]],
            patch,
            done,
        }
    }

    #[test]
    fn a_step_is_written_and_read_back_as_it_was() {
        let folder = scratch("read");
        let journal = Journal::of(&folder);
        let before = texts(&[("screens.yaml", "a: 1\n")]);
        let after = texts(&[("screens.yaml", "a: 2\n"), ("rules/quiet.yaml", "b: 1\n")]);
        let written = entry("chg_0001", diff(&before, &after), true);
        journal.write(&written).unwrap();
        assert_eq!(journal.entries().unwrap(), vec![written]);
    }

    #[test]
    fn a_step_goes_forwards_and_backwards() {
        let before = texts(&[("screens.yaml", "a: 1\nb: 2\n"), ("gone.yaml", "c: 3\n")]);
        let after = texts(&[
            ("screens.yaml", "a: 1\nb: 5\n"),
            ("new/rules.yaml", "d: 4\n"),
        ]);
        let patch = diff(&before, &after);
        let mut made = before.clone();
        settle(&mut made, &apply(&patch, &before, false).unwrap());
        assert_eq!(made, after);
        let mut made = after.clone();
        settle(&mut made, &apply(&patch, &after, true).unwrap());
        assert_eq!(made, before);
    }

    #[test]
    fn a_step_is_taken_back_over_a_later_one_on_other_lines_and_not_over_the_same() {
        let lines = |one: &str, seven: &str| {
            texts(&[(
                "a.yaml",
                &format!(
                    "one: {one}\ntwo: 2\nthree: 3\nfour: 4\nfive: 5\nsix: 6\nseven: {seven}\n"
                ),
            )])
        };
        let step = diff(&lines("1", "7"), &lines("10", "7"));
        let taken = apply(&step, &lines("10", "70"), true).unwrap();
        let mut made = lines("10", "70");
        settle(&mut made, &taken);
        assert_eq!(made, lines("1", "70"));
        assert!(
            apply(&step, &lines("11", "7"), true)
                .unwrap_err()
                .contains("a.yaml")
        );
    }

    #[test]
    fn a_step_cut_off_is_finished_or_undone() {
        let folder = scratch("recover");
        let journal = Journal::of(&folder);
        let before = texts(&[("a.yaml", "x: 1\n"), ("b.yaml", "y: 1\n")]);
        let after = texts(&[("a.yaml", "x: 2\n"), ("b.yaml", "y: 2\n")]);
        journal.set_last(&before).unwrap();

        // Cut off after every document was written: finished.
        journal
            .write(&entry("chg_0001", diff(&before, &after), false))
            .unwrap();
        let (back, said) = journal.recover(&after).unwrap();
        assert!(back.is_empty());
        assert_eq!(said.len(), 1);
        assert!(journal.entries().unwrap()[0].done);
        assert_eq!(journal.last().unwrap(), Some(after.clone()));

        // Cut off after one document of two: undone.
        let further = texts(&[("a.yaml", "x: 3\n"), ("b.yaml", "y: 3\n")]);
        journal
            .write(&entry("chg_0002", diff(&after, &further), false))
            .unwrap();
        let half = texts(&[("a.yaml", "x: 3\n"), ("b.yaml", "y: 2\n")]);
        // Only what was written already is written back.
        let (back, _) = journal.recover(&half).unwrap();
        assert_eq!(
            back,
            Outcome::from([(PathBuf::from("a.yaml"), Some("x: 2\n".into()))])
        );
        assert_eq!(journal.entries().unwrap().len(), 1);
    }

    #[test]
    fn identifiers_keep_their_order_when_the_clock_goes_back() {
        let folder = scratch("order");
        let journal = Journal::of(&folder);
        let first = journal.next_id(2_000_000, None).unwrap();
        journal.write(&entry(&first, String::new(), true)).unwrap();
        let second = journal.next_id(1_000_000, None).unwrap();
        assert!(second > first);
    }

    /// A document written in place of another keeps its permissions, so that whoever edits it by hand still may.
    #[cfg(unix)]
    #[test]
    fn a_document_written_again_keeps_who_may_edit_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = scratch("permissions");
        let path = folder.join("home.yaml");
        std::fs::write(&path, "schema: 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).unwrap();
        super::write_whole(&path, "schema: 1\nscreens: {}\n").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o660);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "schema: 1\nscreens: {}\n"
        );
    }
}
