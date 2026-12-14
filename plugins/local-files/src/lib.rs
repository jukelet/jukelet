//! The local-files source: audio files in a folder on the node (F-SRC-2).
//!
//! The folder is the catalogue. A folder is an item to open and an audio file an item to play, offered as a
//! local file (ADR 0015). An item's identifier is its path below the root, with `/` between the parts, in Unicode's
//! composed form (NFC), so it stays the same for as long as the file is not moved; a path as a Mac stores it, with
//! accents apart, finds the item too, which then answers with the composed identifier.
//!
//! A file is audio if its extension says so, which also gives its encoding as far as the extension tells it. Its
//! title, artist, length and picture come from its tags, read with Symphonia's format readers and read again when the
//! file changes (row C5 of the plan for milestone 0.1); a file without tags is named by its file name.
//!
//! The source offers the tree of its folders too ([`tree`]).

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::TreeProvider;
use jukelet_plugin_api::types::{
    Artwork, Encoding, Error, ExternalId, Item, ItemKind, ItemPage, LocalFile, Page, Picture,
    PlayableForm,
};
mod settings;
mod tags;
pub mod tree;

pub use settings::{SETTINGS_SCHEMA, SettingsDocument};

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Extensions of the files offered as audio, in lower case.
const AUDIO: [&str; 8] = ["aac", "flac", "m4a", "m4b", "mp3", "ogg", "opus", "wav"];

/// A source that offers the audio files below one folder.
#[derive(Debug, Clone)]
pub struct LocalFiles {
    root: PathBuf,
    /// The tags of the files read so far, with the time and the size they were read at: a file whose time or size
    /// changed is read again.
    tags: RefCell<HashMap<PathBuf, Read>>,
}

/// How many files' tags are kept before all are dropped and read again as they are needed.
const KEPT: usize = 4096;

/// The tags of one file, as read.
#[derive(Debug, Clone)]
struct Read {
    modified: Option<SystemTime>,
    /// When the file's contents or metadata last changed, where the system says, which a tagger that keeps the
    /// modification time does not hide.
    changed: Option<(i64, i64)>,
    size: u64,
    tags: Option<tags::Tags>,
}

impl LocalFiles {
    /// A source over `root`. The folder is read on every call, so files added later appear without a restart.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            tags: RefCell::new(HashMap::new()),
        }
    }

    /// The media folder as it is on disk. One that is not there is out of reach rather than empty: a drive or a
    /// share that is not mounted yet, or for a while, takes away no item that was described before it went.
    fn root(&self) -> Result<PathBuf, Error> {
        self.root
            .canonicalize()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Error::Unreachable(
                    format!("the media folder {} is not there", self.root.display()),
                ),
                _ => failure(&self.root, &error),
            })
    }

    /// The place on disk that an identifier names. Nothing outside the root has an identifier: not a path with
    /// `..`, not an absolute path, and not a link that leads out of the root. And a file has one identifier
    /// only: on a file system that ignores case, `stories` opens `Stories`, but it is not its identifier.
    ///
    /// An identifier is in Unicode's composed form (NFC), and each of its parts names the entry of its folder whose
    /// name is the same in that form: macOS stores "ó" as "o" and an accent, and a configuration names it as one
    /// letter, and both are the same name.
    fn locate(&self, id: &str) -> Result<PathBuf, Error> {
        let relative = Path::new(id);
        let plain = !id.is_empty()
            && relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        if !plain || id.contains('\\') {
            return Err(Error::NotFound);
        }
        let root = self.root()?;
        let mut on_disk = root.clone();
        for part in relative.components() {
            let name = part.as_os_str().to_str().ok_or(Error::NotFound)?;
            let entry = entry_named(&on_disk, name, &root)?.ok_or(Error::NotFound)?;
            on_disk.push(entry);
        }
        let path = on_disk
            .canonicalize()
            .map_err(|error| failure(relative, &error))?;
        let visible = relative
            .components()
            .all(|part| !hidden(part.as_os_str().to_str()));
        let offered = path.is_dir() || is_audio(&path);
        // The path as walked, not as resolved: a link inside the root is described as the listing describes it.
        if path.starts_with(&root) && visible && offered {
            Ok(on_disk)
        } else {
            Err(Error::NotFound)
        }
    }

    /// The items directly inside a folder, in the order people expect: by name, ignoring case, with numbers
    /// compared as numbers.
    fn list(&self, folder: &Path, parent: Option<&str>) -> Result<Vec<Item>, Error> {
        let names = self.names(folder)?;
        Ok(self.describe_all(folder, parent, &names))
    }

    /// What a folder offers, by name in composed form and as stored, in the order people expect. Entries that are
    /// one name in composed form are one item, the one [`entry_named`] takes too. Tags kept of files no longer there
    /// are dropped.
    fn names(&self, folder: &Path) -> Result<Vec<(String, String)>, Error> {
        let root = self.root()?;
        let mut names = Vec::new();
        for entry in folder.read_dir().map_err(|error| failure(folder, &error))? {
            let entry = entry.map_err(|error| failure(folder, &error))?;
            // A name that is not Unicode cannot be an identifier; such a file is not offered.
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if offered(&entry.path(), &name, &root) {
                names.push((composed(&name), name));
            }
        }
        names.sort_by(|(a, stored_a), (b, stored_b)| {
            natural(a, b).then_with(|| standing(stored_a, stored_b))
        });
        names.dedup_by(|later, kept| later.0 == kept.0);
        let mut cache = self.tags.borrow_mut();
        cache.retain(|path, _| path.parent() != Some(folder) || path.exists());
        // Files reached only by `get`, or in folders deleted whole, are not dropped above; a bound keeps them few.
        if cache.len() > KEPT {
            cache.clear();
        }
        Ok(names)
    }

    fn describe_all(
        &self,
        folder: &Path,
        parent: Option<&str>,
        names: &[(String, String)],
    ) -> Vec<Item> {
        let items = names.iter().map(|(name, stored)| {
            let id = match parent {
                Some(parent) => format!("{parent}/{name}"),
                None => name.clone(),
            };
            self.describe(id, &folder.join(stored))
        });
        items.collect()
    }
}

/// The folders an item's identifier names above it, the nearest first: `Bajki/Straszne` and `Bajki` for
/// `Bajki/Straszne/01.mp3`. The media folder itself is not an item, so an item at its top has none.
fn ancestors(id: &str) -> Vec<String> {
    let mut ancestors = Vec::new();
    let mut rest = id;
    while let Some((parent, _)) = rest.rsplit_once('/') {
        ancestors.push(parent.to_owned());
        rest = parent;
    }
    ancestors
}

impl LocalFiles {
    /// An item as the folder and the file's tags describe it. A file is named by its tag's title, or else by its name
    /// without its extension; a folder by all of its name ("Vol. 2").
    fn describe(&self, id: String, path: &Path) -> Item {
        let folder = path.is_dir();
        let tags = if folder { None } else { self.tags_of(path) };
        let name = if folder {
            path.file_name()
        } else {
            path.file_stem()
        };
        let named = composed(name.and_then(|name| name.to_str()).unwrap_or(&id));
        let tags = tags.unwrap_or_default();
        let number = tags.number();
        let ancestors = ancestors(&id);
        Item {
            title: tags.title.unwrap_or(named),
            external: id,
            subtitle: tags.artist,
            duration_ms: tags.duration.map(|duration| duration.as_millis() as u64),
            artwork: tags.picture.then_some(Artwork::FromSource),
            playable: !folder,
            has_children: folder
                && has_entries(
                    path,
                    &self
                        .root
                        .canonicalize()
                        .unwrap_or_else(|_| self.root.clone()),
                ),
            kind: Some(if folder {
                ItemKind::Folder
            } else {
                ItemKind::File
            }),
            number,
            released: None,
            policy: Default::default(),
            cache_for: None,
            ancestors,
        }
    }

    /// The tags of a file, read again when the file's time or size changed since they were read.
    fn tags_of(&self, path: &Path) -> Option<tags::Tags> {
        let metadata = path.metadata().ok()?;
        let (modified, size) = (metadata.modified().ok(), metadata.len());
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            Some((metadata.ctime(), metadata.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let changed = None;
        let mut cache = self.tags.borrow_mut();
        if let Some(read) = cache.get(path)
            && read.modified == modified
            && read.changed == changed
            && read.size == size
        {
            return read.tags.clone();
        }
        let tags = tags::read(path);
        cache.insert(
            path.to_path_buf(),
            Read {
                modified,
                changed,
                size,
                tags: tags.clone(),
            },
        );
        tags
    }
}

impl Source for LocalFiles {
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        let root = self.root()?;
        self.list(&root, None)
    }

    fn get(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        let path = self.locate(&id)?;
        Ok(self.describe(identifier(&id), &path))
    }

    /// The cursor is the index of the first item of the page.
    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        let path = self.locate(&id)?;
        // Only the page asked for is described, so that a large folder's tags are not all read for one page.
        let children = if path.is_dir() {
            self.names(&path)?
        } else {
            Vec::new()
        };
        let (start, end) = tree::window(&page, children.len())?;
        Ok(ItemPage {
            items: self.describe_all(&path, Some(&identifier(&id)), &children[start..end]),
            next: (end < children.len()).then(|| end.to_string()),
        })
    }

    fn forms(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        let path = self.locate(&id)?;
        if path.is_dir() {
            return Ok(Vec::new());
        }
        let encoding = encoding_of(&path);
        match path.into_os_string().into_string() {
            Ok(path) => Ok(vec![PlayableForm::LocalFile(LocalFile { path, encoding })]),
            // The root itself is not Unicode, so the file cannot be named to an output.
            Err(_) => Err(Error::InvalidConfiguration(
                "the path of the media folder is not Unicode".into(),
            )),
        }
    }

    /// The picture a file carries in its tags; a folder, or a file without one, has none.
    fn artwork(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        let path = self.locate(&id)?;
        if path.is_dir() || !self.tags_of(&path).is_some_and(|tags| tags.picture) {
            return Err(Error::NotFound);
        }
        // Read again from the file: pictures are not kept, as they may be large.
        let picture = tags::picture(&path).ok_or(Error::NotFound)?;
        Ok(Picture {
            media_type: picture.media_type.into(),
            bytes: picture.bytes,
        })
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

/// How a file is stored, as far as its extension tells (`docs/plugin-api.md`, section 14). An Ogg file holds
/// Vorbis or Opus and an MP4 file AAC or ALAC, and a WAV file may hold more than plain samples, so their codec is
/// not named.
fn encoding_of(path: &Path) -> Encoding {
    let extension = path.extension().and_then(|extension| extension.to_str());
    let (container, codec) = match extension.map(str::to_lowercase).as_deref() {
        Some("aac") => ("adts", Some("aac")),
        Some("flac") => ("flac", Some("flac")),
        Some("m4a" | "m4b") => ("mp4", None),
        Some("mp3") => ("mp3", Some("mp3")),
        Some("ogg") => ("ogg", None),
        Some("opus") => ("ogg", Some("opus")),
        Some("wav") => ("wav", None),
        _ => return Encoding::default(),
    };
    Encoding {
        container: Some(container.into()),
        codec: codec.map(Into::into),
    }
}

/// Whether a folder has anything this source offers.
fn has_entries(folder: &Path, root: &Path) -> bool {
    let Ok(entries) = folder.read_dir() else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        name.to_str()
            .is_some_and(|name| offered(&entry.path(), name, root))
    })
}

/// An item's identifier as the source writes it: its parts joined by `/`, in composed form, whatever form and
/// separators it was asked with.
fn identifier(id: &str) -> String {
    let parts: Vec<&str> = (Path::new(id).components())
        .filter_map(|part| part.as_os_str().to_str())
        .collect();
    composed(&parts.join("/"))
}

/// A name in Unicode's composed form (NFC), in which identifiers are. Most names are in it already, which a quick
/// look tells without composing them.
fn composed(name: &str) -> String {
    use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};
    match is_nfc_quick(name.chars()) {
        IsNormalized::Yes => name.to_owned(),
        _ => name.nfc().collect(),
    }
}

/// The entry of a folder that a listing offers under `name` in composed form, as stored; of several, the one the
/// listing takes ([`standing`]). Case counts: on a file system that ignores it, `stories` does not name `Stories`.
fn entry_named(folder: &Path, name: &str, root: &Path) -> Result<Option<String>, Error> {
    let wanted = composed(name);
    let mut found = Vec::new();
    for entry in folder.read_dir().map_err(|error| failure(folder, &error))? {
        let entry = entry.map_err(|error| failure(folder, &error))?;
        let Ok(stored) = entry.file_name().into_string() else {
            continue;
        };
        // A name stored as it is asked for is the same at once; others are composed, which a name already composed,
        // as most are, costs only a quick look.
        let same = stored == name || stored == wanted || composed(&stored) == wanted;
        if same && offered(&entry.path(), &stored, root) {
            found.push(stored);
        }
    }
    found.sort_by(|a, b| standing(a, b));
    Ok(found.into_iter().next())
}

/// Whether a folder offers an entry: one not hidden, inside the root, and a folder or an audio file. A link that
/// leads out of the root is not offered, and its file is not read.
fn offered(path: &Path, name: &str, root: &Path) -> bool {
    let inside = path.canonicalize().is_ok_and(|path| path.starts_with(root));
    inside && !hidden(Some(name)) && (path.is_dir() || is_audio(path))
}

/// Of entries that are one name in composed form, which stands for it: the one stored composed, then the first as
/// people order names.
fn standing(a: &str, b: &str) -> Ordering {
    let apart = |name: &str| composed(name) != name;
    apart(a).cmp(&apart(b)).then_with(|| natural(a, b))
}

fn is_audio(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    path.is_file()
        && extension.is_some_and(|extension| AUDIO.contains(&extension.to_lowercase().as_str()))
}

/// Files and folders that start with a dot are housekeeping of the system or of other programs.
fn hidden(name: Option<&str>) -> bool {
    name.is_none_or(|name| name.starts_with('.'))
}

fn failure(path: &Path, error: &io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Error::NotFound,
        _ => Error::Other(format!("{}: {error}", path.display())),
    }
}

/// Compares names as a person would: ignoring case, and "2" before "10".
fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |digits: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut text = String::new();
                    while let Some(digit) = digits.next_if(char::is_ascii_digit) {
                        text.push(digit);
                    }
                    text.trim_start_matches('0').to_owned()
                };
                let (x, y) = (number(&mut left), number(&mut right));
                let order = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                left.next();
                right.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_as_people_expect() {
        let mut names = vec![
            "Track 10", "track 2", "Track 1", "żaba", "Zebra", "2", "10", "01", "Track 02",
        ];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            names,
            [
                "01", "2", "10", "Track 1", "Track 02", "track 2", "Track 10", "Zebra", "żaba"
            ]
        );
    }
}
