//! The podcast source: the RSS feeds named in the configuration (F-SRC-8, row G3 of the plan for milestone 0.2).
//!
//! A feed is read with a function the host gives, which fetches a URL (A-6); this crate makes no connection of its
//! own. The items, by identifier:
//!
//! - `feed/<key>`: a feed of the configuration, under the key it was given there; its children are its episodes,
//!   the newest first.
//! - `episode/<key>/<guid>`: an episode of that feed, by the `guid` the feed gives it, or by the address of its file
//!   when it gives none. It plays its enclosure, the file the feed names, as an HTTP stream that is not live
//!   (ADR 0015), and says the day it was released as its second line.
//!
//! The source offers a tree too (ADR 0032): a node per feed, keyed `feed/<key>` and named as its item is, whose
//! entries are its episodes, the newest first. It has no child nodes, and it does not search.
//!
//! A feed is asked on a thread of the source's own (ADR 0031), so that the node never waits for it, and read again
//! when it is older than the interval it was given; until the new answer comes, and when it fails, the episodes read
//! before are what the feed has.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::{Node, NodeKind, NodePage, TreeProvider};
use jukelet_plugin_api::types::{
    Artwork, Encoding, Error, ExternalId, HttpStream, Item, ItemKind, ItemPage, Page, Picture,
    PlayableForm,
};
pub mod settings;

pub use settings::{Configured, SETTINGS_SCHEMA, SettingsDocument};

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Fetches a URL and gives its body, or says why it could not. It is called on a thread of the source's own.
pub type Fetch = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// How many of a feed's episodes are kept, the newest.
pub const KEPT: usize = 1000;

/// How often a feed is read again when the configuration does not say.
pub const EVERY: Duration = Duration::from_secs(3600);

/// The shortest interval a feed can be given: a feed is a file on someone else's server, read by every household
/// that follows it.
pub const SHORTEST: Duration = Duration::from_secs(5 * 60);

/// A feed named in the configuration.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Feed {
    /// The feed's key, a word of lower-case letters, digits and hyphens: the feed is the item `feed/<key>`.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = settings::KEY)))]
    pub key: String,
    /// The address of the feed, `http` or `https`.
    pub url: String,
    /// The name the feed is shown under in place of the title it gives itself.
    #[serde(default, deserialize_with = "jukelet_plugin_api::settings::present")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Option<String>,
}

impl Feed {
    /// Checks a feed as configured: a key that is a word, an absolute `http` or `https` address, and a name that is
    /// not empty if there is one.
    pub fn check(&self) -> Result<(), String> {
        let word = !self.key.is_empty()
            && (self.key.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !word {
            return Err(format!(
                "'{}' is not a key: lower-case letters, digits and hyphens",
                self.key
            ));
        }
        if !web_address(&self.url) {
            return Err(format!(
                "the feed '{}' has no http or https address: '{}'",
                self.key, self.url
            ));
        }
        if self
            .name
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(format!("the name of the feed '{}' is empty", self.key));
        }
        Ok(())
    }
}

/// Reads an interval as the configuration writes times: a whole number and `s`, `m` or `h`, as `30m` or `2h`, no
/// shorter than [`SHORTEST`].
pub fn interval(written: &str) -> Result<Duration, String> {
    let wrong = || {
        format!(
            "'{written}' is not an interval: a whole number and 's', 'm' or 'h', as in '30m' or '2h', of at least \
             {} minutes",
            SHORTEST.as_secs() / 60
        )
    };
    let unit = written.chars().last().ok_or_else(wrong)?;
    let digits = written.strip_suffix(unit).ok_or_else(wrong)?;
    // Digits only: the number parser would also take a sign.
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(wrong());
    }
    let number: u64 = digits.parse().map_err(|_| wrong())?;
    let seconds = match unit {
        's' => Some(number),
        'm' => number.checked_mul(60),
        'h' => number.checked_mul(3600),
        _ => None,
    }
    .ok_or_else(wrong)?;
    let every = Duration::from_secs(seconds);
    if every < SHORTEST {
        return Err(wrong());
    }
    Ok(every)
}

/// How a feed is asked.
#[derive(Debug, Clone, Copy)]
enum Asking {
    Background,
    AtOnce,
}

/// The feeds that are asked, by key, and the answers that came and are not taken yet.
#[derive(Default)]
struct Answers {
    asked: HashSet<String>,
    /// When each feed was fetched, and the feed as read or why it could not be: read on the thread that fetched it,
    /// not the node's.
    came: HashMap<String, (Instant, Result<Channel, String>)>,
}

fn broken() -> Error {
    Error::Other("a thread that read a feed failed".into())
}

/// A source of podcasts.
pub struct Podcasts {
    feeds: Vec<Followed>,
    fetch: Fetch,
    every: Duration,
    asking: Asking,
    answers: Arc<Mutex<Answers>>,
}

struct Followed {
    feed: Feed,
    /// What the feed said when it was last read.
    read: Option<Channel>,
    /// When the last answer came, whether it was read or failed.
    answered: Option<Instant>,
    /// Why the last answer could not be read, if it could not.
    failure: Option<String>,
}

/// A feed as read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Channel {
    title: String,
    artwork: Option<String>,
    /// The newest first.
    episodes: Vec<Episode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Episode {
    guid: String,
    title: String,
    /// The day it was released, as `2026-11-30`, and the moment, in seconds since 1970 in UTC.
    released: Option<(String, i64)>,
    duration_ms: Option<u64>,
    artwork: Option<String>,
    url: String,
    encoding: Encoding,
}

impl Podcasts {
    /// A source of these feeds, read with `fetch` and read again when they are older than `every`.
    ///
    /// The feeds are asked on threads of the source's own (ADR 0031), so that the node never waits for them: a
    /// question about a feed whose first answer has not come yet is answered `timeout`, and asked again by the host
    /// a moment later, when the answer is there.
    pub fn new(feeds: Vec<Feed>, fetch: Fetch, every: Duration) -> Self {
        Self::asking(feeds, fetch, every, Asking::Background)
    }

    /// As [`new`](Self::new), with the feeds asked at once, on the caller's thread: for tests.
    pub fn answering_at_once(feeds: Vec<Feed>, fetch: Fetch, every: Duration) -> Self {
        Self::asking(feeds, fetch, every, Asking::AtOnce)
    }

    fn asking(feeds: Vec<Feed>, fetch: Fetch, every: Duration, asking: Asking) -> Self {
        Self {
            feeds: (feeds.into_iter())
                .map(|feed| Followed {
                    feed,
                    read: None,
                    answered: None,
                    failure: None,
                })
                .collect(),
            fetch,
            every,
            asking,
            answers: Arc::default(),
        }
    }

    fn index(&self, key: &str) -> Result<usize, Error> {
        (self.feeds.iter())
            .position(|followed| followed.feed.key == key)
            .ok_or(Error::NotFound)
    }

    /// The feed at `index` as last read. It is asked when it has not been, again when it was read longer ago than
    /// the interval, and, when it has never been read, again after a failed answer only once the shorter of the
    /// interval and [`SHORTEST`] has passed, so that a feed that is gone is not asked on every question. A feed
    /// never read is `timeout` until its first answer comes, and `unreachable` with the reason while its last
    /// answer failed.
    fn channel(&mut self, index: usize) -> Result<&Channel, Error> {
        self.take(index)?;
        let followed = &self.feeds[index];
        let wait = if followed.read.is_some() {
            self.every
        } else {
            self.every.min(SHORTEST)
        };
        if followed
            .answered
            .is_none_or(|answered| answered.elapsed() >= wait)
        {
            self.ask(index)?;
            self.take(index)?;
        }
        let followed = &self.feeds[index];
        match (&followed.read, &followed.failure) {
            (Some(channel), _) => Ok(channel),
            (None, Some(failure)) => Err(Error::Unreachable(failure.clone())),
            (None, None) => Err(Error::Timeout),
        }
    }

    /// Takes the answer that came for the feed at `index`, if one did. A failed answer, or one that is not a feed,
    /// leaves what was read before and is kept as the feed's failure until an answer is read.
    fn take(&mut self, index: usize) -> Result<(), Error> {
        let key = &self.feeds[index].feed.key;
        let came = self.answers.lock().map_err(|_| broken())?.came.remove(key);
        let Some((fetched, came)) = came else {
            return Ok(());
        };
        let followed = &mut self.feeds[index];
        // The interval counts from the fetch, not from when the node first asked after it.
        followed.answered = Some(fetched);
        match came {
            Ok(channel) => {
                followed.read = Some(channel);
                followed.failure = None;
            }
            Err(failure) => followed.failure = Some(failure),
        }
        Ok(())
    }

    /// Asks for the feed at `index`, unless it is asked already, on a thread of its own or at once.
    fn ask(&mut self, index: usize) -> Result<(), Error> {
        let Feed { key, url, .. } = self.feeds[index].feed.clone();
        if !(self.answers.lock().map_err(|_| broken())?.asked).insert(key.clone()) {
            return Ok(());
        }
        let (fetch, answers, asked) = (self.fetch.clone(), self.answers.clone(), key.clone());
        let job = move || {
            // A fetch that panics is a failed one, so that the feed is not left asked for ever.
            // Read here too, so that the node does not wait while a large feed is decoded and parsed.
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                fetch(&url).and_then(|body| channel(&body))
            }))
            .unwrap_or_else(|_| Err("the fetch failed".into()));
            // Also after a panic elsewhere, so that the feed is not left asked for ever.
            let mut answers = answers.lock().unwrap_or_else(PoisonError::into_inner);
            answers.asked.remove(&key);
            answers.came.insert(key, (Instant::now(), answer));
        };
        match self.asking {
            Asking::AtOnce => job(),
            Asking::Background => {
                let started = std::thread::Builder::new()
                    .name("jukelet-podcasts".into())
                    .spawn(job);
                if let Err(error) = started {
                    // Not asked after all, so that the next question asks again.
                    (self
                        .answers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .asked)
                        .remove(&asked);
                    return Err(Error::Other(format!("no thread to read a feed: {error}")));
                }
            }
        }
        Ok(())
    }

    /// The item of the feed at `index`: under its configured name, else under the title it gives itself once it
    /// has been read, else under its key. While its last answer could not be read, its second line says why, also
    /// when it shows the episodes read before.
    fn feed_item(&mut self, index: usize) -> Item {
        let read = self.channel(index);
        // A failure of the source itself, as a thread it could not start, is said as a failure of the feed is.
        let own = match &read {
            Err(Error::Other(reason)) => Some(reason.clone()),
            _ => None,
        };
        let read = read.ok().cloned();
        let Followed { feed, failure, .. } = &self.feeds[index];
        let failure = failure.as_ref().or(own.as_ref());
        let title = (feed.name.as_ref().map(|name| name.trim().to_owned()))
            .or_else(|| read.as_ref().map(|channel| channel.title.clone()))
            .unwrap_or_else(|| feed.key.clone());
        Item {
            external: format!("feed/{}", feed.key),
            title,
            subtitle: failure
                .as_ref()
                .map(|failure| format!("Not read: {failure}")),
            duration_ms: None,
            artwork: read.and_then(|channel| channel.artwork).map(Artwork::Url),
            playable: false,
            has_children: true,
            kind: Some(ItemKind::Podcast),
            number: None,
            released: None,
            policy: Default::default(),
            cache_for: None,
            ancestors: Vec::new(),
        }
    }

    fn episode(&mut self, key: &str, guid: &str) -> Result<Episode, Error> {
        let index = self.index(key)?;
        (self.channel(index)?.episodes.iter())
            .find(|episode| episode.guid == guid)
            .cloned()
            .ok_or(Error::NotFound)
    }
}

impl Source for Podcasts {
    /// The feeds of the configuration, in its order. Listing them starts reading those not read yet.
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Item>, Error> {
        Ok((0..self.feeds.len())
            .map(|index| self.feed_item(index))
            .collect())
    }

    fn get(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Item, Error> {
        match parse(&id) {
            Some(Id::Feed(key)) => {
                let index = self.index(key)?;
                Ok(self.feed_item(index))
            }
            Some(Id::Episode(key, guid)) => Ok(episode(key, &self.episode(key, guid)?)),
            None => Err(Error::NotFound),
        }
    }

    fn children(
        &mut self,
        id: ExternalId,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        // A page of none would never move on.
        let limit = (page.limit as usize).max(1);
        match parse(&id) {
            Some(Id::Feed(key)) => {
                let index = self.index(key)?;
                let episodes = &self.channel(index)?.episodes;
                // The cursor is where the next page starts, and the moment and guid of the last episode given, so
                // that a feed read again between two pages neither repeats nor skips an episode that was there
                // before, also when that episode has left the feed.
                let start = match &page.cursor {
                    None => 0,
                    Some(cursor) => {
                        let mut parts = cursor.splitn(3, ':');
                        let (at, moment, after) = (parts.next(), parts.next(), parts.next());
                        let at = at.and_then(|at| at.parse::<usize>().ok());
                        let (Some(at), Some(moment), Some(after)) = (at, moment, after) else {
                            return Err(Error::Other(format!(
                                "'{cursor}' is not a cursor of this source"
                            )));
                        };
                        let moment = moment.parse::<i64>().ok();
                        let found = (episodes.iter()).position(|episode| episode.guid == after);
                        match (found, moment) {
                            (Some(found), _) => found + 1,
                            // Gone, and it had a date: the first episode older than it, which neither repeats nor
                            // skips one however many came or went.
                            (None, Some(moment)) => (episodes.iter())
                                .position(|episode| {
                                    episode.released.as_ref().is_none_or(|(_, at)| *at < moment)
                                })
                                .unwrap_or(episodes.len()),
                            // Gone, and undated: where it was.
                            (None, None) => at,
                        }
                    }
                };
                let page: Vec<&Episode> = episodes.iter().skip(start).take(limit).collect();
                let end = start.saturating_add(page.len());
                let more = end < episodes.len();
                Ok(ItemPage {
                    next: (more.then(|| {
                        page.last().map(|last| {
                            let moment = last.released.as_ref().map(|(_, at)| at.to_string());
                            format!("{end}:{}:{}", moment.unwrap_or_default(), last.guid)
                        })
                    }))
                    .flatten(),
                    items: page.into_iter().map(|found| episode(key, found)).collect(),
                })
            }
            Some(Id::Episode(..)) => {
                self.get(id, None)?;
                Ok(ItemPage {
                    items: Vec::new(),
                    next: None,
                })
            }
            None => Err(Error::NotFound),
        }
    }

    fn forms(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<PlayableForm>, Error> {
        match parse(&id) {
            Some(Id::Episode(key, guid)) => {
                let episode = self.episode(key, guid)?;
                Ok(vec![PlayableForm::HttpStream(HttpStream {
                    url: episode.url,
                    encoding: episode.encoding,
                    live: false,
                })])
            }
            Some(Id::Feed(_)) => {
                self.get(id, None)?;
                Ok(Vec::new())
            }
            None => Err(Error::NotFound),
        }
    }

    /// A feed's or an episode's picture is at its own address, given as its artwork; none is handed over.
    fn artwork(
        &mut self,
        id: ExternalId,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Picture, Error> {
        match self.get(id, None) {
            Ok(_) | Err(Error::NotFound) => Err(Error::NotFound),
            Err(error) => Err(error),
        }
    }

    fn tree(&mut self) -> Option<&mut dyn TreeProvider> {
        Some(self)
    }
}

impl TreeProvider for Podcasts {
    /// The feeds, in the configuration's order. Listing them starts reading those not read yet, as the roots of the
    /// source do.
    fn roots(
        &mut self,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<Vec<Node>, Error> {
        Ok((0..self.feeds.len())
            .map(|index| {
                let item = self.feed_item(index);
                Node {
                    key: item.external,
                    name: item.title,
                    icon: item.artwork,
                    kind: NodeKind::Listing,
                    explicit: None,
                }
            })
            .collect())
    }

    fn child_nodes(
        &mut self,
        key: String,
        _page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<NodePage, Error> {
        self.feed_of(&key)?;
        Ok(NodePage {
            nodes: Vec::new(),
            next: None,
        })
    }

    /// The episodes, as the feed's children are given, with the same cursors.
    fn entries(
        &mut self,
        key: String,
        page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.feed_of(&key)?;
        self.children(key, page, None)
    }

    fn entries_by_prefix(
        &mut self,
        key: String,
        _prefix: String,
        _page: Page,
        _account: Option<jukelet_plugin_api::types::AccountId>,
    ) -> Result<ItemPage, Error> {
        self.feed_of(&key)?;
        Err(Error::NotSupported)
    }
}

impl Podcasts {
    /// The index of the feed whose node has this key.
    fn feed_of(&self, key: &str) -> Result<usize, Error> {
        match parse(key) {
            Some(Id::Feed(feed)) => self.index(feed),
            _ => Err(Error::NotFound),
        }
    }
}

enum Id<'a> {
    Feed(&'a str),
    Episode(&'a str, &'a str),
}

fn parse(id: &str) -> Option<Id<'_>> {
    if let Some(key) = id.strip_prefix("feed/") {
        return (!key.is_empty() && !key.contains('/')).then_some(Id::Feed(key));
    }
    let (key, guid) = id.strip_prefix("episode/")?.split_once('/')?;
    (!key.is_empty() && !guid.is_empty()).then_some(Id::Episode(key, guid))
}

fn episode(key: &str, episode: &Episode) -> Item {
    Item {
        external: format!("episode/{key}/{}", episode.guid),
        title: episode.title.clone(),
        subtitle: episode.released.as_ref().map(|(day, _)| day.clone()),
        duration_ms: episode.duration_ms,
        artwork: episode.artwork.clone().map(Artwork::Url),
        playable: true,
        has_children: false,
        kind: Some(ItemKind::Episode),
        number: None,
        released: episode.released.as_ref().map(|(_, moment)| *moment),
        policy: Default::default(),
        cache_for: None,
        ancestors: vec![format!("feed/{key}")],
    }
}

/// Whether `url` is an absolute `http` or `https` address.
fn web_address(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

/// The namespace of the elements that Apple's podcast directory defined and that most feeds carry.
const ITUNES: &str = "http://www.itunes.com/dtds/podcast-1.0.dtd";

/// Reads an RSS 2.0 feed, or says why it is not one. Episodes without a file to play are left out, and so is an
/// episode whose `guid` an earlier one has; the newest come first, and those without a date of release last, in
/// the feed's order.
fn channel(body: &[u8]) -> Result<Channel, String> {
    let decoded = decoded(body)?;
    let text = decoded.strip_prefix('\u{feff}').unwrap_or(&decoded);
    // Without a document type: a feed needs none, and its entities are a way to make a small file large.
    let document = roxmltree::Document::parse(text)
        .map_err(|error| format!("the feed is not XML: {error}"))?;
    let root = document.root_element();
    if !root.has_tag_name("rss") {
        return Err(format!(
            "the feed is not RSS: its root is '{}'",
            root.tag_name().name()
        ));
    }
    let channel = child(root, "channel").ok_or("the feed has no channel")?;
    let artwork = itunes_image(channel).or_else(|| {
        (child(channel, "image").and_then(|image| child(image, "url")))
            .map(text_of)
            .filter(|url| web_address(url))
    });
    let mut seen = HashSet::new();
    let mut episodes: Vec<Episode> = (channel.children())
        .filter(|node| node.has_tag_name("item"))
        .filter_map(|item| episode_of(item, artwork.as_ref()))
        .filter(|episode| seen.insert(episode.guid.clone()))
        .collect();
    // Stable: episodes released at the same moment, and those without a date, keep the feed's order.
    episodes.sort_by_key(|episode| {
        core::cmp::Reverse(episode.released.as_ref().map(|(_, moment)| *moment))
    });
    // What a node keeps of a feed stays bounded, whatever the feed lists.
    episodes.truncate(KEPT);
    Ok(Channel {
        title: child(channel, "title")
            .map(text_of)
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Podcast".into()),
        artwork,
        episodes,
    })
}

fn episode_of(item: roxmltree::Node<'_, '_>, channel_artwork: Option<&String>) -> Option<Episode> {
    let enclosure = child(item, "enclosure")?;
    // A space in a file's name, as feeds written by hand have, is written as an address needs it.
    let url = enclosure.attribute("url")?.trim().replace(' ', "%20");
    if !web_address(&url) {
        return None;
    }
    let guid = (child(item, "guid").map(text_of))
        .filter(|guid| !guid.is_empty())
        .unwrap_or_else(|| url.clone());
    let title = (child(item, "title").map(text_of))
        .filter(|title| !title.is_empty())
        .or_else(|| (itunes(item, "title").map(text_of)).filter(|title| !title.is_empty()))
        .unwrap_or_else(|| file_name(&url));
    Some(Episode {
        guid,
        title,
        released: child(item, "pubDate").and_then(|date| released(&text_of(date))),
        duration_ms: itunes(item, "duration").and_then(|duration| duration_ms(&text_of(duration))),
        artwork: itunes_image(item).or_else(|| channel_artwork.cloned()),
        encoding: encoding(enclosure.attribute("type").unwrap_or_default(), &url),
        url,
    })
}

/// The text of a feed in the encoding its XML declaration names, or in UTF-8 without one; a mark of the byte order
/// at its start wins over both, as XML has it. Only an encoding that is not known is refused.
fn decoded(body: &[u8]) -> Result<std::borrow::Cow<'_, str>, String> {
    let declared = declared_encoding(body).unwrap_or("utf-8");
    let encoding = encoding_rs::Encoding::for_label(declared.as_bytes())
        .ok_or_else(|| format!("the feed is in the encoding '{declared}', which is not known"))?;
    // A declaration that could be read as ASCII is not in UTF-16, whatever it says; XML then reads it as UTF-8.
    let encoding = if encoding == encoding_rs::UTF_16LE || encoding == encoding_rs::UTF_16BE {
        encoding_rs::UTF_8
    } else {
        encoding
    };
    // A stray byte that does not fit, as feeds written by hand have in their notes, becomes U+FFFD and costs the
    // feed nothing else; a feed that is not XML at all is refused by the parser.
    let (text, _, _) = encoding.decode(body);
    Ok(text)
}

/// The value of `encoding` in the XML declaration at the start of a feed, read as ASCII, which every encoding a
/// declaration may name writes it in apart from UTF-16, whose mark of the byte order says it.
fn declared_encoding(body: &[u8]) -> Option<&str> {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    let end = (body.iter()).position(|byte| *byte == b'>')?;
    let declaration = std::str::from_utf8(body.get(..end)?)
        .ok()?
        .strip_prefix("<?xml")?;
    let (_, rest) = declaration.split_once("encoding")?;
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let quote = rest
        .chars()
        .next()
        .filter(|quote| matches!(quote, '"' | '\''))?;
    let rest = &rest[1..];
    Some(&rest[..rest.find(quote)?])
}

/// The first child of `node` named `name` in no namespace, as RSS writes its own elements.
fn child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    (node.children()).find(|child| {
        child.is_element()
            && child.tag_name().name() == name
            && child.tag_name().namespace().is_none()
    })
}

fn itunes<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    (node.children()).find(|child| child.has_tag_name((ITUNES, name)))
}

fn itunes_image(node: roxmltree::Node<'_, '_>) -> Option<String> {
    itunes(node, "image")
        .and_then(|image| image.attribute("href"))
        .map(|url| url.trim().to_owned())
        .filter(|url| web_address(url))
}

/// The text of an element and of everything in it, with white space at its ends removed.
fn text_of(node: roxmltree::Node<'_, '_>) -> String {
    let text: String = (node.descendants())
        .filter(roxmltree::Node::is_text)
        .filter_map(|text| text.text())
        .collect();
    text.trim().to_owned()
}

/// The last part of the path of an address, without its query.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// The encoding of an enclosure, in the words of `docs/plugin-api.md` section 14: by the type the feed gives it,
/// else by the end of its address; left out when neither says.
fn encoding(media_type: &str, url: &str) -> Encoding {
    let media_type = media_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let by_type = match media_type.as_str() {
        "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mp3" | "audio/x-mpeg" => {
            Some((Some("mp3"), Some("mp3")))
        }
        // An MPEG-4 file may hold AAC or Apple Lossless, which only the file says; as the source of local files does,
        // the codec is left out.
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "audio/x-m4b" | "video/mp4" | "video/x-m4v" => {
            Some((Some("mp4"), None))
        }
        "audio/aac" | "audio/aacp" | "audio/x-aac" => Some((Some("adts"), Some("aac"))),
        "audio/ogg" | "audio/vorbis" => Some((Some("ogg"), None)),
        "audio/opus" => Some((Some("ogg"), Some("opus"))),
        "audio/flac" | "audio/x-flac" => Some((Some("flac"), Some("flac"))),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some((Some("wav"), None)),
        _ => None,
    };
    let extension = file_name(url)
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    let by_name = match extension.as_deref() {
        Some("mp3") => (Some("mp3"), Some("mp3")),
        Some("m4a" | "m4b" | "mp4" | "m4v") => (Some("mp4"), None),
        Some("wav") => (Some("wav"), None),
        Some("aac") => (Some("adts"), Some("aac")),
        Some("ogg" | "oga") => (Some("ogg"), None),
        Some("opus") => (Some("ogg"), Some("opus")),
        Some("flac") => (Some("flac"), Some("flac")),
        _ => (None, None),
    };
    let (container, codec) = by_type.unwrap_or(by_name);
    Encoding {
        container: container.map(Into::into),
        codec: codec.map(Into::into),
    }
}

/// How long an episode plays, as `itunes:duration` writes it: seconds, `MM:SS` or `HH:MM:SS`.
fn duration_ms(written: &str) -> Option<u64> {
    let mut seconds: u64 = 0;
    let parts: Vec<&str> = written.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for (index, part) in parts.iter().enumerate() {
        // The last part may have a fraction, which is dropped.
        let whole = if index + 1 == parts.len() {
            part.split_once('.').map_or(*part, |(whole, _)| whole)
        } else {
            part
        };
        if whole.is_empty() || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(whole.parse().ok()?)?;
    }
    (seconds > 0).then(|| seconds.saturating_mul(1000))
}

/// The day an episode was released, as `2026-11-30` in the feed's own time zone, and the moment, in seconds since
/// 1970 in UTC: from a date of RFC 822 as RSS writes it (`Mon, 30 Nov 2026 06:00:00 +0100`), or from one of
/// ISO 8601 (`2026-11-30T06:00:00Z`), which some feeds write instead.
fn released(written: &str) -> Option<(String, i64)> {
    let written = written.trim();
    let (year, month, day, time, zone) = if written.as_bytes().get(4) == Some(&b'-') {
        iso_8601(written)?
    } else {
        rfc_822(written)?
    };
    // Years a podcast can have been released in, which also keep the arithmetic below far from overflowing.
    if !(1900..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days_in(year, month)).contains(&day)
    {
        return None;
    }
    let (hours, minutes, seconds) = time;
    if hours > 23 || minutes > 59 || seconds > 60 {
        return None;
    }
    let moment =
        days_from_civil(year, month, day) * 86_400 + hours * 3600 + minutes * 60 + seconds - zone;
    Some((format!("{year:04}-{month:02}-{day:02}"), moment))
}

/// How many days the month has in that year.
fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

type Parts = (i64, i64, i64, (i64, i64, i64), i64);

fn rfc_822(written: &str) -> Option<Parts> {
    // The day of the week is optional, with its comma or without it, and says nothing the date does not.
    let date = written.split_once(',').map_or(written, |(_, date)| date);
    let mut words = date.split_whitespace().peekable();
    if words.peek()?.starts_with(|c: char| c.is_ascii_alphabetic()) {
        words.next();
    }
    let day: i64 = words.next()?.parse().ok()?;
    let month = words.next()?.get(..3)?.to_ascii_lowercase();
    let month = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .position(|name| *name == month)? as i64
        + 1;
    let year: i64 = words.next()?.parse().ok()?;
    let year = match year {
        0..50 => 2000 + year,
        50..100 => 1900 + year,
        _ => year,
    };
    let time = match words.next() {
        Some(time) => clock(time)?,
        None => (0, 0, 0),
    };
    let zone = words.next().map_or(Some(0), zone_822)?;
    Some((year, month, day, time, zone))
}

fn iso_8601(written: &str) -> Option<Parts> {
    let (date, rest) = written.split_once(['T', ' ']).unwrap_or((written, ""));
    let mut parts = date.splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if rest.is_empty() {
        return Some((year, month, day, (0, 0, 0), 0));
    }
    let at = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
    let (time, zone) = rest.split_at(at);
    let zone = match zone {
        "" | "Z" | "z" => 0,
        zone => offset(&zone.replace(':', ""))?,
    };
    // A fraction of a second is dropped, and a space before the zone.
    let time = time.trim_end();
    let time = time.split_once('.').map_or(time, |(whole, _)| whole);
    Some((year, month, day, clock(time)?, zone))
}

/// `HH:MM` or `HH:MM:SS`.
fn clock(written: &str) -> Option<(i64, i64, i64)> {
    // Without a sign: the number parser would take one.
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse::<u8>().ok().map(i64::from))
            .flatten()
    };
    let mut parts = written.split(':');
    let hours = number(parts.next()?)?;
    let minutes = number(parts.next()?)?;
    let seconds = parts.next().map_or(Some(0), number)?;
    parts.next().is_none().then_some((hours, minutes, seconds))
}

/// The offset of a zone of RFC 822 from UTC, in seconds; a zone it does not know is taken as UTC.
fn zone_822(zone: &str) -> Option<i64> {
    let hours = match zone.to_ascii_uppercase().as_str() {
        "EDT" => -4,
        "EST" | "CDT" => -5,
        "CST" | "MDT" => -6,
        "MST" | "PDT" => -7,
        "PST" => -8,
        // Written `+0100` as RFC 822 has it, or `+01:00`, `GMT+0100` or `UTC+01:00` as some feeds write it.
        upper => {
            let rest = ["GMT", "UTC", "UT"]
                .iter()
                .find_map(|named| upper.strip_prefix(named))
                .unwrap_or(upper);
            if rest.starts_with(['+', '-']) {
                return offset(&rest.replace(':', ""));
            }
            0
        }
    };
    Some(hours * 3600)
}

/// `+hhmm` or `-hhmm`, in seconds.
fn offset(zone: &str) -> Option<i64> {
    let (sign, digits) = zone.split_at_checked(1)?;
    if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    let seconds = hours * 3600 + minutes * 60;
    Some(if sign == "-" { -seconds } else { seconds })
}

/// Days since 1970-01-01 of a date of the proleptic Gregorian calendar (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_era_days - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_of_both_forms_give_the_day_and_the_moment() {
        assert_eq!(
            released("Mon, 30 Nov 2026 06:00:00 +0100"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("2026-11-30T05:00:00Z"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("30 Nov 2026 00:00 EST"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("1 Jan 1970 00:00:00 GMT"),
            Some(("1970-01-01".into(), 0))
        );
        assert_eq!(
            released("2024-02-29"),
            Some(("2024-02-29".into(), 1_709_164_800))
        );
        assert_eq!(
            released("Mon 30 Nov 2026 06:00:00 +01:00"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("2026-11-30 06:00:00 +0100"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("Mon, 30 Nov 2026 06:00:00 GMT+0100"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        assert_eq!(
            released("Mon, 30 Nov 2026 06:00:00 UTC+01:00"),
            Some(("2026-11-30".into(), 1_796_014_800))
        );
        // Found by the review of G3: a year so large that the moment would overflow, and a time with a sign.
        assert_eq!(released("Mon, 30 Nov 1000000000000 06:00:00 GMT"), None);
        assert_eq!(released("30 Nov 2026 -5:-3 GMT"), None);
        assert_eq!(released("2026-02-30"), None);
        assert_eq!(released("31 Apr 2026 06:00 GMT"), None);
        assert_eq!(released("yesterday"), None);
        assert_eq!(released("Mon, 32 Nov 2026 06:00:00 GMT"), None);
    }

    #[test]
    fn a_feed_is_read_in_the_encoding_it_declares() {
        let latin = b"<?xml version=\"1.0\" encoding=\"ISO-8859-2\"?><rss/>";
        assert_eq!(declared_encoding(latin), Some("ISO-8859-2"));
        let mut polish = b"<?xml version='1.0' encoding='windows-1250'?><rss>".to_vec();
        polish.extend([0xA3, 0xF3, 0x64, 0x9F]); // "Łódź"
        polish.extend(b"</rss>");
        assert!(decoded(&polish).unwrap().contains("Łódź"));
        assert_eq!(declared_encoding(b"<rss/>"), None);
        // Found by the third review of G3: a declaration that says UTF-16 but is written in ASCII.
        assert_eq!(
            decoded(b"<?xml version=\"1.0\" encoding=\"UTF-16\"?><rss/>").unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?><rss/>"
        );
        // A stray byte costs the feed nothing else.
        assert_eq!(decoded(b"<rss>\xFF</rss>").unwrap(), "<rss>\u{FFFD}</rss>");
        assert!(decoded(b"<?xml encoding=\"klingon\"?><rss/>").is_err());
    }

    #[test]
    fn durations_are_seconds_or_clock_times() {
        assert_eq!(duration_ms("3723"), Some(3_723_000));
        assert_eq!(duration_ms("62:03"), Some(3_723_000));
        assert_eq!(duration_ms("1:02:03"), Some(3_723_000));
        assert_eq!(duration_ms("1:02:03.5"), Some(3_723_000));
        assert_eq!(duration_ms("0"), None);
        assert_eq!(duration_ms("an hour"), None);
        assert_eq!(duration_ms("1:2:3:4"), None);
    }

    #[test]
    fn intervals_are_minutes_or_hours_and_not_too_short() {
        assert_eq!(interval("30m"), Ok(Duration::from_secs(1800)));
        assert_eq!(interval("2h"), Ok(Duration::from_secs(7200)));
        assert_eq!(interval("600s"), Ok(Duration::from_secs(600)));
        for wrong in ["1m", "90s", "-5m", "m", "", "1d", "+30m"] {
            assert!(interval(wrong).is_err(), "{wrong}");
        }
    }
}
