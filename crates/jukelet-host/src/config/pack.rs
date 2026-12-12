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
#[cfg(feature = "native")]
use crate::storage::lock::{self, Held, NotHeld};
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

/// The most files and folders a pack may have, its documents, pictures and recordings and the folders they are in
/// together: many times the tiles of a household's screens, each with a picture. A folder counts, so that a pack of
/// empty folders is bounded too.
pub const PACK_FILES: usize = 4096;

/// How the folder that an import copies a pack into, in the folder of packs, begins, before the namespace of the pack:
/// with a dot, so that no node reads it as a pack ([`super::Layers::read_with_packs`]).
pub const IMPORTING: &str = ".import-";

/// The file in the folder of packs that an import locks while it puts a pack in or takes one out, so that two imports
/// do not write one folder at once; its name begins with a dot, so that no node reads it.
pub const IMPORT_LOCK: &str = ".import.lock";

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
    let mut size = Size::default();
    files_below(
        folder,
        Path::new(""),
        &mut found,
        &mut size,
        &mut diagnostics,
    );
    size.said(folder, &mut diagnostics);
    // A pack with more files and folders than it may have is not walked whole: what else it lacks would mislead.
    if size.files > PACK_FILES {
        return Err(diagnostics);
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
    let (mut found, mut size, mut diagnostics) = (Vec::new(), Size::default(), Vec::new());
    files_below(
        folder,
        Path::new(""),
        &mut found,
        &mut size,
        &mut diagnostics,
    );
    size.said(folder, &mut diagnostics);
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

/// How much a pack has: its files and folders, and the bytes of its files.
#[derive(Debug, Default)]
struct Size {
    files: usize,
    bytes: u64,
}

impl Size {
    /// Says, of the pack in `folder`, where it has more than a pack may.
    fn said(&self, folder: &Path, diagnostics: &mut Vec<Diagnostic>) {
        let Size { files, bytes } = *self;
        if files > PACK_FILES {
            let message = format!(
                "the pack has more than the {PACK_FILES} files and folders a pack may have"
            );
            diagnostics.push(about(folder, message));
        }
        if bytes > PACK_BYTES {
            let message = format!(
                "the pack's files have {bytes} bytes together, more than the {PACK_BYTES} a pack may have"
            );
            diagnostics.push(about(folder, message));
        }
    }
}

/// Finds the files below `inside`, a folder of the pack at `folder` given by its path inside it, without following a
/// link: the documents, by their paths inside the folder, and how many files there are with how many bytes. A link, a
/// file that is neither a file nor a folder, a document larger than [`DOCUMENT_BYTES`] and a folder that cannot be
/// read are diagnostics.
fn files_below(
    folder: &Path,
    inside: &Path,
    documents: &mut Vec<PathBuf>,
    size: &mut Size,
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
        // A pack with more than it may have is not looked at further: it is refused whatever else it has.
        if size.files > PACK_FILES {
            return;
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
            size.files += 1;
            files_below(folder, &path, documents, size, diagnostics);
        } else if !kind.is_file() {
            let message = "neither a file nor a folder, which is all a pack has".into();
            diagnostics.push(about(&shown, message));
        } else if names > 1 {
            diagnostics.push(about(&shown, ANOTHER_NAME.into()));
        } else {
            size.files += 1;
            size.bytes = size.bytes.saturating_add(length);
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

/// Copies the pack in `folder`, which was read and checked as `checked`, into the folder of packs `packs`, in its
/// namespace, and returns where it stands there. The copy is written into a folder of its own whose name starts with
/// [`IMPORTING`], which no node reads as a pack, made durable, and then given the pack's name in one step: a node sees
/// the pack whole or not at all, and an import that stops on the way leaves only that folder, which the next import, of
/// any pack, takes away. A pack that is there already is not replaced. The import holds [`IMPORT_LOCK`] meanwhile, and
/// one that finds it held by another import is refused. Should the folder of packs not be made durable once the pack
/// has its name, the pack is taken out again ([`withdraw`]), so that an import that fails leaves no pack behind.
///
/// Only what a node reads of a pack is copied: every file and folder whose name does not start with a dot. A pack comes
/// from someone else, and it may change while it is copied, so each file is looked at again as it is copied: a link, a
/// file with another name too, anything that is neither a file nor a folder, more than [`PACK_FILES`] files and folders
/// and more than [`PACK_BYTES`] bytes together end the copy, and nothing is put in place. So does a copy that is not
/// the pack as it was checked: what was shown of it is what is imported.
#[cfg(feature = "native")]
pub fn install(folder: &Path, packs: &Path, checked: &Checked) -> Result<PathBuf, String> {
    let namespace = &checked.manifest.namespace;
    let at = packs.join(namespace.as_str());
    let failed = |what: &str, path: &Path, error: std::io::Error| {
        format!("{what} {}: {error}", path.display())
    };
    std::fs::create_dir_all(packs)
        .map_err(|error| failed("the folder of packs cannot be made:", packs, error))?;
    let _held = importing(packs)?;
    if std::fs::symlink_metadata(&at).is_ok() {
        return Err(format!(
            "{} is there already: an import does not replace a pack",
            at.display()
        ));
    }
    // What an import left that was stopped on the way, of any pack: no other import runs while this one holds the lock.
    let entries = std::fs::read_dir(packs)
        .and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        .map_err(|error| failed("the folder of packs cannot be read:", packs, error))?;
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with(IMPORTING) {
            take_away(&entry.path()).map_err(|error| {
                failed(
                    "what an earlier import left cannot be taken away:",
                    &entry.path(),
                    error,
                )
            })?;
        }
    }
    let copy = packs.join(format!("{IMPORTING}{namespace}"));
    std::fs::create_dir(&copy)
        .map_err(|error| failed("the copy cannot be made in", &copy, error))?;
    let copied = copy_below(folder, Path::new(""), &copy, &mut Size::default())
        .and_then(|()| match check(&copy) {
            Ok(copied) if copied == *checked => Ok(()),
            _ => Err(format!(
                "{}: the pack changed while it was copied; import it again to see what it is now",
                folder.display()
            )),
        })
        .and_then(|()| {
            sync(&copy).map_err(|error| failed("the copy cannot be kept in", &copy, error))
        })
        .and_then(|()| {
            std::fs::rename(&copy, &at)
                .map_err(|error| failed("the copy cannot be put in place at", &at, error))
        });
    if let Err(problem) = copied {
        let _ = take_away(&copy);
        return Err(problem);
    }
    match sync(packs) {
        Ok(()) => Ok(at),
        Err(error) => {
            let problem = failed("the pack cannot be kept in", packs, error);
            match take_out(packs, namespace) {
                Ok(()) => Err(format!("{problem}, so it is taken out again")),
                Err(trouble) => Err(format!("{problem}, and {trouble}: take it out by hand")),
            }
        }
    }
}

/// Holds [`IMPORT_LOCK`] of the folder of packs `packs`, or says why it cannot.
#[cfg(feature = "native")]
fn importing(packs: &Path) -> Result<Held, String> {
    lock::hold_file(&packs.join(IMPORT_LOCK)).map_err(|refused| match refused {
        NotHeld::Taken => format!(
            "another import puts a pack into {} or takes one out now: import again once it has ended",
            packs.display()
        ),
        NotHeld::CannotLock(error) => format!(
            "the folder of packs {} cannot be locked here ({error}), so another import could write it at once",
            packs.display()
        ),
        NotHeld::Failed(reason) => reason,
    })
}

/// Whether the pack in `other` is the pack in `folder` as a node reads it: the same folders and files, apart from those
/// whose names start with a dot, with the same bytes, and in neither a link, anything that is neither a file nor a
/// folder, or more than [`PACK_FILES`] files and folders. A pack that an import put in place is so, until someone
/// changes one of the two.
///
/// # Errors
///
/// A folder or a file of either that cannot be read.
#[cfg(feature = "native")]
pub fn same(folder: &Path, other: &Path) -> std::io::Result<bool> {
    let (mut mine, mut theirs) = (BTreeMap::new(), BTreeMap::new());
    if !listed(folder, Path::new(""), &mut mine)?
        || !listed(other, Path::new(""), &mut theirs)?
        || mine != theirs
    {
        return Ok(false);
    }
    for path in (mine.iter()).filter_map(|(path, file)| file.then_some(path)) {
        if !same_bytes(&folder.join(path), &other.join(path))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Adds to `found` the folders (`false`) and files (`true`) below `inside`, a folder of the pack in `folder`, by their
/// paths inside it, apart from those whose names start with a dot; whether there is no link, nothing that is neither
/// a file nor a folder, and no more than [`PACK_FILES`] of them.
#[cfg(feature = "native")]
fn listed(
    folder: &Path,
    inside: &Path,
    found: &mut BTreeMap<PathBuf, bool>,
) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(folder.join(inside))? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = inside.join(entry.file_name());
        if found.len() >= PACK_FILES || !(kind.is_dir() || kind.is_file()) {
            return Ok(false);
        }
        found.insert(path.clone(), kind.is_file());
        if kind.is_dir() && !listed(folder, &path, found)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether two files have the same bytes, read a piece at a time.
#[cfg(feature = "native")]
fn same_bytes(one: &Path, other: &Path) -> std::io::Result<bool> {
    const PIECE: u64 = 1 << 16;
    let (mut one, mut other) = (std::fs::File::open(one)?, std::fs::File::open(other)?);
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let (mut mine, mut theirs) = (Vec::new(), Vec::new());
    loop {
        mine.clear();
        theirs.clear();
        (&mut one).take(PIECE).read_to_end(&mut mine)?;
        (&mut other).take(PIECE).read_to_end(&mut theirs)?;
        if mine != theirs {
            return Ok(false);
        }
        if mine.is_empty() {
            return Ok(true);
        }
    }
}

/// Takes the pack of `namespace` out of the folder of packs `packs` again, as an import that cannot be finished does:
/// it is first given the name of the folder an import copies into, which no node reads, in one step, and then taken
/// away, so that a node sees it go whole. It holds [`IMPORT_LOCK`] meanwhile, as [`install`] does.
#[cfg(feature = "native")]
pub fn withdraw(packs: &Path, namespace: &Slug) -> Result<(), String> {
    let _held = importing(packs)?;
    take_out(packs, namespace)
}

/// What [`withdraw`] does, by one that holds [`IMPORT_LOCK`] already.
#[cfg(feature = "native")]
fn take_out(packs: &Path, namespace: &Slug) -> Result<(), String> {
    let at = packs.join(namespace.as_str());
    let aside = packs.join(format!("{IMPORTING}{namespace}"));
    let failed =
        |error: std::io::Error| format!("{} cannot be taken out again: {error}", at.display());
    take_away(&aside).map_err(failed)?;
    std::fs::rename(&at, &aside).map_err(failed)?;
    take_away(&aside).map_err(failed)
}

/// Takes away what stands at `path`, a folder with all in it or anything else, without following a link; nothing
/// there is no error.
#[cfg(feature = "native")]
fn take_away(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    }
}

/// Makes durable what the folder `folder` names, where the system does that by syncing the folder.
#[cfg(feature = "native")]
fn sync(folder: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(folder)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Copies the files and folders below `inside`, a folder of the pack at `folder` given by its path inside it, to the
/// same paths below `to`, as [`install`] says, with `size` what was copied before.
/// Why the copy of the pack in `folder` ends where it has more files and folders than a pack may have.
#[cfg(feature = "native")]
fn too_many(folder: &Path) -> String {
    format!(
        "{}: the pack has more than the {PACK_FILES} files and folders a pack may have",
        folder.display()
    )
}

#[cfg(feature = "native")]
fn copy_below(folder: &Path, inside: &Path, to: &Path, size: &mut Size) -> Result<(), String> {
    let at = folder.join(inside);
    let unreadable = |error| format!("{}: the folder cannot be read: {error}", at.display());
    let mut entries = (std::fs::read_dir(&at))
        .and_then(|entries| entries.collect::<Result<Vec<_>, _>>())
        .map_err(unreadable)?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = inside.join(entry.file_name());
        let shown = folder.join(&path).display().to_string();
        let target = to.join(&path);
        // What the entry is itself: a link is not followed.
        let kind = (entry.file_type())
            .map_err(|error| format!("{shown}: the file cannot be read: {error}"))?;
        if kind.is_symlink() {
            return Err(format!(
                "{shown}: a link, which a pack does not have: everything of a pack is in its folder"
            ));
        } else if kind.is_dir() {
            size.files += 1;
            if size.files > PACK_FILES {
                return Err(too_many(folder));
            }
            std::fs::create_dir(&target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
            copy_below(folder, &path, to, size)?;
            sync(&target).map_err(|error| format!("{}: {error}", target.display()))?;
        } else if !kind.is_file() {
            return Err(format!(
                "{shown}: neither a file nor a folder, which is all a pack has"
            ));
        } else {
            let opened =
                open_below(folder, &path).map_err(|problem| format!("{shown}: {problem}"))?;
            let metadata = (opened.metadata())
                .map_err(|error| format!("{shown}: the file cannot be read: {error}"))?;
            if !metadata.is_file() {
                return Err(format!("{shown}: it is not a file"));
            }
            if names(&metadata) > 1 {
                return Err(format!("{shown}: {ANOTHER_NAME}"));
            }
            size.files += 1;
            if size.files > PACK_FILES {
                return Err(too_many(folder));
            }
            // The file may grow while it is copied; no more than what the pack may still have is taken.
            let left = PACK_BYTES - size.bytes;
            let mut written = std::fs::File::create_new(&target)
                .map_err(|error| format!("{}: {error}", target.display()))?;
            let copied = std::io::copy(&mut opened.take(left + 1), &mut written)
                .map_err(|error| format!("{shown}: the file cannot be copied: {error}"))?;
            if copied > left {
                return Err(format!(
                    "{}: the pack's files have more than the {PACK_BYTES} bytes a pack may have",
                    folder.display()
                ));
            }
            size.bytes += copied;
            written
                .sync_all()
                .map_err(|error| format!("{}: {error}", target.display()))?;
        }
    }
    Ok(())
}
