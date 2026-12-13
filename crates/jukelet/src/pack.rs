//! `jukelet pack`: a content pack in a folder, read as a node reads one before it imports it, and imported into a
//! node's state folder (F-COL-2, F-COL-3).

use crate::Said;
use crate::config::problems;
use crate::status::{command_or_reason, query_or_reason};
use jukelet_api::config::{Change, Edit};
use jukelet_host::config::editor::Editor;
use jukelet_host::config::pack::{self, Checked, PERMITTED};
use jukelet_host::config::{Diagnostic, Layers, steers, visible};
use jukelet_host::storage::lock::{self, NotHeld, STATE_LOCK};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// What a pack brings, in words: how many entities of each section, in the order of the sections.
fn brings(checked: &Checked) -> String {
    let mut said = Vec::new();
    for (section, one) in PERMITTED {
        let count = match checked.document.get(section) {
            Some(Value::Object(entities)) => entities.len(),
            _ => 0,
        };
        // Of the words for one, only "series" is its own plural.
        let many = match one {
            "series" => "series".to_string(),
            one => format!("{one}s"),
        };
        match count {
            0 => {}
            1 => said.push(format!("1 {one}")),
            count => said.push(format!("{count} {many}")),
        }
    }
    if said.is_empty() {
        "it brings nothing".into()
    } else {
        said.join(", ")
    }
}

/// What a pack plays from the household's sources, a line for each plugin: what it names there, folders among them,
/// which a node plays from the household's source of the plugin.
fn plays(checked: &Checked) -> String {
    let mut said = String::new();
    for (plugin, names) in &checked.sources {
        let names: Vec<String> = names.iter().cloned().collect();
        let Some(names) = quoted(&names) else {
            continue;
        };
        said.push_str(&format!(
            "It plays from the household's source of the plugin '{plugin}' what it names there: {names}.\n"
        ));
    }
    if steered(checked) {
        said.push_str(STEERED);
    }
    said
}

/// What a preview of a pack says where the pack's text has characters that steer a terminal.
const STEERED: &str = "Some of what the pack writes has characters that steer a terminal or the direction of text: \
                       they are shown here escaped, as \\u{1b}. Look at the pack with care.\n";

/// Whether anything the pack writes, in its manifest or its documents, has a character that [`steers`] a terminal.
fn steered(checked: &Checked) -> bool {
    fn within(value: &Value) -> bool {
        match value {
            Value::String(text) => text.chars().any(steers),
            Value::Array(values) => values.iter().any(within),
            Value::Object(entries) => entries
                .iter()
                .any(|(key, value)| key.chars().any(steers) || within(value)),
            _ => false,
        }
    }
    let manifest = &checked.manifest;
    let texts = (manifest.name.values())
        .chain(&manifest.authors)
        .chain(&manifest.licence)
        .chain(&manifest.capabilities)
        .chain(checked.sources.values().flatten());
    texts.into_iter().any(|text| text.chars().any(steers))
        || checked
            .document
            .iter()
            .any(|(key, value)| key.chars().any(steers) || within(value))
}

/// `pack check`: whether the pack in a folder may be imported, or everything that is wrong with it.
pub fn check(folder: &Path) -> Said {
    match pack::check(folder) {
        Ok(checked) => Said {
            out: format!(
                "The pack {} {} is valid: {}.\n{}",
                checked.manifest.namespace,
                checked.manifest.version,
                brings(&checked),
                plays(&checked)
            ),
            ..Said::default()
        },
        Err(diagnostics) => Said {
            problems: problems(&diagnostics, "the pack cannot be imported"),
            ..Said::default()
        },
    }
}

/// What `pack import` is asked to do.
#[derive(Debug, PartialEq)]
pub struct Import {
    /// The pack's folder.
    pub folder: PathBuf,
    /// The household's configuration: a file, or a folder of them.
    pub files: PathBuf,
    /// The node's state folder, with its folder of packs.
    pub state: PathBuf,
    /// The household's source chosen for a plugin of the pack: the plugin, and the source's key.
    pub sources: Vec<(String, String)>,
    /// The profiles that the pack's screens are attached to, of those that list the screens they show.
    pub attach: Vec<String>,
    /// Where the API of a node that runs on the state folder listens.
    pub node: String,
    pub confirm: Confirm,
}

/// Whether an import asks before it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// It asks on the terminal, and imports nothing without one.
    Ask,
    /// It imports without asking (`--yes`).
    Yes,
    /// It shows what it would import and writes nothing (`--dry-run`).
    DryRun,
}

/// The folder of packs in a node's state folder, as the node reads it.
const PACKS: &str = "packs";

/// `pack import`: shows what the pack in a folder is, which of the household's sources it would play from and what it
/// names there, what to look at before it is imported, and whether a node would run it or leave it out and why; then,
/// asked and confirmed, copies it into the node's folder of packs. Nothing is written before that, and nothing at all
/// for a pack that a node would leave out. Whatever refuses the import is said before it is asked for, and by a dry run
/// too: a state folder that is not there, which is not made; a choice of sources or profiles where no node runs; and
/// a state folder whose lock a program holds where no node answers at `--node`, as a restore of a backup does.
///
/// The import never writes the household's documents: the node does, and only one program writes a file. A source
/// chosen with `--source`, and the pack's screens attached to a profile with `--attach`, are given to the node that runs
/// on the state folder in one `config.change`, which writes them into the household's documents, once the pack is in
/// place, as the node checks a change with the packs that are there; where the node refuses, or takes the change and
/// the household's documents do not hold it, as a node that runs on another folder does, the pack is taken out; where no
/// answer comes, the pack stays, as the node may have taken the change; and where no node runs, they are refused. A
/// profile without a list of screens has every screen, and is left so. The folder of packs is written by imports only,
/// and the copy is put in place in one step ([`pack::install`]). The import takes no lock of the state folder, and
/// makes no lock file there: a node that starts while it copies reads the pack once it is in place. A pack in place
/// that is this one file for file, as an import stopped before it gave the node its change leaves it, is not copied
/// again, and the import goes on to the change; it is not taken out where the node refuses the change, as this import
/// did not put it there. Any other pack in place is not replaced.
pub fn import(
    asked: &Import,
    typed: &mut dyn BufRead,
    out: &mut dyn Write,
    terminal: bool,
) -> Said {
    // A refusal may quote the names of a pack's files, or what the node answered of the pack.
    let refused = |problem: String| Said {
        problems: format!("jukelet: {}\n", visible(&problem)),
        ..Said::default()
    };
    let checked = match pack::check(&asked.folder) {
        Ok(checked) => checked,
        Err(diagnostics) => {
            return Said {
                problems: problems(&diagnostics, "the pack cannot be imported"),
                ..Said::default()
            };
        }
    };
    if !asked.state.is_dir() {
        return refused(format!(
            "there is no state folder at {}: name the one the node is started with, which it makes when it first \
             starts",
            asked.state.display()
        ));
    }
    let namespace = checked.manifest.namespace.clone();
    let packs = asked.state.join(PACKS);
    let at = packs.join(namespace.as_str());
    // A pack in place that is this one file for file, as an import stopped after it put the pack in place leaves it,
    // is not copied again: the import goes on to what it gives the node. Any other is not replaced.
    let in_place = match std::fs::symlink_metadata(&at) {
        Err(_) => false,
        Ok(_)
            if pack::same(&asked.folder, &at).unwrap_or(false)
                && pack::check(&at).is_ok_and(|there| there == checked) =>
        {
            true
        }
        Ok(_) => {
            return refused(format!(
                "the household has the pack '{namespace}' already, at {}, and not as it is in {}: an import does \
                 not replace it",
                at.display(),
                asked.folder.display()
            ));
        }
    };
    let required: Vec<String> = (checked.manifest.plugins.iter())
        .map(|required| required.plugin.to_string())
        .collect();
    let mut edits = Vec::new();
    for (plugin, source) in &asked.sources {
        if !required.contains(plugin) {
            return refused(format!(
                "--source names the plugin '{plugin}', which the pack does not require: it requires {}",
                quoted(&required).unwrap_or_else(|| "none".into())
            ));
        }
        edits.push(Edit::Set {
            path: ["packs", namespace.as_str(), "sources", plugin]
                .map(String::from)
                .to_vec(),
            value: Value::String(source.clone()),
        });
    }

    // What a node would run with the pack in place, and the household's sources chosen and profiles attached.
    let unreadable = |diagnostics: Vec<Diagnostic>| Said {
        problems: problems(
            &diagnostics,
            "the household's configuration cannot be read with the pack; nothing is imported",
        ),
        ..Said::default()
    };
    let walked = match Layers::find(&asked.files, Some(&packs))
        .and_then(|walked| walked.with_pack(&asked.folder, &packs, &namespace))
    {
        Ok(walked) => walked,
        Err(diagnostics) => return unreadable(diagnostics),
    };
    let screens: Vec<String> = (checked
        .document
        .get("screens")
        .and_then(Value::as_object)
        .into_iter())
    .flat_map(Map::keys)
    .map(|screen| format!("{namespace}/{screen}"))
    .collect();
    let mut attached = String::new();
    if !asked.attach.is_empty() {
        if screens.is_empty() {
            return refused(
                "--attach attaches the pack's screens to a profile, and the pack has none".into(),
            );
        }
        let now = Layers::load(&walked);
        let profiles = match now
            .as_ref()
            .map_err(Clone::clone)
            .and_then(Layers::effective)
        {
            Ok(effective) => profiles(effective.document()),
            Err(diagnostics) => return unreadable(diagnostics),
        };
        for profile in &asked.attach {
            let Some(listed) = profiles.get(profile) else {
                return refused(format!(
                    "--attach names '{profile}', which is no profile of the household's"
                ));
            };
            let Some(listed) = listed else {
                let _ = writeln!(
                    attached,
                    "--attach {profile}: the profile '{profile}' has every screen, and is left so; nothing is \
                     attached to it."
                );
                continue;
            };
            let added: Vec<&String> = (screens.iter())
                .filter(|screen| !lists(listed, screen))
                .collect();
            if added.is_empty() {
                let _ = writeln!(
                    attached,
                    "--attach {profile}: the profile '{profile}' has the pack's screens already."
                );
                continue;
            }
            let added: Vec<String> = added.into_iter().cloned().collect();
            let _ = writeln!(
                attached,
                "--attach {profile}: the profile '{profile}' gets the screens {}, written into its list of screens \
                 in the household's documents.",
                quoted(&added).unwrap_or_default()
            );
            let list = (listed.iter().cloned())
                .chain(added.into_iter().map(Value::String))
                .collect();
            edits.push(Edit::Set {
                path: ["profiles", profile, "screens"].map(String::from).to_vec(),
                value: Value::Array(list),
            });
        }
    }
    let with_edits = || -> Result<Layers, Vec<Diagnostic>> {
        if edits.is_empty() {
            return Layers::load(&walked);
        }
        let layers = Layers::load(&walked)?;
        (Editor::new(&asked.files).with_packs(&packs))
            .with_edits(&layers, &edits)
            .map_err(|error| {
                vec![Diagnostic {
                    layer: None,
                    file: None,
                    position: None,
                    path: None,
                    message: error.message,
                }]
            })
    };
    let layers = match with_edits() {
        Ok(layers) => layers,
        Err(diagnostics) => return unreadable(diagnostics),
    };
    let running = match layers.running() {
        Ok(running) => running,
        Err(diagnostics) => {
            return Said {
                problems: problems(
                    &diagnostics,
                    "a node would not run the household's configuration with the pack; nothing is imported",
                ),
                ..Said::default()
            };
        }
    };
    let left_out = (running.left_out.iter())
        .find(|left_out| left_out.namespace().as_deref() == Some(namespace.as_str()));
    let bound = running.sources.get(namespace.as_str());
    let mut preview = preview(&checked, bound);
    if !screens.is_empty() {
        let shown = (layers.effective().ok()).map(|effective| profiles(effective.document()));
        let (mut have, mut lack) = (Vec::new(), Vec::new());
        for (profile, listed) in shown.unwrap_or_default() {
            match listed.is_none_or(|listed| screens.iter().all(|screen| lists(&listed, screen))) {
                true => have.push(profile),
                false => lack.push(profile),
            }
        }
        let _ = match quoted(&have) {
            Some(have) => writeln!(preview, "Its screens would be shown to {have}."),
            None => writeln!(preview, "Its screens would be shown to no profile."),
        };
        if let Some(lack) = quoted(&lack) {
            let _ = writeln!(
                preview,
                "They would not be shown to {lack}, which list the screens they show: --attach <profile> adds the \
                 pack's."
            );
        }
        preview.push_str(&attached);
        let _ = writeln!(
            preview,
            "A screen of the pack opens from a placement or a profile's home of the household's, as `{}`.",
            (checked
                .manifest
                .provides
                .get("screens")
                .and_then(|provided| provided.first()))
            .map_or_else(
                || visible(&screens[0]).into_owned(),
                |screen| format!("{namespace}/{screen}")
            )
        );
    }
    match left_out {
        Some(left_out) => {
            preview.push_str("A node would leave it out:\n");
            for diagnostic in left_out.problems.iter().chain(&left_out.overrides) {
                let _ = writeln!(preview, "  {}", unplaced(diagnostic, &at));
            }
        }
        None => preview.push_str("A node would run it.\n"),
    }
    if in_place {
        let _ = writeln!(
            preview,
            "It is in place already, at {}, file for file, and is not copied again.",
            at.display()
        );
    }
    let _ = out.write_all(preview.as_bytes());
    if left_out.is_some() {
        return refused("a node would leave the pack out; nothing is imported".into());
    }
    let edits_sent = !edits.is_empty();
    if in_place && !edits_sent {
        return Said {
            out: format!("Nothing is left to import: the pack {namespace} is in place.\n"),
            ..Said::default()
        };
    }
    // Whether the import can be made is said before it is asked for, and by a dry run.
    let node_ran = match node_runs(asked) {
        Ok(runs) => runs,
        Err(problem) => return refused(format!("{problem}; nothing is imported")),
    };
    let no_node = || {
        refused(format!(
            "no node runs on {}, and {} are kept by the node that runs: start it and import again, or write them in \
             the household's files and import without them; nothing is imported",
            asked.state.display(),
            kept(asked)
        ))
    };
    if edits_sent && !node_ran {
        return no_node();
    }
    match asked.confirm {
        Confirm::DryRun => return Said::default(),
        Confirm::Yes => {}
        Confirm::Ask if !terminal => {
            return refused(
                "the import asks before it writes, and there is no terminal to ask on: run it with --yes to import \
                 without asking, or with --dry-run to see only what it would import"
                    .into(),
            );
        }
        Confirm::Ask if !confirmed(typed, out) => return refused("nothing is imported".into()),
        Confirm::Ask => {}
    }

    // A node may have started or stopped while the import asked, or a restore begun. The import takes no lock of the
    // state folder: a node that starts while it copies reads the pack once it is in place, as no node reads a name in
    // the folder of packs that starts with a dot, which the copy and the import's own lock have.
    let node_runs = match node_runs(asked) {
        Ok(runs) => runs,
        Err(problem) => return refused(format!("{problem}; nothing is imported")),
    };
    if edits_sent && !node_runs {
        return no_node();
    }
    let installed = match in_place {
        true => Ok(at.clone()),
        false => pack::install(&asked.folder, &packs, &checked),
    };
    // One change, which the node takes whole or not at all, and checks with the pack in place.
    if let (Ok(_), true) = (&installed, edits_sent) {
        let change = serde_json::to_value(Change {
            edits: edits.clone(),
            session: None,
            description: Some(format!("the pack '{namespace}' imported")),
        })
        .expect("a change is data");
        // Only a pack this import put in place is taken out again.
        let withdrawn = || match in_place {
            true => "and the pack stays in place, as it was before this import".to_string(),
            false => match pack::withdraw(&packs, &namespace) {
                Ok(()) => "so the pack is taken out again and nothing is imported".to_string(),
                Err(trouble) => format!("and {trouble}: take it out by hand"),
            },
        };
        match command_or_reason(&asked.node, "config.change", &change) {
            // The node that runs on the state folder writes the change into the household's documents.
            Ok(_) => match kept_here(asked, &packs, &edits) {
                Ok(true) => {}
                Ok(false) => {
                    return refused(format!(
                        "the node at {} took {}, and {} does not hold them: it is not the node that runs on {}, \
                         and keeps them in documents of its own, {}; name the node of {} with --node",
                        asked.node,
                        kept(asked),
                        asked.files.display(),
                        asked.state.display(),
                        withdrawn(),
                        asked.state.display()
                    ));
                }
                Err(problem) => {
                    return refused(format!(
                        "the node at {} took {}, and whether {} holds them cannot be seen: {problem}; the pack \
                         stays in place",
                        asked.node,
                        kept(asked),
                        asked.files.display()
                    ));
                }
            },
            // The node answered, and refused the change: it keeps nothing of it.
            Err(problem) if problem.kind.is_some() => {
                return refused(format!(
                    "{}; the node that runs on {} did not take {}, {}",
                    problem.said,
                    asked.state.display(),
                    kept(asked),
                    withdrawn()
                ));
            }
            // No answer came: the node may have taken the change before it was lost.
            Err(problem) => {
                return refused(format!(
                    "{}; whether the node that runs on {} took {} is not known, so the pack stays in place: the \
                     node's log says whether it runs it, and the history of the configuration whether it took them",
                    problem.said,
                    asked.state.display(),
                    kept(asked)
                ));
            }
        }
    }
    match installed {
        Ok(at) => {
            let reads = match node_runs {
                true => "the node that runs reads it within about ten seconds",
                false => "a node reads it when it starts",
            };
            let chosen = match edits_sent {
                false => String::new(),
                true => format!(
                    " The node wrote {} into the household's documents.",
                    kept(asked)
                ),
            };
            let placed = match in_place {
                true => format!("is in place already, at {}.", at.display()),
                false => format!("is imported into {}: {reads}.", at.display()),
            };
            Said {
                out: format!(
                    "The pack {namespace} {} {placed}{chosen}\n",
                    checked.manifest.version
                ),
                ..Said::default()
            }
        }
        Err(problem) => refused(format!("{problem}; nothing is imported")),
    }
}

/// Whether a node runs on the state folder of `asked`: a program holds its lock, and a node answers at `--node`. The
/// lock is let go of at once, and a folder without its lock file, where no node has run yet, is not written. A lock
/// held where no node answers is refused: a restore of a backup may be putting files back, or the node listens where
/// `--node` does not say.
fn node_runs(asked: &Import) -> Result<bool, String> {
    if !asked.state.join(STATE_LOCK).exists() {
        return Ok(false);
    }
    match lock::hold(&asked.state) {
        Ok(_) => Ok(false),
        Err(NotHeld::Taken) => answers(asked).map(|()| true),
        Err(NotHeld::CannotLock(error)) => Err(unlockable(asked, &error)),
        Err(NotHeld::Failed(reason)) => Err(reason),
    }
}

/// Whether a node answers at `--node`, where a program holds the lock of the state folder: one that does not answer
/// may be a restore of a backup.
fn answers(asked: &Import) -> Result<(), String> {
    match query_or_reason(&asked.node, "node.overview", "") {
        Err(problem) if problem.kind.is_none() => Err(format!(
            "a program holds the state folder {}, and {}: a restore of a backup may be putting files back, or the \
             node listens where --node does not say",
            asked.state.display(),
            problem.said
        )),
        _ => Ok(()),
    }
}

/// Whether the household's documents hold every edit of `edits`, as they do once the node that runs on the state
/// folder took them: a node that answers at `--node` and runs on other documents writes them there.
fn kept_here(asked: &Import, packs: &Path, edits: &[Edit]) -> Result<bool, String> {
    let said = |problems: Vec<Diagnostic>| {
        (problems.iter().map(ToString::to_string))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let layers = Layers::read_with_packs(&asked.files, Some(packs)).map_err(said)?;
    let effective = layers.effective().map_err(said)?;
    Ok(edits.iter().all(|edit| match edit {
        Edit::Set { path, value } => {
            let mut at = Some(effective.document());
            let mut found = None;
            for (depth, key) in path.iter().enumerate() {
                let here = at.and_then(|map| map.get(key));
                match depth + 1 == path.len() {
                    true => found = here,
                    false => at = here.and_then(Value::as_object),
                }
            }
            found == Some(value)
        }
        _ => true,
    }))
}

/// Why an import cannot be made where the state folder cannot be locked.
fn unlockable(asked: &Import, error: &std::io::Error) -> String {
    format!(
        "the state folder '{}' cannot be locked here ({error}), so whether a node runs on it cannot be told",
        asked.state.display()
    )
}

/// Asks whether to import, and whether the answer typed is yes: `y` or `yes`, in any case. Anything else, nothing
/// included, is no.
fn confirmed(typed: &mut dyn BufRead, out: &mut dyn Write) -> bool {
    let _ = write!(out, "Import it? [y/N] ");
    let _ = out.flush();
    let mut answer = String::new();
    typed.read_line(&mut answer).is_ok()
        && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// A diagnostic of the pack as a person reads it in the preview: one of the pack as a whole, which names the place it
/// would stand in, is said without it; one of a document names the file it is in, where the pack is now.
fn unplaced(diagnostic: &Diagnostic, at: &Path) -> String {
    let whole = diagnostic.position.is_none()
        && (diagnostic.file.as_ref()).is_none_or(|file| *file == at.display().to_string());
    match whole {
        true => visible(&diagnostic.message).into_owned(),
        false => visible(&diagnostic.to_string()).into_owned(),
    }
}

/// The household's profiles in an effective configuration, each with the screens it lists, or nothing for one that
/// lists none and has every screen.
fn profiles(document: &Map<String, Value>) -> BTreeMap<String, Option<Vec<Value>>> {
    (document
        .get("profiles")
        .and_then(Value::as_object)
        .into_iter())
    .flatten()
    .map(|(key, profile)| {
        let listed = profile.get("screens").and_then(Value::as_array).cloned();
        (key.clone(), listed)
    })
    .collect()
}

/// Whether a profile's list of screens has `screen`, by its key or with the placements it hides.
fn lists(listed: &[Value], screen: &str) -> bool {
    listed.iter().any(|attached| {
        attached.as_str() == Some(screen)
            || attached.get("screen").and_then(Value::as_str) == Some(screen)
    })
}

/// What `--source` and `--attach` ask the node to keep, in words.
fn kept(asked: &Import) -> &'static str {
    match (asked.sources.is_empty(), asked.attach.is_empty()) {
        (false, true) => "the sources chosen",
        (true, false) => "the profiles attached",
        _ => "the sources chosen and the profiles attached",
    }
}

/// Names quoted and listed as a person reads them: 'a', 'b' and 'c'; nothing for none.
fn quoted(names: &[String]) -> Option<String> {
    let names: Vec<String> = (names.iter())
        .map(|name| format!("'{}'", visible(name)))
        .collect();
    match names.split_last() {
        None => None,
        Some((last, [])) => Some(last.clone()),
        Some((last, rest)) => Some(format!("{} and {last}", rest.join(", "))),
    }
}

/// What the import shows of a pack before it writes anything: what the pack is, what it brings, the household's source
/// each plugin it requires would play from (`bound`, by the plugin, where a node would run it) with every folder and
/// item it names there, the capabilities it asks for, and what to look at before importing it.
fn preview(checked: &Checked, bound: Option<&BTreeMap<String, String>>) -> String {
    let manifest = &checked.manifest;
    let mut said = String::new();
    let name = (manifest
        .name
        .get("en")
        .or_else(|| manifest.name.values().next()))
    .cloned();
    let _ = write!(said, "The pack {} {}", manifest.namespace, manifest.version);
    if let Some(name) = name {
        let _ = write!(said, ", {}", visible(&name));
    }
    if !manifest.authors.is_empty() {
        let _ = write!(said, ", by {}", visible(&manifest.authors.join(", ")));
    }
    if let Some(licence) = &manifest.licence {
        let _ = write!(said, ", licence {}", visible(licence));
    }
    let _ = writeln!(said, ": {}.", brings(checked));
    for required in &manifest.plugins {
        let plugin = required.plugin.as_str();
        let versions = match required.versions.to_string().as_str() {
            "*" => String::new(),
            versions => format!(" ({versions})"),
        };
        let names: Vec<String> = (checked.sources.get(plugin).into_iter().flatten())
            .cloned()
            .collect();
        let source = bound.and_then(|bound| bound.get(plugin));
        let _ = match (quoted(&names), source) {
            (None, _) => writeln!(
                said,
                "It requires the plugin '{plugin}'{versions}, and names nothing at its sources."
            ),
            (Some(names), Some(source)) => writeln!(
                said,
                "It requires the plugin '{plugin}'{versions}, and plays from the household's source '{source}' what it \
                 names there: {names}."
            ),
            (Some(names), None) => writeln!(
                said,
                "It requires the plugin '{plugin}'{versions}, and would play from a source of it what it names there: \
                 {names}."
            ),
        };
    }
    if let Some(capabilities) = quoted(&manifest.capabilities) {
        let _ = writeln!(
            said,
            "It asks for the capabilities {capabilities}: a node does not yet say which it has, so they are not \
             compared."
        );
    }
    let review = review(&checked.document);
    if !review.is_empty() {
        said.push_str("Look at these before importing, as they act at times of their own or change the volume:\n");
        for (at, what) in review {
            let _ = writeln!(said, "  {}: {}", visible(&at), what.join(", "));
        }
    }
    if steered(checked) {
        said.push_str(STEERED);
    }
    said
}

/// What of a pack, as it writes it, acts at times of its own or changes the volume (threat model 4.6): every scene,
/// which a key or a rule runs, and the rules of modes and the rule templates that act at a time of day, after a while
/// without a press or when a timer runs out, start a timer, stop playback after a while, or set or limit the volume.
/// Each by the entity it is in: a scene, a rule of a mode, a template, or a placement whose gesture does it.
fn review(document: &Map<String, Value>) -> Vec<(String, Vec<&'static str>)> {
    let mut found: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    if let Some(Value::Object(scenes)) = document.get("scenes") {
        for key in scenes.keys() {
            found
                .entry(format!("scenes.{key}"))
                .or_default()
                .push("a scene, which a key or a rule runs");
        }
    }
    for (section, value) in document {
        walk(value, &mut vec![section.clone()], &mut found);
    }
    found
        .into_iter()
        .filter(|(_, what)| !what.is_empty())
        .collect()
}

/// Looks for what [`review`] says below `value`, at the keys `keys`.
fn walk(value: &Value, keys: &mut Vec<String>, found: &mut BTreeMap<String, Vec<&'static str>>) {
    let mut say = |what: &'static str, keys: &[String]| {
        // The entity: a rule of a mode, or a scene, a template or a placement of a screen.
        let depth = match keys.first().map(String::as_str) {
            Some("modes") if keys.get(2).is_some_and(|key| key == "rules") => 4,
            Some("screens") if keys.get(2).is_some_and(|key| key == "placements") => 4,
            _ => 2,
        };
        let at = keys[..depth.min(keys.len())].join(".");
        let said = found.entry(at).or_default();
        if !said.contains(&what) {
            said.push(what);
        }
    };
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(when)) = map.get("when") {
                for (key, what) in [
                    ("time", "acts at a time of day"),
                    ("inactivity", "acts after a while without a press"),
                    ("timer", "acts when a timer runs out"),
                ] {
                    if when.contains_key(key) {
                        say(what, keys);
                    }
                }
            }
            let after = (map.get("with")).is_some_and(|with| with.get("after").is_some());
            match map
                .get("do")
                .or_else(|| map.get("action"))
                .and_then(Value::as_str)
            {
                Some("volume.set" | "volume.step") => say("changes the volume", keys),
                Some("timer.start") => say("starts a timer", keys),
                Some("playback.stop") if after => say("stops playback after a while", keys),
                _ => {}
            }
            if (map.get("restrict")).is_some_and(|restrict| restrict.get("volume.max").is_some()) {
                say("limits the volume", keys);
            }
            for (key, inner) in map {
                keys.push(key.clone());
                walk(inner, keys, found);
                keys.pop();
            }
        }
        Value::Array(values) => {
            for (number, inner) in values.iter().enumerate() {
                keys.push(number.to_string());
                walk(inner, keys, found);
                keys.pop();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_is_confirmed_by_a_yes_only() {
        for (typed, yes) in [
            ("y\n", true),
            (" Yes \n", true),
            ("Y", true),
            ("\n", false),
            ("", false),
            ("n\n", false),
            ("yes please\n", false),
        ] {
            let mut out = Vec::new();
            assert_eq!(confirmed(&mut typed.as_bytes(), &mut out), yes, "{typed:?}");
            assert_eq!(out, b"Import it? [y/N] ");
        }
    }

    #[test]
    fn what_acts_on_its_own_or_on_the_volume_is_found_where_it_is() {
        let document = serde_json::json!({
            "screens": { "stories": { "placements": {
                "calm": { "gestures": { "press": { "action": "volume.step", "with": { "by": -10 } } } },
                "wolf": { "label": "The wolf" },
            } } },
            "modes": { "quiet": { "rules": {
                "cap": { "then": [{ "restrict": { "volume.max": 30 } }] },
                "idle": { "when": { "inactivity": "20m" }, "then": [{ "do": "timer.start", "with": { "timer": "t" } }] },
                "ring": { "when": { "timer": "t" }, "then": [{ "do": "playback.stop" }] },
                "press": { "when": { "press": "stories/wolf" }, "then": [{ "do": "playback.stop" }] },
            } } },
            "rule-templates": { "wake": { "rule": { "when": { "time": "$at" }, "then": [{ "do": "play" }] } } },
        });
        let Value::Object(document) = document else {
            unreachable!()
        };
        assert_eq!(
            review(&document),
            [
                (
                    "modes.quiet.rules.cap".to_string(),
                    vec!["limits the volume"]
                ),
                (
                    "modes.quiet.rules.idle".into(),
                    vec!["acts after a while without a press", "starts a timer"]
                ),
                (
                    "modes.quiet.rules.ring".into(),
                    vec!["acts when a timer runs out"]
                ),
                ("rule-templates.wake".into(), vec!["acts at a time of day"]),
                (
                    "screens.stories.placements.calm".into(),
                    vec!["changes the volume"]
                ),
            ]
        );
    }
}
