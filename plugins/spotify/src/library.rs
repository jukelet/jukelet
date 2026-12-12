//! The account's library and the items of the service, read through the Web API as an app in development mode gets
//! it (row C1 of the plan of 0.4; `docs/open-questions.md`, section 1.1).
//!
//! The items, by identifier:
//!
//! - `library/albums`, `library/artists`, `library/playlists`, `library/shows`, `library/audiobooks` and
//!   `library/tracks`: the shelves of the account's library, which are folders of the plugin's own. Their children
//!   are what the account saved or follows (`GET /me/albums`, `/me/following?type=artist`, `/me/playlists`,
//!   `/me/shows`, `/me/audiobooks`, `/me/tracks`).
//! - Everything else is named by the URI the service gives it, as `spotify:album:<id>`: an album opens its tracks
//!   (`/albums/{id}/tracks`), an artist their albums (`/artists/{id}/albums`, ten a request), a playlist its entries
//!   (`/playlists/{id}/items`), a show its episodes (`/shows/{id}/episodes`), an audiobook its chapters
//!   (`/audiobooks/{id}/chapters`). A track and an episode are played by their URI, as a service URI (ADR 0015); a
//!   chapter is an episode to the service and has an episode's URI.
//!
//! What an item is does not depend on the account that asks (D183, D194): every playlist can be opened and every
//! track and episode is playable, as the thing it is. What the service does not let an account do is refused when
//! it is tried: the entries of a playlist come only for an account that owns it or collaborates on it, and the
//! service's refusal (403) of them, with its words, is the answer of the listing; a track the service will not
//! play for an account is refused by whatever plays it. An entry without an identifier, as a file of the
//! listener's own in a playlist, and an entry without a name, as an album that was taken down, are left out. A
//! track a playlist holds many times is listed where it is first, whichever page is asked for: when the source does not remember the
//! entries before a page, it reads them again, a few requests at each try, and answers `timeout` until it has them
//! (D178).
//!
//! One request describes one item: the service has no request for several. A list is asked in pages of at most
//! fifty, and an item is described the same from every list it is in, so an album's tracks and a show's episodes,
//! which the service lists without their album or show, are described with a request for that album or show, kept
//! for [`REMEMBERED`] seconds. An album is kept under its first artist, and a track under its album and its own
//! artists, as their ancestors, so that what plays after a track by its artist can be found (`core.next: artist`), and
//! so that the tracks of an artist are told from the others of an album the service lists under the artist, as a
//! recital of several composers is. An album
//! that a list describes is remembered as the container of its tracks, as one asked for is, so that its tracks are
//! listed with one request.
//!
//! A search (`GET /search`) asks for one kind of the service at a time, ten results a request at most, and pages
//! through the kinds one after another: artists, albums, playlists, tracks, shows, and audiobooks where the account
//! has them. It finds no episodes: the service describes an episode it finds without its show, which every other
//! answer names, and asking for each would cost a request an episode.
//!
//! A favourite is marked and taken away with `PUT` and `DELETE /me/library`, which take the URI of any of the
//! service's things; a shelf is the plugin's own and is not marked.
//!
//! Every request to read a list or to search is one of exploration ([`Urgency::Exploration`]), the question who the
//! account is among them; the description of one item, which the host asks for by itself to draw and refresh its
//! tiles, is one of background ([`Urgency::Background`]), which leaves room for a list a press opens; a mark is asked
//! as playback is, as someone pressed a key for it.

use crate::client::{Client, Failure};
use crate::http::{Method, encoded};
use crate::limits::{Urgency, WINDOW};
use jukelet_plugin_api::types::{
    Artwork, ContentPolicy, Error, Item, ItemKind, ItemNumber, ItemPage,
};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

/// The name of the service in a service URI (ADR 0015).
pub const SERVICE: &str = "spotify";

/// How long, in seconds, the plugin remembers in its memory what the service said of an item: long enough that
/// opening a list and then its items asks once, short enough that what is shown is what the service has. Nothing
/// is written anywhere; what the host keeps, and for how long, is the host's (D90).
pub const REMEMBERED: u64 = 15 * 60;

/// For how many seconds the host may keep what the service said of an item, and its picture, where they outlive the
/// program: a day (D90). The service's terms allow temporary caching only.
pub const KEPT_FOR: u32 = 24 * 60 * 60;

/// What the service's terms ask of every item of the service (ADR 0021, Q-01; D169): no other sound over it, no
/// use as an alarm, its title and whose it is shown where it plays, and its picture shown as it is given.
pub const POLICY: ContentPolicy = ContentPolicy {
    no_overlap: true,
    no_alarm: true,
    metadata_required: true,
    artwork_as_given: true,
};

/// The most items the service gives in one request of a list, and of an artist's albums.
const MOST: u32 = 50;
const MOST_ALBUMS_OF_AN_ARTIST: u32 = 10;

/// The most results of a search in one request, and the furthest offset the service pages a search to.
const MOST_FOUND: u32 = 10;
const FURTHEST_FOUND: u64 = 1000;

/// How many requests one try at a page may take when the service's pages hold nothing that can be shown. A page
/// that is not found within them is answered `timeout`, and the next try goes on where this one came to.
const ROUNDS: usize = 5;

/// Of how many playlists the entries are remembered at once, and of how many pages how far a try came.
const PLAYLISTS_REMEMBERED: usize = 50;
const TRIES_REMEMBERED: usize = 200;

/// A shelf of the account's library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shelf {
    Albums,
    Artists,
    Playlists,
    Shows,
    Audiobooks,
    Tracks,
}

impl Shelf {
    pub(crate) const ALL: [Shelf; 6] = [
        Shelf::Albums,
        Shelf::Artists,
        Shelf::Playlists,
        Shelf::Shows,
        Shelf::Audiobooks,
        Shelf::Tracks,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Shelf::Albums => "library/albums",
            Shelf::Artists => "library/artists",
            Shelf::Playlists => "library/playlists",
            Shelf::Shows => "library/shows",
            Shelf::Audiobooks => "library/audiobooks",
            Shelf::Tracks => "library/tracks",
        }
    }

    /// The shelf's name. It is English until names come from the message catalogue (ADR 0024); a household names
    /// a tile as it likes.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Shelf::Albums => "Albums",
            Shelf::Artists => "Artists",
            Shelf::Playlists => "Playlists",
            Shelf::Shows => "Podcasts",
            Shelf::Audiobooks => "Audiobooks",
            Shelf::Tracks => "Liked songs",
        }
    }

    pub(crate) fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shelf| shelf.id() == id)
    }

    pub(crate) fn item(self) -> Item {
        Item {
            external: self.id().to_owned(),
            title: self.name().to_owned(),
            subtitle: None,
            duration_ms: None,
            artwork: None,
            playable: false,
            has_children: true,
            kind: Some(ItemKind::Folder),
            number: None,
            released: None,
            // A shelf is the plugin's own and is never played.
            policy: ContentPolicy::default(),
            cache_for: None,
            ancestors: Vec::new(),
        }
    }
}

/// What the service names with a URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thing {
    Album,
    Artist,
    Playlist,
    Show,
    Audiobook,
    Track,
    Episode,
}

impl Thing {
    fn word(self) -> &'static str {
        match self {
            Thing::Album => "album",
            Thing::Artist => "artist",
            Thing::Playlist => "playlist",
            Thing::Show => "show",
            Thing::Audiobook => "audiobook",
            Thing::Track => "track",
            Thing::Episode => "episode",
        }
    }

    fn uri(self, key: &str) -> String {
        format!("{SERVICE}:{}:{key}", self.word())
    }
}

/// Whether text is an identifier of the service: letters and digits, so that it can stand in a path as it is.
fn is_key(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The kind and the identifier in a URI of the service, as `spotify:album:<id>`.
fn thing(id: &str) -> Option<(Thing, &str)> {
    let (word, key) = id.strip_prefix("spotify:")?.split_once(':')?;
    let thing = [
        Thing::Album,
        Thing::Artist,
        Thing::Playlist,
        Thing::Show,
        Thing::Audiobook,
        Thing::Track,
        Thing::Episode,
    ]
    .into_iter()
    .find(|thing| thing.word() == word)?;
    is_key(key).then_some((thing, key))
}

/// Whether an identifier is of what is played and holds nothing: a track, or an episode or a chapter.
pub(crate) fn holds_nothing(id: &str) -> bool {
    matches!(thing(id), Some((Thing::Track | Thing::Episode, _)))
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

/// The identifier of an object of the service, if it has one that can be used.
fn key(value: &Value) -> Option<&str> {
    text(value, "id").filter(|key| is_key(key))
}

/// The name of an object, if it has one that is not empty.
fn name(value: &Value) -> Option<&str> {
    text(value, "name").filter(|name| !name.trim().is_empty())
}

/// The first of an object's pictures, which the service lists the widest first, at its address.
fn picture(value: &Value) -> Option<Artwork> {
    let url = text(value.get("images")?.get(0)?, "url")?;
    let absolute = ["https://", "http://"].iter().any(|scheme| {
        url.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    });
    absolute.then(|| Artwork::Url(url.to_owned()))
}

/// The names in a list of objects, as the artists of a track, in one line.
fn names(value: &Value, list: &str) -> Option<String> {
    let names: Vec<&str> = (value.get(list)?.as_array()?.iter())
        .filter_map(name)
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

fn number(value: &Value, name: &str) -> Option<u32> {
    (value.get(name)?.as_u64()).and_then(|number| u32::try_from(number).ok())
}

/// The day the service names as a release date, as seconds since 1970 in UTC: `2020`, `2020-05` or `2020-05-17`,
/// with the first month and the first day for what it leaves out.
fn released(value: &Value) -> Option<i64> {
    let mut parts = text(value, "release_date")?.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next().map_or(Some(1), |month| month.parse().ok())?;
    let day: i64 = parts.next().map_or(Some(1), |day| day.parse().ok())?;
    if parts.next().is_some()
        || !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    // The days from 1970-01-01 to a day of the Gregorian calendar, counted in years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400)
}

/// An item of the service with what every kind has; the kind's own is set by its maker.
fn item(thing: Thing, value: &Value, kind: ItemKind) -> Option<Item> {
    Some(Item {
        cache_for: Some(KEPT_FOR),
        external: thing.uri(key(value)?),
        title: name(value)?.to_owned(),
        subtitle: None,
        duration_ms: None,
        artwork: picture(value),
        playable: false,
        has_children: false,
        kind: Some(kind),
        number: None,
        released: None,
        policy: POLICY,
        ancestors: Vec::new(),
    })
}

fn album(value: &Value) -> Option<Item> {
    Some(Item {
        subtitle: names(value, "artists"),
        has_children: true,
        released: released(value),
        ancestors: first_artist(value).into_iter().collect(),
        ..item(Thing::Album, value, ItemKind::Album)?
    })
}

fn artist(value: &Value) -> Option<Item> {
    Some(Item {
        has_children: true,
        ..item(Thing::Artist, value, ItemKind::Artist)?
    })
}

fn show(value: &Value) -> Option<Item> {
    Some(Item {
        has_children: true,
        ..item(Thing::Show, value, ItemKind::Podcast)?
    })
}

/// An audiobook is described as an album and its chapters as its tracks, numbered: the contract has no kind for
/// either yet.
fn audiobook(value: &Value) -> Option<Item> {
    Some(Item {
        subtitle: names(value, "authors"),
        has_children: true,
        ..item(Thing::Audiobook, value, ItemKind::Album)?
    })
}

/// A playlist. It can be opened as every playlist can; whether the service gives its entries to the account that
/// asks is found when they are asked for.
fn playlist(value: &Value) -> Option<Item> {
    Some(Item {
        subtitle: (value.get("owner"))
            .and_then(|owner| text(owner, "display_name"))
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned),
        has_children: true,
        ..item(Thing::Playlist, value, ItemKind::Playlist)?
    })
}

/// What an item takes from the container it is in.
#[derive(Debug, Clone)]
struct Parent {
    uri: String,
    name: Option<String>,
    artwork: Option<Artwork>,
}

impl Parent {
    fn of(thing: Thing, value: &Value) -> Option<Self> {
        Some(Self {
            uri: thing.uri(key(value)?),
            name: name(value).map(str::to_owned),
            artwork: picture(value),
        })
    }

    /// The album an item describes, as the container of its tracks.
    fn of_album(item: &Item) -> Option<Self> {
        (item.kind == Some(ItemKind::Album) && thing(&item.external)?.0 == Thing::Album).then(
            || Self {
                uri: item.external.clone(),
                name: Some(item.title.clone()),
                artwork: item.artwork.clone(),
            },
        )
    }
}

/// The URIs of the artists an object names, each once, in its order.
fn artists(value: &Value) -> Vec<String> {
    let mut uris: Vec<String> = Vec::new();
    let listed = (value.get("artists").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
    for uri in listed
        .iter()
        .filter_map(key)
        .map(|key| Thing::Artist.uri(key))
    {
        if !uris.contains(&uri) {
            uris.push(uri);
        }
    }
    uris
}

/// The URI of the first artist an object names, as an album's: the artist it is kept under.
fn first_artist(value: &Value) -> Option<String> {
    let artist = value.get("artists")?.as_array()?.first()?;
    Some(Thing::Artist.uri(key(artist)?))
}

/// A track, with its album's picture and inside its album and its own artists, the first first. The album is in the
/// track where the service describes a track whole, and is `given` where it lists the tracks of an album.
fn track(value: &Value, given: Option<&Parent>) -> Option<Item> {
    let own = (value.get("album")).and_then(|album| Parent::of(Thing::Album, album));
    let parent = own.as_ref().or(given);
    let base = item(Thing::Track, value, ItemKind::Track)?;
    Some(Item {
        subtitle: names(value, "artists"),
        duration_ms: value.get("duration_ms").and_then(Value::as_u64),
        artwork: parent.and_then(|album| album.artwork.clone()),
        playable: true,
        number: number(value, "track_number")
            .filter(|track| *track > 0)
            .map(|track| ItemNumber {
                disc: number(value, "disc_number"),
                track,
            }),
        ancestors: (parent.map(|album| album.uri.clone()).into_iter())
            .chain(artists(value))
            .collect(),
        ..base
    })
}

/// An episode of a show, or a chapter of an audiobook, which the service describes alike: with its own picture or
/// else its container's, named by its container in the second line, and inside it.
fn part(value: &Value, parent: Option<&Parent>, kind: ItemKind) -> Option<Item> {
    let base = item(Thing::Episode, value, kind)?;
    Some(Item {
        subtitle: parent.and_then(|parent| parent.name.clone()),
        duration_ms: value.get("duration_ms").and_then(Value::as_u64),
        artwork: (base.artwork.clone())
            .or_else(|| parent.and_then(|parent| parent.artwork.clone())),
        playable: true,
        number: number(value, "chapter_number").map(|track| ItemNumber { disc: None, track }),
        released: released(value),
        ancestors: parent
            .map(|parent| parent.uri.clone())
            .into_iter()
            .collect(),
        ..base
    })
}

fn episode(value: &Value, given: Option<&Parent>) -> Option<Item> {
    let own = (value.get("show")).and_then(|show| Parent::of(Thing::Show, show));
    part(value, own.as_ref().or(given), ItemKind::Episode)
}

fn chapter(value: &Value, given: Option<&Parent>) -> Option<Item> {
    let own = (value.get("audiobook")).and_then(|book| Parent::of(Thing::Audiobook, book));
    part(value, own.as_ref().or(given), ItemKind::Track)
}

/// An entry of a playlist: a track or an episode, by what it says it is.
fn entry(value: &Value) -> Option<Item> {
    let played = (value.get("item"))
        .filter(|item| !item.is_null())
        .or_else(|| value.get("track"))?;
    match text(played, "type") {
        Some("episode") => episode(played, None),
        _ => track(played, None),
    }
}

/// That the service refused (403) the account that asks the entries of a playlist, with the service's own words,
/// as a refusal of the account is said. The likely cause is that the account neither owns the playlist nor
/// collaborates on it, but a 403 does not say so, and may have another cause.
fn not_given(said: &str) -> Error {
    let likely = "the service refuses the account the entries of the playlist, likely because it neither owns \
                  the playlist nor collaborates on it";
    Error::Other(match said.is_empty() {
        true => likely.into(),
        false => format!("{likely}: {said}"),
    })
}

/// The failure as the contract says it; an answer that the thing asked for is not there is `not-found`.
fn unknown(failure: Failure) -> Error {
    match failure {
        Failure::Unexpected {
            status: 400 | 404, ..
        } => Error::NotFound,
        failure => failure.into(),
    }
}

/// The entries of a playlist from its first, as far as they were read.
struct Listed {
    /// When they were last used.
    used: u64,
    /// For each entry of the service, in its order, the item it gives, or none.
    ids: Vec<Option<String>>,
}

/// The reader of one account's library. What it remembers is of that account, and is dropped when the account
/// may have changed ([`Library::of`]).
pub(crate) struct Library {
    client: Client,
    /// The generation of the client what is remembered was learnt under.
    generation: u64,
    /// The albums, shows and audiobooks asked for, by URI, with the time they were asked at.
    parents: HashMap<String, (u64, Parent)>,
    /// The entries of playlists, by the playlist's URI.
    listed: HashMap<String, Listed>,
    /// How far a try at a page came that did not find it, by the list and the page's cursor, with the time.
    tries: HashMap<String, (u64, String)>,
    /// When the last marks of favourites were sent, the oldest first, as many as [`MARKS`].
    marks: VecDeque<u64>,
    /// What the question asked now is for, and the seconds the plugin's own count held a request of it back for.
    urgency: Urgency,
    held: Option<u32>,
}

/// How many marks of favourites one account sends within the window of the ceilings ([`WINDOW`]) at most: marks are
/// asked as playback is, and presses on a heart one after another must not take what playback needs (D176).
pub const MARKS: usize = 5;

impl Library {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            generation: client.generation(),
            client,
            parents: HashMap::new(),
            listed: HashMap::new(),
            tries: HashMap::new(),
            marks: VecDeque::new(),
            urgency: Urgency::Exploration,
            held: None,
        }
    }

    /// Makes the library that of the account as it is under `generation`: what was learnt under another, of an
    /// account that may have been another, is dropped.
    pub(crate) fn of(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.parents.clear();
            self.listed.clear();
            self.tries.clear();
        }
    }

    /// Where the next try at a page goes on, if an earlier one came somewhere.
    fn came_to(&mut self, page: &str) -> Option<String> {
        let now = self.now();
        (self.tries).retain(|_, (tried, _)| now.saturating_sub(*tried) < REMEMBERED);
        self.tries.get(page).map(|(_, reached)| reached.clone())
    }

    /// Remembers how far a try at a page came, and gives the answer for it: not come yet.
    fn not_yet(&mut self, page: String, reached: String) -> Error {
        if self.tries.len() >= TRIES_REMEMBERED {
            self.tries.clear();
        }
        let now = self.now();
        self.tries.insert(page, (now, reached));
        Error::Timeout
    }

    fn ask(&mut self, path: &str) -> Result<Value, Failure> {
        let asked = self.client.get(self.urgency, path);
        if let Err(Failure::Held { seconds }) = &asked {
            self.held = Some(*seconds);
        }
        asked
    }

    /// Asks what follows with `urgency`: a question for a screen, or the description of an item the host asks for by
    /// itself ([`Urgency::Background`]).
    pub(crate) fn asking_as(&mut self, urgency: Urgency) {
        self.urgency = urgency;
        self.held = None;
    }

    /// The seconds after which the plugin's own count has room again, if it held back a request of the question
    /// asked last: the question is then asked again, and nothing of it is remembered.
    pub(crate) fn held(&mut self) -> Option<u32> {
        self.held.take()
    }

    fn now(&self) -> u64 {
        (self.client.clock())()
    }

    /// One object of the service, as `/albums/<id>`; what is kept of it as a container is remembered.
    fn one(&mut self, thing: Thing, key: &str) -> Result<Value, Error> {
        let path = match thing {
            // Without its entries, which are asked for in pages of their own.
            Thing::Playlist => {
                format!("/playlists/{key}?fields=id,name,images,owner(display_name)")
            }
            thing => format!("/{}s/{key}", thing.word()),
        };
        let value = self.ask(&path).map_err(unknown)?;
        let holds = matches!(thing, Thing::Album | Thing::Show | Thing::Audiobook);
        if let Some(parent) = Parent::of(thing, &value).filter(|_| holds) {
            let now = self.now();
            (self.parents).retain(|_, (asked, _)| now.saturating_sub(*asked) < REMEMBERED);
            self.parents.insert(parent.uri.clone(), (now, parent));
        }
        Ok(value)
    }

    /// Remembers the albums among `items` as the containers of their tracks, as an album asked for is.
    fn keep_albums(&mut self, items: &[Item]) {
        let now = self.now();
        for parent in items.iter().filter_map(Parent::of_album) {
            self.parents.insert(parent.uri.clone(), (now, parent));
        }
    }

    /// The container the items of a list are in, from what is remembered or asked for.
    fn parent(&mut self, thing: Thing, key: &str) -> Result<Parent, Error> {
        let now = self.now();
        match self.parents.get(&thing.uri(key)) {
            Some((asked, parent)) if now.saturating_sub(*asked) < REMEMBERED => Ok(parent.clone()),
            _ => {
                let value = self.one(thing, key)?;
                Parent::of(thing, &value).ok_or(Error::NotFound)
            }
        }
    }

    /// Describes an item.
    pub(crate) fn item(&mut self, id: &str) -> Result<Item, Error> {
        if let Some(shelf) = Shelf::of(id) {
            return Ok(shelf.item());
        }
        let (thing, key) = thing(id).ok_or(Error::NotFound)?;
        let described = match thing {
            Thing::Album => album(&self.one(thing, key)?),
            Thing::Artist => artist(&self.one(thing, key)?),
            Thing::Show => show(&self.one(thing, key)?),
            Thing::Audiobook => audiobook(&self.one(thing, key)?),
            Thing::Track => track(&self.one(thing, key)?, None),
            Thing::Playlist => playlist(&self.one(thing, key)?),
            // A chapter of an audiobook has an episode's URI, and is asked for as a chapter when the service
            // has no such episode.
            Thing::Episode => match self.one(thing, key) {
                Ok(value) => episode(&value, None),
                Err(Error::NotFound) => {
                    let value = self.ask(&format!("/chapters/{key}")).map_err(unknown)?;
                    chapter(&value, None)
                }
                Err(error) => return Err(error),
            },
        };
        // An object without a name is none the source has. The item keeps the identifier it was asked by, also
        // where the service answers with another it plays in its place.
        let mut described = described.ok_or(Error::NotFound)?;
        described.external = id.to_owned();
        Ok(described)
    }

    /// A page of what an item holds.
    pub(crate) fn children(
        &mut self,
        id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ItemPage, Error> {
        if let Some(shelf) = Shelf::of(id) {
            return match shelf {
                Shelf::Albums => {
                    let page = self.pages("/me/albums?", cursor, limit, MOST, false, &|saved| {
                        album(saved.get("album")?)
                    })?;
                    self.keep_albums(&page.items);
                    Ok(page)
                }
                Shelf::Tracks => self.pages("/me/tracks?", cursor, limit, MOST, false, &|saved| {
                    track(saved.get("track")?, None)
                }),
                Shelf::Shows => self.pages("/me/shows?", cursor, limit, MOST, false, &|saved| {
                    show(saved.get("show")?)
                }),
                Shelf::Audiobooks => {
                    self.pages("/me/audiobooks?", cursor, limit, MOST, false, &audiobook)
                }
                Shelf::Playlists => {
                    self.pages("/me/playlists?", cursor, limit, MOST, false, &playlist)
                }
                Shelf::Artists => self.followed(cursor, limit),
            };
        }
        let (thing, key) = thing(id).ok_or(Error::NotFound)?;
        match thing {
            Thing::Album => {
                let parent = self.parent(thing, key)?;
                let path = format!("/albums/{key}/tracks?");
                self.pages(&path, cursor, limit, MOST, true, &|listed| {
                    track(listed, Some(&parent))
                })
            }
            Thing::Show => {
                let parent = self.parent(thing, key)?;
                let path = format!("/shows/{key}/episodes?");
                self.pages(&path, cursor, limit, MOST, true, &|listed| {
                    episode(listed, Some(&parent))
                })
            }
            Thing::Audiobook => {
                let parent = self.parent(thing, key)?;
                let path = format!("/audiobooks/{key}/chapters?");
                self.pages(&path, cursor, limit, MOST, true, &|listed| {
                    chapter(listed, Some(&parent))
                })
            }
            Thing::Artist => {
                // The artist's own releases; those the artist only appears on are another artist's.
                let path =
                    format!("/artists/{key}/albums?include_groups=album,single,compilation&");
                let page =
                    self.pages(&path, cursor, limit, MOST_ALBUMS_OF_AN_ARTIST, true, &album)?;
                self.keep_albums(&page.items);
                Ok(page)
            }
            Thing::Playlist => self.entries(key, cursor, limit),
            // What is played holds nothing, and is asked for so that one the service does not have is said so.
            Thing::Track | Thing::Episode => self.item(id).map(|_| nothing()),
        }
    }

    /// A page of a list the service pages by an offset. `path` ends where `limit` and `offset` are added. The
    /// cursor is the offset in the service's list, which is further than the number of items given when the
    /// service's list holds what cannot be shown. With `named`, the list is of something named in the path, and
    /// the service's "no such thing" is `not-found`.
    fn pages(
        &mut self,
        path: &str,
        cursor: Option<&str>,
        limit: u32,
        most: u32,
        named: bool,
        make: &dyn Fn(&Value) -> Option<Item>,
    ) -> Result<ItemPage, Error> {
        let start = offset_of(cursor)?;
        let limit = limit.min(most);
        if limit == 0 {
            return Ok(nothing());
        }
        let page = format!("{path}{start}");
        let mut offset = (self.came_to(&page))
            .and_then(|reached| reached.parse::<u64>().ok())
            .map_or(start, |reached| reached.max(start));
        for _ in 0..ROUNDS {
            let answer = match self.ask(&format!("{path}limit={limit}&offset={offset}")) {
                Ok(answer) => answer,
                Err(failure) if named => return Err(unknown(failure)),
                Err(failure) => return Err(failure.into()),
            };
            let listed =
                (answer.get("items").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            let more = !listed.is_empty() && answer.get("next").is_some_and(Value::is_string);
            offset = offset.saturating_add(listed.len() as u64);
            let items: Vec<Item> = listed.iter().filter_map(make).collect();
            if !items.is_empty() || !more {
                self.tries.remove(&page);
                return Ok(ItemPage {
                    items,
                    next: more.then(|| offset.to_string()),
                });
            }
        }
        // Nothing to show yet and more to ask: the list is not cut short here, the next try goes on.
        Err(self.not_yet(page, offset.to_string()))
    }

    /// A page of a playlist's entries. A playlist may hold a track many times, and a list names an item once: an
    /// entry is given where the playlist has it first. That needs the entries before the page, which are
    /// remembered while the playlist is read page after page, and read again when they are forgotten: a try reads
    /// as many as its requests allow and keeps them, and the page is answered `timeout` until they are all there.
    fn entries(&mut self, key: &str, cursor: Option<&str>, limit: u32) -> Result<ItemPage, Error> {
        let start = usize::try_from(offset_of(cursor)?).map_err(|_| Error::NotFound)?;
        let limit = limit.min(MOST);
        if limit == 0 {
            return Ok(nothing());
        }
        let uri = Thing::Playlist.uri(key);
        let now = self.now();
        let page = format!("{uri}#{start}");
        let reached = (self.came_to(&page)).and_then(|reached| reached.parse::<usize>().ok());
        let mut listed = (self.listed.remove(&uri))
            .filter(|listed| now.saturating_sub(listed.used) < REMEMBERED)
            .unwrap_or(Listed {
                used: now,
                ids: Vec::new(),
            });
        listed.used = now;
        let asked = |key: &str, limit: usize, offset: usize| {
            format!(
                "/playlists/{key}/items?additional_types=track,episode&limit={limit}&offset={offset}"
            )
        };
        let mut items = Vec::new();
        let mut answer = None;
        let mut rounds = ROUNDS;
        // The entries before the page say which of its tracks the playlist has had already. Those that are not
        // remembered are read again, as far as this try's requests go.
        while answer.is_none() && listed.ids.len() < start && rounds > 0 {
            rounds -= 1;
            let most = (start - listed.ids.len()).min(MOST as usize);
            let value = match self.ask(&asked(key, most, listed.ids.len())) {
                Ok(value) => value,
                Err(Failure::NotAllowed(said)) => {
                    answer = Some(Err(not_given(&said)));
                    break;
                }
                Err(failure) => {
                    answer = Some(Err(unknown(failure)));
                    break;
                }
            };
            let entries =
                (value.get("items").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            (listed.ids)
                .extend((entries.iter()).map(|value| entry(value).map(|item| item.external)));
            if entries.is_empty() || !value.get("next").is_some_and(Value::is_string) {
                // The playlist ends before the page begins.
                answer = Some(Ok(nothing()));
            }
        }
        if answer.is_none() && listed.ids.len() >= start {
            // The page starts at its cursor, or where an earlier try at it came to.
            let resumed = reached
                .filter(|reached| *reached > start && *reached <= listed.ids.len())
                .unwrap_or(start);
            listed.ids.truncate(resumed);
        }
        while answer.is_none() && listed.ids.len() >= start && rounds > 0 {
            rounds -= 1;
            let value = match self.ask(&asked(key, limit as usize, listed.ids.len())) {
                Ok(value) => value,
                // The entries of a playlist the account likely neither owns nor collaborates on are refused.
                Err(Failure::NotAllowed(said)) => {
                    answer = Some(Err(not_given(&said)));
                    break;
                }
                Err(failure) => {
                    answer = Some(Err(unknown(failure)));
                    break;
                }
            };
            let entries =
                (value.get("items").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            let more = !entries.is_empty() && value.get("next").is_some_and(Value::is_string);
            for value in entries {
                let item = entry(value);
                let id = item.as_ref().map(|item| item.external.clone());
                let first = !listed.ids.contains(&id);
                listed.ids.push(id);
                items.extend(item.filter(|_| first));
            }
            if !items.is_empty() || !more {
                let next = more.then(|| listed.ids.len().to_string());
                answer = Some(Ok(ItemPage {
                    items: core::mem::take(&mut items),
                    next,
                }));
            }
        }
        // What was learnt is kept whatever the answer is, in place of the playlist used longest ago.
        let came_to = listed.ids.len();
        if self.listed.len() >= PLAYLISTS_REMEMBERED {
            let oldest = (self.listed.iter())
                .min_by_key(|(_, listed)| listed.used)
                .map(|(uri, _)| uri.clone());
            if let Some(oldest) = oldest {
                self.listed.remove(&oldest);
            }
        }
        self.listed.insert(uri, listed);
        match answer {
            Some(answer) => {
                if answer.is_ok() {
                    self.tries.remove(&page);
                }
                answer
            }
            None => Err(self.not_yet(page, came_to.to_string())),
        }
    }

    /// A page of the artists the account follows, which the service pages by the last artist of the page before.
    fn followed(&mut self, cursor: Option<&str>, limit: u32) -> Result<ItemPage, Error> {
        if cursor.is_some_and(|cursor| !is_key(cursor)) {
            return Err(Error::NotFound);
        }
        let limit = limit.min(MOST);
        if limit == 0 {
            return Ok(nothing());
        }
        let page = format!("following#{}", cursor.unwrap_or_default());
        let mut after = (self.came_to(&page))
            .filter(|reached| is_key(reached))
            .or_else(|| cursor.map(str::to_owned));
        for _ in 0..ROUNDS {
            let from = (after.as_deref())
                .map_or(String::new(), |after| format!("&after={}", encoded(after)));
            let path = format!("/me/following?type=artist&limit={limit}{from}");
            let answer = self.ask(&path)?;
            let artists = answer.get("artists").unwrap_or(&Value::Null);
            let listed =
                (artists.get("items").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            let next = (artists.get("cursors"))
                .and_then(|cursors| text(cursors, "after"))
                .filter(|next| is_key(next) && Some(*next) != after.as_deref())
                .filter(|_| !listed.is_empty() && artists.get("next").is_some_and(Value::is_string))
                .map(str::to_owned);
            let items: Vec<Item> = listed.iter().filter_map(artist).collect();
            let Some(further) = next.clone().filter(|_| items.is_empty()) else {
                self.tries.remove(&page);
                return Ok(ItemPage { items, next });
            };
            after = Some(further);
        }
        Err(self.not_yet(page, after.unwrap_or_default()))
    }
}

impl Library {
    /// A page of what the service finds for `query` among `kinds`, every kind for none. The cursor names the kind of
    /// the service the page is of, by its place among those asked for, and the offset within it: `<place>:<offset>`.
    /// With `audiobooks`, an album may be an audiobook, which is described as one.
    pub(crate) fn search(
        &mut self,
        query: &str,
        kinds: &[ItemKind],
        cursor: Option<&str>,
        limit: u32,
        audiobooks: bool,
    ) -> Result<ItemPage, Error> {
        let searched: Vec<Thing> = (SEARCHED.into_iter())
            .filter(|thing| audiobooks || *thing != Thing::Audiobook)
            .filter(|thing| {
                kinds.is_empty() || found_as(*thing).is_some_and(|kind| kinds.contains(&kind))
            })
            .collect();
        let query = query.trim();
        let limit = limit.min(MOST_FOUND);
        if query.is_empty() || searched.is_empty() || limit == 0 {
            return Ok(nothing());
        }
        let (mut place, mut offset) = match cursor {
            None => (0, 0),
            Some(cursor) => found_at(cursor).ok_or(Error::NotFound)?,
        };
        if place >= searched.len() || offset >= FURTHEST_FOUND {
            return Err(Error::NotFound);
        }
        let words: Vec<&str> = searched.iter().map(|thing| thing.word()).collect();
        let page = format!(
            "search#{}#{query}#{}",
            words.join(","),
            cursor.unwrap_or_default()
        );
        // A try that asked for every kind it could and found nothing to show goes on from where it came.
        if let Some(reached) = (self.came_to(&page).as_deref())
            .and_then(found_at)
            .filter(|(reached, _)| *reached < searched.len())
        {
            (place, offset) = reached;
        }
        // A kind that finds nothing ends at its first request, so a try may ask each kind once.
        for _ in 0..SEARCHED.len().max(ROUNDS) {
            let thing = searched[place];
            let path = format!(
                "/search?q={}&type={}&limit={limit}&offset={offset}",
                encoded(query),
                thing.word()
            );
            let answer = self.ask(&path)?;
            let list = answer
                .get(format!("{}s", thing.word()))
                .unwrap_or(&Value::Null);
            let listed =
                (list.get("items").and_then(Value::as_array)).map_or(&[][..], Vec::as_slice);
            let more = !listed.is_empty() && list.get("next").is_some_and(Value::is_string);
            offset = offset.saturating_add(listed.len() as u64);
            let items: Vec<Item> = (listed.iter())
                .filter_map(|value| match thing {
                    Thing::Artist => artist(value),
                    Thing::Album => album(value),
                    Thing::Playlist => playlist(value),
                    Thing::Track => track(value, None),
                    Thing::Show => show(value),
                    Thing::Audiobook => audiobook(value),
                    Thing::Episode => None,
                })
                .collect();
            self.keep_albums(&items);
            // What follows is more of this kind, else the next kind; nothing after the last.
            (place, offset) = match more && offset < FURTHEST_FOUND {
                true => (place, offset),
                false => (place + 1, 0),
            };
            let next = (place < searched.len()).then(|| format!("{place}:{offset}"));
            // A page with nothing to show is not given while more follows: the host takes an empty page as the end.
            if next.is_none() || !items.is_empty() {
                self.tries.remove(&page);
                return Ok(ItemPage { items, next });
            }
        }
        Err(self.not_yet(page, format!("{place}:{offset}")))
    }

    /// Marks a thing of the service as a favourite of the account, or takes the mark away. A shelf is not marked.
    pub(crate) fn set_favourite(&mut self, id: &str, favourite: bool) -> Result<(), Error> {
        if Shelf::of(id).is_some() {
            return Err(Error::NotSupported);
        }
        let (thing, key) = thing(id).ok_or(Error::NotFound)?;
        let method = match favourite {
            true => Method::Put,
            false => Method::Delete,
        };
        let path = format!("/me/library?uris={}", encoded(&thing.uri(key)));
        let now = self.now();
        while (self.marks.front()).is_some_and(|sent| now.saturating_sub(*sent) >= WINDOW) {
            self.marks.pop_front();
        }
        if let Some(oldest) = self.marks.front().filter(|_| self.marks.len() >= MARKS) {
            // The plugin's own count, as the ceilings of `limits` are: the mark is held back and asked when the count
            // has room, and the host hears `timeout` meanwhile, not a wait its service asked for (D172).
            let left = WINDOW.saturating_sub(now.saturating_sub(*oldest)).max(1);
            self.held = Some(u32::try_from(left).unwrap_or(u32::MAX));
            return Err(Error::Timeout);
        }
        let changed = (self.client).change(Urgency::Playback, method, &path);
        // Only a request the service may have acted on counts: one the client held back itself, for a wait, its
        // own count or a sign-in, or that the service answered with a wait of its own, changed nothing there.
        let held_back = matches!(
            changed,
            Err(Failure::SignInNeeded(_)
                | Failure::RateLimited { .. }
                | Failure::Held { .. }
                | Failure::QuotaExceeded { .. }
                | Failure::TokenRefused { .. }
                | Failure::Store(_)
                | Failure::Superseded)
        );
        if !held_back {
            self.marks.push_back(now);
        }
        if let Err(Failure::Held { seconds }) = &changed {
            self.held = Some(*seconds);
        }
        changed.map_err(unknown)
    }
}

/// The kinds of the service a search asks for, in the order it pages through them.
const SEARCHED: [Thing; 6] = [
    Thing::Artist,
    Thing::Album,
    Thing::Playlist,
    Thing::Track,
    Thing::Show,
    Thing::Audiobook,
];

/// The kind and the offset within it that a cursor of a search names, as `<place>:<offset>`.
fn found_at(cursor: &str) -> Option<(usize, u64)> {
    let (place, offset) = cursor.split_once(':')?;
    Some((place.parse().ok()?, offset.parse().ok()?))
}

/// The kind of item a thing of the service is found as.
fn found_as(thing: Thing) -> Option<ItemKind> {
    match thing {
        Thing::Artist => Some(ItemKind::Artist),
        Thing::Album | Thing::Audiobook => Some(ItemKind::Album),
        Thing::Playlist => Some(ItemKind::Playlist),
        Thing::Track => Some(ItemKind::Track),
        Thing::Show => Some(ItemKind::Podcast),
        Thing::Episode => None,
    }
}

/// The place in a list a cursor names: none is the start, and anything but a number is no cursor of the source.
fn offset_of(cursor: Option<&str>) -> Result<u64, Error> {
    match cursor {
        None => Ok(0),
        Some(cursor) if !cursor.is_empty() && cursor.chars().all(|c| c.is_ascii_digit()) => {
            cursor.parse().map_err(|_| Error::NotFound)
        }
        Some(_) => Err(Error::NotFound),
    }
}

fn nothing() -> ItemPage {
    ItemPage {
        items: Vec::new(),
        next: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_uri_of_the_service_is_known_by_its_kind_and_a_plain_identifier() {
        assert_eq!(
            thing("spotify:album:madeUp1"),
            Some((Thing::Album, "madeUp1"))
        );
        assert_eq!(thing("spotify:episode:9"), Some((Thing::Episode, "9")));
        for id in [
            "spotify:track:made-up",
            "spotify:track:",
            "spotify:track:a/../b",
            "spotify:track:a?b",
            "spotify:user:someone",
            "spotify:local:a:b:c:1",
            "album:madeUp1",
            "library/else",
            "",
        ] {
            assert_eq!(thing(id), None, "{id}");
            assert_eq!(Shelf::of(id), None, "{id}");
        }
        for shelf in Shelf::ALL {
            assert_eq!(Shelf::of(shelf.id()), Some(shelf));
            assert!(shelf.item().has_children && !shelf.item().policy.no_overlap);
        }
    }

    /// The contract names a shelf of an account's library `library/<shelf>`, and nothing else of a source with accounts
    /// so: a content pack may not name one, as it is all the household's account keeps of a kind.
    #[test]
    fn a_shelf_is_named_as_the_contract_names_one() {
        for shelf in Shelf::ALL {
            assert!(shelf.id().starts_with("library/"), "{}", shelf.id());
        }
        assert!(thing("spotify:playlist:madeUp1").is_some());
    }

    #[test]
    fn a_release_date_is_a_day_however_much_of_it_is_written() {
        let day = |written: &str| released(&json!({ "release_date": written }));
        assert_eq!(day("1970-01-01"), Some(0));
        assert_eq!(day("1970"), Some(0));
        assert_eq!(day("2000-03-01"), Some(951_868_800));
        assert_eq!(day("2024-02-29"), Some(1_709_164_800));
        assert_eq!(day("2026-12"), Some(1_796_083_200));
        assert_eq!(day("1969-12-31"), Some(-86_400));
        for written in ["", "soon", "2026-13", "2026-00-10", "2026-01-01-01", "0000"] {
            assert_eq!(day(written), None, "{written}");
        }
        assert_eq!(released(&json!({})), None);
    }
}
