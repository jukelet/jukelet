//! Reading a content pack from its folder (F-COL-2): the YAML and the files in front of the core's checks
//! ([`jukelet_core::config::pack`]).
//!
//! A pack's folder has its manifest, `pack.yaml`, at the top, and its configuration documents in and below it: every
//! other file whose name ends in `.yaml` or `.yml`, as a folder of the layer `files` has them. Names that start with a
//! dot are passed over. The pictures and recordings that its documents name are files of the folder too.

use super::{Diagnostic, Place, data, documents_below, keys, places, shown};
use jukelet_core::config::Document;
use jukelet_core::config::pack::{self, ManifestDocument, Written};
use jukelet_core::config::templates;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

pub use jukelet_core::config::pack::{MANIFEST, Manifest, PERMITTED, PluginRequirement};

/// A pack that was read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub manifest: Manifest,
    /// What the pack's documents define together, as they write it: with keys without the namespace.
    pub document: Map<String, Value>,
}

/// A file of a pack, and where its values are, once a problem is shown in it.
struct File {
    /// Its path, as diagnostics name it.
    name: String,
    text: String,
    places: Option<BTreeMap<String, Place>>,
}

impl File {
    /// A diagnostic for a problem at a path of the file.
    fn diagnostic(&mut self, path: String, message: String) -> Diagnostic {
        let places = (self.places).get_or_insert_with(|| places(&self.text));
        Diagnostic {
            layer: None,
            file: Some(self.name.clone()),
            position: shown(places, &path, &message),
            path: (!path.is_empty()).then_some(path),
            message,
        }
    }

    /// The file as data, or a diagnostic at the first place where it is not valid YAML.
    fn data(&self) -> Result<Map<String, Value>, Diagnostic> {
        data(&self.text).map_err(|(position, message)| Diagnostic {
            layer: None,
            file: Some(self.name.clone()),
            position,
            path: None,
            message,
        })
    }
}

/// A diagnostic for a file or a folder as a whole.
fn about(path: &Path, message: String) -> Diagnostic {
    Diagnostic {
        layer: None,
        file: Some(path.display().to_string()),
        position: None,
        path: None,
        message,
    }
}

/// Reads the pack in a folder and checks it as a whole: its manifest, and what its documents define as a
/// configuration of its own, of which a pack may have only some sections and in which it refers only to itself
/// ([`jukelet_core::config::pack`]). Everything that is wrong is said at once, with the file and the place, except that
/// a value of a document that does not have the shape of the schema (an unknown key, a wrong type) is said alone of
/// its kind, as with a household's configuration. Nothing is imported.
///
/// Diagnostics carry no layer: a pack that is checked is no layer of a configuration.
pub fn check(folder: &Path) -> Result<Checked, Vec<Diagnostic>> {
    if !folder.is_dir() {
        let message = format!("a pack is a folder with its manifest, {MANIFEST}, at the top");
        return Err(vec![about(folder, message)]);
    }
    let unreadable =
        |path: &Path, error| about(path, format!("the folder cannot be read: {error}"));
    let mut found = Vec::new();
    let mut refused = Vec::new();
    documents_below(folder, &mut found, &mut refused)
        .map_err(|(path, error)| vec![unreadable(&path, error)])?;
    // A pack is its author's, and all of it is read: a folder of it that cannot be read is not passed over.
    let mut diagnostics: Vec<Diagnostic> = (refused.into_iter())
        .map(|(path, error)| unreadable(&path, error))
        .collect();
    // Whether a document was missed, whose entities the rest would miss too.
    let mut unread = !diagnostics.is_empty();
    let at_manifest = folder.join(MANIFEST);
    found.retain(|path| *path != at_manifest);
    // File names carry no meaning; the order only keeps diagnostics the same from run to run.
    found.sort();
    if found.is_empty() {
        let message = format!(
            "the pack has no configuration document (*.yaml, *.yml) besides its manifest, {MANIFEST}"
        );
        diagnostics.push(about(folder, message));
    }

    let read = |path: &Path| -> Result<File, Diagnostic> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| about(path, format!("the file cannot be read: {error}")))?;
        Ok(File {
            name: path.display().to_string(),
            text,
            places: None,
        })
    };
    let mut manifest_file = match std::fs::exists(&at_manifest) {
        Ok(false) => {
            let message = format!("the pack has no manifest: {MANIFEST} at the top of its folder");
            diagnostics.push(about(folder, message));
            None
        }
        _ => match read(&at_manifest) {
            Ok(file) => Some(file),
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                None
            }
        },
    };
    let mut files = Vec::new();
    for path in &found {
        match read(path) {
            Ok(file) => files.push(file),
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                unread = true;
            }
        }
    }

    // The manifest, which says what the pack is.
    let manifest = manifest_file.as_mut().and_then(|file| {
        let content = file
            .data()
            .map_err(|diagnostic| diagnostics.push(diagnostic))
            .ok()?;
        let written =
            serde_path_to_error::deserialize::<_, ManifestDocument>(Value::Object(content));
        let written = match written {
            Ok(written) => written,
            Err(error) => {
                let path = keys(error.path());
                diagnostics.push(file.diagnostic(path, error.inner().to_string()));
                return None;
            }
        };
        match pack::manifest(&written) {
            Ok(manifest) => Some(manifest),
            Err(problems) => {
                for problem in problems {
                    diagnostics.push(file.diagnostic(problem.path, problem.message));
                }
                None
            }
        }
    });

    // The documents, read as one layer. Where one could not be read or is not valid YAML, that is said, and nothing
    // further is looked at: what it defines would be missed by the rest.
    let mut contents = Vec::new();
    for (number, file) in files.iter().enumerate() {
        match file.data() {
            Ok(content) => contents.push((number, content)),
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                unread = true;
            }
        }
    }
    if unread {
        return Err(diagnostics);
    }
    let written: Vec<Written<'_>> = (contents.iter())
        .map(|(number, content)| Written {
            name: &files[*number].name,
            content,
        })
        .collect();
    let mut gathered = pack::gather(&written);
    for problem in std::mem::take(&mut gathered.problems) {
        let file = &mut files[contents[problem.document].0];
        diagnostics.push(file.diagnostic(problem.path, problem.message));
    }

    // What the documents define, as a configuration is checked: with the rules that the pack's templates make in
    // place, read into the model and validated.
    let as_written = gathered.document.clone();
    let expanded = templates::expand(&mut gathered.document);
    let mut problems: Vec<(String, String)> = (expanded.problems.into_iter())
        .map(|problem| (problem.path, problem.message))
        .collect();
    let document = Value::Object(std::mem::take(&mut gathered.document));
    match serde_path_to_error::deserialize::<_, Document>(document) {
        Ok(document) => problems.extend(
            (pack::validate(&document).into_iter()).map(|problem| (problem.path, problem.message)),
        ),
        Err(error) => problems.push((keys(error.path()), error.inner().to_string())),
    }
    for (path, message) in problems {
        let diagnostic = match gathered.document_of(&path) {
            Some(number) => files[contents[number].0].diagnostic(path, message),
            None => Diagnostic {
                layer: None,
                file: None,
                position: None,
                path: Some(path),
                message,
            },
        };
        diagnostics.push(diagnostic);
    }

    if let (Some(manifest), Some(file)) = (&manifest, manifest_file.as_mut()) {
        for problem in pack::provided(manifest, &gathered) {
            diagnostics.push(file.diagnostic(problem.path, problem.message));
        }
    }

    match manifest {
        Some(manifest) if diagnostics.is_empty() => Ok(Checked {
            manifest,
            document: as_written,
        }),
        _ => Err(diagnostics),
    }
}
