//! Reading a content pack from its folder (F-COL-2): the YAML and the files in front of the core's checks
//! ([`jukelet_core::config::pack`]).
//!
//! A pack's folder has its manifest, `pack.yaml`, at the top, and its configuration documents in and below it: every
//! other file whose name ends in `.yaml` or `.yml`, as a folder of the layer `files` has them. Names that start with a
//! dot are passed over. The pictures and recordings that its documents name are files of the folder too.
//!
//! A pack comes from someone else, so all of it is inside its folder: a link, which could lead out of it, and anything
//! that is neither a file nor a folder, as a named pipe or a device, are refused, wherever they are in the folder, and
//! nothing is read through one. Documents and the pack as a whole have a largest size.

use super::{Diagnostic, Place, data, keys, places, segments, shown};
use crate::pictures::open_below;
use jukelet_core::config::pack::{self, ManifestDocument, Misfit, Written};
use jukelet_core::config::{Document, Problem};
use jukelet_domain::id::Slug;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub use jukelet_core::config::pack::{MANIFEST, Manifest, PERMITTED, PluginRequirement};

/// The most bytes a document of a pack, its manifest included, may have: 1 MiB, many times what the documents of a
/// household take.
pub const DOCUMENT_BYTES: u64 = 1 << 20;

/// The most bytes all the files of a pack may have together, its pictures and recordings included: 256 MiB.
pub const PACK_BYTES: u64 = 256 << 20;

/// A pack that was read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub manifest: Manifest,
    /// What the pack's documents define together, as they write it: with keys without the namespace.
    pub document: Map<String, Value>,
    /// What the pack names at the household's source of each plugin it plays from, by the plugin: the `path` or the
    /// `uri` of each of its items and containers there, folders among them.
    pub sources: BTreeMap<String, BTreeSet<String>>,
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
    let mut diagnostics = Vec::new();
    let mut found = Vec::new();
    let mut bytes = 0;
    files_below(
        folder,
        Path::new(""),
        &mut found,
        &mut bytes,
        &mut diagnostics,
    );
    if bytes > PACK_BYTES {
        let message = format!(
            "the pack's files have {bytes} bytes together, more than the {PACK_BYTES} a pack may have"
        );
        diagnostics.push(about(folder, message));
    }
    // Whether a document was missed, whose entities the rest would miss too.
    let mut unread = !diagnostics.is_empty();
    let manifest_found = found.iter().any(|path| path == Path::new(MANIFEST));
    found.retain(|path| path != Path::new(MANIFEST));
    // File names carry no meaning; the order only keeps diagnostics the same from run to run.
    found.sort();
    if found.is_empty() {
        let message = format!(
            "the pack has no configuration document (*.yaml, *.yml) besides its manifest, {MANIFEST}"
        );
        diagnostics.push(about(folder, message));
    }

    let read = |inside: &Path| -> Result<File, Diagnostic> {
        let path = folder.join(inside);
        let text = read_document(folder, inside).map_err(|message| about(&path, message))?;
        Ok(File {
            name: path.display().to_string(),
            text,
            places: None,
        })
    };
    // A manifest that is there but was refused, as a link, has its diagnostic already.
    let mut manifest_file = match manifest_found {
        false if std::fs::symlink_metadata(folder.join(MANIFEST)).is_err() => {
            let message = format!("the pack has no manifest: {MANIFEST} at the top of its folder");
            diagnostics.push(about(folder, message));
            None
        }
        false => None,
        true => match read(Path::new(MANIFEST)) {
            Ok(file) => Some(file),
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                None
            }
        },
    };
    let mut files = Vec::new();
    for inside in &found {
        match read(inside) {
            Ok(file) => files.push(file),
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                unread = true;
            }
        }
    }

    // The manifest, which says what the pack is.
    let manifest = manifest_file.as_mut().and_then(|file| {
        manifest_of(file)
            .map_err(|problems| diagnostics.extend(problems))
            .ok()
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
    // place, and a rule of each template with its holes filled, read into the model and validated.
    let as_written = gathered.document.clone();
    let plugins: Vec<Slug> = (manifest.iter())
        .flat_map(|manifest| &manifest.plugins)
        .map(|required| required.plugin.clone())
        .collect();
    let problems = pack::defined(
        std::mem::take(&mut gathered.document),
        &plugins,
        |document| {
            serde_path_to_error::deserialize::<_, Document>(document).map_err(|error| Misfit {
                keys: segments(error.path()),
                message: error.inner().to_string(),
            })
        },
    );
    for Problem { path, message } in problems {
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
            sources: pack::named(&as_written),
            document: as_written,
        }),
        _ => Err(diagnostics),
    }
}

/// The manifest written in `file`, or what is wrong with it.
fn manifest_of(file: &mut File) -> Result<Manifest, Vec<Diagnostic>> {
    let content = file.data().map_err(|diagnostic| vec![diagnostic])?;
    let written = serde_path_to_error::deserialize::<_, ManifestDocument>(Value::Object(content))
        .map_err(|error| {
        let path = keys(error.path());
        vec![file.diagnostic(path, error.inner().to_string())]
    })?;
    pack::manifest(&written).map_err(|problems| {
        (problems.into_iter())
            .map(|problem| file.diagnostic(problem.path, problem.message))
            .collect()
    })
}

/// The files of the pack in `folder` that are read, by their paths inside it: its manifest, if it is there, and its
/// documents, in an order that is the same from run to run. A folder in which [`check`] finds a file that does not
/// belong to a pack, as a link, is an error, with each such file.
pub(super) fn files(folder: &Path) -> Result<Vec<PathBuf>, Vec<Diagnostic>> {
    let (mut found, mut bytes, mut diagnostics) = (Vec::new(), 0, Vec::new());
    files_below(
        folder,
        Path::new(""),
        &mut found,
        &mut bytes,
        &mut diagnostics,
    );
    if bytes > PACK_BYTES {
        let message = format!(
            "the pack's files have {bytes} bytes together, more than the {PACK_BYTES} a pack may have"
        );
        diagnostics.push(about(folder, message));
    }
    found.sort();
    match diagnostics.is_empty() {
        true => Ok(found),
        false => Err(diagnostics),
    }
}

/// The text of a file of the pack in `folder`, by its path inside it, read as [`check`] reads it.
pub(super) fn text(folder: &Path, inside: &Path) -> Result<String, Diagnostic> {
    read_document(folder, inside).map_err(|message| about(&folder.join(inside), message))
}

/// The manifest of a pack, written in the file `name` as `text`, or what is wrong with it.
pub(super) fn manifest(name: &str, text: &str) -> Result<Manifest, Vec<Diagnostic>> {
    manifest_of(&mut File {
        name: name.into(),
        text: text.into(),
        places: None,
    })
}

/// Finds the files below `inside`, a folder of the pack at `folder` given by its path inside it, without following a
/// link: the documents, by their paths inside the folder, and the bytes of every file. A link, a file that is neither a
/// file nor a folder, a document larger than [`DOCUMENT_BYTES`] and a folder that cannot be read are diagnostics.
fn files_below(
    folder: &Path,
    inside: &Path,
    documents: &mut Vec<PathBuf>,
    bytes: &mut u64,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let at = folder.join(inside);
    let unreadable = |error| about(&at, format!("the folder cannot be read: {error}"));
    let entries =
        (std::fs::read_dir(&at)).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
    let mut entries = match entries {
        Ok(entries) => entries,
        Err(error) => return diagnostics.push(unreadable(error)),
    };
    // By name, so that what is said comes in the same order on every system.
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = inside.join(entry.file_name());
        let shown = folder.join(&path);
        // What the entry is itself: a link is not followed.
        let (kind, length, names) = match entry.metadata() {
            Ok(metadata) => (metadata.file_type(), metadata.len(), names(&metadata)),
            Err(error) => {
                diagnostics.push(about(&shown, format!("the file cannot be read: {error}")));
                continue;
            }
        };
        if kind.is_symlink() {
            let message =
                "a link, which a pack does not have: everything of a pack is in its folder".into();
            diagnostics.push(about(&shown, message));
        } else if kind.is_dir() {
            files_below(folder, &path, documents, bytes, diagnostics);
        } else if !kind.is_file() {
            let message = "neither a file nor a folder, which is all a pack has".into();
            diagnostics.push(about(&shown, message));
        } else if names > 1 {
            diagnostics.push(about(&shown, ANOTHER_NAME.into()));
        } else {
            *bytes = bytes.saturating_add(length);
            let document = (path.extension())
                .is_some_and(|extension| extension == "yaml" || extension == "yml");
            if document && length > DOCUMENT_BYTES {
                let message = format!(
                    "the document has {length} bytes, more than the {DOCUMENT_BYTES} a document of a pack may have"
                );
                diagnostics.push(about(&shown, message));
            } else if document {
                documents.push(path);
            }
        }
    }
}

/// Why a file with more than one name is refused: a hard link, whose other name may be outside the pack.
const ANOTHER_NAME: &str = "a file with another name too (a hard link), which may be outside the pack: everything of a pack is in its folder";

/// How many names the file of `metadata` has in its file system. Where the system does not say, as Windows does
/// not to the standard library, it is taken as one.
fn names(metadata: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::nlink(metadata)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        1
    }
}

/// The text of the document at `inside` in the pack's folder, opened without following a link or waiting on a pipe,
/// and read up to [`DOCUMENT_BYTES`]; or what is wrong.
fn read_document(folder: &Path, inside: &Path) -> Result<String, String> {
    let opened = open_below(folder, inside)?;
    let metadata =
        (opened.metadata()).map_err(|error| format!("the file cannot be read: {error}"))?;
    if !metadata.is_file() {
        return Err("it is not a file".into());
    }
    if names(&metadata) > 1 {
        return Err(ANOTHER_NAME.into());
    }
    // The file may grow while it is read; no more than the limit is taken.
    let mut bytes = Vec::new();
    (opened.take(DOCUMENT_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("the file cannot be read: {error}"))?;
    if bytes.len() as u64 > DOCUMENT_BYTES {
        return Err(format!(
            "the document has more than the {DOCUMENT_BYTES} bytes a document of a pack may have"
        ));
    }
    String::from_utf8(bytes).map_err(|_| "the file is not text in UTF-8".into())
}
