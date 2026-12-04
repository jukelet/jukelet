//! The configuration of the proof of concept, `config.yaml`, as its program reads it.
//!
//! Every key the PoC's loader reads is here, with the rules its loader checks. A key that it does not read is an
//! error, so that nothing a household wrote is passed over unseen.

use serde::Deserialize;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

/// A map that keeps the order of its file: the genres are the keys of the main screen, in that order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ordered<T>(pub Vec<(String, T)>);

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Ordered<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a map")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, T>()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub main: Main,
    #[serde(default)]
    pub genres: Ordered<Genre>,
    #[serde(default)]
    pub settings: Option<Settings>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Main {
    pub title: String,
    pub layout: Layout,
    /// Checked by the PoC's loader and used by nothing in its program.
    #[serde(default)]
    pub buttons: Option<Vec<IgnoredAny>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub rows: i64,
    pub cols: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub artist: Option<ArtistSettings>,
    #[serde(default)]
    pub playlist: Option<PlaylistSettings>,
}

/// What a press on an artist does and what the artist's screen shows; an entry may set each for itself.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtistSettings {
    #[serde(default)]
    pub autoplay: Option<bool>,
    #[serde(default)]
    pub allow_navigation: Option<bool>,
    #[serde(default)]
    pub show_albums: Option<bool>,
    #[serde(default)]
    pub show_top_tracks: Option<bool>,
    #[serde(default)]
    pub top_tracks_limit: Option<i64>,
}

impl ArtistSettings {
    /// Whether any of the settings is written.
    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    /// The settings with what the PoC takes for those that are not written here: `over`'s first, then its own
    /// defaults. A limit of top tracks is from 1 to 10, as the PoC holds it.
    pub fn over(&self, below: &Self) -> [(&'static str, i64); 5] {
        let limit =
            |limit: Option<i64>| limit.filter(|limit| *limit >= 1).map(|limit| limit.min(10));
        let flag = |own: Option<bool>, below: Option<bool>, default: bool| {
            i64::from(own.or(below).unwrap_or(default))
        };
        [
            ("autoplay", flag(self.autoplay, below.autoplay, false)),
            (
                "allow_navigation",
                flag(self.allow_navigation, below.allow_navigation, true),
            ),
            (
                "show_albums",
                flag(self.show_albums, below.show_albums, true),
            ),
            (
                "show_top_tracks",
                flag(self.show_top_tracks, below.show_top_tracks, true),
            ),
            (
                "top_tracks_limit",
                limit(self.top_tracks_limit)
                    .or(limit(below.top_tracks_limit))
                    .unwrap_or(5),
            ),
        ]
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaylistSettings {
    #[serde(default)]
    pub autoplay: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GenreType {
    Music,
    Podcast,
}

/// What plays after a tile's item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Continue {
    None,
    Artist,
    Album,
    Group,
}

impl Continue {
    pub fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Group => "group",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Genre {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<GenreType>,
    #[serde(default)]
    pub artists: Vec<Entry>,
    #[serde(default, rename = "continue")]
    pub continuation: Option<Continue>,
    #[serde(default, deserialize_with = "true_or_false")]
    pub daily_limit: Option<bool>,
}

/// `true` or `false` as written, and nothing else: the PoC's loader refuses a `daily_limit` that is a text, as
/// `"true"` in quotes is, where a reader that takes a text for what it spells would let it pass.
fn true_or_false<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    struct Written;
    impl<'de> Visitor<'de> for Written {
        type Value = Option<bool>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("true or false, written without quotes")
        }

        fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
            Ok(Some(value))
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
    deserializer.deserialize_any(Written)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EpisodeOverride {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub hide: Option<bool>,
}

/// An entry of a genre or of a collection: an artist, a show, a track, an episode, a local file, a radio station
/// or a collection of further entries.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub spotify_id: Option<String>,
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub show_id: Option<String>,
    #[serde(default)]
    pub episode_id: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub stream: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(flatten)]
    pub artist: ArtistSettings,
    #[serde(default)]
    pub track_icons: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub episodes: Option<BTreeMap<String, Option<EpisodeOverride>>>,
    #[serde(default)]
    pub items: Option<Vec<Entry>>,
    #[serde(default, rename = "continue")]
    pub continuation: Option<Continue>,
}

/// What an entry is, by the keys it has, in the order the PoC looks for them: an entry with a track and a show is a
/// track.
#[derive(Debug, Clone, Copy)]
pub enum Kind<'a> {
    Track(&'a str),
    Episode(&'a str),
    Stream(&'a str),
    File(&'a str),
    Collection(&'a [Entry]),
    Show(&'a str),
    Artist(&'a str),
    /// No identifier: the PoC searches Spotify for the name each time it builds the screen, for a show in a genre
    /// of podcasts and for an artist otherwise.
    Search {
        show: bool,
    },
    /// Neither an identifier nor a name to search for: the PoC's loader lets the entry pass, as its `name` is
    /// there, and its screens show no key for it.
    Nothing,
}

/// A text that is there and not empty: the PoC takes an empty one as none.
fn given(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

impl Entry {
    pub fn name(&self) -> Option<&str> {
        given(&self.name)
    }

    pub fn kind(&self, genre: GenreType) -> Kind<'_> {
        let items = self.items.as_deref().filter(|items| !items.is_empty());
        let podcast = genre == GenreType::Podcast;
        match (
            given(&self.track_id),
            given(&self.episode_id),
            given(&self.stream),
            given(&self.file),
            items,
            given(&self.show_id),
            given(&self.spotify_id),
        ) {
            (Some(id), ..) => Kind::Track(id),
            (_, Some(id), ..) => Kind::Episode(id),
            (_, _, Some(url), ..) => Kind::Stream(url),
            (_, _, _, Some(path), ..) => Kind::File(path),
            (_, _, _, _, Some(items), ..) => Kind::Collection(items),
            (_, _, _, _, _, Some(id), _) => Kind::Show(id),
            (.., Some(id)) if podcast => Kind::Show(id),
            (.., Some(id)) => Kind::Artist(id),
            _ if self.name().is_some() => Kind::Search { show: podcast },
            _ => Kind::Nothing,
        }
    }

    /// The keys an entry has that the PoC does not read for an entry of its kind.
    pub fn unread(&self, kind: Kind) -> Vec<&'static str> {
        let (artist, show) = match kind {
            Kind::Artist(_) | Kind::Search { show: false } => (true, false),
            Kind::Show(_) | Kind::Search { show: true } => (false, true),
            _ => (false, false),
        };
        let play = matches!(kind, Kind::Track(_) | Kind::Episode(_) | Kind::File(_));
        let has = |text: &Option<String>| given(text).is_some();
        let keys = [
            (
                "spotify_id",
                has(&self.spotify_id),
                artist || matches!(kind, Kind::Show(id) if Some(id) != given(&self.show_id)),
            ),
            (
                "track_id",
                has(&self.track_id),
                matches!(kind, Kind::Track(_)),
            ),
            ("show_id", has(&self.show_id), show),
            (
                "episode_id",
                has(&self.episode_id),
                matches!(kind, Kind::Episode(_)),
            ),
            ("file", has(&self.file), matches!(kind, Kind::File(_))),
            ("stream", has(&self.stream), matches!(kind, Kind::Stream(_))),
            (
                "items",
                self.items.as_deref().is_some_and(|items| !items.is_empty()),
                matches!(kind, Kind::Collection(_)),
            ),
            ("autoplay", self.artist.autoplay.is_some(), artist),
            (
                "allow_navigation",
                self.artist.allow_navigation.is_some(),
                artist,
            ),
            ("show_albums", self.artist.show_albums.is_some(), artist),
            (
                "show_top_tracks",
                self.artist.show_top_tracks.is_some(),
                artist,
            ),
            (
                "top_tracks_limit",
                self.artist.top_tracks_limit.is_some(),
                artist,
            ),
            (
                "track_icons",
                self.track_icons
                    .as_ref()
                    .is_some_and(|icons| !icons.is_empty()),
                artist,
            ),
            (
                "episodes",
                self.episodes
                    .as_ref()
                    .is_some_and(|episodes| !episodes.is_empty()),
                show,
            ),
            // A collection hands it to its entries; nothing follows a live stream.
            (
                "continue",
                self.continuation.is_some(),
                play || artist || matches!(kind, Kind::Collection(_)),
            ),
        ];
        (keys.iter())
            .filter(|(_, written, read)| *written && !read)
            .map(|(key, ..)| *key)
            .collect()
    }
}

/// Reads a configuration of the PoC and checks what its loader checks. The error says where and what, on one or
/// more lines.
pub fn read(text: &str) -> Result<Config, String> {
    let config: Config = serde_saphyr::from_str(text).map_err(|error| error.to_string())?;
    let mut problems = Vec::new();
    if config.main.layout.rows <= 0 || config.main.layout.cols <= 0 {
        problems.push("main.layout: rows and cols are whole numbers above 0".to_owned());
    }
    for (name, genre) in &config.genres.0 {
        check(
            &genre.artists,
            &format!("genres.{name}.artists"),
            &mut problems,
        );
    }
    if problems.is_empty() {
        Ok(config)
    } else {
        Err(problems.join("\n"))
    }
}

/// The rules of the PoC's loader for entries, so that what it would refuse is not migrated as if it ran.
fn check(entries: &[Entry], path: &str, problems: &mut Vec<String>) {
    for (index, entry) in entries.iter().enumerate() {
        let at = format!("{path}[{index}]");
        if entry.name.is_none() && entry.spotify_id.is_none() {
            problems.push(format!("{at}: an entry has 'name' or 'spotify_id'"));
        }
        if let Some(file) = &entry.file {
            let parts = || file.split(['/', '\\']);
            if file.trim().is_empty()
                || file.starts_with(['/', '\\'])
                || parts().any(|part| part == "..")
            {
                problems.push(format!(
                    "{at}: 'file' is a path below the media folder, without '..': '{file}'"
                ));
            }
        }
        if let Some(stream) = &entry.stream {
            let host = (stream.strip_prefix("http://"))
                .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'));
            if !host || stream.contains(char::is_whitespace) {
                problems.push(format!(
                    "{at}: 'stream' is an http:// address (the PoC plays no https stream): '{stream}'"
                ));
            }
            let has = |text: &Option<String>| given(text).is_some();
            let others = [
                ("spotify_id", has(&entry.spotify_id)),
                ("track_id", has(&entry.track_id)),
                ("show_id", has(&entry.show_id)),
                ("episode_id", has(&entry.episode_id)),
                ("file", has(&entry.file)),
                (
                    "items",
                    entry.items.as_ref().is_some_and(|items| !items.is_empty()),
                ),
            ];
            let others: Vec<&str> = (others.iter())
                .filter(|(_, written)| *written)
                .map(|(key, _)| *key)
                .collect();
            if !others.is_empty() {
                problems.push(format!(
                    "{at}: 'stream' cannot be combined with {}",
                    others.join(", ")
                ));
            }
        }
        if let Some(items) = &entry.items {
            if items.is_empty() {
                problems.push(format!("{at}: 'items' is a list of at least one entry"));
            }
            check(items, &format!("{at}.items"), problems);
        }
        let named = [
            given(&entry.track_id),
            given(&entry.episode_id),
            given(&entry.file),
            given(&entry.stream),
        ];
        let needs_name = named.iter().any(Option::is_some)
            || entry.items.as_ref().is_some_and(|items| !items.is_empty());
        if needs_name && entry.name().is_none() {
            problems.push(format!(
                "{at}: the entry needs 'name', which its key is labelled with"
            ));
        }
    }
}
