//! Changing the household's configuration documents, with the history of their changes (ADR 0044).
//!
//! What the panel, MCP, the API and the command line change is written into the household's own documents, in place,
//! keeping what a person wrote around it ([`super::document`]). Each change is one step of the history, a patch in the
//! journal beside the documents ([`super::journal`]), and is taken back by applying patches in reverse. A step is
//! validated as a whole with the packs and the defaults, and the documents are written only once the node has
//! applied what they say; a step the node refuses leaves the documents as they were.
//!
//! The household chooses whether the history is kept (`household.configuration-history`). Without it the journal
//! holds a step only while it is being written, and the steps made since the node started are remembered so that
//! `config.undo` can take them back.

use super::document::Documents;
use super::journal::{self, Entry, Journal, Outcome, Texts};
use super::withheld::Withholding;
use super::{Diagnostic, Layers, Running, Written};
use crate::node::{Author, Node, Plugins, Previewed, TakeBack};
use jukelet_api::audit::Who;
use jukelet_api::config::{
    Change, Current, Edit, Effect as Told, Origin as ToldOrigin, Overridden,
    Override as ToldOverride, Place, StepKind, Steps,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_core::config::Config;
use jukelet_core::config::layers::{Effect, REMOVE};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How many steps one answer of `config.history` holds at most.
pub const STEPS_AT_ONCE: usize = 100;

/// How many steps a node without the history remembers for `config.undo`.
const REMEMBERED: usize = 100;

/// What changes the household's documents of one configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    /// The configuration: one file, or a folder of documents.
    files: PathBuf,
    /// The folder of the layer `packs`, if the node reads one.
    packs: Option<PathBuf>,
    /// The steps made since the node started while the history is not kept, oldest first.
    remembered: Vec<Entry>,
    /// The key of the revisions this editor answers, random for each: a revision tells a client of the API whether
    /// the documents changed, and is no digest of them that a guess at a value it is not shown could be checked
    /// against.
    revisions: [u8; 32],
}

/// A change made: the layers as they are now, for whoever watches the files, and what runs of them.
pub type Made = (Layers, Running);

/// What a step made for a caller must keep as it is ([`Withholding`]), with the documents merged as they are written
/// before the step.
type Withheld = (Withholding, serde_json::Map<String, Value>);

/// Whether a line that a step from `before` to `after` makes or takes away is one an entry of a profile `withholding`
/// hides is written on, in a map keyed by profiles ([`super::withheld::keyed_by_profiles`]), in the document as it is
/// before the step for a line taken away and after it for a line made ([`super::entry_lines`]).
fn shows_withheld(before: &Texts, after: &Texts, withholding: Option<&Withheld>) -> bool {
    let Some((withholding, _)) = withholding else {
        return false;
    };
    let hidden = |path: &[String]| {
        path.split_last().is_some_and(|(key, map)| {
            withholding.hidden.contains(key) && super::withheld::keyed_by_profiles(map)
        })
    };
    let within = |lines: &[(u64, u64)], line: usize| {
        let line = line as u64;
        lines
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&line))
    };
    let documents: std::collections::BTreeSet<&PathBuf> =
        before.keys().chain(after.keys()).collect();
    documents.into_iter().any(|document| {
        let (old, new) = (
            before.get(document).map_or("", String::as_str),
            after.get(document).map_or("", String::as_str),
        );
        if old == new {
            return false;
        }
        let (taken, made) = (
            super::entry_lines(old, &hidden),
            super::entry_lines(new, &hidden),
        );
        if taken.is_empty() && made.is_empty() {
            return false;
        }
        let mut options = diffy::DiffOptions::new();
        options.set_context_len(0);
        let patch = options.create_patch(old, new);
        patch.hunks().iter().any(|hunk| {
            let (mut at_old, mut at_new) = (hunk.old_range().start(), hunk.new_range().start());
            hunk.lines().iter().any(|line| match line {
                diffy::Line::Context(_) => {
                    at_old += 1;
                    at_new += 1;
                    false
                }
                diffy::Line::Delete(_) => {
                    at_old += 1;
                    within(&taken, at_old - 1)
                }
                diffy::Line::Insert(_) => {
                    at_new += 1;
                    within(&made, at_new - 1)
                }
            })
        })
    })
}

pub use crate::node::Stepped;

impl Editor {
    /// What changes the configuration that [`Layers::read`] reads from `files`.
    pub fn new(files: impl Into<PathBuf>) -> Self {
        Editor {
            files: files.into(),
            packs: None,
            remembered: Vec::new(),
            revisions: revision_key(),
        }
    }

    /// The same, over the layer `packs` too, read from the folder `packs` ([`Layers::read_with_packs`]).
    #[must_use]
    pub fn with_packs(mut self, packs: impl Into<PathBuf>) -> Self {
        self.packs = Some(packs.into());
        self
    }

    /// The folder the history is kept in and the documents' paths in it are relative to: the configuration's folder,
    /// or the folder of its one file.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        match self.files.is_dir() {
            true => self.files.clone(),
            false => (self.files.parent()).map_or_else(PathBuf::new, Path::to_path_buf),
        }
    }

    /// The journal of the configuration.
    #[must_use]
    pub fn journal(&self) -> Journal {
        Journal::of(&self.folder())
    }

    /// The folder the history of the configuration is kept in.
    #[must_use]
    pub fn journal_folder(&self) -> PathBuf {
        self.folder().join(journal::FOLDER)
    }

    /// The layers as they are on disk, and the household's documents among them by their relative paths.
    pub fn read(&self) -> Result<(Layers, Texts), Error> {
        let layers = Layers::read_with_packs(&self.files, self.packs.as_deref())
            .map_err(|problems| unreadable(&problems))?;
        let texts = self.texts(&layers);
        Ok((layers, texts))
    }

    /// The household's documents of `layers` by their paths relative to [`Editor::folder`].
    #[must_use]
    pub fn texts(&self, layers: &Layers) -> Texts {
        let folder = self.folder();
        (layers.household_documents().into_iter())
            .map(|(name, text)| {
                let path = PathBuf::from(&name);
                let relative = path
                    .strip_prefix(&folder)
                    .map_or(path.clone(), Path::to_path_buf);
                (relative, text)
            })
            .collect()
    }

    /// The name a document is read under, from its relative path.
    fn name(&self, relative: &Path) -> String {
        self.folder().join(relative).display().to_string()
    }

    /// Makes ready what the node starts with: finishes or undoes a step that a power cut or a failure cut off, and
    /// records what a person changed in the documents while the node was stopped. Answers lines for the log.
    pub fn start(&mut self, keep: bool) -> Result<Vec<String>, Error> {
        let journal = self.journal();
        let (_, current) = self.read()?;
        let (back, mut said) = journal
            .recover(&current)
            .map_err(|error| self.not_kept(&error))?;
        if !back.is_empty() {
            self.write(&back).map_err(|error| self.not_kept(&error))?;
        }
        let (_, current) = self.read()?;
        if let Some(line) = self
            .catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))?
        {
            said.push(line);
        }
        Ok(said)
    }

    /// Records what a person changed in the documents since the last step, as a step of its own, once the node runs
    /// what they say: for the configuration a change of the files gave. Answers a line for the log, if it recorded one.
    pub fn noticed(&mut self, layers: &Layers, keep: bool) -> Result<Option<String>, Error> {
        let current = self.texts(layers);
        self.catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))
    }

    /// Records what a person changed in the documents as they are on disk now, as [`Editor::noticed`] does: for a
    /// change of the files that the node applied.
    pub fn noticed_on_disk(&mut self, keep: bool) -> Result<Option<String>, Error> {
        let (_, current) = self.read()?;
        self.catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))
    }

    /// Brings the history up to the documents as they are: a step of the kind `file` for what a person changed, or the
    /// step where the history begins if there is none to compare with. Without the history, it forgets the documents
    /// the last step left, so that switching it on again starts anew.
    fn catch_up(&mut self, current: &Texts, keep: bool) -> std::io::Result<Option<String>> {
        let journal = self.journal();
        if !keep {
            journal.forget_last()?;
            return Ok(None);
        }
        let (how, patch) = match journal.last()? {
            None => (StepKind::Start, String::new()),
            Some(last) if last != *current => (StepKind::File, journal::diff(&last, current)),
            Some(_) => return Ok(None),
        };
        let entry = Entry {
            id: journal.next_id(now_ms(), self.last_remembered())?,
            at: utc(now_ms()),
            who: None,
            how,
            session: None,
            description: None,
            takes_back: Vec::new(),
            paths: Vec::new(),
            references: Vec::new(),
            patch,
            done: true,
        };
        journal.write(&entry)?;
        journal.set_last(current)?;
        Ok(Some(match how {
            StepKind::Start => format!(
                "the history of the configuration begins with the step {}",
                entry.id
            ),
            _ => format!(
                "an edit of the configuration's documents was recorded as the step {}",
                entry.id
            ),
        }))
    }

    /// Makes a change: edits the household's documents, validates the configuration that results as a whole, has the
    /// node apply it, and writes the documents, as one step of the history.
    pub fn change(
        &mut self,
        node: &mut Node,
        plugins: &dyn Plugins,
        change: &Change,
        author: Author,
    ) -> Result<Made, Error> {
        self.change_stepped(node, plugins, change, author)
            .map(|(made, _)| made)
    }

    /// Makes a change as [`Editor::change`] does, and answers with what it made the step it was: its identifier and the
    /// lines of the documents it changed, without the lines around them ([`Stepped`]); nothing for a change that
    /// changed no document.
    pub fn change_stepped(
        &mut self,
        node: &mut Node,
        plugins: &dyn Plugins,
        change: &Change,
        author: Author,
    ) -> Result<(Made, Option<Stepped>), Error> {
        let (layers, current) = self.read()?;
        let keep = node.config().configuration_history;
        self.catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))?;
        let withholding = Self::withholding(node, &layers)?;
        // What the caller saves as it was shown it, `private` for a profile's key, stays as written.
        let edits = match &withholding {
            Some((withholding, before)) => withholding.unmasked(before, &change.edits),
            None => change.edits.clone(),
        };
        let after = self.edited(&layers, &current, &edits)?;
        self.keeps_withheld(&layers, &after, withholding.as_ref())?;
        // The paths as written, a hidden profile's key in place of the one the caller is shown, as undo and the
        // journal read them.
        let paths = (edits.iter())
            .map(|edit| match edit {
                Edit::Set { path, .. } | Edit::Drop { path } => path.clone(),
            })
            .collect();
        let step = Step {
            author,
            paths,
            takes_back: Vec::new(),
        };
        let patch = journal::diff_with_context(&current, &after, 0);
        let shows_withheld = shows_withheld(&current, &after, withholding.as_ref());
        let (made, id) = self.make(&layers, &current, &after, step, keep, |config| {
            applied(node, plugins, config)
        })?;
        Ok((
            made,
            id.map(|id| Stepped {
                id,
                patch,
                shows_withheld,
            }),
        ))
    }

    /// What a change would change, nothing written: the lines of the household's documents it makes and takes away,
    /// as a unified diff without the lines around them, once the configuration that results is found valid as a whole.
    /// What only the node can refuse, as a plugin it cannot make, is not known before the change is made.
    ///
    /// What is withheld of the caller of the step `node` is making ([`Node::withholding`]) is judged as
    /// [`Editor::change`] judges it, so that a change the step would refuse as one that changes what is withheld, or
    /// as one that names a profile the caller may not be told of, is refused so here, word for word.
    pub fn preview(&self, node: &Node, edits: &[Edit]) -> Result<Previewed, Error> {
        let (layers, current) = self.read()?;
        let withholding = Self::withholding(node, &layers)?;
        let edits = match &withholding {
            Some((withholding, before)) => withholding.unmasked(before, edits),
            None => edits.to_vec(),
        };
        let after = self.edited(&layers, &current, &edits)?;
        self.keeps_withheld(&layers, &after, withholding.as_ref())?;
        let names: BTreeMap<String, String> = (after.iter())
            .map(|(path, text)| (self.name(path), text.clone()))
            .collect();
        layers
            .with_household_documents(&names)
            .running()
            .map_err(|problems| {
                invalid(&problems.iter().map(ToString::to_string).collect::<Vec<_>>())
            })?;
        Ok(Previewed {
            patch: journal::diff_with_context(&current, &after, 0),
            shows_withheld: shows_withheld(&current, &after, withholding.as_ref()),
        })
    }

    /// The configuration as its layers write it, merged: what a command that changes one thing at a time reads to
    /// find the keys, orders and lists it changes.
    pub fn written(&self) -> Result<super::commands::Layered, Error> {
        let (layers, _) = self.read()?;
        let effective = layers
            .effective()
            .map_err(|problems| unreadable(&problems))?;
        let below = layers
            .below_household()
            .map_err(|problems| unreadable(&problems))?;
        let as_written = layers
            .merged_as_written()
            .map_err(|problems| unreadable(&problems))?;
        Ok(super::commands::Layered {
            merged: effective.document().clone(),
            as_written,
            below,
        })
    }

    /// What of the documents `layers` has the step being made must keep, if it is made for a caller who is not told of
    /// every profile ([`Node::withholding`]), with the documents merged as they are written. Nothing is merged for a
    /// caller from whom nothing is withheld, so that a step that mends documents that cannot be read is made for it;
    /// for one from whom something may be, such documents refuse the step, as what they withhold cannot be judged.
    fn withholding(node: &Node, layers: &Layers) -> Result<Option<Withheld>, Error> {
        if !node.steps_for_a_caller() || node.withholds_nothing() {
            return Ok(None);
        }
        let written = layers.written().map_err(|_| unjudged())?;
        let before = written.document();
        Ok(node
            .withholding(before)
            .map(|withholding| (withholding, before.clone())))
    }

    /// Refuses a step that takes the documents of `layers` to `after` where it changes what `withholding` withholds of
    /// its caller, value or place: no edit made for a caller changes anything withheld from it. A value the step writes
    /// anew where a profile is named that names no profile told to the caller, a hidden one's or a key no profile has
    /// ([`super::withheld::Withholding::written`]), is judged with a key nowhere in the documents in its place, and
    /// the caller's key is put back in what the refusal says: so either is refused word for word as the other, and
    /// where the configuration takes any key there, as a plugin's setting `profile`, either is refused `withheld`.
    fn keeps_withheld(
        &self,
        layers: &Layers,
        after: &Texts,
        withholding: Option<&Withheld>,
    ) -> Result<(), Error> {
        let Some((withholding, _)) = withholding else {
            return Ok(());
        };
        let changed = |texts: &Texts| {
            let names: BTreeMap<String, String> = (texts.iter())
                .map(|(path, text)| (self.name(path), text.clone()))
                .collect();
            layers.with_household_documents(&names)
        };
        let invalid_merge = |problems: Vec<Diagnostic>| {
            invalid(&problems.iter().map(ToString::to_string).collect::<Vec<_>>())
        };
        let place = |written: &super::Effective<'_>, path: &[String]| {
            (written.origin(&path.join(".")))
                .map(|origin| format!("{}\n{}", origin.layer.name(), origin.file))
        };
        let before = layers.written().map_err(|_| unjudged())?;
        let keeps = |after_layers: &Layers| -> Result<(), Error> {
            let after = after_layers.written().map_err(invalid_merge)?;
            withholding.keeps(
                before.document(),
                after.document(),
                &|path| place(&before, path),
                &|path| place(&after, path),
            )
        };
        let after_layers = changed(after);
        let written = {
            let after = after_layers.written().map_err(invalid_merge)?;
            withholding.written(before.document(), after.document())
        };
        if written.is_empty() {
            return keeps(&after_layers);
        }
        // Each hidden key written is put out of the way, as a key that is nowhere in the documents.
        let all: String = after.values().cloned().collect::<Vec<_>>().join("\n");
        let mut swaps: Vec<(String, String)> = Vec::new();
        for super::withheld::WrittenKey { key, .. } in &written {
            if swaps.iter().any(|(_, known)| known == key) {
                continue;
            }
            let free = (0..)
                .map(|number| format!("{key}-{number}"))
                .find(|free| {
                    !all.contains(free.as_str())
                        && withholding.hidden.iter().all(|hidden| hidden != free)
                })
                .unwrap_or_default();
            swaps.push((free, key.clone()));
        }
        let swapped = |key: &str| {
            (swaps.iter())
                .find(|(_, known)| known == key)
                .map(|(free, _)| free.clone())
                .unwrap_or_else(|| key.to_owned())
        };
        let edits = {
            let after = after_layers.written().map_err(invalid_merge)?;
            super::withheld::swapping(after.document(), &written, &swapped)
        };
        let refused = super::withheld::withheld_value;
        let Ok(swapped_texts) = self.edited(layers, after, &edits) else {
            return Err(refused());
        };
        let swapped_layers = changed(&swapped_texts);
        keeps(&swapped_layers)?;
        match swapped_layers.running() {
            Ok(_) => Err(refused()),
            Err(problems) => {
                let said: Vec<String> = (problems.iter())
                    .map(|problem| {
                        let mut said = problem.to_string();
                        for (free, key) in &swaps {
                            said = said.replace(free.as_str(), key);
                        }
                        said
                    })
                    .collect();
                Err(invalid(&said))
            }
        }
    }

    /// The layers as they would be after the edits, nothing written and nothing validated beyond the edits: for what
    /// shows a change before a node makes it, as `jukelet pack import` does.
    pub fn with_edits(&self, layers: &Layers, edits: &[Edit]) -> Result<Layers, Error> {
        let current = self.texts(layers);
        let after = self.edited(layers, &current, edits)?;
        let names: BTreeMap<String, String> = (after.iter())
            .map(|(path, text)| (self.name(path), text.clone()))
            .collect();
        Ok(layers.with_household_documents(&names))
    }

    /// The household's documents as they are after the edits.
    fn edited(&self, layers: &Layers, current: &Texts, edits: &[Edit]) -> Result<Texts, Error> {
        let below = layers
            .below_household()
            .map_err(|problems| unreadable(&problems))?;
        let folder = (self.files.is_dir()).then(PathBuf::new);
        let mut documents = Documents::new(folder, current.clone());
        documents
            .edit(edits, &below)
            .map_err(|reason| invalid(&[reason]))?;
        Ok(documents.texts().clone())
    }

    /// Makes a step that takes `current` to `after`: validates the configuration of `after`, writes the step as begun,
    /// writes the documents, has `apply` run the configuration, then records the step as done. Should the node refuse,
    /// the documents are written back as they were and the step is taken out.
    fn make(
        &mut self,
        layers: &Layers,
        current: &Texts,
        after: &Texts,
        step: Step,
        kept: bool,
        apply: impl FnOnce(&Config) -> Result<(), Error>,
    ) -> Result<(Made, Option<String>), Error> {
        let names: BTreeMap<String, String> = (after.iter())
            .map(|(path, text)| (self.name(path), text.clone()))
            .collect();
        let layers = layers.with_household_documents(&names);
        let running = layers.running().map_err(|problems| {
            invalid(&problems.iter().map(ToString::to_string).collect::<Vec<_>>())
        })?;
        // A step that changes no document changes nothing to record; the node is still given what the files say.
        if after == current {
            apply(&running.config)?;
            return Ok(((layers, running), None));
        }
        // Switching the history on starts it here; switching it off is the last step it records.
        let keep = kept || running.config.configuration_history;
        let journal = self.journal();
        let folder = self.folder();
        let io = |error: std::io::Error| not_kept(&folder, &error);
        if keep && journal.last().map_err(io)?.is_none() {
            self.catch_up(current, true).map_err(io)?;
        }
        let mut entry = Entry {
            id: journal
                .next_id(now_ms(), self.last_remembered())
                .map_err(io)?,
            at: utc(now_ms()),
            who: step.author.who,
            how: step.author.how,
            session: step.author.session,
            description: step.author.description,
            takes_back: step.takes_back,
            paths: step.paths,
            references: step.author.references,
            patch: journal::diff(current, after),
            done: false,
        };
        journal.write(&entry).map_err(io)?;
        let back: Outcome = (current.keys().chain(after.keys()))
            .map(|path| (path.clone(), current.get(path).cloned()))
            .collect();
        let forth: Outcome = (current.keys().chain(after.keys()))
            .map(|path| (path.clone(), after.get(path).cloned()))
            .collect();
        let undone = |editor: &Self| {
            // Should this fail as well, the step is still begun, and the next start finishes or undoes it.
            if editor.write(&back).is_ok() {
                let _ = journal.remove(&entry.id);
            }
        };
        if let Err(error) = self.write(&forth) {
            undone(self);
            return Err(not_kept(&folder, &error));
        }
        if let Err(refused) = apply(&running.config) {
            undone(self);
            return Err(refused);
        }
        // The documents are written and the node runs them. What follows only records that; should it fail, the step
        // stays begun, and the next start finds the documents as the step leaves them and finishes it.
        entry.done = true;
        let id = entry.id.clone();
        if keep {
            if journal.set_last(after).is_ok() {
                let _ = journal.write(&entry);
            }
            if !running.config.configuration_history {
                let _ = journal.forget_last();
            }
        } else {
            let _ = journal.remove(&entry.id);
            self.remembered.push(entry);
            let over = self.remembered.len().saturating_sub(REMEMBERED);
            self.remembered.drain(..over);
        }
        Ok(((layers, running), Some(id)))
    }

    /// Writes documents, each whole, and removes those the outcome has nothing for.
    fn write(&self, outcome: &Outcome) -> std::io::Result<()> {
        let folder = self.folder();
        for (path, text) in outcome {
            let at = folder.join(path);
            match text {
                Some(text) => {
                    if std::fs::read_to_string(&at).ok().as_ref() != Some(text) {
                        journal::write_whole(&at, text)?;
                    }
                }
                None => match std::fs::remove_file(&at) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error);
                    }
                    _ => {}
                },
            }
        }
        Ok(())
    }

    /// The identifier of the newest step remembered and not kept in the journal, as while the history is off.
    fn last_remembered(&self) -> Option<&str> {
        self.remembered.last().map(|entry| entry.id.as_str())
    }

    /// Every step there is, kept or remembered, in their order.
    fn steps(&self) -> Result<Vec<Entry>, Error> {
        let mut entries = self
            .journal()
            .entries()
            .map_err(|error| self.not_kept(&error))?;
        entries.retain(|entry| entry.done);
        entries.extend(self.remembered.iter().cloned());
        Ok(entries)
    }

    /// The steps after the step `after`, oldest first, as many as one answer holds.
    pub fn history(&self, kept: bool, after: Option<&str>) -> Result<Steps, Error> {
        let steps = self.steps()?;
        let from = match after {
            None => 0,
            Some(after) => (steps.iter().position(|step| step.id == after))
                .map(|at| at + 1)
                .ok_or_else(|| no_step(after))?,
        };
        let page: Vec<_> = steps[from..].iter().take(STEPS_AT_ONCE).collect();
        let more_after = (steps.len() > from + STEPS_AT_ONCE)
            .then(|| page.last().map(|step| step.id.clone()))
            .flatten();
        Ok(Steps {
            steps: page.into_iter().map(Entry::step).collect(),
            kept,
            more_after,
        })
    }

    /// The last step that `config.undo` takes back for `who`: the last step of the session `session` made by `who`,
    /// or, without a session, the last step of the history that a caller of the API or the node made. A step that was
    /// taken back, and an undo, are passed over, so that undoing again goes further back.
    pub fn last_step(
        &self,
        who: &Who,
        session: Option<&str>,
    ) -> Result<(String, Vec<Vec<String>>), Error> {
        let steps = self.steps()?;
        let taken: Vec<&String> = steps.iter().flat_map(|step| &step.takes_back).collect();
        let found = (steps.iter().rev())
            .filter(|step| !taken.contains(&&step.id))
            .filter(|step| !matches!(step.how, StepKind::Start | StepKind::File | StepKind::Undo))
            .filter(|step| step.who.as_ref() == Some(who))
            .find(|step| session.is_none_or(|session| step.session.as_deref() == Some(session)));
        let Some(step) = found else {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: match session {
                    Some(session) => format!("the session '{session}' has no step left to undo"),
                    None => "the history has no step of yours left to undo".into(),
                },
                reason: Some("nothing-to-undo".into()),
            });
        };
        // What only took a reference away is put back with the step, as it was taken with it: it asks nothing more.
        let paths = (step.paths.iter())
            .filter(|path| !step.references.contains(path))
            .cloned()
            .collect();
        Ok((step.id.clone(), paths))
    }

    /// Takes back steps: applies their patches in reverse to the documents as they are, newest first, and makes that a
    /// step of its own.
    pub fn take_back(
        &mut self,
        node: &mut Node,
        plugins: &dyn Plugins,
        which: &TakeBack,
        author: Author,
    ) -> Result<Made, Error> {
        let kept = node.config().configuration_history;
        if !kept && author.how != StepKind::Undo {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: "the household does not keep the history of its configuration \
                          (household.configuration-history), so only the steps since the node started can be undone"
                    .into(),
                reason: Some("no-history".into()),
            });
        }
        let (layers, current) = self.read()?;
        self.catch_up(&current, kept)
            .map_err(|error| self.not_kept(&error))?;
        let steps = self.steps()?;
        let at =
            |id: &str| (steps.iter().position(|step| step.id == id)).ok_or_else(|| no_step(id));
        let taken: Vec<&Entry> = match which {
            TakeBack::One(id) => vec![&steps[at(id)?]],
            TakeBack::Since(id) => steps[at(id)?..].iter().rev().collect(),
        };
        if let Some(start) = taken.iter().find(|step| step.how == StepKind::Start) {
            return Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "the step {} is where the history begins; nothing before it can be brought back",
                    start.id
                ),
                reason: Some("history-begins".into()),
            });
        }
        let mut after = current.clone();
        for step in &taken {
            let outcome = journal::apply(&step.patch, &after, true).map_err(|why| Error {
                kind: ErrorKind::Conflict,
                message: format!("the step {} cannot be taken back: {why}", step.id),
                reason: Some("changed-since".into()),
            })?;
            journal::settle(&mut after, &outcome);
        }
        let mut paths: Vec<Vec<String>> = Vec::new();
        for path in taken.iter().flat_map(|step| &step.paths) {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        let withholding = Self::withholding(node, &layers)?;
        self.keeps_withheld(&layers, &after, withholding.as_ref())?;
        let step = Step {
            author,
            paths,
            takes_back: taken.iter().map(|step| step.id.clone()).collect(),
        };
        self.make(&layers, &current, &after, step, kept, |config| {
            applied(node, plugins, config)
        })
        .map(|(made, _)| made)
    }

    /// Deletes every step of the history; with the history kept, it begins again from the documents as they are.
    pub fn delete_history(&mut self, keep: bool) -> Result<(), Error> {
        let journal = self.journal();
        journal.clear().map_err(|error| self.not_kept(&error))?;
        self.remembered.clear();
        let (_, current) = self.read()?;
        self.catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))?;
        Ok(())
    }

    /// Writes what the file `old`, the layer `managed` of an earlier version, says into the household's documents, as
    /// one step of the node, and removes the file. The configuration that results must be valid; `apply` gives it to
    /// the node, if the node runs already. Answers a line for the log, or nothing if there is no such file.
    pub fn fold_in(
        &mut self,
        old: &Path,
        apply: impl FnOnce(&Config) -> Result<(), Error>,
    ) -> Result<Option<String>, Error> {
        let text = match std::fs::read_to_string(old) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(self.not_kept(&error)),
        };
        let written = Written {
            layer: jukelet_core::config::layers::Layer::Files,
            name: old.display().to_string(),
            text,
            namespace: None,
        };
        let content = written
            .content()
            .map_err(|diagnostic| unreadable(&[diagnostic]))?;
        let mut edits = Vec::new();
        for (section, value) in content {
            if section != "schema" {
                leaves(vec![section], value, &mut edits);
            }
        }
        let (layers, current) = self.read()?;
        let after = self.edited(&layers, &current, &edits)?;
        let keep = (layers
            .running()
            .map(|running| running.config.configuration_history))
        .unwrap_or(true);
        let paths = (edits.iter())
            .map(|edit| match edit {
                Edit::Set { path, .. } | Edit::Drop { path } => path.clone(),
            })
            .collect();
        let step = Step {
            author: Author {
                who: None,
                how: StepKind::Node,
                session: None,
                description: Some(format!(
                    "what {} said, from an earlier version of Jukelet, brought into the household's documents",
                    old.display()
                )),
                references: Vec::new(),
            },
            paths,
            takes_back: Vec::new(),
        };
        self.catch_up(&current, keep)
            .map_err(|error| self.not_kept(&error))?;
        self.make(&layers, &current, &after, step, keep, apply)?;
        std::fs::remove_file(old).map_err(|error| self.not_kept(&error))?;
        Ok(Some(format!(
            "what {} said was written into the household's documents, and the file was removed",
            old.display()
        )))
    }

    /// What the household's documents override of the packs and the defaults, as the API tells it.
    pub fn overrides(&self) -> Result<Overridden, Error> {
        let found = Layers::read_with_packs(&self.files, self.packs.as_deref())
            .and_then(|layers| layers.overrides())
            .map_err(|problems| unreadable(&problems))?;
        let overrides = found.into_iter().map(|found| ToldOverride {
            effect: match found.change.effect() {
                Effect::Adds => Told::Adds,
                Effect::Changes => Told::Changes,
                Effect::Removes => Told::Removes,
                Effect::ChangesNothing => Told::ChangesNothing,
                Effect::RemovesNothing => Told::RemovesNothing,
            },
            path: found.change.keys,
            before: found.change.before,
            after: found.change.after,
            defined: found.below.map(|below| Place {
                layer: below.layer.name().into(),
                document: below.file,
                line: below.position.map(|(line, _)| line),
                column: below.position.map(|(_, column)| column),
            }),
        });
        Ok(Overridden {
            overrides: overrides.collect(),
        })
    }

    /// The configuration as the documents on disk say it now, merged as they are written, with where each value is
    /// written, what the household's documents are, and the step of the history that left them so if `kept` says the
    /// node keeps one: what `config.get` answers before the node leaves out what a caller is not shown.
    pub fn current(&self, kept: bool) -> Result<Current, Error> {
        let (layers, texts) = self.read()?;
        let written = layers.written().map_err(|problems| unreadable(&problems))?;
        let configuration = written.document().clone();
        let mut leaves = Vec::new();
        for (key, value) in &configuration {
            values(vec![key.clone()], value, &mut leaves);
        }
        let origins = (leaves.into_iter())
            // The schema of the merge is the program's, whatever a document says.
            .filter(|path| path.first().is_some_and(|section| section != "schema"))
            .filter_map(|path| {
                let origin = written.origin(&path.join("."))?;
                Some(ToldOrigin {
                    layer: origin.layer.name().into(),
                    document: origin.file,
                    line: origin.position.map(|(line, _)| line),
                    column: origin.position.map(|(_, column)| column),
                    path,
                })
            })
            .collect();
        let journal = self.journal();
        let left = kept && journal.last().ok().flatten().as_ref() == Some(&texts);
        let step = match left {
            // The journal's newest step left `last/`: those remembered from while the history was off are older.
            true => (journal.entries().map_err(|error| self.not_kept(&error))?)
                .into_iter()
                .filter(|entry| entry.done)
                .map(|entry| entry.id)
                .max(),
            false => None,
        };
        Ok(Current {
            configuration,
            origins,
            withheld: Vec::new(),
            revision: revision(
                &self.revisions,
                (layers.documents.iter()).map(|document| {
                    (
                        document.layer.name(),
                        document.name.as_str(),
                        document.text.as_str(),
                    )
                }),
            ),
            step,
            judged_for_assistant: false,
        })
    }

    fn not_kept(&self, error: &std::io::Error) -> Error {
        not_kept(&self.folder(), error)
    }
}

/// The documents or the history in `folder` cannot be written.
fn not_kept(folder: &Path, error: &std::io::Error) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: format!(
            "the change cannot be kept in {}: {error}; nothing was changed",
            folder.display()
        ),
        reason: Some("not-kept".into()),
    }
}

/// What a step is besides what it changes.
struct Step {
    author: Author,
    paths: Vec<Vec<String>>,
    takes_back: Vec<String>,
}

/// Has the node run a configuration.
fn applied(node: &mut Node, plugins: &dyn Plugins, config: &Config) -> Result<(), Error> {
    node.apply(config, plugins)
        .map(|_| ())
        .map_err(|reasons| Error {
            kind: ErrorKind::Unavailable,
            message: reasons.join("\n"),
            reason: Some("not-applied".into()),
        })
}

/// The edits that put every value of a map, key by key, as the layer `managed` merged it over the documents below. An
/// empty map merged into what was below it changed nothing there, so it is no edit: put whole, it would take out what
/// the documents say at its place.
fn leaves(path: Vec<String>, value: Value, edits: &mut Vec<Edit>) {
    match value {
        Value::Object(map) if map.is_empty() => {}
        Value::Object(map) if !map.contains_key(REMOVE) => {
            for (key, value) in map {
                let mut deeper = path.clone();
                deeper.push(key);
                leaves(deeper, value, edits);
            }
        }
        value => edits.push(Edit::Set { path, value }),
    }
}

/// The paths of the values of a document that are not maps, and of the maps that are empty, in the order of their keys.
fn values(path: Vec<String>, value: &Value, found: &mut Vec<Vec<String>>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                let mut deeper = path.clone();
                deeper.push(key.clone());
                values(deeper, value, found);
            }
        }
        _ => found.push(path),
    }
}

/// A key for the revisions of an editor, from the system's random bytes.
fn revision_key() -> [u8; 32] {
    let mut key = [0; 32];
    getrandom::fill(&mut key).expect("the system gives random bytes");
    key
}

/// What the documents of every layer are, the household's, the packs' and the defaults': an HMAC-SHA-256 under `key`
/// of each one's layer, name and text, in the order of their layers and names, cut to 32 hexadecimal digits. Each part
/// follows its length, so that no two sets of documents are digested alike. It changes with a document the caller is
/// not shown too, and with the key, so a node's revisions are new after it starts again.
fn revision<'a>(
    key: &[u8; 32],
    documents: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> String {
    use sha2::{Digest, Sha256};
    const BLOCK: usize = 64;
    let mut documents: Vec<_> = documents.into_iter().collect();
    documents.sort_unstable();
    let mut padded = [0u8; BLOCK];
    padded[..key.len()].copy_from_slice(key);
    let mut inner = Sha256::new();
    inner.update(padded.map(|byte| byte ^ 0x36));
    for (layer, name, text) in documents {
        for part in [layer, name, text] {
            inner.update((part.len() as u64).to_le_bytes());
            inner.update(part.as_bytes());
        }
    }
    let mut outer = Sha256::new();
    outer.update(padded.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    (outer.finalize().iter().take(16))
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The node cannot read its own documents as they are on disk now.
fn unreadable(problems: &[Diagnostic]) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: (problems.iter().map(ToString::to_string))
            .collect::<Vec<_>>()
            .join("\n"),
        reason: Some("unreadable-configuration".into()),
    }
}

/// The refusal of a step made for a caller from whom something of the documents may be withheld, where the documents
/// cannot be read as they are written: what they withhold from it cannot be judged, and what they say is not told.
fn unjudged() -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: "the household's documents cannot be read as they are written, so what of them you are not shown \
                  cannot be kept; someone who is shown every profile can mend them"
            .into(),
        reason: Some("unreadable-configuration".into()),
    }
}

/// A change that cannot be made, or a configuration that is not valid.
fn invalid(problems: &[String]) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: problems.join("\n"),
        reason: Some("invalid-configuration".into()),
    }
}

fn no_step(id: &str) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: format!("the history has no step '{id}'"),
        reason: Some("no-such-step".into()),
    }
}

/// The time now, in milliseconds since 1970.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// A moment, in milliseconds since 1970, in UTC as RFC 3339 writes it, to the second.
fn utc(millis: u64) -> String {
    let seconds = i64::try_from(millis / 1000).unwrap_or(i64::MAX);
    (jiff::Timestamp::from_second(seconds)).map_or_else(
        |_| String::new(),
        |at| at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::{revision, revision_key};

    /// The revision changes with a document of any layer: a pack put in place or a release's defaults too.
    #[test]
    fn the_revision_covers_every_layer() {
        let household = ("files", "/etc/jukelet/home.yaml", "schema: 1\n");
        let defaults = |text| ("defaults", "defaults.yaml", text);
        let key = revision_key();
        let before = revision(&key, [household, defaults("schema: 1\n")]);
        assert_eq!(before.len(), 32);
        assert_eq!(before, revision(&key, [defaults("schema: 1\n"), household]));
        assert_ne!(
            before,
            revision(&key, [household, defaults("schema: 1\nspeech: {}\n")])
        );
        let pack = (
            "packs",
            "/var/lib/jukelet/packs/tales/screens.yaml",
            "schema: 1\n",
        );
        assert_ne!(
            before,
            revision(&key, [household, defaults("schema: 1\n"), pack])
        );
        // The same text in another layer is another set of documents.
        assert_ne!(
            revision(&key, [("files", "a.yaml", "schema: 1\n")]),
            revision(&key, [("packs", "a.yaml", "schema: 1\n")])
        );
    }

    /// A revision is an HMAC under the editor's own key: no one who does not have the key can check a guess at a
    /// document against it, and another editor's revisions of the same documents differ.
    #[test]
    fn the_revision_is_keyed() {
        let documents = [("files", "home.yaml", "schema: 1\n")];
        let key: [u8; 32] = core::array::from_fn(|index| index as u8);
        // What Python's `hmac` module gives for the same key and the same parts, each after its length.
        assert_eq!(
            revision(&key, documents),
            "98245a3e28d335b8e5f8c21a41b1ed08"
        );
        assert_ne!(
            revision(&revision_key(), documents),
            revision(&revision_key(), documents)
        );
    }
}
