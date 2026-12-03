//! The persistent cache of what sources said of their items (NF-OFF-3, D43): a folder `cache` in the state folder,
//! with a file for each item in `items`, so that the tiles of library screens have the titles and the forms their
//! sources gave them when the sources cannot be reached, after a restart too.
//!
//! The cache may be deleted, whole or file by file, without losing anything a listener did: what is missing is asked
//! of the sources again. A description is kept for [`LIVES`], as the plugin contract gives no lifetime of its own yet,
//! and is written again only when it changed or half its life has gone, so that the minute's sweep (D20) does not
//! wear the card of a board. The folder is kept under its bound by dropping the files that were used least recently
//! first: a file is used when it is written or read.

use jukelet_domain::id::ItemId;
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::playback::{Encoding, Form, Scheme};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The name of the cache's folder in the state folder (ADR 0028, D43).
pub const FOLDER: &str = "cache";
/// How large the cache may grow (D43).
pub const BOUND: u64 = 256 * 1024 * 1024;
/// How long a description is kept without its source saying it again (D43).
pub const LIVES: Duration = Duration::from_secs(30 * 24 * 3600);

/// The cache in its folder.
#[derive(Debug, Clone)]
pub struct Cache {
    items: PathBuf,
    bound: u64,
    /// Whether a failure to write was said and no write has succeeded since.
    said: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Cache {
    /// Opens the cache in `folder`, made if it is not there, bounded to [`BOUND`].
    pub fn open(folder: &Path) -> Result<Self, String> {
        let items = folder.join("items");
        fs::create_dir_all(&items).map_err(|error| {
            format!(
                "the cache folder {} cannot be made: {error}",
                items.display()
            )
        })?;
        let cache = Self {
            items,
            bound: BOUND,
            said: Default::default(),
        };
        cache.trim();
        Ok(cache)
    }

    /// The same cache, bounded to `bound` bytes.
    pub fn bounded(self, bound: u64) -> Self {
        Self { bound, ..self }
    }

    fn file(&self, id: ItemId) -> PathBuf {
        self.items.join(format!("{id}.json"))
    }

    /// What the cache holds of an item at `now`, if it holds it and its life is not over; a file that cannot be read,
    /// or whose life is over, is removed. A description kept at a time after `now`, as a board whose clock is behind
    /// sees one, is taken as fresh.
    pub fn item(&self, id: ItemId, now: SystemTime) -> Option<Item> {
        let path = self.file(id);
        let kept = read(&path, id);
        match &kept {
            Some(kept) if !over(kept.kept_s, now) => {
                touch(&path);
                kept.item.to_item(id)
            }
            _ => {
                let _ = fs::remove_file(&path);
                None
            }
        }
    }

    /// Keeps what a source said of an item at `now`, unless the cache holds the same and half its life is not over.
    /// A file that cannot be written is an error that says so; the item is described all the same.
    pub fn keep(&self, item: &Item, now: SystemTime) -> Result<(), String> {
        let path = self.file(item.id);
        let described = Described::of(item);
        if let Some(kept) = read(&path, item.id)
            && kept.item == described
            && !over(
                kept.kept_s + (LIVES.as_secs() / 2) as i64 - LIVES.as_secs() as i64,
                now,
            )
        {
            // Used all the same, for the order in which the bound drops files.
            touch(&path);
            return Ok(());
        }
        let kept = Kept {
            kept_s: seconds(now),
            item: described,
        };
        let text = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
        // Written beside and renamed, so that a power cut leaves the old file or the new one, never half of one.
        let fresh = path.with_extension("json.new");
        let written = fs::File::create(&fresh).and_then(|mut file| {
            file.write_all(&text)?;
            file.sync_all()
        });
        written
            .and_then(|()| fs::rename(&fresh, &path))
            .map_err(|error| {
                format!(
                    "the cache file {} cannot be written: {error}",
                    path.display()
                )
            })?;
        self.said.store(false, std::sync::atomic::Ordering::Relaxed);
        self.trim();
        Ok(())
    }

    /// Whether a failure to write is the first since the last write that succeeded: a folder that cannot be written
    /// is said once, not at every item of every minute's sweep.
    pub fn first_failure(&self) -> bool {
        !self.said.swap(true, std::sync::atomic::Ordering::Relaxed)
    }

    /// Forgets an item its source does not have any more.
    pub fn forget(&self, id: ItemId) {
        let _ = fs::remove_file(self.file(id));
    }

    /// Drops the files not used for a life, as those of items no screen shows any more, and then those used least
    /// recently until the folder is under its bound.
    fn trim(&self) {
        let Ok(entries) = fs::read_dir(&self.items) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                let used = meta.modified().unwrap_or(UNIX_EPOCH);
                Some((used, meta.len(), entry.path()))
            })
            .collect();
        let unused = SystemTime::now().checked_sub(LIVES).unwrap_or(UNIX_EPOCH);
        files.retain(|(used, _, path)| *used >= unused || fs::remove_file(path).is_err());
        let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
        files.sort();
        for (_, size, path) in files {
            if total <= self.bound {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
    }
}

fn seconds(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// Whether a life that began at `kept_s` is over at `now`.
fn over(kept_s: i64, now: SystemTime) -> bool {
    seconds(now).saturating_sub(kept_s) > LIVES.as_secs() as i64
}

fn read(path: &Path, id: ItemId) -> Option<Kept> {
    let text = fs::read(path).ok()?;
    let kept: Kept = serde_json::from_slice(&text).ok()?;
    // A file of another item, renamed by hand, is not this one's.
    (kept.item.id == id.to_string()).then_some(kept)
}

/// Marks a file as used now, for [`Cache::trim`].
fn touch(path: &Path) {
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// A file of the cache.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When the source said it, in seconds since 1970 in UTC, by the node's clock.
    kept_s: i64,
    item: Described,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Described {
    id: String,
    title: String,
    forms: Vec<KeptForm>,
    #[serde(rename = "type")]
    item_type: Option<String>,
    has_children: bool,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "kebab-case")]
enum KeptForm {
    ServiceUri {
        service: String,
        uri: String,
    },
    HttpStream {
        https: bool,
        url: String,
        container: Option<String>,
        codec: Option<String>,
        live: bool,
    },
    LocalFile {
        path: String,
        container: Option<String>,
        codec: Option<String>,
    },
}

impl Described {
    fn of(item: &Item) -> Self {
        let slug = |slug: &Option<jukelet_domain::id::Slug>| slug.as_ref().map(ToString::to_string);
        let forms = (item.forms.iter())
            .map(|form| match form {
                Form::ServiceUri { service, uri } => KeptForm::ServiceUri {
                    service: service.to_string(),
                    uri: uri.clone(),
                },
                Form::HttpStream {
                    scheme,
                    url,
                    encoding,
                    live,
                } => KeptForm::HttpStream {
                    https: *scheme == Scheme::Https,
                    url: url.clone(),
                    container: slug(&encoding.container),
                    codec: slug(&encoding.codec),
                    live: *live,
                },
                Form::LocalFile { path, encoding } => KeptForm::LocalFile {
                    path: path.clone(),
                    container: slug(&encoding.container),
                    codec: slug(&encoding.codec),
                },
            })
            .collect();
        Self {
            id: item.id.to_string(),
            title: item.title.clone(),
            forms,
            item_type: item.item_type.map(|kind| kind.as_str().to_owned()),
            has_children: item.has_children,
        }
    }

    /// The item again; nothing if a word of it is not one the domain takes, as after a change of the program.
    fn to_item(&self, id: ItemId) -> Option<Item> {
        let slug = |text: &Option<String>| match text {
            None => Some(None),
            Some(text) => text.parse().ok().map(Some),
        };
        let encoding = |container: &Option<String>, codec: &Option<String>| {
            Some(Encoding {
                container: slug(container)?,
                codec: slug(codec)?,
            })
        };
        let forms = (self.forms.iter())
            .map(|form| {
                Some(match form {
                    KeptForm::ServiceUri { service, uri } => Form::ServiceUri {
                        service: service.parse().ok()?,
                        uri: uri.clone(),
                    },
                    KeptForm::HttpStream {
                        https,
                        url,
                        container,
                        codec,
                        live,
                    } => Form::HttpStream {
                        scheme: if *https { Scheme::Https } else { Scheme::Http },
                        url: url.clone(),
                        encoding: encoding(container, codec)?,
                        live: *live,
                    },
                    KeptForm::LocalFile {
                        path,
                        container,
                        codec,
                    } => Form::LocalFile {
                        path: path.clone(),
                        encoding: encoding(container, codec)?,
                    },
                })
            })
            .collect::<Option<Vec<Form>>>()?;
        let item_type = match &self.item_type {
            None => None,
            Some(kind) => Some(kind.parse::<ItemType>().ok()?),
        };
        Some(Item {
            id,
            title: self.title.clone(),
            forms,
            item_type,
            has_children: self.has_children,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(test: &str) -> PathBuf {
        let path = std::env::temp_dir()
            .join(format!("jukelet-cache-{}", std::process::id()))
            .join(test);
        let _ = fs::remove_dir_all(&path);
        path
    }

    fn station(title: &str) -> Item {
        Item {
            id: ItemId::derive(&"radio".parse().unwrap(), "trojka"),
            title: title.into(),
            forms: vec![
                Form::HttpStream {
                    scheme: Scheme::Https,
                    url: "https://stream.example/trojka.aac".into(),
                    encoding: Encoding {
                        container: Some("adts".parse().unwrap()),
                        codec: Some("aac".parse().unwrap()),
                    },
                    live: true,
                },
                Form::ServiceUri {
                    service: "spotify".parse().unwrap(),
                    uri: "spotify:album:1".into(),
                },
                Form::LocalFile {
                    path: "a.mp3".into(),
                    encoding: Encoding::default(),
                },
            ],
            item_type: Some(ItemType::Station),
            has_children: false,
        }
    }

    const DAY: Duration = Duration::from_secs(24 * 3600);

    #[test]
    fn an_item_is_kept_and_read_back_as_it_was_until_its_life_is_over() {
        let cache = Cache::open(&folder("kept")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let item = station("Trójka");
        assert_eq!(cache.item(item.id, now), None);
        cache.keep(&item, now).unwrap();
        assert_eq!(cache.item(item.id, now + 29 * DAY), Some(item.clone()));
        // A clock behind, as on a board without a clock module: fresh.
        assert_eq!(cache.item(item.id, UNIX_EPOCH), Some(item.clone()));
        assert_eq!(cache.item(item.id, now + 31 * DAY), None);
        assert!(
            !cache.file(item.id).exists(),
            "a file whose life is over is removed"
        );
    }

    #[test]
    fn the_same_description_is_written_again_only_when_half_its_life_is_gone() {
        let cache = Cache::open(&folder("again")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let item = station("Trójka");
        cache.keep(&item, now).unwrap();
        let written = || read(&cache.file(item.id), item.id).unwrap().kept_s;
        cache.keep(&item, now + DAY).unwrap();
        assert_eq!(written(), seconds(now));
        cache
            .keep(&station("Polskie Radio Trójka"), now + DAY)
            .unwrap();
        assert_eq!(written(), seconds(now + DAY));
        cache
            .keep(&station("Polskie Radio Trójka"), now + 17 * DAY)
            .unwrap();
        assert_eq!(written(), seconds(now + 17 * DAY));
    }

    #[test]
    fn a_file_not_used_for_a_life_is_dropped_when_the_cache_is_opened() {
        let path = folder("unused");
        let cache = Cache::open(&path).unwrap();
        let item = station("Trójka");
        cache.keep(&item, SystemTime::now()).unwrap();
        let file = fs::File::options()
            .write(true)
            .open(cache.file(item.id))
            .unwrap();
        file.set_modified(SystemTime::now() - LIVES - DAY).unwrap();
        let cache = Cache::open(&path).unwrap();
        assert!(!cache.file(item.id).exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_removed_and_the_item_asked_again() {
        let cache = Cache::open(&folder("broken")).unwrap();
        let item = station("Trójka");
        fs::write(cache.file(item.id), b"{ not json").unwrap();
        assert_eq!(cache.item(item.id, SystemTime::now()), None);
        assert!(!cache.file(item.id).exists());
    }

    #[test]
    fn the_folder_is_kept_under_its_bound_by_dropping_what_was_used_least_recently() {
        let mut cache = Cache::open(&folder("bound")).unwrap();
        let now = SystemTime::now();
        let item = |number: u32| Item {
            id: ItemId::derive(&"radio".parse().unwrap(), &number.to_string()),
            ..station(&"x".repeat(300))
        };
        for number in 0..3 {
            cache.keep(&item(number), now).unwrap();
            // Times of use a second apart, which every file system tells apart.
            let file = fs::File::options()
                .write(true)
                .open(cache.file(item(number).id))
                .unwrap();
            file.set_modified(now - Duration::from_secs(10 - u64::from(number)))
                .unwrap();
        }
        // Room for two and a half files of this size.
        let size = fs::metadata(cache.file(item(0).id)).unwrap().len();
        cache = cache.bounded(size * 5 / 2);
        // The first is used again; the second is then the least recently used.
        assert!(cache.item(item(0).id, now).is_some());
        cache.keep(&item(3), now).unwrap();
        let kept: Vec<bool> = (0..4)
            .map(|number| cache.file(item(number).id).exists())
            .collect();
        assert_eq!(kept, [true, false, false, true]);
    }
}
