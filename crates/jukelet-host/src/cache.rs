//! The persistent cache of what sources said of their items (NF-OFF-3, D43): a folder `cache` in the state folder,
//! with a file for each item in `items`, so that the tiles of library screens have the titles and the forms their
//! sources gave them when the sources cannot be reached, after a restart too; and beside it the item's artwork, as
//! its source gave it. Beside them, a file for each node of a source's tree that was listed, its child nodes and
//! entries, so that an exploration screen opens at once as it was, and while its source cannot be reached (F-EXP-9,
//! D117).
//!
//! The cache may be deleted, whole or file by file, without losing anything a listener did: what is missing is asked
//! of the sources again. A description is kept for [`LIVES`], or for as long as its source says if that is less
//! (`cache-for` of the plugin contract, D90), and is written again only when it changed or half its life has gone, so
//! that an item asked for every minute while it is in sight (D20, D230) does not wear the card of a board. What a
//! source says is not to be kept at all is not written, and what the cache held of it is removed; a picture has the
//! lifetime its item has, counted from when it was fetched, and stands for the one at its address, after a restart
//! too, only for [`LIVES`] from then. The folder is kept under its bound by dropping the files
//! that were used least recently first: a file is used when it is written or read, marked so at most once a day.

use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType, Policy};
use jukelet_domain::playback::{Encoding, Form, Scheme};
use jukelet_domain::tree::Node;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The name of the cache's folder in the state folder (ADR 0028, D43).
pub const FOLDER: &str = "cache";
/// How large the cache may grow (D43).
pub const BOUND: u64 = 256 * 1024 * 1024;
/// How long a description is kept without its source saying it again (D43).
pub const LIVES: Duration = Duration::from_secs(30 * 24 * 3600);

/// The generation of the files that keep a listing for an account, part of their names. A plugin that took the
/// account of a call without heeding it listed its default account's library under every account; the change that
/// makes such a plugin heed the account raises this, so that no file written before is read as an account's own.
/// They leave with the files used least.
const BY_ACCOUNT: u32 = 2;

/// How long a use of a file is not marked again: a file is marked used at most once a day, so that an item asked for
/// every minute does not write to the card even what a file's time of use is, and the bound drops by the day.
const USED: Duration = Duration::from_secs(24 * 3600);

/// How old a file being written must be to count as left behind by a write that was cut off: far longer than writing
/// the largest picture the node's HTTP client takes.
const LEFT: Duration = Duration::from_secs(3600);

/// The cache in its folder.
#[derive(Debug, Clone)]
pub struct Cache {
    items: PathBuf,
    bound: u64,
    /// Whether a failure to write was said and no write has succeeded since.
    said: Arc<AtomicBool>,
    /// How many bytes the files hold, as last counted and then changed by what was written and removed. The node's
    /// thread and the thread of the image service both write, so it is changed under its lock.
    total: Arc<Mutex<u64>>,
    /// Why a picture could not be kept, for the node to say: the image service keeps pictures on its own thread.
    unsaid: Arc<Mutex<Option<String>>>,
    /// When the folder was last trimmed, in seconds since 1970: it is trimmed when it is over its bound, and at least
    /// once a day, so that files unused for a life go.
    trimmed: Arc<AtomicI64>,
    /// Whether a picture kept on the thread of the image service took the folder over its bound or past its daily
    /// trim: the trim is left to the node's thread, [`Cache::trim_if_wanted`], so that the node does not wait for it
    /// on the count's lock in the middle of a press (found by the review of A3's artwork).
    wanted: Arc<AtomicBool>,
    /// For how many seconds the source of an item lets it be kept, of the items whose source says: what a picture
    /// that is fetched later, on the thread of the image service, is kept by ([`Cache::lifetime`]).
    lifetimes: Arc<Mutex<BTreeMap<ItemId, u32>>>,
    /// How many times an item's file was looked up ([`Cache::kept`]), by every clone of this cache.
    looked_up: Arc<AtomicUsize>,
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
            total: Default::default(),
            unsaid: Default::default(),
            trimmed: Default::default(),
            wanted: Default::default(),
            lifetimes: Default::default(),
            looked_up: Default::default(),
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
        // A file whose words the domain does not take any more, as after a change of the program, is as one that
        // cannot be read.
        let item = (kept.as_ref())
            .filter(|kept| !over(kept.kept_s, kept.lives_s, now))
            .and_then(|kept| kept.item.to_item(id));
        match item {
            Some(_) => touch(&path),
            None => self.remove(&path),
        }
        if let Some(kept) = kept.filter(|_| item.is_some()) {
            self.lifetime(id, kept.lives_s);
        }
        item
    }

    /// What the cache holds of an item at `now`, as [`Cache::item`] gives it, with when it was kept and for how many
    /// seconds its source lets it be kept, if it said: the node draws the item from it, and asks its source again
    /// once that lifetime is over (D230). A time kept after `now`, as a clock that was ahead wrote it, is given as
    /// 1970, so that the item is asked for again.
    pub fn kept(&self, id: ItemId, now: SystemTime) -> Option<(Item, SystemTime, Option<u32>)> {
        self.looked_up.fetch_add(1, Ordering::Relaxed);
        let path = self.file(id);
        let kept = read(&path, id);
        let item = (kept.as_ref())
            .filter(|kept| !over(kept.kept_s, kept.lives_s, now))
            .and_then(|kept| kept.item.to_item(id));
        let Some((item, kept)) = item.zip(kept) else {
            self.remove(&path);
            return None;
        };
        touch(&path);
        self.lifetime(id, kept.lives_s);
        let at = (UNIX_EPOCH
            .checked_add(Duration::from_secs(u64::try_from(kept.kept_s).unwrap_or(0))))
        .filter(|at| *at <= now)
        .unwrap_or(UNIX_EPOCH);
        Some((item, at, kept.lives_s))
    }

    /// How many times an item's file was looked up since the cache was opened, by every clone of it: each costs a read
    /// of the card, and a removal when the file is over its life.
    pub fn looked_up(&self) -> usize {
        self.looked_up.load(Ordering::Relaxed)
    }

    /// Notes how long the source of an item lets it be kept, for the picture that is fetched for it later, on
    /// another thread: none for the cache's own rule. The cache notes it itself for what it keeps and reads; the
    /// host says it for every item a source answers with. A picture kept by the cache's own rule, as before its
    /// source said a lifetime, is removed when the source says one: when it was had is not known, so it is had again.
    pub fn lifetime(&self, id: ItemId, cache_for: Option<u32>) {
        let mut lifetimes = self
            .lifetimes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match cache_for {
            Some(seconds) => lifetimes.insert(id, seconds),
            None => lifetimes.remove(&id),
        };
        drop(lifetimes);
        let unbounded = self.picture(id);
        if cache_for.is_some() && unbounded.exists() {
            self.remove(&unbounded);
        }
    }

    fn lifetime_of(&self, id: ItemId) -> Option<u32> {
        self.lifetimes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .copied()
    }

    fn remove(&self, path: &Path) {
        // Under the count's lock, so that a trim of the other thread counts the folder before or after, not between.
        let mut total = self
            .total
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let size = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        if fs::remove_file(path).is_ok() {
            *total = total.saturating_sub(size);
        }
    }

    /// Keeps what a source said of an item at `now`, for as long as the cache keeps anything.
    pub fn keep(&self, item: &Item, now: SystemTime) -> Result<(), String> {
        self.keep_for(item, None, now)
    }

    /// Keeps what a source said of an item at `now`, unless the cache holds the same and half its life is not over.
    /// The source lets it be kept for `cache_for` seconds: none is the cache's own rule, and zero is not at all, so
    /// that what the cache held of the item, its picture too, is removed. A file that cannot be written is an error
    /// that says so; the item is described all the same.
    pub fn keep_for(
        &self,
        item: &Item,
        cache_for: Option<u32>,
        now: SystemTime,
    ) -> Result<(), String> {
        self.lifetime(item.id, cache_for);
        if cache_for == Some(0) {
            self.forget(item.id);
            return Ok(());
        }
        let path = self.file(item.id);
        let described = Described::of(item);
        // A time kept after `now` is one a clock that was ahead gave: written again, so that the life counts again.
        if let Some(kept) = read(&path, item.id)
            && kept.item == described
            && kept.lives_s == cache_for
            && (0..=life(cache_for) / 2).contains(&seconds(now).saturating_sub(kept.kept_s))
        {
            // Used all the same, for the order in which the bound drops files.
            touch(&path);
            return Ok(());
        }
        let kept = Kept {
            kept_s: seconds(now),
            lives_s: cache_for,
            item: described,
        };
        let text = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
        self.write(&path, &text, true)
    }

    /// Writes a file of the cache: beside and renamed, so that a power cut leaves the old file or the new one, never
    /// half of one. A folder over its bound is trimmed now when `trim_here`, and otherwise at the next
    /// [`Cache::trim_if_wanted`].
    fn write(&self, path: &Path, text: &[u8], trim_here: bool) -> Result<(), String> {
        let mut fresh = path.as_os_str().to_owned();
        fresh.push(".new");
        let fresh = PathBuf::from(fresh);
        let written = fs::File::create(&fresh).and_then(|mut file| {
            file.write_all(text)?;
            file.sync_all()
        });
        // The file is put in place under the count's lock, so that a trim of the other thread counts the folder
        // before or after, not between (found by the review of A3's artwork).
        let mut held = self
            .total
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        if let Err(error) = written.and_then(|()| fs::rename(&fresh, path)) {
            drop(held);
            // What was written of it would hold the room a full card lacks.
            let _ = fs::remove_file(&fresh);
            return Err(format!(
                "the cache file {} cannot be written: {error}",
                path.display()
            ));
        }
        let size = text.len() as u64;
        *held = (*held + size).saturating_sub(before);
        let total = *held;
        drop(held);
        self.said.store(false, Ordering::Relaxed);
        let trimmed = self.trimmed.load(Ordering::Relaxed);
        if total > self.bound || seconds(SystemTime::now()).abs_diff(trimmed) > USED.as_secs() {
            match trim_here {
                true => self.trim(),
                false => self.wanted.store(true, Ordering::Relaxed),
            }
        }
        Ok(())
    }

    /// Trims the folder if a picture kept on another thread wanted it; on the node's thread.
    pub fn trim_if_wanted(&self) {
        if self.wanted.swap(false, Ordering::Relaxed) {
            self.trim();
        }
    }

    /// Whether a failure to write is the first since the last write that succeeded: a folder that cannot be written
    /// is said once, not at every item asked for.
    pub fn first_failure(&self) -> bool {
        !self.said.swap(true, Ordering::Relaxed)
    }

    /// Forgets an item its source does not have any more, with its artwork.
    pub fn forget(&self, id: ItemId) {
        self.remove(&self.file(id));
        self.remove(&self.picture(id));
        self.remove(&self.picture_for_a_while(id));
        self.remove(&self.picture_from(id));
    }

    /// The file of a picture that is kept by the cache's own rule: the bytes as they were had.
    fn picture(&self, id: ItemId) -> PathBuf {
        self.items.join(format!("{id}.picture"))
    }

    /// The file of a picture whose source lets it be kept for a while only: a [`PictureLife`], then the bytes as they
    /// were had. A file of its own name, so that a picture kept by the cache's own rule is never read as one.
    fn picture_for_a_while(&self, id: ItemId) -> PathBuf {
        self.items.join(format!("{id}.picture-for-a-while"))
    }

    /// The file that says where the picture of an item was had from and when ([`PictureFrom`]).
    fn picture_from(&self, id: ItemId) -> PathBuf {
        self.items.join(format!("{id}.picture-from"))
    }

    /// Where the picture the cache keeps of an item was had from, and when, if the cache says; an old one for a
    /// picture kept before the cache said, or whose file the bound let go of first.
    fn had_from(&self, id: ItemId) -> Option<PictureFrom> {
        let path = self.picture_from(id);
        let from = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        touch(&path);
        Some(from)
    }

    /// Whether the picture the cache keeps of an item may be taken for the one at `url`, or for the one its source
    /// hands over for `None`, without having it again: it was had from there, and less than [`LIVES`] ago. One whose
    /// source gives no lifetime is otherwise kept as long as it is in use, so a cover that changed, at the same address
    /// or at another, would never be had again. One had after now, by a clock that has since gone back, is as
    /// untrusted as an old one, as [`Cache::kept`] treats a description.
    fn had_lately_from(&self, id: ItemId, url: Option<&str>) -> bool {
        let now = SystemTime::now();
        self.had_from(id).is_some_and(|from| {
            from.url.as_deref() == url && from.had_s <= seconds(now) && !over(from.had_s, None, now)
        })
    }

    /// Whether the cache has the artwork of an item, had from `url`, or handed over by its source for `None`, less
    /// than [`LIVES`] ago.
    pub fn has_artwork_from(&self, id: ItemId, url: Option<&str>) -> bool {
        self.has_artwork(id) && self.had_lately_from(id, url)
    }

    /// The bytes of the artwork of an item as the cache kept them, if it did. They live as the files of
    /// descriptions do, by their use, under the same bound; one whose source lets it be kept for a while only is
    /// removed when that while is over, by the machine's clock.
    pub fn artwork(&self, id: ItemId) -> Option<Vec<u8>> {
        let limited = self.picture_for_a_while(id);
        if let Ok(kept) = fs::read(&limited) {
            match PictureLife::split(&kept) {
                Some((life, bytes))
                    if !over(life.kept_s, Some(life.lives_s), SystemTime::now()) =>
                {
                    touch(&limited);
                    return Some(bytes.to_vec());
                }
                _ => self.remove(&limited),
            }
        }
        // One kept by the cache's own rule is not that of an item whose source says a lifetime.
        if self.lifetime_of(id).is_some() {
            return None;
        }
        let path = self.picture(id);
        let bytes = fs::read(&path).ok()?;
        touch(&path);
        Some(bytes)
    }

    /// Keeps the bytes of the artwork of an item, had now from `url`, or handed over by its source for `None`, unless
    /// the cache holds the same, for as long as the item's source lets the item be kept ([`Cache::lifetime`]): not at
    /// all if that is no time, and from now if it is a while. Where it was had from and when is kept beside it, written
    /// again when the address changed or half of [`LIVES`] has gone. A failure that is the first since the last write
    /// that succeeded is kept for [`Cache::take_unsaid`].
    pub fn keep_artwork(&self, id: ItemId, bytes: &[u8], url: Option<&str>) {
        let (path, limited) = (self.picture(id), self.picture_for_a_while(id));
        let written = match self.lifetime_of(id) {
            Some(0) => {
                self.remove(&path);
                self.remove(&limited);
                self.remove(&self.picture_from(id));
                return;
            }
            Some(lives_s) => {
                self.remove(&path);
                let now = seconds(SystemTime::now());
                // The same picture, had again: kept as it is until half its while is over, as a description is.
                if fs::read(&limited).is_ok_and(|kept| {
                    PictureLife::split(&kept).is_some_and(|(life, kept)| {
                        kept == bytes
                            && life.lives_s == lives_s
                            && (0..=life_of(lives_s) / 2).contains(&now.saturating_sub(life.kept_s))
                    })
                }) {
                    touch(&limited);
                    self.keep_from(id, url);
                    return;
                }
                let life = PictureLife {
                    kept_s: now,
                    lives_s,
                };
                self.write(&limited, &life.before(bytes), false)
            }
            None => {
                self.remove(&limited);
                if fs::read(&path).is_ok_and(|kept| kept == bytes) {
                    touch(&path);
                    self.keep_from(id, url);
                    return;
                }
                self.write(&path, bytes, false)
            }
        };
        let written = written.and_then(|()| self.write_from(id, url));
        if let Err(error) = written
            && self.first_failure()
        {
            *self
                .unsaid
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
        }
    }

    /// Says beside the picture of an item, which the cache holds as it was had again now, where it was had from and
    /// when, unless it says so already of less than half of [`LIVES`] ago.
    fn keep_from(&self, id: ItemId, url: Option<&str>) {
        let now = seconds(SystemTime::now());
        let said = self.had_from(id).is_some_and(|from| {
            from.url.as_deref() == url
                && (0..=life(None) / 2).contains(&now.saturating_sub(from.had_s))
        });
        if !said
            && let Err(error) = self.write_from(id, url)
            && self.first_failure()
        {
            *self
                .unsaid
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
        }
    }

    fn write_from(&self, id: ItemId, url: Option<&str>) -> Result<(), String> {
        let from = PictureFrom {
            url: url.map(String::from),
            had_s: seconds(SystemTime::now()),
        };
        let text = serde_json::to_vec(&from).map_err(|error| error.to_string())?;
        self.write(&self.picture_from(id), &text, false)
    }

    /// Whether the cache has the artwork of an item.
    pub fn has_artwork(&self, id: ItemId) -> bool {
        (self.lifetime_of(id).is_none() && self.picture(id).is_file())
            || self.picture_for_a_while(id).is_file()
    }

    /// The file of what a node of a source's tree listed for an account, `None` for the tree's roots and for a source
    /// without accounts: named by a digest of the source, the account and the node, as a node's key may be any text.
    /// Neither a source's key nor an account's has `/` or `@`, so the roots and a node differ, and so do the listings
    /// of two accounts.
    fn node_file(&self, source: &ConfigKey, node: Option<&str>, account: Option<&str>) -> PathBuf {
        let kind: Slug = "tree-node".parse().expect("a valid slug");
        let of = match account {
            Some(account) => format!("{source}@{account}#{BY_ACCOUNT}"),
            None => source.to_string(),
        };
        let at = match node {
            Some(key) => format!("{of}/{key}"),
            None => of,
        };
        self.items
            .join(format!("node-{}.json", ItemId::derive(&kind, &at)))
    }

    /// What the cache holds of what a node of a source's tree listed for `account` at `now` (D117), if it holds it and
    /// its life is not over; a file that cannot be read, or whose life is over, is removed, as an item's is. What one
    /// account listed is not what another has (contract 0.11): each account of a source has its own files.
    pub fn node(
        &self,
        source: &ConfigKey,
        node: Option<&str>,
        account: Option<&str>,
        now: SystemTime,
    ) -> Option<(Vec<Node>, Vec<Entry>)> {
        let path = self.node_file(source, node, account);
        let kept = (fs::read(&path).ok())
            .and_then(|text| serde_json::from_slice::<KeptNode>(&text).ok())
            // A file of another node, renamed by hand, is not this one's.
            .filter(|kept| kept.source == source.to_string() && kept.node.as_deref() == node)
            .filter(|kept| kept.account.as_deref() == account)
            .filter(|kept| !over(kept.kept_s, kept.listing.lives_s(), now));
        let listing = kept.and_then(|kept| kept.listing.read());
        match &listing {
            Some((_, entries)) => {
                touch(&path);
                for entry in entries {
                    self.lifetime(entry.item.id, entry.cache_for);
                }
            }
            None => self.remove(&path),
        }
        listing
    }

    /// Keeps what a node of a source's tree listed for `account` at `now`, unless the cache holds the same and half its
    /// life is not over, as an item's description is kept. A listing lives as long as the entry in it that its source
    /// lets be kept the shortest, and one with an entry that is not to be kept at all is not kept: what the cache
    /// held of the node is removed.
    ///
    /// `with_kept` says that part of the listing is what the cache held before and the source has not listed again,
    /// as the tail of a long listing whose first pages were listed: the listing is then as old as what the cache
    /// held, so that a part that is never listed again does not live on with every first page.
    #[allow(clippy::too_many_arguments)]
    pub fn keep_node(
        &self,
        source: &ConfigKey,
        node: Option<&str>,
        account: Option<&str>,
        nodes: &[Node],
        entries: &[Entry],
        with_kept: bool,
        now: SystemTime,
    ) -> Result<(), String> {
        let path = self.node_file(source, node, account);
        for entry in entries {
            self.lifetime(entry.item.id, entry.cache_for);
        }
        let listing = KeptListing::of(nodes, entries);
        let lives_s = listing.lives_s();
        if lives_s == Some(0) {
            self.remove(&path);
            return Ok(());
        }
        let before =
            (fs::read(&path).ok()).and_then(|text| serde_json::from_slice::<KeptNode>(&text).ok());
        if let Some(kept) = &before
            && kept.listing == listing
            && (0..=life(lives_s) / 2).contains(&seconds(now).saturating_sub(kept.kept_s))
        {
            touch(&path);
            return Ok(());
        }
        // Only what a source lets be kept for a time ages so: a listing without a lifetime lives by its use.
        let since = match (&before, with_kept) {
            (Some(kept), true) if lives_s.is_some() => kept.kept_s.min(seconds(now)),
            _ => seconds(now),
        };
        let kept = KeptNode {
            kept_s: since,
            source: source.to_string(),
            node: node.map(str::to_owned),
            account: account.map(str::to_owned),
            listing,
        };
        let text = serde_json::to_vec(&kept).map_err(|error| error.to_string())?;
        self.write(&path, &text, true)
    }

    /// Forgets what the nodes of a source's tree listed for `account`: the account was signed out, or someone
    /// signed in for it, who may be another person at the service. The files are named by a digest, so each is read
    /// for whose it is.
    pub fn forget_account(&self, source: &ConfigKey, account: &str) {
        let Ok(entries) = fs::read_dir(&self.items) else {
            return;
        };
        let source = source.to_string();
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !(name.starts_with("node-") && name.ends_with(".json")) {
                continue;
            }
            let path = entry.path();
            let of_the_account = (fs::read(&path).ok())
                .and_then(|text| serde_json::from_slice::<KeptNode>(&text).ok())
                .is_some_and(|kept| {
                    kept.source == source && kept.account.as_deref() == Some(account)
                });
            if of_the_account {
                self.remove(&path);
            }
        }
    }

    /// Why a picture could not be kept, if that was not said yet.
    pub fn take_unsaid(&self) -> Option<String> {
        self.unsaid
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    /// Drops the files not used for a life, as those of items no screen shows any more, and then those used least
    /// recently until the folder is under its bound.
    fn trim(&self) {
        self.trimmed
            .store(seconds(SystemTime::now()), Ordering::Relaxed);
        // The count is held while the folder is listed and trimmed, so that a write of the other thread is counted
        // after the trim and not lost in it (found by the review of A3's artwork).
        let mut held = self
            .total
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Ok(entries) = fs::read_dir(&self.items) else {
            return;
        };
        let now = SystemTime::now();
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .filter_map(Result::ok)
            // A file being written, by this thread or another, is not the cache's yet; one left behind by a write that
            // was cut off, by a power cut or a crash, is removed once it is older than any write takes.
            .filter(|entry| {
                if !entry.file_name().to_string_lossy().ends_with(".new") {
                    return true;
                }
                let modified = entry.metadata().and_then(|meta| meta.modified());
                if modified
                    .is_ok_and(|modified| now.duration_since(modified).is_ok_and(|age| age > LEFT))
                {
                    let _ = fs::remove_file(entry.path());
                }
                false
            })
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
        *held = total;
    }
}

fn seconds(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// How long what a source lets be kept for `cache_for` seconds is kept, in seconds: that long, and never longer
/// than the cache keeps anything.
fn life(cache_for: Option<u32>) -> i64 {
    cache_for.map_or(LIVES.as_secs() as i64, life_of)
}

fn life_of(lives_s: u32) -> i64 {
    i64::from(lives_s).min(LIVES.as_secs() as i64)
}

/// Whether a life that began at `kept_s`, of what its source lets be kept for `cache_for` seconds, is over at `now`.
fn over(kept_s: i64, cache_for: Option<u32>, now: SystemTime) -> bool {
    seconds(now).saturating_sub(kept_s) > life(cache_for)
}

/// Where a picture the cache keeps was had from, and when: the file beside it.
#[derive(Debug, Serialize, Deserialize)]
struct PictureFrom {
    /// The address it was fetched from; none for one its source handed over.
    url: Option<String>,
    /// When it was had, in seconds since 1970 in UTC by the machine's clock.
    had_s: i64,
}

/// What a picture that is kept for a while only begins with in its file: when it was had, in seconds since 1970 in
/// UTC by the machine's clock, and for how many seconds its source lets it be kept; twelve bytes, the low ones
/// first.
struct PictureLife {
    kept_s: i64,
    lives_s: u32,
}

impl PictureLife {
    const LENGTH: usize = 12;

    fn before(&self, bytes: &[u8]) -> Vec<u8> {
        let mut file = Vec::with_capacity(Self::LENGTH + bytes.len());
        file.extend_from_slice(&self.kept_s.to_le_bytes());
        file.extend_from_slice(&self.lives_s.to_le_bytes());
        file.extend_from_slice(bytes);
        file
    }

    /// The life and the picture of a file; none of a file too short to have both.
    fn split(file: &[u8]) -> Option<(Self, &[u8])> {
        let (life, bytes) = file.split_at_checked(Self::LENGTH)?;
        let (kept_s, lives_s) = life.split_at(8);
        Some((
            Self {
                kept_s: i64::from_le_bytes(kept_s.try_into().ok()?),
                lives_s: u32::from_le_bytes(lives_s.try_into().ok()?),
            },
            bytes,
        ))
    }
}

fn is_false(flag: &bool) -> bool {
    !flag
}

fn read(path: &Path, id: ItemId) -> Option<Kept> {
    let text = fs::read(path).ok()?;
    let kept: Kept = serde_json::from_slice(&text).ok()?;
    // A file of another item, renamed by hand, is not this one's.
    (kept.item.id == id.to_string()).then_some(kept)
}

/// Marks a file as used now, for [`Cache::trim`], unless it was within [`USED`].
fn touch(path: &Path) {
    let now = SystemTime::now();
    let used = fs::metadata(path).and_then(|meta| meta.modified());
    if used.is_ok_and(|used| now.duration_since(used).unwrap_or_default() < USED) {
        return;
    }
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(now);
    }
}

/// An entry that a node of a source's tree listed, with where its source has it (D117).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub item: Item,
    pub external: String,
    /// Where its artwork is on the network, if its source gives an address.
    pub artwork_url: Option<String>,
    pub number: Option<(Option<u32>, u32)>,
    /// When its source released it, in seconds since 1970 in UTC.
    pub released: Option<i64>,
    /// For how many seconds its source lets it be kept (`cache-for` of the plugin contract): none for the cache's
    /// own rule, zero for not at all.
    pub cache_for: Option<u32>,
}

/// What a node of a source's tree listed, in a file of the cache.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct KeptNode {
    /// When the source listed it, in seconds since 1970 in UTC, by the node's clock.
    kept_s: i64,
    source: String,
    node: Option<String>,
    /// The account the source listed it for, of a source with accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    listing: KeptListing,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct KeptListing {
    nodes: Vec<KeptChild>,
    entries: Vec<KeptEntry>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct KeptChild {
    key: String,
    name: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct KeptEntry {
    item: Described,
    external: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    artwork_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<(Option<u32>, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    released: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cache_for: Option<u32>,
}

impl KeptListing {
    /// For how long the sources of its entries let all of it be kept: as the shortest of them, none when none says.
    fn lives_s(&self) -> Option<u32> {
        (self.entries.iter())
            .filter_map(|entry| entry.cache_for)
            .min()
    }

    fn of(nodes: &[Node], entries: &[Entry]) -> Self {
        Self {
            nodes: (nodes.iter())
                .map(|node| KeptChild {
                    key: node.key.clone(),
                    name: node.name.clone(),
                })
                .collect(),
            entries: (entries.iter())
                .map(|entry| KeptEntry {
                    item: Described::of(&entry.item),
                    external: entry.external.clone(),
                    artwork_url: entry.artwork_url.clone(),
                    number: entry.number,
                    released: entry.released,
                    cache_for: entry.cache_for,
                })
                .collect(),
        }
    }

    /// The listing as it was kept; none when an entry has words the domain does not take any more, as after a change
    /// of the program, so that the whole node is asked of its source again.
    fn read(self) -> Option<(Vec<Node>, Vec<Entry>)> {
        let nodes = (self.nodes.into_iter())
            .map(|child| Node {
                key: child.key,
                name: child.name,
            })
            .collect();
        let entries = (self.entries.into_iter())
            .map(|entry| {
                let id = entry.item.id.parse().ok()?;
                Some(Entry {
                    item: entry.item.to_item(id)?,
                    external: entry.external,
                    artwork_url: entry.artwork_url,
                    number: entry.number,
                    released: entry.released,
                    cache_for: entry.cache_for,
                })
            })
            .collect::<Option<_>>()?;
        Some((nodes, entries))
    }
}

/// A file of the cache.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When the source said it, in seconds since 1970 in UTC, by the node's clock.
    kept_s: i64,
    /// For how many seconds the source lets it be kept, if it says (contract 0.11); never zero in a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lives_s: Option<u32>,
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
    /// Whether the source had a picture of it, which the cache keeps beside ([`Cache::artwork`]). A file written
    /// before the cache kept pictures has none.
    #[serde(default)]
    artwork: bool,
    /// Whether its source asks that no other sound is heard over it (contract 0.7). A file written before has none:
    /// it is described again when its source answers.
    #[serde(default)]
    no_overlap: bool,
    /// What else its source asks of how it is played and shown (contract 0.11), as [`Policy`] names them.
    #[serde(default, skip_serializing_if = "is_false")]
    no_alarm: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    metadata_required: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    artwork_as_given: bool,
    /// The containers its source keeps it in, the nearest first (contract 0.8). A file written before has none: they
    /// are known when its source answers again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ancestors: Vec<String>,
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
            artwork: item.artwork,
            no_overlap: item.policy.no_overlap,
            no_alarm: item.policy.no_alarm,
            metadata_required: item.policy.metadata_required,
            artwork_as_given: item.policy.artwork_as_given,
            ancestors: (item.ancestors.iter()).map(ToString::to_string).collect(),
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
        let ancestors = (self.ancestors.iter())
            .map(|ancestor| ancestor.parse().ok())
            .collect::<Option<Vec<ItemId>>>()?;
        Some(Item {
            id,
            title: self.title.clone(),
            forms,
            item_type,
            has_children: self.has_children,
            artwork: self.artwork,
            policy: Policy {
                no_overlap: self.no_overlap,
                no_alarm: self.no_alarm,
                metadata_required: self.metadata_required,
                artwork_as_given: self.artwork_as_given,
            },
            ancestors,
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
            artwork: false,
            policy: Default::default(),
            // Read back, so that a rule on the directory selects the station before its source answers (D99).
            ancestors: vec![ItemId::derive(&"radio".parse().unwrap(), "directory")],
        }
    }

    const DAY: Duration = Duration::from_secs(24 * 3600);

    #[test]
    fn an_item_is_kept_for_as_long_as_its_source_lets_it_be() {
        let cache = Cache::open(&folder("cache-for")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let item = Item {
            policy: Policy {
                no_overlap: true,
                no_alarm: true,
                metadata_required: true,
                artwork_as_given: true,
            },
            ..station("Trójka")
        };
        cache.keep_for(&item, Some(24 * 3600), now).unwrap();
        // What its source asks of it is read back, so that it holds while the source is away.
        assert_eq!(cache.item(item.id, now + DAY), Some(item.clone()));
        assert_eq!(cache.item(item.id, now + DAY + DAY / 24), None);
        assert!(
            !cache.file(item.id).exists(),
            "a life that is over removes the file"
        );

        // A source cannot have it kept for longer than the cache keeps anything.
        cache.keep_for(&item, Some(u32::MAX), now).unwrap();
        assert_eq!(cache.item(item.id, now + 30 * DAY), Some(item.clone()));
        assert_eq!(cache.item(item.id, now + 31 * DAY), None);

        // Kept by the cache's own rule and then not to be kept at all: nothing of it stays, its picture neither.
        cache.keep(&item, now).unwrap();
        cache.keep_artwork(item.id, b"a picture", None);
        assert!(cache.has_artwork(item.id));
        cache.keep_for(&item, Some(0), now).unwrap();
        assert_eq!(cache.item(item.id, now), None);
        assert!(!cache.has_artwork(item.id));
        cache.keep_artwork(item.id, b"a picture", None);
        assert_eq!(cache.artwork(item.id), None);
    }

    #[test]
    fn what_is_kept_comes_with_when_and_for_how_long() {
        let cache = Cache::open(&folder("kept")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let item = station("Trójka");
        cache.keep_for(&item, Some(24 * 3600), now).unwrap();
        let later = now + DAY / 2;
        assert_eq!(
            cache.kept(item.id, later),
            Some((item.clone(), now, Some(24 * 3600)))
        );
        // Its life over, it is not given any more, and its file goes.
        assert_eq!(
            cache.kept(item.id, now + DAY + Duration::from_secs(1)),
            None
        );
        assert_eq!(cache.item(item.id, now), None);
        // Kept at a time after now, as by a clock that was ahead: given as kept long ago, so that it is asked again.
        cache.keep_for(&item, Some(24 * 3600), now).unwrap();
        assert_eq!(
            cache.kept(item.id, now - Duration::from_secs(1)),
            Some((item.clone(), UNIX_EPOCH, Some(24 * 3600)))
        );
        // Kept by the cache's own rule, as for a source that says no lifetime.
        cache.keep(&item, now).unwrap();
        assert_eq!(cache.kept(item.id, later), Some((item, now, None)));
    }

    #[test]
    fn a_picture_is_kept_for_as_long_as_its_item_is() {
        let cache = Cache::open(&folder("picture-for")).unwrap();
        let item = station("Trójka");
        cache.keep_artwork(item.id, b"a picture", None);
        assert!(cache.picture(item.id).is_file());

        // The source says a lifetime: the picture is kept as one that has it, from when it is had.
        cache.lifetime(item.id, Some(3600));
        cache.keep_artwork(item.id, b"a picture", None);
        assert!(!cache.picture(item.id).exists());
        assert_eq!(cache.artwork(item.id), Some(b"a picture".to_vec()));
        // Had two hours ago, it is over, and removed when it is asked for.
        let life = PictureLife {
            kept_s: seconds(SystemTime::now()) - 2 * 3600,
            lives_s: 3600,
        };
        fs::write(
            cache.picture_for_a_while(item.id),
            life.before(b"a picture"),
        )
        .unwrap();
        assert_eq!(cache.artwork(item.id), None);
        assert!(!cache.has_artwork(item.id));
        // A file cut short is no picture.
        fs::write(cache.picture_for_a_while(item.id), b"short").unwrap();
        assert_eq!(cache.artwork(item.id), None);

        // The source says none again: kept by the cache's own rule.
        cache.keep_artwork(item.id, b"a picture", None);
        cache.lifetime(item.id, None);
        cache.keep_artwork(item.id, b"a picture", None);
        assert!(cache.picture(item.id).is_file());
        assert!(!cache.picture_for_a_while(item.id).exists());
    }

    /// A kept picture stands for the one at an address, or for the one its source hands over, only if it was had
    /// from there less than [`LIVES`] ago, whatever its lifetime: one whose source says none is otherwise kept as long
    /// as it is in use, and a cover that changed would never be had again.
    #[test]
    fn a_kept_picture_stands_for_where_it_was_had_from_for_a_life() {
        let cache = Cache::open(&folder("picture-from")).unwrap();
        let item = station("Trójka");
        let (logo, moved) = (
            "https://images.example/logo.png",
            "https://images.example/new.png",
        );
        cache.keep_artwork(item.id, b"a picture", Some(logo));
        assert!(cache.has_artwork_from(item.id, Some(logo)));
        assert!(
            !cache.has_artwork_from(item.id, Some(moved)),
            "another address"
        );
        assert!(!cache.has_artwork_from(item.id, None), "not handed over");
        // The cache alone still gives it, as when its source cannot be reached.
        assert_eq!(cache.artwork(item.id), Some(b"a picture".to_vec()));
        // The same picture had from the new address stands for that one.
        cache.keep_artwork(item.id, b"a picture", Some(moved));
        assert!(cache.has_artwork_from(item.id, Some(moved)));
        assert!(!cache.has_artwork_from(item.id, Some(logo)));

        // Had more than a life ago, it stands for nothing, though it was used since.
        let old = PictureFrom {
            url: Some(moved.into()),
            had_s: seconds(SystemTime::now() - LIVES - DAY),
        };
        fs::write(
            cache.picture_from(item.id),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        assert!(!cache.has_artwork_from(item.id, Some(moved)));
        // Had again, it is the same picture from now.
        cache.keep_artwork(item.id, b"a picture", Some(moved));
        assert!(cache.has_artwork_from(item.id, Some(moved)));
        // Had after now, by a clock that ran ahead, it stands for nothing either.
        let ahead = PictureFrom {
            url: Some(moved.into()),
            had_s: seconds(SystemTime::now() + 30 * DAY),
        };
        fs::write(
            cache.picture_from(item.id),
            serde_json::to_vec(&ahead).unwrap(),
        )
        .unwrap();
        assert!(
            !cache.has_artwork_from(item.id, Some(moved)),
            "had after now"
        );
        cache.keep_artwork(item.id, b"a picture", Some(moved));
        assert!(cache.has_artwork_from(item.id, Some(moved)));

        // One its source hands over, kept for a while.
        cache.lifetime(item.id, Some(3600));
        cache.keep_artwork(item.id, b"a picture", None);
        assert!(cache.has_artwork_from(item.id, None));
        assert!(!cache.has_artwork_from(item.id, Some(moved)));
        // Kept before the cache said where it was had from: had again.
        fs::remove_file(cache.picture_from(item.id)).unwrap();
        assert!(!cache.has_artwork_from(item.id, None));
        assert!(cache.has_artwork(item.id));
    }

    /// A picture kept by the cache's own rule, as before its source said a lifetime, is not served once the source
    /// says one: when it was had is not known.
    #[test]
    fn a_picture_kept_before_its_source_said_a_lifetime_is_had_again() {
        let cache = Cache::open(&folder("picture-before")).unwrap();
        let item = station("Trójka");
        cache.keep_artwork(item.id, b"a picture", None);
        assert_eq!(cache.artwork(item.id), Some(b"a picture".to_vec()));
        cache.lifetime(item.id, Some(3600));
        assert!(!cache.has_artwork(item.id));
        assert_eq!(cache.artwork(item.id), None);
        assert!(!cache.picture(item.id).exists());
    }

    /// A listing of a source that says no lifetime lives by its use, though part of it is what the cache held: a
    /// long directory whose first page alone is listed again is as fresh as that.
    #[test]
    fn a_listing_without_a_lifetime_lives_from_when_it_was_last_listed_in_part() {
        let cache = Cache::open(&folder("listing-without-a-lifetime")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let source: ConfigKey = "radio".parse().unwrap();
        let entry = |external: &str| Entry {
            item: Item {
                id: ItemId::derive(&"simulated-source".parse().unwrap(), external),
                ..station(external)
            },
            external: external.into(),
            artwork_url: None,
            number: None,
            released: None,
            cache_for: None,
        };
        let day = Duration::from_secs(24 * 3600);
        let whole = vec![entry("one"), entry("two")];
        cache
            .keep_node(&source, Some("all"), None, &[], &whole, false, now)
            .unwrap();
        let again = vec![entry("first"), entry("two")];
        cache
            .keep_node(
                &source,
                Some("all"),
                None,
                &[],
                &again,
                true,
                now + day * 20,
            )
            .unwrap();
        let file = fs::read(cache.node_file(&source, Some("all"), None)).unwrap();
        let kept: KeptNode = serde_json::from_slice(&file).unwrap();
        assert_eq!(kept.kept_s, seconds(now + day * 20));
        assert_eq!(
            cache.node(&source, Some("all"), None, now + day * 40),
            Some((Vec::new(), again))
        );
    }

    /// What the cache held beyond the pages that were listed again is as old as it was: a first page that is listed
    /// every day does not make the rest of a long listing live on.
    #[test]
    fn the_tail_of_a_listing_that_is_not_listed_again_is_as_old_as_it_was() {
        let cache = Cache::open(&folder("listing-tail")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let source: ConfigKey = "streaming".parse().unwrap();
        let entry = |external: &str| Entry {
            item: Item {
                id: ItemId::derive(&"simulated-source".parse().unwrap(), external),
                ..station(external)
            },
            external: external.into(),
            artwork_url: None,
            number: None,
            released: None,
            cache_for: Some(3600),
        };
        let hour = Duration::from_secs(3600);
        let whole = vec![entry("one"), entry("two")];
        cache
            .keep_node(&source, Some("shelf"), None, &[], &whole, false, now)
            .unwrap();
        // Most of an hour on, the first page is listed again, changed, and the second entry is what the cache held.
        let again = vec![entry("first"), entry("two")];
        let later = now + hour * 9 / 10;
        cache
            .keep_node(&source, Some("shelf"), None, &[], &again, true, later)
            .unwrap();
        assert_eq!(
            cache.node(&source, Some("shelf"), None, later),
            Some((Vec::new(), again.clone()))
        );
        assert_eq!(
            cache.node(&source, Some("shelf"), None, now + hour + hour / 60),
            None,
            "the listing is over an hour after its oldest part was listed"
        );
        // Listed whole again, it lives from then.
        cache
            .keep_node(&source, Some("shelf"), None, &[], &again, false, later)
            .unwrap();
        assert!(
            cache
                .node(&source, Some("shelf"), None, now + hour + hour / 60)
                .is_some()
        );
    }

    #[test]
    fn the_listings_of_an_account_are_forgotten_and_no_other() {
        let cache = Cache::open(&folder("forget-account")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let (streaming, other): (ConfigKey, ConfigKey) =
            ("streaming".parse().unwrap(), "other".parse().unwrap());
        let nodes = vec![Node {
            key: "shelf".into(),
            name: "Shelf".into(),
        }];
        for (source, account) in [
            (&streaming, Some("kids")),
            (&streaming, Some("family")),
            (&streaming, None),
            (&other, Some("kids")),
        ] {
            for node in [None, Some("shelf")] {
                cache
                    .keep_node(source, node, account, &nodes, &[], false, now)
                    .unwrap();
            }
        }
        cache.keep(&station("Trójka"), now).unwrap();
        cache.forget_account(&streaming, "kids");
        for node in [None, Some("shelf")] {
            assert_eq!(cache.node(&streaming, node, Some("kids"), now), None);
            assert!(cache.node(&streaming, node, Some("family"), now).is_some());
            assert!(cache.node(&streaming, node, None, now).is_some());
            assert!(cache.node(&other, node, Some("kids"), now).is_some());
        }
        assert!(cache.item(station("Trójka").id, now).is_some());
    }

    /// A listing kept for an account under an earlier generation of these files is one that a plugin may have
    /// answered for another account than the one named: it is not read as the account's own. A listing kept for
    /// nobody in particular has no generation and is read as before.
    #[test]
    fn a_listing_kept_for_an_account_under_an_earlier_generation_is_not_read() {
        let cache = Cache::open(&folder("generation")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let source: ConfigKey = "streaming".parse().unwrap();
        let nodes = vec![Node {
            key: "shelf".into(),
            name: "Shelf".into(),
        }];
        let kind: Slug = "tree-node".parse().unwrap();
        for node in [None, Some("shelf")] {
            cache
                .keep_node(&source, node, Some("kids"), &nodes, &[], false, now)
                .unwrap();
            cache
                .keep_node(&source, node, None, &nodes, &[], false, now)
                .unwrap();
            // The same file under the name that the generation before gave it.
            let at = match node {
                Some(key) => format!("{source}@kids#{}/{key}", BY_ACCOUNT - 1),
                None => format!("{source}@kids#{}", BY_ACCOUNT - 1),
            };
            let before = (cache.items).join(format!("node-{}.json", ItemId::derive(&kind, &at)));
            let kept = cache.node_file(&source, node, Some("kids"));
            assert_ne!(before, kept);
            fs::rename(&kept, &before).unwrap();
            assert_eq!(cache.node(&source, node, Some("kids"), now), None);
            // It is not removed either: it leaves with the files used least.
            assert!(before.is_file());
            assert!(cache.node(&source, node, None, now).is_some());
        }
    }

    #[test]
    fn a_listing_lives_as_long_as_the_entry_kept_the_shortest() {
        let cache = Cache::open(&folder("listing-for")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let source: ConfigKey = "streaming".parse().unwrap();
        let entry = |external: &str, cache_for| Entry {
            item: Item {
                id: ItemId::derive(&"simulated-source".parse().unwrap(), external),
                ..station(external)
            },
            external: external.into(),
            artwork_url: None,
            number: None,
            released: None,
            cache_for,
        };
        let entries = vec![
            entry("one", Some(7200)),
            entry("two", Some(3600)),
            entry("three", None),
        ];
        cache
            .keep_node(&source, Some("shelf"), None, &[], &entries, false, now)
            .unwrap();
        let hour = Duration::from_secs(3600);
        assert_eq!(
            cache.node(&source, Some("shelf"), None, now + hour),
            Some((Vec::new(), entries.clone()))
        );
        assert_eq!(
            cache.node(&source, Some("shelf"), None, now + hour + hour / 60),
            None
        );

        // With an entry that is not to be kept, the listing is not kept, and what was kept of the node is removed.
        cache
            .keep_node(&source, Some("shelf"), None, &[], &entries, false, now)
            .unwrap();
        let entries = vec![entry("one", Some(7200)), entry("four", Some(0))];
        cache
            .keep_node(&source, Some("shelf"), None, &[], &entries, false, now)
            .unwrap();
        assert_eq!(cache.node(&source, Some("shelf"), None, now), None);
        // The picture of an entry is kept by what the listing said of it.
        cache.keep_artwork(entries[1].item.id, b"a picture", None);
        assert_eq!(cache.artwork(entries[1].item.id), None);
    }

    #[test]
    fn what_a_node_listed_is_kept_for_that_node_until_its_life_is_over() {
        let cache = Cache::open(&folder("node")).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(1_796_299_200);
        let source: ConfigKey = "radio".parse().unwrap();
        let nodes = vec![Node {
            key: "tag/jazz".into(),
            name: "Jazz".into(),
        }];
        let entries = vec![Entry {
            cache_for: None,
            item: station("Trójka"),
            external: "trojka".into(),
            artwork_url: Some("https://images.example/trojka.png".into()),
            number: Some((None, 3)),
            released: Some(1_796_000_000),
        }];
        assert_eq!(cache.node(&source, Some("tags"), None, now), None);
        cache
            .keep_node(&source, Some("tags"), None, &nodes, &entries, false, now)
            .unwrap();
        assert_eq!(
            cache.node(&source, Some("tags"), None, now + 29 * DAY),
            Some((nodes.clone(), entries.clone()))
        );
        // The roots and another node of the source, and the node of another source, are not that node.
        assert_eq!(cache.node(&source, None, None, now), None);
        assert_eq!(cache.node(&source, Some("tag"), None, now), None);
        assert_eq!(
            cache.node(&"files".parse().unwrap(), Some("tags"), None, now),
            None
        );
        cache
            .keep_node(&source, None, None, &nodes, &[], false, now)
            .unwrap();
        assert_eq!(
            cache.node(&source, None, None, now),
            Some((nodes.clone(), Vec::new()))
        );
        // What one account listed is not what another has, nor what was listed for nobody in particular.
        assert_eq!(cache.node(&source, Some("tags"), Some("kids"), now), None);
        cache
            .keep_node(
                &source,
                Some("tags"),
                Some("kids"),
                &[],
                &entries,
                false,
                now,
            )
            .unwrap();
        assert_eq!(
            cache.node(&source, Some("tags"), Some("kids"), now),
            Some((Vec::new(), entries.clone()))
        );
        assert_eq!(cache.node(&source, Some("tags"), Some("family"), now), None);
        assert_eq!(
            cache.node(&source, Some("tags"), None, now),
            Some((nodes.clone(), entries.clone()))
        );
        assert_eq!(cache.node(&source, None, Some("kids"), now), None);
        assert_eq!(
            cache.node(&source, Some("tags"), None, now + 31 * DAY),
            None
        );
        assert!(
            !cache.node_file(&source, Some("tags"), None).exists(),
            "a file whose life is over is removed"
        );
    }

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
        // Kept by a clock that was ahead: written again with the time now, so that its life counts from now.
        cache.keep(&station("Polskie Radio Trójka"), now).unwrap();
        assert_eq!(written(), seconds(now));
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
    fn a_file_left_behind_by_a_write_that_was_cut_off_is_removed_and_one_being_written_is_not() {
        let path = folder("left");
        let cache = Cache::open(&path).unwrap();
        let left = path.join("items/left.picture.new");
        let writing = path.join("items/writing.json.new");
        fs::write(&left, b"half").unwrap();
        fs::write(&writing, b"half").unwrap();
        let file = fs::File::options().write(true).open(&left).unwrap();
        file.set_modified(SystemTime::now() - 2 * LEFT).unwrap();
        drop(cache);
        let _cache = Cache::open(&path).unwrap();
        assert!(!left.exists());
        assert!(writing.exists());
    }

    #[test]
    fn a_picture_over_the_bound_leaves_the_trim_to_the_nodes_thread() {
        let path = folder("wanted");
        let mut cache = Cache::open(&path).unwrap();
        cache.bound = 10;
        let item = station("Trójka").id;
        cache.keep_artwork(item, &[7; 100], None);
        assert!(
            cache.picture(item).exists(),
            "not trimmed on the image service's thread"
        );
        cache.trim_if_wanted();
        assert!(!cache.picture(item).exists());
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
            // Times of use days ago and a second apart, which every file system tells apart.
            let file = fs::File::options()
                .write(true)
                .open(cache.file(item(number).id))
                .unwrap();
            file.set_modified(now - 3 * DAY + Duration::from_secs(u64::from(number)))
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
