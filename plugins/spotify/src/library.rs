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
//! What the service does not give is not shown as if it were there: the entries of a playlist come only for a
//! playlist the account owns or collaborates on, so any other playlist is an item that cannot be opened, and a
//! refusal (403) of a playlist's entries is an empty list. A track or an episode the service marks as not playable,
//! or as restricted, is listed and is not playable. An entry without an identifier, as a file of the listener's own
//! in a playlist, and an entry without a name, as an album that was taken down, are left out. A track a playlist
//! holds many times is listed where it is first, whichever page is asked for: when the source does not remember the
//! entries before a page, it reads them again, a few requests at each try, and answers `timeout` until it has them
//! (D178).
//!
//! One request describes one item: the service has no request for several. A list is asked in pages of at most
//! fifty, and an item is described the same from every list it is in, so an album's tracks and a show's episodes,
//! which the service lists without their album or show, are described with a request for that album or show, kept
//! for [`REMEMBERED`] seconds. Every request here is one of exploration ([`Urgency::Exploration`]), the question
//! who the account is among them.

use crate::client::{Client, Failure};
use crate::http::encoded;
use crate::limits::Urgency;
use jukelet_plugin_api::types::{
    Artwork, ContentPolicy, Error, Item, ItemKind, ItemNumber, ItemPage,
};
use serde_json::Value;
use std::collections::HashMap;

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

/// Whether the service lets the account play a track or an episode: it is not marked as not playable, and has no
/// restriction.
fn plays(value: &Value) -> bool {
    let restricted =
        matches!(value.get("restrictions"), Some(restrictions) if !restrictions.is_null());
    value.get("is_playable").and_then(Value::as_bool) != Some(false) && !restricted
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

/// A playlist. Its entries come only when the account owns it or collaborates on it, so only then can it be
/// opened; `user` is the account's user as the service names an owner, and when that is not known every playlist is
/// tried.
fn playlist(value: &Value, user: Option<&str>) -> Option<Item> {
    let owner = value.get("owner");
    let owned = match (user, owner.and_then(|owner| text(owner, "id"))) {
        (Some(user), Some(owner)) => user == owner,
        _ => true,
    };
    let collaborative = value.get("collaborative").and_then(Value::as_bool) == Some(true);
    Some(Item {
        subtitle: (owner.and_then(|owner| text(owner, "display_name")))
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned),
        has_children: owned || collaborative,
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
}

/// A track, with its album's picture and inside its album. The album is in the track where the service describes
/// a track whole, and is `given` where it lists the tracks of an album.
fn track(value: &Value, given: Option<&Parent>) -> Option<Item> {
    let own = (value.get("album")).and_then(|album| Parent::of(Thing::Album, album));
    let parent = own.as_ref().or(given);
    let base = item(Thing::Track, value, ItemKind::Track)?;
    Some(Item {
        subtitle: names(value, "artists"),
        duration_ms: value.get("duration_ms").and_then(Value::as_u64),
        artwork: parent.and_then(|album| album.artwork.clone()),
        playable: plays(value),
        number: number(value, "track_number")
            .filter(|track| *track > 0)
            .map(|track| ItemNumber {
                disc: number(value, "disc_number"),
                track,
            }),
        ancestors: parent.map(|album| album.uri.clone()).into_iter().collect(),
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
        playable: plays(value),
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
    /// The account's user as the service names an owner, once asked: none if the service did not say.
    user: Option<Option<String>>,
    /// The albums, shows and audiobooks asked for, by URI, with the time they were asked at.
    parents: HashMap<String, (u64, Parent)>,
    /// The entries of playlists, by the playlist's URI.
    listed: HashMap<String, Listed>,
    /// How far a try at a page came that did not find it, by the list and the page's cursor, with the time.
    tries: HashMap<String, (u64, String)>,
}

impl Library {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            generation: client.generation(),
            client,
            user: None,
            parents: HashMap::new(),
            listed: HashMap::new(),
            tries: HashMap::new(),
        }
    }

    /// Makes the library that of the account as it is under `generation`: what was learnt under another, of an
    /// account that may have been another, is dropped.
    pub(crate) fn of(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.user = None;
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
        self.client.get(Urgency::Exploration, path)
    }

    fn now(&self) -> u64 {
        (self.client.clock())()
    }

    /// The account's user, asked once.
    fn user(&mut self) -> Result<Option<String>, Error> {
        if self.user.is_none() {
            self.user = Some(self.client.who(Urgency::Exploration)?.user);
        }
        Ok(self.user.clone().flatten())
    }

    /// One object of the service, as `/albums/<id>`; what is kept of it as a container is remembered.
    fn one(&mut self, thing: Thing, key: &str) -> Result<Value, Error> {
        let path = match thing {
            // Without its entries, which are asked for in pages of their own.
            Thing::Playlist => format!(
                "/playlists/{key}?fields=id,name,images,collaborative,owner(id,display_name)"
            ),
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
            Thing::Playlist => {
                let user = self.user()?;
                playlist(&self.one(thing, key)?, user.as_deref())
            }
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
                Shelf::Albums => self.pages("/me/albums?", cursor, limit, MOST, false, &|saved| {
                    album(saved.get("album")?)
                }),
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
                    let user = self.user()?;
                    self.pages("/me/playlists?", cursor, limit, MOST, false, &|listed| {
                        playlist(listed, user.as_deref())
                    })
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
                self.pages(&path, cursor, limit, MOST_ALBUMS_OF_AN_ARTIST, true, &album)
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
                Err(Failure::NotAllowed(_)) => {
                    answer = Some(Ok(nothing()));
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
                // The entries of a playlist the account neither owns nor collaborates on are not given.
                Err(Failure::NotAllowed(_)) => {
                    answer = Some(Ok(nothing()));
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

    #[test]
    fn what_is_restricted_or_marked_so_does_not_play() {
        assert!(plays(&json!({})));
        assert!(plays(&json!({ "is_playable": true, "restrictions": null })));
        assert!(!plays(&json!({ "is_playable": false })));
        assert!(!plays(&json!({ "restrictions": { "reason": "market" } })));
    }
}
