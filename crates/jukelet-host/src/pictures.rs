//! The image service of a node (ADR 0022): the pictures that tiles show as icons, read and decoded off the node's
//! thread.
//!
//! The node asks for a picture when it draws a tile that shows one, and when a configuration names it. A thread
//! of the service reads the file and decodes it; until it has, and for good when it cannot, the tile is drawn with
//! what stands in for the picture, and the node draws it again when the picture comes. The node's thread reads no
//! file and decodes nothing, so a large, broken or slow picture cannot hold up a press.
//!
//! A picture is a file below the folder of the configuration, which the path names relative to it; a path that
//! leads out of the folder, also through a link, is refused. A file is read whole, up to [`MOST_BYTES`]; it must
//! be PNG or JPEG of at most [`LONGEST_SIDE`] pixels a side and [`MOST_PIXELS`] in all, and is kept scaled down to
//! [`kept_side`]. The pictures in use are looked at again every [`LOOK`], so that a file replaced on disk under the
//! same name is shown, and one that could not be read is tried again; a file whose size and time are as they were
//! is read again only every [`FULL_LOOK`]th look.
//!
//! The artwork of an item (NF-OFF-3) is had as its source says: fetched from its address with the node's HTTP
//! client, within that client's limits, or the bytes its source handed over. It is kept in the node's cache, which
//! gives it while the source cannot, after a restart too, and is decoded with the same limits as a file. It is not
//! looked at again while the node runs: asked for again in the same run, it is taken from the cache first. At most
//! [`ARTWORKS`] are kept decoded, those drawn longest ago forgotten first; one that failed is kept, to be asked for
//! again after a wait that grows.

use crate::cache::Cache;
use jukelet_core::config::Config;
use jukelet_domain::id::ItemId;
use jukelet_domain::tile::{Icon, ImageRef};
use jukelet_render::{LARGEST_TILE, Limits, Picture, decode, icon_side};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

/// The largest file that is read as a picture.
pub const MOST_BYTES: u64 = 8 * 1024 * 1024;
/// The longest side of a picture that is decoded, in pixels.
pub const LONGEST_SIDE: u32 = 4096;
/// The most pixels of a picture that is decoded: 16 megapixels, more than a phone's camera takes today.
pub const MOST_PIXELS: u64 = 16 * 1024 * 1024;
/// The limits of what is decoded, as the renderer's decoder takes them.
const LIMITS: Limits = Limits {
    longest_side: LONGEST_SIDE,
    most_pixels: MOST_PIXELS,
};

/// The longest side of a picture as it is kept: the largest square an icon takes on the largest tile a host draws
/// (`jukelet_render::LARGEST_TILE`, 512 pixels), as the renderer says (307 pixels), so that no tile needs it
/// larger. A smaller picture is kept as it is.
pub fn kept_side() -> u16 {
    icon_side(LARGEST_TILE)
}
/// How many pictures of items are fetched at once, each on a thread of its own: a bound of their own, apart from
/// what a source counts of the requests it makes of its service, as the pictures come from where the source said
/// they are and not from the source.
pub const ARTWORK_FETCHES: usize = 4;

/// How many pictures of items are kept decoded: those of the tiles shown last. A list of many entries with artwork
/// would otherwise keep them all, and a decoded picture takes hundreds of kilobytes.
pub const ARTWORKS: usize = 64;

/// The most minutes a picture of an item that keeps failing waits before it is asked for again.
const RETRIED_AFTER_AT_MOST: u32 = 60;

/// How the artwork of an item is had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    /// From its address on the network.
    Url(String),
    /// From the cache, and from its address when the cache has none: a picture fetched before in this run.
    KeptOr(String),
    /// The bytes its source handed over.
    Bytes(Vec<u8>),
    /// From the cache alone, as its source cannot give it now.
    Kept(&'static str),
}

/// How often the pictures in use are read again.
pub const LOOK: Duration = Duration::from_secs(5);

/// The pictures that the placements of a configuration show, the slots of its templates (on the screens of the
/// library, on the screens the node makes, and those of the profiles' own templates), the profiles that its station
/// can show on the active-profile widget, and the icons its behaviours give items (`core.icon`).
pub fn in_config(config: &Config) -> BTreeSet<ImageRef> {
    let placements = (config.screens.values())
        .flat_map(|screen| screen.placements())
        .filter_map(|placement| placement.icon.as_ref());
    let selectable = || (config.stations.iter()).flat_map(|station| station.profiles.selectable());
    let profiles = selectable().filter_map(|profile| profile.icon.as_ref());
    let of_profiles = selectable().flat_map(|profile| {
        let slotted = profile.screens.slotted.values().flatten();
        slotted.chain(profile.screens.slots.iter().flatten())
    });
    let slots = (config.screens.values())
        .flat_map(|screen| screen.slots())
        .chain(&config.household_slots)
        .chain(of_profiles)
        .filter_map(|slot| slot.icon.as_ref());
    placements
        .chain(slots)
        .chain(profiles)
        .chain(config.behaviours.icons())
        .filter_map(|icon| match icon {
            Icon::Picture { image, .. } => Some(image.clone()),
            Icon::Emoji(_) | Icon::Character(_) => None,
        })
        .collect()
}

/// Reads and decodes a picture as the node does, on the thread that calls it, and keeps it at [`kept_side`]; or
/// says why it cannot be shown. `jukelet config check` uses it to say so before a node runs.
pub fn read(folder: &Path, image: &ImageRef) -> Result<Picture, String> {
    let ImageRef::File(path) = image else {
        return Err("the artwork of an item is had from its source, not read from a file".into());
    };
    match read_file(folder, path, Seen::default(), true) {
        Outcome::Read { picture, .. } => Ok(picture),
        Outcome::Failed { reason, .. } => Err(reason),
        Outcome::Same { .. } | Outcome::Retry => {
            unreachable!("a file read in full and never seen is read, or not")
        }
    }
}

/// How a picture is named for a person.
pub fn name(image: &ImageRef) -> String {
    match image {
        ImageRef::File(path) => format!("the icon file '{path}'"),
        ImageRef::Artwork(item) => format!("the artwork of the item {item}"),
    }
}

/// Why a picture was not read when the thread that reads pictures stopped.
const STOPPED: &str = "the thread that reads pictures stopped";

/// Every how many looks the pictures in use are read in full, whatever their size and time say: once a minute.
pub const FULL_LOOK: u32 = 12;

/// What a file looked like when it was last read: its size and the time it was last written, as the file system
/// says them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

/// What was seen of a file when it was last read: its stamp, and a digest of its bytes if they were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Seen {
    stamp: Option<Stamp>,
    digest: Option<u64>,
}

/// What the service knows of a picture.
enum Known {
    /// Asked for and not read yet.
    Reading,
    /// Read: the picture, a number that changes whenever the picture does, and what was seen of the file.
    Read {
        picture: Rc<Picture>,
        number: u64,
        seen: Seen,
    },
    /// It cannot be had, and why; with what was seen of the file.
    Failed { reason: String, seen: Seen },
}

impl Known {
    fn seen(&self) -> Seen {
        match self {
            Known::Reading => Seen::default(),
            Known::Read { seen, .. } | Known::Failed { seen, .. } => *seen,
        }
    }
}

/// A picture to read: where it is, what was seen of it last, and whether to read it whatever its stamp says.
struct Job {
    image: ImageRef,
    /// The folder of a picture file; none for an item's artwork.
    folder: Option<PathBuf>,
    seen: Seen,
    full: bool,
    /// How an item's artwork is had, and the cache that keeps it.
    artwork: Option<(Origin, Option<Cache>)>,
}

/// What became of a job.
enum Outcome {
    /// A picture of an item that could not be had is asked for again: its tiles are to be drawn again.
    Retry,
    /// The picture is as it was; what was seen of the file now.
    Same {
        seen: Seen,
    },
    Read {
        picture: Picture,
        seen: Seen,
    },
    Failed {
        reason: String,
        seen: Seen,
    },
}

/// The thread that reads pictures, and the two ends the node keeps of it.
struct Worker {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<(ImageRef, Outcome)>,
}

/// A change in what a picture looks like on its tiles.
pub(crate) struct Changed {
    pub(crate) image: ImageRef,
    /// The number of the picture it had before, whose drawn tiles are no longer of use.
    pub(crate) before: Option<u64>,
}

/// The pictures of a node.
pub(crate) struct Pictures {
    /// The folder that paths are relative to; without one no picture file is read.
    folder: Option<PathBuf>,
    known: BTreeMap<ImageRef, Known>,
    /// The pictures the configuration names, which are kept and read again; others are forgotten.
    in_use: BTreeSet<ImageRef>,
    worker: Option<Worker>,
    /// The pictures handed to the worker and not answered yet. A picture is not asked for again while it is here,
    /// so that a file system that stopped answering does not pile up jobs (found by the review of B4).
    outstanding: BTreeSet<ImageRef>,
    /// Answers taken from the worker while waiting, and not handed on yet.
    answered: Vec<(ImageRef, Outcome)>,
    /// Time since the pictures were last read again, and how many looks there were.
    since_look: Duration,
    looks: u32,
    next_number: u64,
    /// The cache that keeps the artwork of items.
    cache: Option<Cache>,
    /// The artwork of items asked for, the oldest first, so that no more than [`ARTWORKS`] are kept.
    artworks: std::collections::VecDeque<ImageRef>,
    /// The numbers of pictures of items that were forgotten, whose drawn tiles are no longer of use.
    forgotten: Vec<u64>,
    /// The pictures of items that could not be had and are asked for again, with why they could not: said again
    /// only when the reason changes.
    retried: BTreeMap<ImageRef, String>,
    /// The pictures of items that failed, with how many times in a row and the look at which they are asked for
    /// again.
    failures: BTreeMap<ImageRef, (u32, u32)>,
    /// The pictures of items asked for in a way their source no longer gives, whose answers are dropped.
    stale: BTreeSet<ImageRef>,
    /// The items whose artwork was had in this run: asked for again, after the bound forgot it, it is taken from the
    /// cache first, as is one the cache kept from a run before.
    had: BTreeSet<ItemId>,
    /// How many jobs were handed to the worker, for the tests.
    #[cfg(test)]
    jobs: usize,
}

impl Pictures {
    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            known: BTreeMap::new(),
            in_use: BTreeSet::new(),
            worker: None,
            outstanding: BTreeSet::new(),
            answered: Vec::new(),
            since_look: Duration::ZERO,
            looks: 0,
            next_number: 0,
            cache: None,
            artworks: Default::default(),
            forgotten: Vec::new(),
            retried: BTreeMap::new(),
            failures: BTreeMap::new(),
            stale: BTreeSet::new(),
            had: BTreeSet::new(),
            #[cfg(test)]
            jobs: 0,
        }
    }

    /// Keeps the artwork of items in `cache`.
    pub(crate) fn use_cache(&mut self, cache: Cache) {
        self.cache = Some(cache);
    }

    /// Forgets the artwork of an item that could not be had, as its source described it again, and has its tiles
    /// drawn again, which asks for it.
    pub(crate) fn renew(&mut self, item: ItemId) {
        let image = ImageRef::Artwork(item);
        match self.known.get(&image) {
            Some(Known::Failed { .. }) => self.forget_failed(image),
            // What is being read was asked for the old way: its answer is dropped and the picture asked for again.
            Some(Known::Reading) => {
                self.stale.insert(image);
            }
            _ => {}
        }
    }

    /// Asks again at once for the artwork of items that could not be had, as when the network is back.
    pub(crate) fn renew_failed(&mut self) {
        let failed: Vec<ImageRef> = (self.known.iter())
            .filter(|(image, known)| {
                matches!(image, ImageRef::Artwork(_)) && matches!(known, Known::Failed { .. })
            })
            .map(|(image, _)| image.clone())
            .collect();
        for image in failed {
            self.forget_failed(image);
        }
    }

    /// Forgets a picture of an item that failed, and how often it did, and has its tiles drawn again, which asks for
    /// it.
    fn forget_failed(&mut self, image: ImageRef) {
        self.known.remove(&image);
        self.failures.remove(&image);
        self.artworks.retain(|asked| *asked != image);
        self.answered.push((image, Outcome::Retry));
    }

    /// Forgets the decoded pictures of items drawn longest ago while more than [`ARTWORKS`] are kept. Only decoded
    /// pictures take room worth bounding: one being read is not forgotten, as its answer would find nothing to change
    /// and its tiles would stay without it, and one that failed stays, so that it is asked for again (found by the
    /// reviews of A3's artwork).
    fn bound_artworks(&mut self) {
        let known = &self.known;
        let mut decoded = (self.artworks.iter())
            .filter(|asked| matches!(known.get(*asked), Some(Known::Read { .. })))
            .count();
        while decoded > ARTWORKS {
            let known = &self.known;
            let Some(oldest) = (self.artworks.iter())
                .position(|asked| matches!(known.get(asked), Some(Known::Read { .. })))
            else {
                break;
            };
            if let Some(old) = self.artworks.remove(oldest)
                && let Some(Known::Read { number, .. }) = self.known.remove(&old)
            {
                self.forgotten.push(number);
            }
            decoded -= 1;
        }
    }

    /// How the artwork of an item is had: from the cache first when it was had before in this run, as after the bound
    /// forgot it, so that it is not fetched again (found by the review of A3's artwork), and when the cache kept it in
    /// a run before, so that a start does not fetch what it has (D230). One kept in a run before is taken only if it
    /// was fetched from the same address less than [`LIVES`](crate::cache::LIVES) ago ([`Cache::has_artwork_from`]): a
    /// start fetches a cover at a new address, and one that changed at the same address shows once the cache lets go
    /// of the one it kept, with its item's lifetime, or that long after it was fetched.
    fn origin(&self, item: ItemId, origin: Origin) -> Origin {
        let kept = |url: &str| {
            (self.cache.as_ref()).is_some_and(|cache| cache.has_artwork_from(item, Some(url)))
        };
        match origin {
            Origin::Url(url) if self.had.contains(&item) || kept(&url) => Origin::KeptOr(url),
            other => other,
        }
    }

    /// Whether the artwork of the item was had in this run.
    #[cfg(test)]
    fn had(&self, item: ItemId) -> bool {
        self.had.contains(&item)
    }

    /// Whether the service knows the picture: read, being read, or failed.
    pub(crate) fn knows(&self, image: &ImageRef) -> bool {
        self.known.contains_key(image)
    }

    /// Asks for the artwork of an item, had as `origin` says, unless the service knows it. When more than
    /// [`ARTWORKS`] are kept decoded, those drawn longest ago are forgotten ([`Pictures::bound_artworks`]); their
    /// tiles ask for them again when they are drawn.
    pub(crate) fn ask_artwork(&mut self, item: ItemId, origin: Origin) {
        let image = ImageRef::Artwork(item);
        if self.known.contains_key(&image) {
            return;
        }
        let origin = self.origin(item, origin);
        let cache = self.cache.clone();
        self.send(Job {
            image: image.clone(),
            folder: None,
            seen: Seen::default(),
            full: true,
            artwork: Some((origin, cache)),
        });
        self.artworks.push_back(image);
        self.bound_artworks();
    }

    /// The picture, with its number, if it has been read. A picture the service does not know yet is asked for.
    pub(crate) fn get(&mut self, image: &ImageRef) -> Option<(Rc<Picture>, u64)> {
        // The artwork of a tile drawn now is the last to be forgotten.
        if let ImageRef::Artwork(_) = image
            && let Some(at) = self.artworks.iter().position(|asked| asked == image)
            && at + 1 < self.artworks.len()
            && let Some(used) = self.artworks.remove(at)
        {
            self.artworks.push_back(used);
        }
        match self.known.get(image) {
            Some(Known::Read {
                picture, number, ..
            }) => Some((picture.clone(), *number)),
            Some(_) => None,
            // The node asks for an item's artwork itself, as it knows how it is had.
            None if matches!(image, ImageRef::Artwork(_)) => None,
            None => {
                self.ask(image, Seen::default(), true);
                None
            }
        }
    }

    /// The numbers of the pictures of items forgotten since the last call: the tiles drawn with them are of no use.
    pub(crate) fn take_forgotten(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.forgotten)
    }

    /// Says which pictures the configuration names: those not read yet are asked for, so that a screen opened
    /// later finds them read, and those it no longer names are forgotten.
    pub(crate) fn use_only(&mut self, images: BTreeSet<ImageRef>) {
        self.known
            .retain(|image, _| images.contains(image) || matches!(image, ImageRef::Artwork(_)));
        for image in &images {
            if !self.known.contains_key(image) {
                self.ask(image, Seen::default(), true);
            }
        }
        self.in_use = images;
    }

    /// Lets time pass. Every [`LOOK`] the pictures in use are looked at again: a file whose size and time are as
    /// they were is not read, one that changed is read and decoded again if its bytes changed, and every
    /// [`FULL_LOOK`]th look reads every file whatever its stamp says.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.since_look += elapsed;
        if self.since_look < LOOK {
            return;
        }
        self.since_look = Duration::ZERO;
        self.looks += 1;
        let full = self.looks.is_multiple_of(FULL_LOOK);
        // The artwork of an item that could not be had is forgotten and its tiles drawn again, which asks for it
        // again: it is shown once its source, the network or the server is back (NF-OFF-5). It is asked a minute
        // after it first failed, and then after twice as long each time, up to an hour, as no failure tells for sure
        // that it will last: a portal's page, a server that throttles, one that answers it has none (found by the
        // reviews of A3's artwork).
        if full {
            // A picture asked for again and not drawn since needs nothing kept of it.
            let known = &self.known;
            self.retried.retain(|image, _| known.contains_key(image));
            self.failures.retain(|image, _| known.contains_key(image));
            let (failures, looks) = (&self.failures, self.looks);
            let failed: Vec<ImageRef> = (self.known.iter())
                .filter(|(image, known)| {
                    matches!(image, ImageRef::Artwork(_))
                        && matches!(known, Known::Failed { .. })
                        && failures.get(*image).is_none_or(|(_, due)| *due <= looks)
                })
                .map(|(image, _)| image.clone())
                .collect();
            for image in failed {
                if let Some(Known::Failed { reason, .. }) = self.known.remove(&image) {
                    self.retried.insert(image.clone(), reason);
                }
                self.artworks.retain(|asked| *asked != image);
                // Its tiles are drawn again, which asks for it.
                self.answered.push((image, Outcome::Retry));
            }
        }
        let again: Vec<(ImageRef, Seen)> = (self.in_use.iter())
            .filter_map(|image| match self.known.get(image) {
                Some(known @ (Known::Read { .. } | Known::Failed { .. })) => {
                    Some((image.clone(), known.seen()))
                }
                Some(Known::Reading) | None => None,
            })
            .collect();
        for (image, seen) in again {
            self.ask(&image, seen, full);
        }
    }

    /// Waits until every picture asked for has been answered, or until `timeout` has passed; says whether all
    /// were. The answers are kept for [`Pictures::take`]. For tests and benchmarks only.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn wait(&mut self, timeout: Duration) -> bool {
        let until = std::time::Instant::now() + timeout;
        while !self.outstanding.is_empty() {
            let Some(worker) = &self.worker else { break };
            let left = until.saturating_duration_since(std::time::Instant::now());
            match worker.done.recv_timeout(left) {
                Ok(answer) => {
                    self.outstanding.remove(&answer.0);
                    self.answered.push(answer);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        true
    }

    /// How many pictures are being read.
    #[cfg(test)]
    pub(crate) fn outstanding(&self) -> usize {
        self.outstanding.len()
    }

    /// Takes what the worker has answered, without waiting, and returns the pictures whose look changed, with
    /// lines for the log: a picture that cannot be shown, and one that can now.
    pub(crate) fn take(&mut self) -> (Vec<Changed>, Vec<String>) {
        let mut answers = std::mem::take(&mut self.answered);
        let mut gone = false;
        if let Some(worker) = &self.worker {
            loop {
                match worker.done.try_recv() {
                    Ok(answer) => {
                        self.outstanding.remove(&answer.0);
                        answers.push(answer);
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        gone = true;
                        break;
                    }
                }
            }
        }
        if gone {
            self.lost();
            answers.append(&mut self.answered);
        }
        let mut changed = Vec::new();
        let mut log = Vec::new();
        for (image, outcome) in answers {
            if !matches!(outcome, Outcome::Retry) && self.stale.remove(&image) {
                self.forget_failed(image);
                continue;
            }
            if let ImageRef::Artwork(_) = image {
                match &outcome {
                    Outcome::Failed { .. } => {
                        let times = self.failures.get(&image).map_or(0, |(times, _)| *times) + 1;
                        let minutes = (1u32 << (times - 1).min(6)).min(RETRIED_AFTER_AT_MOST);
                        let due = self.looks + FULL_LOOK * minutes;
                        self.failures.insert(image.clone(), (times, due));
                    }
                    Outcome::Read { .. } => {
                        self.failures.remove(&image);
                        if let ImageRef::Artwork(item) = image {
                            self.had.insert(item);
                        }
                    }
                    Outcome::Same { .. } | Outcome::Retry => {}
                }
            }
            // A picture the configuration no longer names is not kept.
            if matches!(outcome, Outcome::Retry) {
                changed.push(Changed {
                    image,
                    before: None,
                });
                continue;
            }
            let Some(known) = self.known.get_mut(&image) else {
                continue;
            };
            let before = match known {
                Known::Read { number, .. } => Some(*number),
                _ => None,
            };
            let failed_before = match known {
                Known::Failed { reason, .. } => Some(reason.clone()),
                _ => self.retried.remove(&image),
            };
            match outcome {
                Outcome::Retry => {}
                // Looked at again and found as it was; what was seen of it is kept for the next look.
                Outcome::Same { seen: now } => match known {
                    Known::Read { seen, .. } | Known::Failed { seen, .. } => *seen = now,
                    Known::Reading => {}
                },
                Outcome::Read { picture, seen } => {
                    self.next_number += 1;
                    *known = Known::Read {
                        picture: Rc::new(picture),
                        number: self.next_number,
                        seen,
                    };
                    if failed_before.is_some() {
                        log.push(format!("{}: the picture can be shown now", name(&image)));
                    }
                    changed.push(Changed { image, before });
                }
                Outcome::Failed { reason, seen } => {
                    if failed_before.as_ref() != Some(&reason) {
                        log.push(format!(
                            "{}: the picture cannot be shown, and its tiles show what stands in for it: {reason}",
                            name(&image)
                        ));
                    }
                    *known = Known::Failed { reason, seen };
                    if before.is_some() {
                        changed.push(Changed { image, before });
                    }
                }
            }
        }
        self.bound_artworks();
        (changed, log)
    }

    /// Asks for a picture file of the configuration.
    fn ask(&mut self, image: &ImageRef, seen: Seen, full: bool) {
        let Some(folder) = self.folder.clone() else {
            self.known.entry(image.clone()).or_insert(Known::Reading);
            let reason = "this node reads no picture files: it was started without the folder of its \
                          configuration";
            let seen = Seen::default();
            (self.answered).push((
                image.clone(),
                Outcome::Failed {
                    reason: reason.into(),
                    seen,
                },
            ));
            return;
        };
        self.send(Job {
            image: image.clone(),
            folder: Some(folder),
            seen,
            full,
            artwork: None,
        });
    }

    /// Hands a job to the worker, which is started when the first job comes, unless the picture is being read.
    fn send(&mut self, mut job: Job) {
        let image = job.image.clone();
        self.known.entry(image.clone()).or_insert(Known::Reading);
        if self.outstanding.contains(&image) {
            return;
        }
        let failed = |reason: String| Outcome::Failed {
            reason,
            seen: Seen::default(),
        };
        // A thread that stopped is found when a job cannot be handed to it; a new one is started and handed the
        // job, once.
        for _ in 0..2 {
            if self.worker.is_none() {
                match start() {
                    Ok(worker) => self.worker = Some(worker),
                    Err(error) => {
                        let reason =
                            format!("no thread to read pictures could be started: {error}");
                        self.answered.push((image.clone(), failed(reason)));
                        return;
                    }
                }
            }
            let Some(worker) = &self.worker else { return };
            match worker.jobs.send(job) {
                Ok(()) => {
                    self.outstanding.insert(image.clone());
                    #[cfg(test)]
                    {
                        self.jobs += 1;
                    }
                    return;
                }
                Err(mpsc::SendError(back)) => {
                    job = back;
                    self.lost();
                }
            }
        }
        self.answered.push((image.clone(), failed(STOPPED.into())));
    }

    /// The thread that reads pictures is gone, which only a fault outside the decoders can cause. A picture it had
    /// not read yet is answered as failed, and every picture it was asked for is asked for again at the next look,
    /// by a new thread; a picture that was read keeps what it shows until then (found by the review of B4: a picture
    /// asked for while the thread was gone stayed unread for good).
    fn lost(&mut self) {
        self.worker = None;
        for image in std::mem::take(&mut self.outstanding) {
            if matches!(self.known.get(&image), Some(Known::Reading)) {
                let seen = Seen::default();
                let reason = STOPPED.into();
                self.answered
                    .push((image, Outcome::Failed { reason, seen }));
            }
        }
    }
}

/// Starts the threads that read pictures: one for the files of the configuration and [`ARTWORK_FETCHES`] for the
/// artwork of items, which may wait for the network as long as the node's HTTP client lets it, so that a changed icon
/// is not held up behind covers that take their time (found by the review of A3's artwork). Those of the artwork are
/// handed their jobs by the first and end after it. Both end when the node drops its end of the jobs; nobody waits
/// for them, so that a file system or a server that stopped answering cannot hold the program when it ends.
fn start() -> std::io::Result<Worker> {
    let (jobs, inbox) = mpsc::channel::<Job>();
    let (outbox, done) = mpsc::channel();
    let (fetches, fetched) = mpsc::channel::<Job>();
    // The artwork is fetched on a few threads at once, as the pictures of a screen come from a server each: a slow
    // answer holds up one of them, not all. Without any thread of its own it is read on the first one, as the files
    // are.
    let fetched = std::sync::Arc::new(std::sync::Mutex::new(fetched));
    let started = (0..ARTWORK_FETCHES).filter(|number| {
        let (fetched, fetcher) = (fetched.clone(), outbox.clone());
        std::thread::Builder::new()
            .name(format!("jukelet-artwork-{number}"))
            .spawn(move || {
                loop {
                    // One thread waits for the next job at a time; the others fetch meanwhile.
                    let job = match fetched.lock() {
                        Ok(fetched) => fetched.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = job else { return };
                    let outcome = answer(&job.image, job.folder, job.seen, job.full, job.artwork);
                    if fetcher.send((job.image, outcome)).is_err() {
                        return;
                    }
                }
            })
            .is_ok()
    });
    let fetches = (started.count() > 0).then_some(fetches);
    std::thread::Builder::new()
        .name("jukelet-pictures".into())
        .spawn(move || {
            while let Ok(job) = inbox.recv() {
                let job = match (&job.image, &fetches) {
                    (ImageRef::Artwork(_), Some(fetches)) => match fetches.send(job) {
                        Ok(()) => continue,
                        Err(mpsc::SendError(back)) => back,
                    },
                    _ => job,
                };
                let outcome = answer(&job.image, job.folder, job.seen, job.full, job.artwork);
                if outbox.send((job.image, outcome)).is_err() {
                    return;
                }
            }
        })?;
    Ok(Worker { jobs, done })
}

/// Reads a picture as its job says.
fn answer(
    image: &ImageRef,
    folder: Option<PathBuf>,
    seen: Seen,
    full: bool,
    artwork: Option<(Origin, Option<Cache>)>,
) -> Outcome {
    match (image, folder, artwork) {
        (ImageRef::File(path), Some(folder), _) => read_file(&folder, path, seen, full),
        // A fault in fetching or keeping a picture must not take its thread, and with it every picture, along; the
        // picture is asked for again later (found by the reviews of A3's artwork).
        (ImageRef::Artwork(item), _, Some((origin, cache))) => {
            catch_unwind(AssertUnwindSafe(|| {
                read_artwork(*item, origin, cache.as_ref())
            }))
            .unwrap_or_else(|_| Outcome::Failed {
                reason: "reading it failed".into(),
                seen: Seen::default(),
            })
        }
        _ => Outcome::Failed {
            reason: "the picture was asked for without saying where it is".into(),
            seen: Seen::default(),
        },
    }
}

/// Reads and decodes the picture file at `path` below `folder`. Unless `full`, a file whose stamp is the one
/// `seen` is not read, and one whose bytes have the digest `seen` is not decoded.
fn read_file(folder: &Path, path: &str, seen: Seen, full: bool) -> Outcome {
    let (opened, metadata) = match open(folder, path) {
        Ok(opened) => opened,
        Err(reason) => {
            let seen = Seen::default();
            return Outcome::Failed { reason, seen };
        }
    };
    let stamp = Some(Stamp {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    });
    if !full && seen.stamp.is_some() && seen.stamp == stamp {
        return Outcome::Same { seen };
    }
    let bytes = match contents(opened, &metadata) {
        Ok(bytes) => bytes,
        Err(reason) => {
            let seen = Seen {
                stamp,
                digest: None,
            };
            return Outcome::Failed { reason, seen };
        }
    };
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let digest = Some(hasher.finish());
    let now = Seen { stamp, digest };
    if seen.digest.is_some() && seen.digest == digest {
        return Outcome::Same { seen: now };
    }
    decoded(&bytes, now)
}

/// Decodes a picture's bytes and keeps it at [`kept_side`].
fn decoded(bytes: &[u8], seen: Seen) -> Outcome {
    // A decoder that panics on a broken file must not take the thread, and with it every picture, along.
    match catch_unwind(AssertUnwindSafe(|| decode(bytes, &LIMITS))) {
        Ok(Ok(picture)) => Outcome::Read {
            picture: picture.fit_within(kept_side()),
            seen,
        },
        Ok(Err(reason)) => Outcome::Failed {
            reason: reason.to_string(),
            seen,
        },
        Err(_) => Outcome::Failed {
            reason: "the decoder failed on this file".into(),
            seen,
        },
    }
}

/// Has the artwork of an item as `origin` says, keeping what it fetched or was handed in `cache`, and taking it from
/// `cache` when it cannot be had otherwise.
fn read_artwork(item: ItemId, origin: Origin, cache: Option<&Cache>) -> Outcome {
    let kept = || cache.and_then(|cache| cache.artwork(item));
    let mut from = None;
    let had = match origin {
        Origin::KeptOr(url) => match kept() {
            Some(bytes) => return decoded(&bytes, Seen::default()),
            None => return read_artwork(item, Origin::Url(url), cache),
        },
        Origin::Url(url) => {
            let fetched = crate::http::fetch(&url)
                .map_err(|error| format!("it cannot be fetched from {url}: {error}"));
            from = Some(url);
            fetched
        }
        Origin::Bytes(bytes) => Ok(bytes),
        Origin::Kept(why) => Err(why.into()),
    };
    let reason = match had {
        Ok(bytes) => match decoded(&bytes, Seen::default()) {
            read @ Outcome::Read { .. } => {
                // Only a picture is kept: bytes that are none, as a page a portal answers with, would take the place
                // of the cover the cache has. A picture that cannot be kept is shown all the same; the node says
                // why, once.
                if let Some(cache) = cache {
                    cache.keep_artwork(item, &bytes, from.as_deref());
                }
                return read;
            }
            Outcome::Failed { reason, .. } => format!("what was had is no picture: {reason}"),
            other => return other,
        },
        Err(failed) => failed,
    };
    match kept() {
        Some(bytes) => decoded(&bytes, Seen::default()),
        None => Outcome::Failed {
            reason: format!("{reason}, and the cache has none"),
            seen: Seen::default(),
        },
    }
}

/// Opens the file at `path` below `folder`, if it is a plain file there, and says what the file system says of it.
///
/// The path is resolved, following links, and checked to stay inside the folder; links that stay inside it are
/// allowed. On Unix the resolved path is then opened from a handle of the folder one name at a time, following no
/// link and waiting for no writer (`openat` with `O_NOFOLLOW`, and `O_NONBLOCK` for the file): a folder on the way,
/// or the file, swapped for a link after the check makes the opening fail instead of leading out of the folder, and
/// a named pipe swapped in is not waited on (found by the review of B4). The open file itself then says whether it
/// is a plain file and how large it is, so what is read is what was decided on.
///
/// On other systems (Windows, which the project neither builds nor tests) the resolved path is checked and then
/// opened by its name, following links and reparse points: a folder swapped for one between the check and the
/// opening leads out of the folder, which needs the right to write in the folder of the configuration.
fn open(folder: &Path, path: &str) -> Result<(std::fs::File, std::fs::Metadata), String> {
    // Validation refuses such paths; a caller of [`read`] may not have validated.
    let leaves = Path::new(path).is_absolute()
        || path.starts_with('/')
        || path.contains('\\')
        || path.split('/').any(|part| part == "..");
    if leaves {
        return Err("the path leads out of the folder of the configuration".into());
    }
    let folder = folder
        .canonicalize()
        .map_err(|error| format!("the folder of the configuration cannot be read: {error}"))?;
    let file = match folder.join(path).canonicalize() {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("there is no such file".into());
        }
        Err(error) => return Err(format!("the file cannot be read: {error}")),
    };
    let Ok(inside) = file.strip_prefix(&folder) else {
        return Err(format!(
            "the file is outside the folder of the configuration ({}), through a link",
            folder.display()
        ));
    };
    let opened = open_below(&folder, inside)?;
    let metadata = opened
        .metadata()
        .map_err(|error| format!("the file cannot be read: {error}"))?;
    if !metadata.is_file() {
        return Err("it is not a file".into());
    }
    Ok((opened, metadata))
}

/// Opens `inside`, a path without links, below `folder`, one name at a time from a handle of the folder, following
/// no link and waiting for no writer.
#[cfg(unix)]
pub(crate) fn open_below(folder: &Path, inside: &Path) -> Result<std::fs::File, String> {
    use nix::fcntl::{OFlag, open, openat};
    use nix::sys::stat::Mode;
    use std::path::Component;

    let unreadable = |error: nix::Error| format!("the file cannot be read: {error}");
    let moved = "the file or a folder on its way changed while it was opened";
    let names: Vec<&std::ffi::OsStr> = (inside.components())
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(String::from(moved)),
        })
        .collect::<Result<_, _>>()?;
    let Some((last, folders)) = names.split_last() else {
        return Err("it is not a file".into());
    };
    let directory = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC;
    let mut at = open(folder, directory, Mode::empty()).map_err(unreadable)?;
    for name in folders {
        at = openat(&at, *name, directory | OFlag::O_NOFOLLOW, Mode::empty()).map_err(|error| {
            match error {
                nix::Error::ELOOP | nix::Error::ENOTDIR | nix::Error::ENOENT => moved.to_owned(),
                error => unreadable(error),
            }
        })?;
    }
    let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
    let file = openat(&at, *last, flags, Mode::empty()).map_err(|error| match error {
        nix::Error::ELOOP | nix::Error::ENOENT => moved.to_owned(),
        error => unreadable(error),
    })?;
    Ok(std::fs::File::from(file))
}

/// Opens `inside` below `folder` by its name. Without the flags of Unix a file that is not plain is refused before
/// it is opened, and links and reparse points are followed (see [`open`]).
#[cfg(not(unix))]
pub(crate) fn open_below(folder: &Path, inside: &Path) -> Result<std::fs::File, String> {
    let file = folder.join(inside);
    let unreadable = |error: std::io::Error| format!("the file cannot be read: {error}");
    if !std::fs::symlink_metadata(&file)
        .map_err(unreadable)?
        .is_file()
    {
        return Err("it is not a file".into());
    }
    std::fs::File::open(&file).map_err(unreadable)
}

/// The bytes of an opened file, if it is not too large.
fn contents(opened: std::fs::File, metadata: &std::fs::Metadata) -> Result<Vec<u8>, String> {
    if metadata.len() > MOST_BYTES {
        return Err(too_large(metadata.len()));
    }
    // The file may grow while it is read; no more than the limit is taken.
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    opened
        .take(MOST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("the file cannot be read: {error}"))?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(too_large(bytes.len() as u64));
    }
    Ok(bytes)
}

fn too_large(bytes: u64) -> String {
    format!(
        "the file has {} KiB, and a picture file has at most {} MiB",
        bytes.div_ceil(1024),
        MOST_BYTES / 1024 / 1024
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of a test, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("jukelet-pictures-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// No link on the way is followed when a file is opened, so that a file or a folder swapped for a link after the
    /// path was checked is not read (found by the review of B4: a folder swapped for a link to elsewhere let a
    /// picture outside the folder be read).
    #[cfg(unix)]
    #[test]
    fn no_link_is_followed_when_a_file_is_opened() {
        use std::os::unix::fs::symlink;
        let scratch = Scratch::new("open");
        let folder = &scratch.0;
        std::fs::create_dir_all(folder.join("real")).unwrap();
        std::fs::write(folder.join("real/a.png"), b"x").unwrap();
        symlink(folder.join("real/a.png"), folder.join("real/link.png")).unwrap();
        symlink(folder.join("real"), folder.join("linked")).unwrap();
        assert!(open_below(folder, Path::new("real/a.png")).is_ok());
        for path in ["real/link.png", "linked/a.png"] {
            let refused = open_below(folder, Path::new(path)).unwrap_err();
            assert!(
                refused.contains("changed while it was opened"),
                "{path}: {refused}"
            );
        }
        // A link that stays inside the folder is resolved before the file is opened, and is allowed.
        assert!(open(folder, "linked/a.png").is_ok());
    }

    /// A path that leads out of the folder is said to, whoever calls without validating it.
    #[test]
    fn a_path_out_of_the_folder_is_named_as_such() {
        let folder = std::env::temp_dir();
        for path in ["../a.png", "/etc/a.png", "tiles/../../a.png"] {
            let reason = read(&folder, &ImageRef::File(path.into())).unwrap_err();
            assert_eq!(
                reason, "the path leads out of the folder of the configuration",
                "{path}"
            );
        }
    }

    /// A thread that stopped, which only a fault outside the decoders can cause.
    fn stopped() -> Worker {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, done) = mpsc::channel::<(ImageRef, Outcome)>();
        drop((inbox, outbox));
        Worker { jobs, done }
    }

    fn png(shade: u8) -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, 8, 8);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[shade, 1, 2, 255].repeat(64))
            .unwrap();
        writer.finish().unwrap();
        file
    }

    /// A picture asked for while the thread that reads pictures has stopped, and before anything noticed, is read by
    /// a new thread; so is one whose job the stopped thread had (found by the review of B4: such a picture stayed
    /// unread for good).
    #[test]
    fn a_picture_asked_for_after_the_thread_stopped_is_read() {
        let scratch = Scratch::new("stopped");
        std::fs::write(scratch.0.join("a.png"), png(0)).unwrap();
        std::fs::write(scratch.0.join("b.png"), png(9)).unwrap();
        let (a, b) = (
            ImageRef::File("a.png".into()),
            ImageRef::File("b.png".into()),
        );
        let read = |pictures: &Pictures, image: &ImageRef| {
            matches!(pictures.known.get(image), Some(Known::Read { .. }))
        };
        let mut pictures = Pictures::new(Some(scratch.0.clone()));
        pictures.use_only(BTreeSet::from([a.clone()]));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(read(&pictures, &a));

        // The thread stops; a configuration names a new picture before anything noticed.
        pictures.worker = Some(stopped());
        pictures.use_only(BTreeSet::from([a.clone(), b.clone()]));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(read(&pictures, &b) && read(&pictures, &a));

        // The thread stops with a job outstanding: the picture is asked for again at the next look.
        pictures.worker = Some(stopped());
        pictures.outstanding.insert(b.clone());
        pictures.known.insert(b.clone(), Known::Reading);
        pictures.take();
        assert!(matches!(pictures.known.get(&b), Some(Known::Failed { .. })));
        pictures.advance(LOOK);
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(read(&pictures, &b));
    }

    /// A picture is not asked for again while it is being read: looks that come faster than a slow file system
    /// answers leave one job per picture, not one per look (found by the review of B4: a thousand looks left a
    /// thousand jobs).
    #[test]
    fn a_picture_being_read_is_not_asked_for_again() {
        let scratch = Scratch::new("jobs");
        let image = ImageRef::File("a.png".into());
        let mut pictures = Pictures::new(Some(scratch.0.clone()));
        // Known as read, so that every look asks for it again, and with nobody taking the answers.
        pictures.known.insert(
            image.clone(),
            Known::Failed {
                reason: String::new(),
                seen: Seen::default(),
            },
        );
        pictures.in_use = BTreeSet::from([image]);
        for _ in 0..1000 {
            pictures.advance(LOOK);
        }
        assert_eq!(pictures.jobs, 1);
        assert!(pictures.wait(Duration::from_secs(20)));
        assert_eq!(pictures.outstanding(), 0);
        // Answered, it is asked for again at the next look.
        pictures.take();
        pictures.advance(LOOK);
        assert_eq!(pictures.jobs, 2);
    }

    /// A PNG file of one pixel.
    fn dot() -> Vec<u8> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[10, 20, 30, 255]).unwrap();
        writer.finish().unwrap();
        file
    }

    #[test]
    fn artwork_that_cannot_be_fetched_is_taken_from_the_cache_and_said_when_the_cache_has_none() {
        let folder = std::env::temp_dir().join(format!("jukelet-artwork-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = Cache::open(&folder).unwrap();
        let item = ItemId::derive(&"radio".parse().unwrap(), "trojka");
        // An address nothing answers at: the node's client refuses this machine's own addresses.
        let away = || Origin::Url("https://127.0.0.1:9/logo.png".into());
        match read_artwork(item, away(), Some(&cache)) {
            Outcome::Failed { reason, .. } => {
                assert!(reason.contains("the cache has none"), "{reason}")
            }
            _ => panic!("nothing to show"),
        }
        // Handed over by its source: kept, and then had from the cache while the address does not answer.
        assert!(matches!(
            read_artwork(item, Origin::Bytes(dot()), Some(&cache)),
            Outcome::Read { .. }
        ));
        assert_eq!(cache.artwork(item), Some(dot()));
        assert!(matches!(
            read_artwork(item, away(), Some(&cache)),
            Outcome::Read { .. }
        ));
        assert!(matches!(
            read_artwork(item, Origin::Kept("away"), Some(&cache)),
            Outcome::Read { .. }
        ));
        // Bytes that are no picture do not take the place of the picture the cache has, which is shown.
        assert!(matches!(
            read_artwork(item, Origin::Bytes(b"not a picture".to_vec()), Some(&cache)),
            Outcome::Read { .. }
        ));
        assert_eq!(cache.artwork(item), Some(dot()));
        assert!(matches!(
            read_artwork(item, Origin::Bytes(b"not a picture".to_vec()), None),
            Outcome::Failed { .. }
        ));
        assert!(matches!(
            read_artwork(item, away(), None),
            Outcome::Failed { .. }
        ));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn no_more_artwork_is_kept_decoded_than_the_bound() {
        let mut pictures = Pictures::new(None);
        let source = "radio".parse().unwrap();
        let ask =
            |pictures: &mut Pictures, numbers: std::ops::Range<usize>, origin: fn() -> Origin| {
                for number in numbers {
                    let item = ItemId::derive(&source, &number.to_string());
                    pictures.ask_artwork(item, origin());
                }
                assert!(pictures.wait(Duration::from_secs(20)));
                pictures.take();
            };
        // Pictures that failed are kept, to be asked for again.
        ask(&mut pictures, 0..4, || Origin::Kept("away"));
        ask(&mut pictures, 4..ARTWORKS + 10, || Origin::Bytes(dot()));
        assert_eq!(pictures.known.len(), ARTWORKS + 4);
        assert!(pictures.knows(&ImageRef::Artwork(ItemId::derive(&source, "0"))));
        // Of the decoded ones, the first asked for are those forgotten.
        assert!(!pictures.knows(&ImageRef::Artwork(ItemId::derive(&source, "4"))));
        assert!(pictures.knows(&ImageRef::Artwork(ItemId::derive(&source, "10"))));
    }

    #[test]
    fn artwork_that_keeps_failing_is_asked_for_again_after_ever_longer_waits() {
        let mut pictures = Pictures::new(None);
        let item = ItemId::derive(&"radio".parse().unwrap(), "away");
        let image = ImageRef::Artwork(item);
        // How many minutes pass, a full look each, until the failed picture is asked for again.
        let waited = |pictures: &mut Pictures| {
            pictures.ask_artwork(item, Origin::Kept("away"));
            assert!(pictures.wait(Duration::from_secs(20)));
            pictures.take();
            let mut minutes = 0;
            while pictures.knows(&image) {
                for _ in 0..FULL_LOOK {
                    pictures.advance(LOOK);
                }
                minutes += 1;
                assert!(
                    minutes <= RETRIED_AFTER_AT_MOST,
                    "asked for again within an hour"
                );
            }
            pictures.take();
            minutes
        };
        let waits: Vec<u32> = (0..8).map(|_| waited(&mut pictures)).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
        // Unless its source says another way to have it.
        pictures.ask_artwork(item, Origin::Kept("away"));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        pictures.renew(item);
        assert!(!pictures.knows(&image));
    }

    #[test]
    fn the_artwork_of_a_tile_drawn_now_is_forgotten_last() {
        let mut pictures = Pictures::new(None);
        let source = "radio".parse().unwrap();
        let item = |number: usize| ItemId::derive(&source, &number.to_string());
        for number in 0..ARTWORKS {
            pictures.ask_artwork(item(number), Origin::Bytes(dot()));
        }
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(pictures.get(&ImageRef::Artwork(item(0))).is_some());
        pictures.ask_artwork(item(ARTWORKS), Origin::Bytes(dot()));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(pictures.knows(&ImageRef::Artwork(item(0))));
        assert!(!pictures.knows(&ImageRef::Artwork(item(1))));
    }

    #[test]
    fn failed_artwork_is_asked_for_again_at_once_when_renewed_and_a_stale_answer_is_dropped() {
        let mut pictures = Pictures::new(None);
        let source = "radio".parse().unwrap();
        let away = ItemId::derive(&source, "away");
        let moved = ItemId::derive(&source, "moved");
        pictures.ask_artwork(away, Origin::Kept("away"));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        // The network is back: asked for again without its wait.
        pictures.renew_failed();
        assert!(!pictures.knows(&ImageRef::Artwork(away)));
        // A picture being read when its source says another way to have it: the answer is dropped.
        pictures.ask_artwork(moved, Origin::Bytes(dot()));
        pictures.renew(moved);
        assert!(pictures.wait(Duration::from_secs(20)));
        let (changed, _) = pictures.take();
        assert!(!pictures.knows(&ImageRef::Artwork(moved)));
        assert!(
            changed
                .iter()
                .any(|change| change.image == ImageRef::Artwork(away))
        );
        let (changed, _) = pictures.take();
        assert!(
            changed
                .iter()
                .any(|change| change.image == ImageRef::Artwork(moved)),
            "its tiles are drawn again"
        );
    }

    #[test]
    fn artwork_had_in_this_run_is_taken_from_the_cache_first() {
        let folder = std::env::temp_dir().join(format!("jukelet-had-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let cache = Cache::open(&folder).unwrap();
        let mut pictures = Pictures::new(None);
        pictures.use_cache(cache.clone());
        let item = ItemId::derive(&"radio".parse().unwrap(), "trojka");
        pictures.ask_artwork(item, Origin::Bytes(dot()));
        assert!(pictures.wait(Duration::from_secs(20)));
        pictures.take();
        assert!(pictures.had(item));
        // Forgotten and asked for again by its address: from the cache, without fetching it.
        let url = || Origin::Url("https://covers.example/trojka.png".into());
        assert!(matches!(pictures.origin(item, url()), Origin::KeptOr(_)));
        assert!(matches!(
            read_artwork(
                item,
                Origin::KeptOr("https://127.0.0.1:9/logo.png".into()),
                Some(&cache)
            ),
            Outcome::Read { .. }
        ));
        // An item not had in this run is fetched, unless the cache kept it in a run before, from the same address.
        let other = ItemId::derive(&"radio".parse().unwrap(), "other");
        assert!(matches!(pictures.origin(other, url()), Origin::Url(_)));
        let mut restarted = Pictures::new(None);
        restarted.use_cache(cache.clone());
        assert!(!restarted.had(item));
        assert!(
            matches!(restarted.origin(item, url()), Origin::Url(_)),
            "handed over, not had from the address"
        );
        cache.keep_artwork(item, &dot(), Some("https://covers.example/trojka.png"));
        assert!(matches!(restarted.origin(item, url()), Origin::KeptOr(_)));
        let moved = Origin::Url("https://covers.example/new.png".into());
        assert!(matches!(restarted.origin(item, moved), Origin::Url(_)));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
