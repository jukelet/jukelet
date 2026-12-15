//! Reading configuration documents from YAML files and merging their layers (ADR 0005, ADR 0044).
//!
//! The model, its validation and the merge of layers are the core's ([`jukelet_core::config`]); this module is
//! the YAML and the files in front of them. A configuration is the documents of its [`Layers`]; what runs is
//! their merge. A configuration that cannot be read or does not validate is reported with the document, the
//! place and the reason (S-25), and nothing of it is applied.

pub mod commands;
#[cfg(feature = "native")]
pub mod document;
#[cfg(feature = "native")]
pub mod editor;
#[cfg(feature = "native")]
pub mod journal;
pub mod pack;
pub mod schema;
pub mod watch;
pub mod withheld;

pub use jukelet_core::config::Config;
pub use jukelet_core::config::SourceInstance;
pub use jukelet_core::config::layers::{Effect, Layer, Override};

use jukelet_core::config::layers::{Merged, Sheet, merge, overrides};
use jukelet_core::config::pack::{
    Misfit, Namespacing, Written as PackDocument, bind, defined, gather, named,
};
use jukelet_core::config::templates::{self, Expanded};
use jukelet_core::config::{Document, Problem, SCHEMA, validate};
use jukelet_domain::id::Slug;
use serde_json::{Map, Value};
use serde_path_to_error::Segment;
use serde_saphyr::granit_parser::{Event, Marker, Parser};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// One thing wrong with a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The layer of the document the problem is in.
    pub layer: Option<Layer>,
    /// The document the problem is in: a file's path. Nothing for what no document says, where several could:
    /// a configuration without a station.
    pub file: Option<String>,
    /// The line and column, counted from 1, where the reader knows them. A column counts characters (Unicode
    /// scalar values), as the YAML reader does; an editor that counts otherwise shows another number after an
    /// emoji on the same line.
    pub position: Option<(u64, u64)>,
    /// The keys that lead to the value, where the problem is in what the configuration says and not in how a
    /// document is written: `stations.demo.output`.
    pub path: Option<String>,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}")?;
            if let Some((line, column)) = self.position {
                write!(f, ":{line}:{column}")?;
            }
            write!(f, ": ")?;
        }
        if let Some(path) = &self.path {
            write!(f, "{path}: ")?;
        }
        write!(f, "{}", self.message)
    }
}

/// A pack that a node leaves out of the configuration it runs, whole, because it fails its checks, with what is wrong
/// with it; or what stands in the folder of packs and is no pack, which it passes over. `jukelet config check` reports
/// the same as problems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The pack's folder, or what stands in the folder of packs where a pack's folder would, or that folder itself.
    pub path: PathBuf,
    /// Whether it is a pack's folder.
    pub pack: bool,
    pub problems: Vec<Diagnostic>,
    /// What the household's documents say of the pack's own entities, which is left out with the pack, the documents
    /// as they are: a change made for them in the panel, applied again once the pack passes its checks.
    pub overrides: Vec<Diagnostic>,
}

impl LeftOut {
    /// The namespace of the pack: the name of its folder. Nothing for what is no pack.
    #[must_use]
    pub fn namespace(&self) -> Option<String> {
        let name = self.path.file_name()?;
        self.pack.then(|| name.to_string_lossy().into_owned())
    }

    /// What a node says of it in its log, line by line.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let first = match self.pack {
            true => format!(
                "{} is left out of the configuration, as it fails the checks of a pack:",
                self.path.display()
            ),
            false => format!("No pack is read from {}:", self.path.display()),
        };
        let problems = (self.problems.iter())
            .chain(&self.overrides)
            .map(|problem| format!("  {problem}"));
        // A pack's names and the names of its files are someone else's text.
        (std::iter::once(first).chain(problems))
            .map(|line| visible(&line).into_owned())
            .collect()
    }

    /// What is wrong with it, and what is left out with it, as problems of the configuration.
    #[must_use]
    pub fn said(&self) -> Vec<Diagnostic> {
        (self.problems.iter())
            .chain(&self.overrides)
            .cloned()
            .collect()
    }

    /// A pack's folder left out for what is wrong with it.
    fn pack(path: PathBuf, problems: Vec<Diagnostic>) -> Self {
        LeftOut {
            path,
            pack: true,
            problems,
            overrides: Vec::new(),
        }
    }

    /// What is no pack, passed over for one reason.
    fn because(path: &Path, message: String) -> Self {
        LeftOut {
            path: path.into(),
            pack: false,
            problems: vec![Diagnostic {
                layer: Some(Layer::Packs),
                file: Some(path.display().to_string()),
                position: None,
                path: None,
                message,
            }],
            overrides: Vec::new(),
        }
    }
}

/// The configuration a node runs: valid, without the packs that fail their checks.
#[derive(Debug, Clone)]
pub struct Running {
    pub config: Config,
    /// The packs left out of it, by their paths.
    pub left_out: Vec<LeftOut>,
    /// What a node says of the packs it runs, line by line, with nothing being wrong: the household's source that each
    /// plays from, and what it names there; and what `packs` says of a pack or a plugin that nothing reads it for.
    pub notes: Vec<String>,
    /// The household's source that each pack it runs plays from, by the pack's namespace and then by the plugin.
    pub sources: BTreeMap<String, BTreeMap<String, String>>,
}

/// The layer `defaults`: what the release brings.
const DEFAULTS: &str = include_str!("config/defaults.yaml");

/// A document of a layer, as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    layer: Layer,
    /// What the document is called in diagnostics: a file's path.
    name: String,
    text: String,
    /// The namespace of the pack whose document it is, which the layer puts its keys in.
    namespace: Option<Slug>,
}

impl Written {
    /// Where a path of the effective configuration is in the document as it is written: a pack writes its keys
    /// without its namespace.
    fn as_written<'a>(&self, path: &'a str) -> std::borrow::Cow<'a, str> {
        match &self.namespace {
            Some(namespace) => path.replace(&format!("{namespace}/"), "").into(),
            None => path.into(),
        }
    }

    fn at(&self, position: Option<(u64, u64)>) -> Origin {
        Origin {
            layer: self.layer,
            file: self.name.clone(),
            position,
        }
    }

    fn diagnostic(&self, position: Option<(u64, u64)>, message: String) -> Diagnostic {
        Diagnostic {
            layer: Some(self.layer),
            file: Some(self.name.clone()),
            position,
            path: None,
            message,
        }
    }

    /// The document as data. A document that is not valid YAML gives one diagnostic, at the first such place.
    fn content(&self) -> Result<Map<String, Value>, Diagnostic> {
        data(&self.text).map_err(|(position, message)| self.diagnostic(position, message))
    }
}

/// The documents as data, in their order, and the packs left out of them.
type Contents = (Vec<Map<String, Value>>, Packs);

/// What reading the packs comes to besides their documents: the packs a node leaves out, and its notes on the rest
/// ([`Running::notes`]).
#[derive(Debug, Clone, Default)]
struct Packs {
    left_out: Vec<LeftOut>,
    notes: Vec<String>,
    sources: BTreeMap<String, BTreeMap<String, String>>,
}

/// Where a document cannot be read, if the reader says so, and why.
type Unreadable = (Option<(u64, u64)>, String);

/// A document as data, or where and why it cannot be read: at the first place that is not valid YAML, or nowhere for a
/// document that is not a map.
///
/// The layers are merged as data before the model reads them, so a value is what its writing makes it and not what the
/// model expects: `label: 123` is a number, and a text that reads as one is quoted. That is the JSON data model which
/// ADR 0005 restricts documents to, and what an editor with the JSON Schema shows. Of YAML's words for true and false
/// only `true` and `false` are taken as such, as in YAML 1.2.
fn data(text: &str) -> Result<Map<String, Value>, Unreadable> {
    let options = serde_saphyr::options! { strict_booleans: true };
    let read = serde_saphyr::from_str_with_options::<Value>(text, options);
    let content = read.map_err(|error| {
        let position = error
            .location()
            .map(|location| (location.line(), location.column()));
        // The reader's own text ends with the position; the diagnostic carries it itself.
        let message = error.without_snippet().to_string();
        let message = match position {
            Some((line, column)) => message
                .strip_suffix(&format!(" at line {line}, column {column}"))
                .unwrap_or(&message),
            None => &message,
        };
        (position, message.trim().into())
    })?;
    match content {
        Value::Object(content) => Ok(content),
        _ => Err((
            None,
            "a document is a map of sections that says its schema, as in 'schema: 1'".into(),
        )),
    }
}

/// The keys that lead to where a value did not fit the model, as a problem's path writes them: elements of a list by
/// their number, counted from 0.
fn keys(path: &serde_path_to_error::Path) -> String {
    segments(path).join(".")
}

/// The keys of [`keys`], one by one.
fn segments(path: &serde_path_to_error::Path) -> Vec<String> {
    (path.iter())
        .filter_map(|segment| match segment {
            Segment::Seq { index } => Some(index.to_string()),
            Segment::Map { key } => Some(key.clone()),
            Segment::Enum { variant } => Some(variant.clone()),
            Segment::Unknown => None,
        })
        .collect()
}

/// The documents a configuration is written in, layer by layer (ADR 0005). The layer `defaults` is always
/// there; the others are given or read from files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layers {
    documents: Vec<Written>,
    /// The folders that were passed over when the documents were found, each as a line for a person.
    passed_over: Vec<String>,
    /// The packs that could not be read, which a node leaves out.
    left_out: Vec<LeftOut>,
    /// Each pack that was read.
    packs: Vec<Installed>,
}

/// A pack that was read: its namespace, its folder and the plugins its manifest requires.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Installed {
    namespace: Slug,
    folder: PathBuf,
    plugins: Vec<Slug>,
}

/// What the household's own documents say that the packs are read with: the keys of its sources and trees, which
/// `explore` names the nodes of, with the word for each; the plugin of each source; and the sources it names for the
/// plugins of each pack (`packs.<namespace>.sources`).
struct Household {
    explored: BTreeMap<String, &'static str>,
    plugins: BTreeMap<String, String>,
    named: BTreeMap<String, BTreeMap<String, String>>,
}

/// What a pack names at a source, by the plugin whose source it is: the `path` or the `uri` of each of its items and
/// containers there.
type Named = BTreeMap<String, BTreeSet<String>>;

/// The documents of the layers `files` and `packs` as a walk found them, for [`Layers::load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walked {
    documents: Vec<PathBuf>,
    passed_over: Vec<String>,
    /// Each pack, with its manifest and documents.
    packs: Vec<Found>,
    /// What stands in the folder of packs and is no pack that can be read.
    left_out: Vec<LeftOut>,
}

/// A pack that a walk found: where it stands in the folder of packs, the folder its files are read from, which is the
/// same but for a pack about to be imported ([`Walked::with_pack`]), and its manifest and documents by their paths
/// inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    at: PathBuf,
    from: PathBuf,
    files: Vec<PathBuf>,
}

impl Walked {
    /// The same walk with the pack in the folder `folder` standing in the folder of packs `packs` as a pack of the
    /// namespace `namespace` would, in place of what stands there: the configuration a node would run once the pack is
    /// imported. Its files are read from `folder`, and what is wrong with them is said there; the node's notes name it
    /// where it would stand. A pack whose files cannot be found is an error.
    pub fn with_pack(
        mut self,
        folder: &Path,
        packs: &Path,
        namespace: &Slug,
    ) -> Result<Self, Vec<Diagnostic>> {
        let files = pack::files(folder)?;
        let at = packs.join(namespace.as_str());
        self.packs.retain(|found| found.at != at);
        self.left_out.retain(|left_out| left_out.path != at);
        self.packs.push(Found {
            at,
            from: folder.to_path_buf(),
            files,
        });
        self.packs.sort_by(|one, other| one.at.cmp(&other.at));
        Ok(self)
    }
}

impl Default for Layers {
    fn default() -> Self {
        Self::new()
    }
}

impl Layers {
    /// What the release brings, and nothing else.
    #[must_use]
    pub fn new() -> Self {
        Layers {
            documents: vec![Written {
                layer: Layer::Defaults,
                name: "the defaults of this release".into(),
                text: DEFAULTS.into(),
                namespace: None,
            }],
            passed_over: Vec::new(),
            left_out: Vec::new(),
            packs: Vec::new(),
        }
    }

    /// Adds a document to a layer. `name` names it in diagnostics.
    #[must_use]
    pub fn with(mut self, layer: Layer, name: impl Into<String>, text: impl Into<String>) -> Self {
        self.documents.push(Written {
            layer,
            name: name.into(),
            text: text.into(),
            namespace: None,
        });
        self
    }

    /// The same layers with the household's documents as `texts` says them, by their names: a document changed, one
    /// added at the end of the layer `files`, and one left out where `texts` does not have it.
    #[must_use]
    pub fn with_household_documents(&self, texts: &BTreeMap<String, String>) -> Self {
        let mut layers = self.clone();
        layers.documents.retain(|document| {
            document.layer != Layer::Files || texts.contains_key(&document.name)
        });
        for document in &mut layers.documents {
            if document.layer == Layer::Files {
                document.text.clone_from(&texts[&document.name]);
            }
        }
        for (name, text) in texts {
            let known = (layers.documents.iter())
                .any(|document| document.layer == Layer::Files && document.name == *name);
            if !known {
                layers = layers.with(Layer::Files, name.clone(), text.clone());
            }
        }
        layers
    }

    /// Reads the layers from disk. The layer `files` is one file, or every file in a folder and in the folders
    /// inside it whose name ends in `.yaml` or `.yml`; names that start with a dot are passed over, as the history of
    /// the configuration in `.jukelet` is. A folder below that the program may not read is passed over;
    /// [`Layers::passed_over`] names such folders.
    ///
    /// Nothing is checked here beyond that the files can be read; [`Layers::config`] does the rest.
    pub fn read(files: &Path) -> Result<Self, Vec<Diagnostic>> {
        Self::read_with_packs(files, None)
    }

    /// Reads the layers from disk as [`Layers::read`] does, and the layer `packs` from the folder `packs`: each folder in
    /// it whose name does not start with a dot is a pack, read as `jukelet pack check` reads one, whose folder is named
    /// after its namespace. A folder of packs that is not there holds none. A pack that cannot be read, and whatever
    /// else is in the folder of packs but a name that starts with a dot, is not an error here: a node leaves it out
    /// ([`Layers::running`]), and [`Layers::config`] reports it.
    pub fn read_with_packs(files: &Path, packs: Option<&Path>) -> Result<Self, Vec<Diagnostic>> {
        Self::load(&Self::find(files, packs)?)
    }

    /// Finds the documents of the layer `files`: the file itself, or the documents in and below a folder, in
    /// an order that is the same from run to run. This is the part of [`Layers::read`] that walks folders; a
    /// watcher does it less often than it reads the documents it knows.
    ///
    /// A folder below that the program is not allowed to read is passed over and noted, as a volume's own
    /// `lost+found` is (the owner's choice, 2026-11-30). Every other failure to read a folder is an error, and
    /// so is a configuration folder that has no document, which then names the folders that were passed over.
    pub fn find(files: &Path, packs: Option<&Path>) -> Result<Walked, Vec<Diagnostic>> {
        let problem = |layer, path: &Path, message: String| Diagnostic {
            layer: Some(layer),
            file: Some(path.display().to_string()),
            position: None,
            path: None,
            message,
        };
        let mut walked = Walked {
            documents: Vec::new(),
            passed_over: Vec::new(),
            packs: Vec::new(),
            left_out: Vec::new(),
        };
        if files.is_dir() {
            let mut refused = Vec::new();
            documents_below(files, &mut walked.documents, &mut refused).map_err(
                |(path, error)| {
                    let message = format!("the folder cannot be read: {error}");
                    vec![problem(Layer::Files, &path, message)]
                },
            )?;
            // File names carry no meaning; the order only keeps diagnostics the same from run to run.
            walked.documents.sort();
            refused.sort_by(|(one, _), (other, _)| one.cmp(other));
            if walked.documents.is_empty() {
                let message = "the folder has no configuration document (*.yaml, *.yml)";
                let mut problems = vec![problem(Layer::Files, files, message.into())];
                problems.extend(refused.iter().map(|(folder, error)| {
                    let message = format!("the folder cannot be read: {error}");
                    problem(Layer::Files, folder, message)
                }));
                return Err(problems);
            }
            walked.passed_over = (refused.iter())
                .map(|(folder, error)| {
                    let folder = folder.display();
                    format!("{folder}: the folder cannot be read and is passed over: {error}")
                })
                .collect();
        } else {
            walked.documents.push(files.to_path_buf());
        }
        // A pack's documents that the walk found would be read twice, as the household's and in their namespace. Whether a document straight in
        // the folder of packs would be found tells whether any below it would.
        if let Some(packs) = packs
            && among_documents(files, &packs.join(pack::MANIFEST))
        {
            let message = format!(
                "the folder of packs is among the documents of {}; keep it outside, or below a folder whose \
                 name starts with a dot",
                files.display()
            );
            return Err(vec![problem(Layer::Packs, packs, message)]);
        }
        if let Some(packs) = packs {
            (walked.packs, walked.left_out) = Self::find_packs(packs);
        }
        Ok(walked)
    }

    /// The packs in the folder of packs, each with its files, as [`Layers::read_with_packs`] reads them, and what is
    /// left out: a pack whose files cannot be found, and whatever else stands there, a link or a file, but a name that
    /// starts with a dot.
    fn find_packs(packs: &Path) -> (Vec<Found>, Vec<LeftOut>) {
        let entries = match std::fs::read_dir(packs) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Vec::new(), Vec::new());
            }
            Err(error) => {
                let message = format!("the folder of packs cannot be read: {error}");
                return (Vec::new(), vec![LeftOut::because(packs, message)]);
            }
            Ok(entries) => entries,
        };
        let (mut folders, mut found, mut left_out) = (Vec::new(), Vec::new(), Vec::new());
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    let message =
                        format!("an entry of the folder of packs cannot be read: {error}");
                    left_out.push(LeftOut::because(packs, message));
                    continue;
                }
            };
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            // What the entry is itself: a link is not followed.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_symlink() => left_out.push(LeftOut::because(
                    &path,
                    "a link, which the folder of packs does not have: a pack is a folder in it, and all of it is \
                     inside that folder"
                        .into(),
                )),
                Ok(_) => left_out.push(LeftOut::because(
                    &path,
                    "a file, which the folder of packs does not have: a pack is a folder in it, with its manifest"
                        .into(),
                )),
                Err(error) => {
                    left_out.push(LeftOut::because(&path, format!("it cannot be read: {error}")));
                }
            }
        }
        folders.sort();
        for folder in folders {
            match pack::files(&folder) {
                Ok(files) => found.push(Found {
                    at: folder.clone(),
                    from: folder,
                    files,
                }),
                Err(problems) => {
                    let problems = (problems.into_iter())
                        .map(|problem| Diagnostic {
                            layer: Some(Layer::Packs),
                            ..problem
                        })
                        .collect();
                    left_out.push(LeftOut::pack(folder, problems));
                }
            }
        }
        (found, left_out)
    }

    /// The folders below the configuration folder that were passed over because the program may not read
    /// them, each as a line for a person. A document in one of them is not part of this configuration, which
    /// whoever starts a node or checks a configuration is told.
    pub fn passed_over(&self) -> &[String] {
        &self.passed_over
    }

    /// Reads the documents a walk found as the layer `files`, and the packs it found.
    pub fn load(walked: &Walked) -> Result<Self, Vec<Diagnostic>> {
        let unreadable = |layer, path: &Path, error: std::io::Error| Diagnostic {
            layer: Some(layer),
            file: Some(path.display().to_string()),
            position: None,
            path: None,
            message: format!("the file cannot be read: {error}"),
        };
        let mut layers = Layers::new();
        layers.passed_over = walked.passed_over.clone();
        layers.left_out = walked.left_out.clone();
        let mut problems = Vec::new();
        for path in &walked.documents {
            match std::fs::read_to_string(path) {
                Ok(text) => layers = layers.with(Layer::Files, path.display().to_string(), text),
                Err(error) => problems.push(unreadable(Layer::Files, path, error)),
            }
        }
        for Found { at, from, files } in &walked.packs {
            match Self::load_pack(at, from, files) {
                Ok((plugins, documents)) => {
                    if let Some(namespace) =
                        documents.first().and_then(|first| first.namespace.clone())
                    {
                        layers.packs.push(Installed {
                            namespace,
                            folder: at.clone(),
                            plugins,
                        });
                    }
                    layers.documents.extend(documents);
                }
                Err(problems) => layers.left_out.push(LeftOut::pack(at.clone(), problems)),
            }
        }
        if problems.is_empty() {
            Ok(layers)
        } else {
            Err(problems)
        }
    }

    /// The documents of the pack that stands at `at` in the folder of packs, whose files `files` are read from the
    /// folder `folder`, in the layer `packs`: in the namespace its manifest names, after which the folder it stands in
    /// is named. With them, the plugins the manifest requires.
    fn load_pack(
        at: &Path,
        folder: &Path,
        files: &[PathBuf],
    ) -> Result<(Vec<Slug>, Vec<Written>), Vec<Diagnostic>> {
        let in_layer = |diagnostic: Diagnostic| Diagnostic {
            layer: Some(Layer::Packs),
            ..diagnostic
        };
        let manifest_at = folder.join(pack::MANIFEST);
        let shown = manifest_at.display().to_string();
        let mut texts = Vec::new();
        let mut manifest = None;
        let mut diagnostics = Vec::new();
        for inside in files {
            match pack::text(folder, inside) {
                Ok(text) if inside == Path::new(pack::MANIFEST) => manifest = Some(text),
                Ok(text) => texts.push((folder.join(inside).display().to_string(), text)),
                Err(diagnostic) => diagnostics.push(in_layer(diagnostic)),
            }
        }
        let Some(manifest) = manifest else {
            let message = format!(
                "a pack has its manifest, {}, at the top of its folder",
                pack::MANIFEST
            );
            diagnostics.push(in_layer(Diagnostic {
                layer: None,
                file: Some(folder.display().to_string()),
                position: None,
                path: None,
                message,
            }));
            return Err(diagnostics);
        };
        let manifest = pack::manifest(&shown, &manifest)
            .map_err(|problems| problems.into_iter().map(in_layer).collect::<Vec<_>>());
        let (namespace, plugins) = match manifest {
            Ok(manifest) => (
                manifest.namespace,
                (manifest.plugins.into_iter())
                    .map(|required| required.plugin)
                    .collect(),
            ),
            Err(problems) => {
                diagnostics.extend(problems);
                return Err(diagnostics);
            }
        };
        if at.file_name() != Some(std::ffi::OsStr::new(namespace.as_str())) {
            let message = format!(
                "the folder of the pack '{namespace}' is named after its namespace: {namespace}"
            );
            diagnostics.push(in_layer(Diagnostic {
                layer: None,
                file: Some(at.display().to_string()),
                position: None,
                path: None,
                message,
            }));
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        let documents = (texts.into_iter())
            .map(|(name, text)| Written {
                layer: Layer::Packs,
                name,
                text,
                namespace: Some(namespace.clone()),
            })
            .collect();
        Ok((plugins, documents))
    }

    /// Merges the layers, and reads and validates the result as a whole.
    ///
    /// Documents of the household's that are not valid YAML give one diagnostic each, and nothing further is looked
    /// at. After that everything wrong is reported at once, except that a value which does not have the shape of the
    /// schema (an unknown key, a wrong type) is reported alone of its kind, and hides the contradictions in what the
    /// configuration says. A pack that fails its checks is reported with what is wrong with it, where a node leaves it
    /// out ([`Layers::running`]).
    pub fn config(&self) -> Result<Config, Vec<Diagnostic>> {
        let running = self.running()?;
        match running.left_out.is_empty() {
            true => Ok(running.config),
            false => Err(running.left_out.iter().flat_map(LeftOut::said).collect()),
        }
    }

    /// The configuration a node runs: the merge of the layers without the packs that fail their checks, each left out
    /// whole with what the household's documents say of its entities ([`Layers::contents`]), read and validated as
    /// [`Layers::config`] does. What is wrong with the rest is an error, which says so where it names something of a
    /// pack that is left out, in its message or in the keys that lead to it; it comes after what is wrong with those
    /// packs.
    pub fn running(&self) -> Result<Running, Vec<Diagnostic>> {
        let (merged, expanded, packs) = self.expanded()?;
        let Packs {
            left_out,
            notes,
            sources,
        } = packs;
        match self.validated(&merged, &expanded) {
            Ok(config) => Ok(Running {
                config,
                left_out,
                notes,
                sources,
            }),
            Err(diagnostics) => {
                let namespaces: Vec<String> =
                    left_out.iter().filter_map(LeftOut::namespace).collect();
                let named = |mut diagnostic: Diagnostic| {
                    let pack = namespaces.iter().find(|namespace| {
                        let within = format!("{namespace}/");
                        diagnostic.message.contains(&format!("'{within}"))
                            || (diagnostic.path.iter())
                                .flat_map(|path| path.split('.'))
                                .any(|key| key.starts_with(&within))
                    });
                    if let Some(pack) = pack {
                        diagnostic.message = format!(
                            "{}; it is of the pack '{pack}', which is left out, as it fails its checks",
                            diagnostic.message
                        );
                    }
                    diagnostic
                };
                let packs = left_out.iter().flat_map(LeftOut::said);
                Err(packs.chain(diagnostics.into_iter().map(named)).collect())
            }
        }
    }

    /// The merge with the rules templates make, read and validated as a whole.
    fn validated(&self, merged: &Merged, expanded: &Expanded) -> Result<Config, Vec<Diagnostic>> {
        let mut found = Finder::new(&self.documents, merged);
        let mut diagnostics = Vec::new();
        for problem in &merged.problems {
            let (path, message) = (problem.path.clone(), problem.message.clone());
            diagnostics.push(found.diagnostic(Some(problem.document), path, message));
        }
        for problem in &expanded.problems {
            let (path, message) = (problem.path.clone(), problem.message.clone());
            diagnostics.push(found.diagnostic(None, path, message));
        }
        // What is wrong with a rule made from a template is said with the template, whose rule it is in (D131).
        let made = |path: String, message: String| {
            let rule = path
                .strip_prefix("rules.")
                .map(|rest| rest.split('.').next().unwrap_or(rest));
            match rule.and_then(|rule| expanded.made.get(rule)) {
                Some(template) => (
                    path,
                    format!("{message} (in the rule the template '{template}' makes)"),
                ),
                None => (path, message),
            }
        };
        let effective = Value::Object(merged.document.clone());
        match serde_path_to_error::deserialize::<_, Document>(effective) {
            Ok(document) => match validate(&document) {
                // The core has no time zone database: the name of the household's zone is checked here (ADR 0018).
                Ok(config) => match crate::clock::Zone::named(config.timezone.as_deref()) {
                    Ok(_) if diagnostics.is_empty() => return Ok(config),
                    Ok(_) => {}
                    Err(message) => diagnostics.push(found.diagnostic(
                        None,
                        "household.timezone".into(),
                        message,
                    )),
                },
                Err(problems) => diagnostics.extend(problems.into_iter().map(|problem| {
                    let (path, message) = made(problem.path, problem.message);
                    found.diagnostic(None, path, message)
                })),
            },
            Err(error) => {
                let (path, message) = made(keys(error.path()), error.inner().to_string());
                diagnostics.push(found.diagnostic(None, path, message));
            }
        }
        Err(diagnostics)
    }

    /// The documents as data, in their order, a pack's in its namespace and bound to the household's sources, and the
    /// packs left out because they fail their checks: a pack that cannot be read, one with a document that is not
    /// valid YAML, one that `jukelet pack check` would refuse, one whose namespace is also the key of a source or a
    /// tree of the household's, as `explore: <namespace>/…` would name a node of both, and one that plays from a plugin
    /// whose source of the household's cannot be told ([`Layers::bound`]). A pack is left out whole: its documents stand
    /// as documents that say nothing, and the entities of its namespace in the household's documents, which the
    /// panel changed or a person wrote over the pack's, are left out with it. A document of the household's that is not valid YAML gives one diagnostic, and
    /// nothing further is looked at.
    fn contents(&self) -> Result<Contents, Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();
        let mut contents = Vec::new();
        let mut unreadable: BTreeMap<&Slug, Vec<Diagnostic>> = BTreeMap::new();
        for document in &self.documents {
            match (document.content(), &document.namespace) {
                (Ok(content), _) => contents.push(content),
                (Err(diagnostic), Some(namespace)) => {
                    unreadable.entry(namespace).or_default().push(diagnostic);
                    contents.push(Map::new());
                }
                (Err(diagnostic), None) => diagnostics.push(diagnostic),
            }
        }
        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }
        let namespaces: std::collections::BTreeSet<&Slug> = (self.documents.iter())
            .filter_map(|document| document.namespace.as_ref())
            .collect();
        // What the household says is read only where a pack or its section `packs` may need it.
        let household = match namespaces.is_empty()
            && !contents.iter().any(|content| content.contains_key("packs"))
        {
            true => None,
            false => Some(self.household(&contents)),
        };
        let mut left_out = self.left_out.clone();
        let mut notes = Vec::new();
        let mut sources = BTreeMap::new();
        for namespace in namespaces {
            let numbers: Vec<usize> = (self.documents.iter().enumerate())
                .filter(|(_, document)| document.namespace.as_ref() == Some(namespace))
                .map(|(number, _)| number)
                .collect();
            let installed = self.packs.iter().find(|pack| pack.namespace == *namespace);
            let folder = installed.map_or_else(
                || PathBuf::from(namespace.as_str()),
                |pack| pack.folder.clone(),
            );
            let plugins = installed.map_or(&[][..], |pack| &pack.plugins);
            let mut checked = match unreadable.remove(namespace) {
                Some(problems) => Err(problems),
                None => self.pack(&numbers, &contents, plugins),
            };
            let household = household
                .as_ref()
                .expect("a pack is read with the household");
            if let Some(what) = household.explored.get(namespace.as_str()) {
                let message = format!(
                    "the namespace of the pack, '{namespace}', is also the key of a {what} of the household's, and \
                     `explore: {namespace}/…` would name a node of both"
                );
                let clash = LeftOut::because(&folder, message).problems;
                checked = match checked {
                    Ok(_) => Err(clash),
                    Err(problems) => Err(problems.into_iter().chain(clash).collect()),
                };
            }
            let checked = checked.and_then(|(namespacing, named)| {
                let bound = Self::bound(namespace, &named, household).map_err(|messages| {
                    (messages.into_iter())
                        .flat_map(|message| LeftOut::because(&folder, message).problems)
                        .collect::<Vec<_>>()
                })?;
                Ok((namespacing, named, bound))
            });
            match checked {
                Ok((namespacing, named, bound)) => {
                    for &number in &numbers {
                        // After the namespace, which puts the rules a pack's mode makes from its templates in place.
                        namespacing.apply(&mut contents[number]);
                        bind(&mut contents[number], &bound);
                    }
                    sources.insert(namespace.to_string(), bound.clone());
                    for (plugin, source) in &bound {
                        let names = named.get(plugin).filter(|names| !names.is_empty());
                        notes.push(match names {
                            None => format!(
                                "{} plays from the household's source '{source}' of the plugin '{plugin}'",
                                folder.display()
                            ),
                            Some(names) => format!(
                                "{} plays from the household's source '{source}' of the plugin '{plugin}', and names \
                                 there {}",
                                folder.display(),
                                few(names)
                            ),
                        });
                    }
                }
                Err(problems) => {
                    for &number in &numbers {
                        contents[number] = Map::from_iter([("schema".into(), SCHEMA.into())]);
                    }
                    left_out.push(LeftOut::pack(folder, problems));
                }
            }
        }
        if let Some(household) = &household {
            notes.extend(self.unread(household, &left_out));
        }
        self.leave_out_overrides(&mut contents, &mut left_out);
        left_out.sort_by(|one, other| one.path.cmp(&other.path));
        Ok((
            contents,
            Packs {
                left_out,
                notes,
                sources,
            },
        ))
    }

    /// What the household's section `packs` says that nothing reads, as a person reads it: the sources it names for a
    /// pack that is not there, and for a plugin that the pack does not require. Either is likely a mistake, and
    /// neither keeps a pack from playing, as a household with one source of a plugin need not name it.
    fn unread(&self, household: &Household, left_out: &[LeftOut]) -> Vec<String> {
        let mut notes = Vec::new();
        for (namespace, sources) in &household.named {
            let pack = (self.packs.iter()).find(|pack| pack.namespace.as_str() == namespace);
            let unreadable = || {
                (left_out.iter()).any(|left_out| left_out.namespace().as_ref() == Some(namespace))
            };
            let Some(pack) = pack else {
                if !unreadable() {
                    notes.push(format!(
                        "`packs.{namespace}` is said of the pack '{namespace}', and there is no such pack: nothing \
                         reads it until there is"
                    ));
                }
                continue;
            };
            let required: Vec<String> = (pack.plugins.iter()).map(ToString::to_string).collect();
            for plugin in sources.keys().filter(|plugin| !required.contains(plugin)) {
                let requires = match required.is_empty() {
                    true => "it requires no plugin".to_owned(),
                    false => format!("it requires {}", listed(&required)),
                };
                notes.push(format!(
                    "`packs.{namespace}.sources.{plugin}` is said of the plugin '{plugin}', which the pack \
                     '{namespace}' does not require: nothing reads it, as {requires}"
                ));
            }
        }
        notes
    }

    /// Takes out of the household's documents, in `contents`, every entity in the namespace of a pack that is left
    /// out, and says it with the pack. What the panel changed of a pack's screen or mode cannot stand without the
    /// pack's own, and a node runs without the pack; the documents are not touched, so the change is applied again
    /// once the pack passes its checks. A household's own entity that names one of the pack's is not taken out.
    fn leave_out_overrides(&self, contents: &mut [Map<String, Value>], left_out: &mut [LeftOut]) {
        for (document, content) in self.documents.iter().zip(contents.iter_mut()) {
            if document.layer != Layer::Files {
                continue;
            }
            let mut found = None;
            for (section, value) in content.iter_mut() {
                let Value::Object(entities) = value else {
                    continue;
                };
                let of_packs: Vec<(String, usize)> = (entities.keys())
                    .filter_map(|key| {
                        let (namespace, _) = key.split_once('/')?;
                        let pack = (left_out.iter())
                            .position(|pack| pack.namespace().as_deref() == Some(namespace))?;
                        Some((key.clone(), pack))
                    })
                    .collect();
                for (key, pack) in of_packs {
                    entities.remove(&key);
                    let places = found.get_or_insert_with(|| places(&document.text));
                    let path = format!("{section}.{key}");
                    let message = format!(
                        "the pack '{}' is left out, and what the household's documents say of it is not applied \
                         until it is back",
                        left_out[pack].namespace().unwrap_or_default()
                    );
                    left_out[pack].overrides.push(Diagnostic {
                        position: shown(places, &path, &message),
                        path: Some(path),
                        ..document.diagnostic(None, message)
                    });
                }
            }
        }
    }

    /// What the household's own documents say that the packs are read with.
    fn household(&self, contents: &[Map<String, Value>]) -> Household {
        let sheets: Vec<Sheet<'_>> = (self.documents.iter().zip(contents))
            .filter(|(document, _)| document.namespace.is_none())
            .map(|(document, content)| Sheet {
                layer: document.layer,
                name: &document.name,
                content,
            })
            .collect();
        let merged = merge(&sheets).document;
        let section =
            |section: &str| (merged.get(section).and_then(Value::as_object).into_iter()).flatten();
        let mut explored = BTreeMap::new();
        for (section_of, what) in [("trees", "tree"), ("sources", "source")] {
            for (key, _) in section(section_of) {
                explored.insert(key.clone(), what);
            }
        }
        let text = |value: &Value| value.as_str().map(String::from);
        let plugins = (section("sources"))
            .filter_map(|(key, source)| Some((key.clone(), text(source.get("plugin")?)?)))
            .collect();
        let named = (section("packs"))
            .map(|(namespace, pack)| {
                let sources = (pack.get("sources").and_then(Value::as_object).into_iter())
                    .flatten()
                    .filter_map(|(plugin, source)| Some((plugin.clone(), text(source)?)))
                    .collect();
                (namespace.clone(), sources)
            })
            .collect();
        Household {
            explored,
            plugins,
            named,
        }
    }

    /// The household's source that the items and the containers of the pack `namespace` play from, for each plugin of
    /// `named`, the plugins they name with what they name at its source: the source the household names for the plugin
    /// in `packs.<namespace>.sources`, or else its only source of the plugin. Where there is none, what the household
    /// should write, as a person reads it, with what the pack names there.
    fn bound(
        namespace: &Slug,
        named: &Named,
        household: &Household,
    ) -> Result<BTreeMap<String, String>, Vec<String>> {
        let mut bound = BTreeMap::new();
        let mut unbound = Vec::new();
        for (plugin, names) in named {
            let of_plugin: Vec<&String> = (household.plugins.iter())
                .filter(|(_, of)| *of == plugin)
                .map(|(key, _)| key)
                .collect();
            let setting = format!("packs.{namespace}.sources.{plugin}");
            let has = match of_plugin.as_slice() {
                [] => "the household has none: add one".to_owned(),
                some => format!("the household has {}", listed(some.iter().copied())),
            };
            let plays = match names.is_empty() {
                true => "plays".to_owned(),
                false => format!("plays {}", few(names)),
            };
            let named = household.named.get(namespace.as_str());
            let source = match named.and_then(|named| named.get(plugin)) {
                Some(key) => match household.plugins.get(key) {
                    Some(of) if of == plugin => Ok(key.clone()),
                    Some(of) => Err(format!(
                        "`{setting}` names '{key}', a source of the plugin '{of}': name the source of the plugin \
                         '{plugin}' that the pack {plays} from; {has}"
                    )),
                    None => Err(format!(
                        "`{setting}` names '{key}', which is no source of the household's: name the source of the \
                         plugin '{plugin}' that the pack {plays} from; {has}"
                    )),
                },
                None => match of_plugin.as_slice() {
                    [only] => Ok((*only).clone()),
                    [] => Err(format!(
                        "the pack {plays} from a source of the plugin '{plugin}', and the household has none: add one"
                    )),
                    several => Err(format!(
                        "the pack {plays} from a source of the plugin '{plugin}', and the household has several, {}: \
                         name the one in `{setting}`",
                        listed(several.iter().copied())
                    )),
                },
            };
            match source {
                Ok(source) => {
                    bound.insert(plugin.clone(), source);
                }
                Err(message) => unbound.push(message),
            }
        }
        match unbound.is_empty() {
            true => Ok(bound),
            false => Err(unbound),
        }
    }

    /// The pack whose documents have the numbers `numbers`, and which requires the plugins `plugins`, checked as
    /// `jukelet pack check` checks one: what a pack may not say, and what it defines read and validated on its own, so
    /// that it refers only to itself. What puts it in its namespace and the plugins its items and containers name, with
    /// what they name at the source of each, or what is wrong with it.
    fn pack(
        &self,
        numbers: &[usize],
        contents: &[Map<String, Value>],
        plugins: &[Slug],
    ) -> Result<(Namespacing, Named), Vec<Diagnostic>> {
        let written: Vec<PackDocument<'_>> = (numbers.iter())
            .map(|&number| PackDocument {
                name: &self.documents[number].name,
                content: &contents[number],
            })
            .collect();
        let gathered = gather(&written);
        let at = |document: usize, path: String, message: String| {
            let written = &self.documents[numbers[document]];
            let places = places(&written.text);
            Diagnostic {
                position: shown(&places, &path, &message),
                path: (!path.is_empty()).then_some(path),
                ..written.diagnostic(None, message)
            }
        };
        let mut diagnostics: Vec<Diagnostic> = (gathered.problems.iter())
            .map(|problem| {
                at(
                    problem.document,
                    problem.path.clone(),
                    problem.message.clone(),
                )
            })
            .collect();
        if diagnostics.is_empty() {
            let problems = defined(gathered.document.clone(), plugins, |document| {
                serde_path_to_error::deserialize::<_, Document>(document).map_err(|error| Misfit {
                    keys: segments(error.path()),
                    message: error.inner().to_string(),
                })
            });
            for Problem { path, message } in problems {
                diagnostics.push(match gathered.document_of(&path) {
                    Some(document) => at(document, path, message),
                    None => Diagnostic {
                        layer: Some(Layer::Packs),
                        file: None,
                        position: None,
                        path: Some(path),
                        message,
                    },
                });
            }
        }
        let namespace = (self.documents[numbers[0]].namespace.clone())
            .expect("a document of a pack has the pack's namespace");
        match diagnostics.is_empty() {
            true => Ok((
                Namespacing::new(namespace, &gathered.document),
                named(&gathered.document),
            )),
            false => Err(diagnostics),
        }
    }

    /// The merge of the documents with the rules that templates make in place (D131), what the templates and the
    /// values the rules give them have wrong, and the packs left out of it, with the notes on the rest.
    fn expanded(&self) -> Result<(Merged, Expanded, Packs), Vec<Diagnostic>> {
        let (mut merged, packs) = self.merged()?;
        let expanded = templates::expand(&mut merged.document);
        Ok((merged, expanded, packs))
    }

    /// The merge of the documents as they are written, with what is wrong with single documents in it, and the packs
    /// left out of it, with the notes on the rest.
    fn merged(&self) -> Result<(Merged, Packs), Vec<Diagnostic>> {
        let (contents, packs) = self.contents()?;
        let sheets: Vec<Sheet<'_>> = (self.documents.iter().zip(&contents))
            .map(|(document, content)| Sheet {
                layer: document.layer,
                name: &document.name,
                content,
            })
            .collect();
        Ok((merge(&sheets), packs))
    }

    /// The effective configuration as data: the merge of the layers, with the rules that templates make in place
    /// of those that name them (D37), before the model reads it. It need not be valid; [`Layers::config`] says
    /// whether it is. Documents that cannot be read as YAML are an error.
    pub fn effective(&self) -> Result<Effective<'_>, Vec<Diagnostic>> {
        let (merged, _, _) = self.expanded()?;
        Ok(Effective {
            documents: &self.documents,
            places: Default::default(),
            merged,
        })
    }

    /// The merge of the layers as they are written, which the overrides of the household's documents are said
    /// against.
    fn written(&self) -> Result<Effective<'_>, Vec<Diagnostic>> {
        let (merged, _) = self.merged()?;
        Ok(Effective {
            documents: &self.documents,
            places: Default::default(),
            merged,
        })
    }

    /// The merge of the layers as they are written, before templates make their rules: where a rule names its
    /// template and the values it gives it.
    pub fn merged_as_written(&self) -> Result<Map<String, Value>, Vec<Diagnostic>> {
        Ok(self.written()?.merged.document)
    }

    /// The layers below the household's documents: the defaults and the packs.
    fn below(&self) -> Layers {
        Layers {
            documents: (self.documents.iter())
                .filter(|document| document.layer < Layer::Files)
                .cloned()
                .collect(),
            passed_over: Vec::new(),
            left_out: Vec::new(),
            packs: self.packs.clone(),
        }
    }

    /// What the defaults and the packs say, merged as they are written: what the household's documents override.
    pub fn below_household(&self) -> Result<Map<String, Value>, Vec<Diagnostic>> {
        Ok(self.below().written()?.merged.document)
    }

    /// The household's documents, by the names they were read under (their paths), with their text.
    #[must_use]
    pub fn household_documents(&self) -> BTreeMap<String, String> {
        (self.documents.iter())
            .filter(|document| document.layer == Layer::Files)
            .map(|document| (document.name.clone(), document.text.clone()))
            .collect()
    }

    /// What the household's documents say against the packs and the defaults, value by value: the overrides that
    /// the CLI lists. Each comes with where it is written and, if it changes or removes a value, with where that
    /// value is written. A household's entity that no pack or default has is no override.
    pub fn overrides(&self) -> Result<Vec<Overridden>, Vec<Diagnostic>> {
        let (contents, _) = self.contents()?;
        let below = self.below();
        let below = below.written()?;
        let mut found = Vec::new();
        for (document, content) in self.documents.iter().zip(&contents) {
            if document.layer != Layer::Files {
                continue;
            }
            let places = places(&document.text);
            for change in overrides(&below.merged.document, content) {
                if change.effect() == Effect::Adds {
                    continue;
                }
                let at = Written::at(document, place(&places, &change.path));
                let under = change
                    .before
                    .as_ref()
                    .and_then(|_| below.origin(&change.path));
                found.push(Overridden {
                    change,
                    at,
                    below: under,
                });
            }
        }
        Ok(found)
    }
}

/// Where a value is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub layer: Layer,
    /// The document: a file's path.
    pub file: String,
    /// The line and column, where the reader knows them.
    pub position: Option<(u64, u64)>,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some((line, column)) = self.position {
            write!(f, ":{line}:{column}")?;
        }
        Ok(())
    }
}

/// One override of the household's documents over the packs or the defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Overridden {
    pub change: Override,
    /// Where the override is written.
    pub at: Origin,
    /// Where the value it changes or removes is written; nothing if there is no such value below.
    pub below: Option<Origin>,
}

/// The merge of the layers as data, and where each value of it is written.
pub struct Effective<'a> {
    documents: &'a [Written],
    merged: Merged,
    /// The places of the documents that were asked about so far, by their number.
    places: std::cell::RefCell<BTreeMap<usize, BTreeMap<String, Place>>>,
}

impl Effective<'_> {
    /// The effective document.
    pub fn document(&self) -> &Map<String, Value> {
        &self.merged.document
    }

    /// Where the value at a path (`screens.stories.name`) is written: the document that says it, and for a map
    /// the highest document that adds to it. Nothing for a path that no document says anything on the way to.
    pub fn origin(&self, path: &str) -> Option<Origin> {
        let number = self.merged.origin(path)?;
        let document = &self.documents[number];
        let mut places_of = self.places.borrow_mut();
        let places = places_of
            .entry(number)
            .or_insert_with(|| places(&document.text));
        Some(Written::at(
            document,
            place(places, &document.as_written(path)),
        ))
    }
}

/// How many of the names a pack names at a source its notice and the node's notes say before they count the rest.
/// `jukelet pack check` lists them all.
const FEW: usize = 5;

/// The first [`FEW`] of the names quoted, as [`listed`] says them, and how many more there are.
fn few(names: &BTreeSet<String>) -> String {
    match names.len().checked_sub(FEW) {
        None | Some(0) => listed(names),
        Some(more) => {
            let first: Vec<String> = (names.iter().take(FEW))
                .map(|name| format!("'{}'", visible(name)))
                .collect();
            format!("{} and {more} more", first.join(", "))
        }
    }
}

/// Names quoted, as `'a', 'b' and 'c'`, and [`visible`].
fn listed<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    let names: Vec<String> = (names.into_iter())
        .map(|name| format!("'{}'", visible(name)))
        .collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Whether a character steers a terminal, or the direction of the text around it, rather than being shown: a control
/// of C0 or C1, or DEL, or an override or isolate of the direction of text (U+202A to U+202E, U+2066 to U+2069).
#[must_use]
pub fn steers(character: char) -> bool {
    character.is_control() || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Text as a terminal or a log may show it: each character that [`steers`] written as its escape, as `\u{1b}`, so that
/// text someone else wrote, a pack's name or a path it names, cannot hide, move or rewrite what is shown around it.
#[must_use]
pub fn visible(text: &str) -> Cow<'_, str> {
    match text.chars().any(steers) {
        false => Cow::Borrowed(text),
        true => Cow::Owned(
            (text.chars())
                .map(|character| match steers(character) {
                    true => character.escape_unicode().to_string(),
                    false => character.to_string(),
                })
                .collect(),
        ),
    }
}

/// Whether a file at this path is, or would be once it is written, a document of the layer `files`. It is decided from
/// the path and not from what is on disk, so that a file which does not exist yet is refused before it is written where
/// the layer of files reads.
fn among_documents(files: &Path, path: &Path) -> bool {
    /// The path with its nearest part that exists made canonical, and the rest as it is written.
    fn resolved(path: &Path) -> PathBuf {
        let mut rest = Vec::new();
        let mut at = path;
        loop {
            if let Ok(mut canonical) = at.canonicalize() {
                canonical.extend(rest.iter().rev());
                return canonical;
            }
            match (at.parent(), at.file_name()) {
                (Some(parent), Some(name)) => {
                    rest.push(name.to_owned());
                    at = match parent.as_os_str().is_empty() {
                        true => Path::new("."),
                        false => parent,
                    };
                }
                _ => return path.to_path_buf(),
            }
        }
    }
    let Ok(files) = files.canonicalize() else {
        return false;
    };
    let path = resolved(path);
    if !files.is_dir() {
        return files == path;
    }
    let Ok(inside) = path.strip_prefix(&files) else {
        return false;
    };
    let document =
        (path.extension()).is_some_and(|extension| extension == "yaml" || extension == "yml");
    let hidden =
        (inside.components()).any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
    document && !hidden
}

/// Collects the documents in a folder and in the folders inside it: every file whose name ends in `.yaml` or
/// `.yml`. A name that starts with a dot is passed over, file or folder, and so is a link to a folder, which
/// could lead back to where the walk came from.
///
/// A folder below that the program is not allowed to read is passed over as well and noted in `refused`: a
/// volume has such folders of its own (`lost+found`), and a household's jukebox should start beside them (the
/// owner's choice, 2026-11-30). Only that is passed over. A folder that fails otherwise, as on a disk or a
/// mount in trouble, may hold documents the configuration is made of, and the failure is the error; so is a
/// refusal of the folder the walk starts in.
fn documents_below(
    folder: &Path,
    found: &mut Vec<PathBuf>,
    refused: &mut Vec<(PathBuf, std::io::Error)>,
) -> Result<(), (PathBuf, std::io::Error)> {
    let failed = |error| (folder.to_path_buf(), error);
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // The name is looked at before the file is: a folder of a household's music beside its documents is
        // listed, and nothing in it is opened or asked about.
        let document =
            (path.extension()).is_some_and(|extension| extension == "yaml" || extension == "yml");
        if entry.file_type().map_err(failed)?.is_dir() {
            // Whether a folder may be read shows when it is opened, before anything of it was found.
            match std::fs::read_dir(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                    refused.push((path, error));
                }
                _ => documents_below(&path, found, refused)?,
            }
        } else if document && path.is_file() {
            found.push(path);
        }
    }
    Ok(())
}

/// Finds where a problem of the merged configuration is written.
struct Finder<'a> {
    documents: &'a [Written],
    merged: &'a Merged,
    /// The places of the documents that had a problem so far, by their number.
    places: BTreeMap<usize, BTreeMap<String, Place>>,
}

impl<'a> Finder<'a> {
    fn new(documents: &'a [Written], merged: &'a Merged) -> Self {
        Finder {
            documents,
            merged,
            places: BTreeMap::new(),
        }
    }

    /// A diagnostic for a problem at a path. It names the document given, or else the one that says the value
    /// at the path or the nearest value around it, which for a map is the highest document that adds to it. A
    /// problem with what no document says is put to the one
    /// document outside the defaults, if there is one only.
    fn diagnostic(&mut self, document: Option<usize>, path: String, message: String) -> Diagnostic {
        let document = document.or_else(|| self.merged.origin(&path)).or_else(|| {
            let mut written = (self.documents.iter().enumerate())
                .filter(|(_, document)| document.layer != Layer::Defaults);
            match (written.next(), written.next()) {
                (Some((number, _)), None) => Some(number),
                _ => None,
            }
        });
        let Some(number) = document else {
            return Diagnostic {
                layer: None,
                file: None,
                position: None,
                path: Some(path),
                message,
            };
        };
        let document = &self.documents[number];
        let places = self
            .places
            .entry(number)
            .or_insert_with(|| places(&document.text));
        Diagnostic {
            position: shown(places, &document.as_written(&path), &message),
            path: (!path.is_empty()).then_some(path),
            ..document.diagnostic(None, message)
        }
    }
}

/// The folder that the paths of picture files in a configuration are relative to: the folder of the layer
/// `files`, or the folder of its one file. It is made absolute, so that it means the same if the program's
/// working folder changes.
pub fn folder_of(files: &Path) -> PathBuf {
    let folder = if files.is_dir() {
        files
    } else {
        match files.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        }
    };
    std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// Reads and validates the configuration in a file, or in the files of a folder (see [`Layers::read`]).
pub fn read(path: impl AsRef<Path>) -> Result<Config, Vec<Diagnostic>> {
    Layers::read(path.as_ref())?.config()
}

/// Reads and validates a configuration that is one document. `file` names it in diagnostics.
pub fn parse(text: &str, file: &str) -> Result<Config, Vec<Diagnostic>> {
    Layers::new().with(Layer::Files, file, text).config()
}

/// Where a value of a document is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    /// Where its key is, for a value of a map.
    key: Option<(u64, u64)>,
    /// Where a problem with the value is shown: at the value, or at its key for a value that starts on a later
    /// line (a map or a list in block style, a text in block style) and for every map and list.
    shown: (u64, u64),
}

/// Where a problem at a path is shown: a key the model does not know at the key, everything else at the value
/// ([`place`]).
fn shown(places: &BTreeMap<String, Place>, path: &str, message: &str) -> Option<(u64, u64)> {
    match places.get(path) {
        Some(place) if message.starts_with("unknown field") => {
            Some(place.key.unwrap_or(place.shown))
        }
        _ => place(places, path),
    }
}

/// Where the value at a path is written, or the nearest value around it that is: a problem with something
/// that is missing is shown at what it is missing from. Nothing for a path that names nothing in the file.
fn place(places: &BTreeMap<String, Place>, path: &str) -> Option<(u64, u64)> {
    let mut path = path;
    loop {
        if let Some(place) = places.get(path) {
            return Some(place.shown);
        }
        let (around, name) = path.rsplit_once('.')?;
        // A value that a map takes over from another one, written in place: `<<: { home: stories }`.
        if let Some(place) = places.get(&format!("{around}.<<.{name}")) {
            return Some(place.shown);
        }
        path = around;
    }
}

/// The lines of each entry of a YAML document whose path `keep` takes, from the line of its key to the last line of
/// its value, both counted from 1: what a line that is changed shows of the entry, written in block style on lines of
/// its own or in flow style on a line it shares with what is around it. The path is the entry's keys, as
/// [`Problem::path`] writes them, a list's elements by their number. An entry the reader cannot follow, under a key
/// that is not plain text, is left out; a document that cannot be read gives what was found before the problem.
///
/// [`Problem::path`]: jukelet_core::config::Problem::path
pub fn entry_lines(text: &str, keep: &dyn Fn(&[String]) -> bool) -> Vec<(u64, u64)> {
    use serde_saphyr::granit_parser::StructureStyle;
    /// A map or a list being read, with the path and the first line of the entry it is the value of, and whether it
    /// is written in flow style, its end a character on the line of its last value.
    enum Inside {
        /// A map, and the key read whose value is next, with the line it is on.
        Map(Option<(String, u64)>),
        /// A list, with the number of its next element.
        List(usize),
    }
    let mut stack: Vec<(Inside, Vec<String>, u64, bool)> = Vec::new();
    let mut lines = Vec::new();
    // The last line a value read so far ends on.
    let mut last = 0u64;
    // How deep the reader is in a key that is a map or a list.
    let mut in_key = 0usize;
    for parsed in Parser::new_from_str(text) {
        let Ok((event, span)) = parsed else { break };
        let line = |marker: &Marker| marker.line() as u64;
        let (scalar, opens) = match &event {
            Event::Scalar(value, ..) => (Some(value.to_string()), None),
            Event::Alias(..) => (Some("?".to_owned()), None),
            Event::MappingStart(style, ..) => (
                None,
                Some((Inside::Map(None), *style == StructureStyle::Flow)),
            ),
            Event::SequenceStart(style, ..) => (
                None,
                Some((Inside::List(0), *style == StructureStyle::Flow)),
            ),
            Event::MappingEnd | Event::SequenceEnd => {
                if in_key > 0 {
                    in_key -= 1;
                    continue;
                }
                let Some((_, path, first, flow)) = stack.pop() else {
                    continue;
                };
                if flow {
                    last = last.max(line(&span.end));
                }
                if keep(&path) {
                    lines.push((first, last));
                }
                continue;
            }
            _ => continue,
        };
        if in_key > 0 {
            in_key += usize::from(opens.is_some());
            continue;
        }
        let (path, first) = match stack.last_mut() {
            Some((Inside::Map(key @ None), ..)) => {
                // A key: its value is next.
                match scalar {
                    Some(name) => {
                        last = last.max(line(&span.end));
                        *key = Some((name, line(&span.start)));
                    }
                    None => {
                        *key = Some(("?".to_owned(), line(&span.start)));
                        in_key = 1;
                    }
                }
                continue;
            }
            Some((Inside::Map(key @ Some(_)), path, ..)) => {
                let (name, first) = key.take().unwrap_or_default();
                let mut path = path.clone();
                path.push(name);
                (path, first)
            }
            Some((Inside::List(next), path, ..)) => {
                let mut path = path.clone();
                path.push(next.to_string());
                *next += 1;
                (path, line(&span.start))
            }
            None => (Vec::new(), line(&span.start)),
        };
        match opens {
            Some((inside, flow)) => stack.push((inside, path, first, flow)),
            None => {
                last = last.max(line(&span.end));
                if keep(&path) {
                    lines.push((first, last));
                }
            }
        }
    }
    lines
}

/// Where every value of a YAML document starts, by the keys that lead to it, as [`Problem::path`] writes
/// them: `screens.stories.placements.sam.item`. Elements of a list are counted from 0. Lines and columns
/// count from 1.
///
/// The reader that fills the model does not say where a value was, so the text is gone through once more for
/// that, and only when a document has problems. What this does not follow (a key that is not plain text, an
/// alias, also one that a map takes its entries from) is left out, and a problem there is shown at what is
/// around it.
///
/// [`Problem::path`]: jukelet_core::config::Problem::path
fn places(text: &str) -> BTreeMap<String, Place> {
    /// What the walk is inside of.
    enum Inside {
        /// A map; `true` while its next node is a key.
        Map(bool),
        /// A list, with the number of its next element.
        List(usize),
        /// A key that is itself a map or a list: nothing in it has a path.
        Key,
    }
    let mut places = BTreeMap::new();
    let mut inside: Vec<Inside> = Vec::new();
    let mut path: Vec<String> = Vec::new();
    // Where the key of the value at hand is.
    let mut key_at = None;

    for parsed in Parser::new_from_str(text) {
        // The document was read once already; if this reader gives up, what it found so far still helps.
        let Ok((event, span)) = parsed else { break };
        let (opens, closes, name) = match &event {
            Event::MappingStart(..) => (Some(Inside::Map(true)), false, None),
            Event::SequenceStart(..) => (Some(Inside::List(0)), false, None),
            Event::MappingEnd | Event::SequenceEnd => (None, true, None),
            Event::Scalar(value, ..) => (None, false, Some(value.to_string())),
            Event::Alias(..) => (None, false, None),
            _ => continue,
        };

        if closes {
            let closed = inside.pop();
            if matches!(closed, Some(Inside::Key)) {
                // The end of a key that was a map or a list, or of something inside one.
                if !matches!(inside.last(), Some(Inside::Key)) {
                    path.push("?".into());
                }
                continue;
            }
        } else {
            match inside.last_mut() {
                Some(Inside::Key) => {
                    if opens.is_some() {
                        inside.push(Inside::Key);
                    }
                    continue;
                }
                Some(Inside::Map(key)) if *key => {
                    *key = false;
                    key_at = Some(span.start);
                    match (name, opens) {
                        (_, Some(_)) => inside.push(Inside::Key),
                        (name, None) => path.push(name.unwrap_or_else(|| "?".into())),
                    }
                    continue;
                }
                Some(Inside::List(next)) => {
                    path.push(next.to_string());
                    *next += 1;
                    key_at = None;
                }
                Some(Inside::Map(_)) | None => {}
            }
            if !path.is_empty() {
                let at = |marker: Marker| (marker.line() as u64, marker.col() as u64 + 1);
                let below = |key: &Marker| opens.is_some() || span.start.line() > key.line();
                let key = key_at.take();
                let shown = at(key.filter(below).unwrap_or(span.start));
                let key = key.map(at);
                places.entry(path.join(".")).or_insert(Place { key, shown });
            }
            if let Some(opened) = opens {
                inside.push(opened);
                continue;
            }
        }
        // A value is complete: its key or its number is behind, and a map awaits its next key.
        path.pop();
        if let Some(Inside::Map(key)) = inside.last_mut() {
            *key = true;
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::{entry_lines, place, places, visible};

    /// The lines of an entry run from its key's to its value's last, written in block style or on a line in flow style.
    #[test]
    fn entry_lines_run_from_the_key_to_the_last_of_the_value() {
        let text = "\
screens:
  stories:
    behaviours:
      profiles:
        dad:
          core.next: group
          core.sort: name
        mia: { core.next: artist }
    placements:
      radio: { label: Radio, behaviours: { profiles: { dad: { core.next: group } } } }
      list: [ { dad: x }, { mia: y } ]
";
        let dad = |path: &[String]| path.last().is_some_and(|key| key == "dad");
        assert_eq!(entry_lines(text, &dad), [(5, 7), (10, 10), (11, 11)]);
        let mia = |path: &[String]| path.last().is_some_and(|key| key == "mia");
        assert_eq!(entry_lines(text, &mia), [(8, 8), (11, 11)]);
        let radio = |path: &[String]| path == ["screens", "stories", "placements", "radio"];
        assert_eq!(entry_lines(text, &radio), [(10, 10)]);
        let stories = |path: &[String]| path == ["screens", "stories"];
        assert_eq!(entry_lines(text, &stories), [(2, 11)]);
    }

    /// What steers a terminal or the direction of text is shown as its escape, and the rest as it is: concealing and
    /// clearing sequences, a carriage return, a newline, DEL, a C1 control and an override of the direction.
    #[test]
    fn what_steers_a_terminal_is_shown_escaped() {
        assert!(matches!(
            visible("Classic tales, ÄÖ 🦊"),
            std::borrow::Cow::Borrowed(_)
        ));
        assert_eq!(
            visible("Tales\u{1b}[8m\r\n\u{1b}[2J\u{7f}\u{9b}\u{202e}txt.exe"),
            "Tales\\u{1b}[8m\\u{d}\\u{a}\\u{1b}[2J\\u{7f}\\u{9b}\\u{202e}txt.exe"
        );
        assert_eq!(visible("a\u{2066}b\u{2069}"), "a\\u{2066}b\\u{2069}");
    }

    #[test]
    fn places_follow_lists_block_texts_and_merged_maps() {
        let text = "\
a:
  - one
  - { b: two }
  -
    - three
text: |
  first line
folded:
  >-
  words
base: &base { home: gone }
copy:
  <<: *base
  name: C
inline:
  <<: { home: gone }
? [odd, key]
: value
after: last
";
        let found = places(text);
        let at = |path: &str| found.get(path).map(|place| place.shown);
        // Elements of a list are counted from 0.
        assert_eq!(at("a"), Some((1, 1)));
        assert_eq!(at("a.0"), Some((2, 5)));
        assert_eq!(at("a.1.b"), Some((3, 10)));
        assert_eq!(at("a.2.0"), Some((5, 7)));
        // A text in block style is shown at its key, as a map is.
        assert_eq!(at("text"), Some((6, 1)));
        assert_eq!(at("folded"), Some((8, 1)));
        // What a map takes over in place is found; what it takes over through an alias is not, and the
        // problem is shown at the map.
        assert_eq!(place(&found, "inline.home"), Some((16, 15)));
        assert_eq!(place(&found, "copy.home"), Some((12, 1)));
        assert_eq!(place(&found, "copy.name"), Some((14, 9)));
        // A key that is not plain text does not stop the walk.
        assert_eq!(at("after"), Some((19, 8)));
        assert_eq!(place(&found, "nothing.like.it"), None);
    }
}
