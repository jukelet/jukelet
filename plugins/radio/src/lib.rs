//! The radio source: stations named in the configuration, and the stations of a radio-browser directory
//! (F-SRC-3, row C4 of the plan for milestone 0.1).
//!
//! A station is an item to play, offered as a live HTTP stream (ADR 0015); an HTTPS stream reaches outputs that
//! fetch plain HTTP only through the node's stream proxy, and the titles a station sends in its stream (ICY) are read
//! by the outputs. The items, by identifier:
//!
//! - `station/<key>`: a station of the configuration, under the key it was given there.
//! - `directory`: the stations of the directory, by country, if the directory is used.
//! - `country/<code>`: the stations of one country, by the code of ISO 3166-1, the most voted first.
//! - `radio-browser/<uuid>`: a station of the directory, by its identifier there, which stays the same for as long as
//!   the station is listed.
//!
//! The directory is read through a function the host gives, which fetches a URL (A-6); this crate makes no
//! connection of its own. A station of the directory once described is kept, so that it is described the same way
//! wherever it appears and is not fetched again; the list of countries is kept too.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{
    Artwork, Encoding, Error, ExternalId, HttpStream, Item, ItemPage, Page, Picture, PlayableForm,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a directory that did not answer is not asked again.
const AWAY: Duration = Duration::from_secs(20);

/// The directory that radio-browser's documentation names for clients: every server of it, by DNS.
pub const RADIO_BROWSER: &str = "https://all.api.radio-browser.info";

/// Fetches a URL and gives its body, or says why it could not.
pub type Fetch = Box<dyn FnMut(&str) -> Result<Vec<u8>, String>>;

/// A station named in the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    /// The key it was given, a word: the identifier is `station/<key>`.
    pub key: String,
    pub name: String,
    /// The address of its stream, `http` or `https`.
    pub url: String,
}

impl Station {
    /// Checks a station as configured: a key that is a word, a name, and an absolute `http` or `https` address.
    pub fn check(&self) -> Result<(), String> {
        let word = !self.key.is_empty()
            && (self.key.chars()).all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !word {
            return Err(format!(
                "'{}' is not a key: lower-case letters, digits and hyphens",
                self.key
            ));
        }
        if self.name.trim().is_empty() {
            return Err(format!("the station '{}' has no name", self.key));
        }
        if !web_address(&self.url) {
            return Err(format!(
                "the station '{}' has no http or https address: '{}'",
                self.key, self.url
            ));
        }
        Ok(())
    }
}

/// A source of radio stations.
pub struct Radio {
    stations: Vec<Station>,
    directory: Option<Directory>,
}

struct Directory {
    base: String,
    fetch: Fetch,
    /// When a fetch last failed, while no fetch has succeeded since.
    failed: Option<Instant>,
    countries: Option<Vec<Country>>,
    stations: HashMap<String, Listed>,
}

/// A country of the directory, as listed.
#[derive(Debug, Clone, Deserialize)]
struct Country {
    name: String,
    iso_3166_1: String,
    stationcount: u64,
}

/// A station of the directory, as listed.
#[derive(Debug, Clone, Deserialize)]
struct Listed {
    stationuuid: String,
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    url_resolved: String,
    #[serde(default)]
    favicon: String,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    hls: u8,
    #[serde(default)]
    countrycode: String,
}

impl Radio {
    /// A source of these stations, and of the directory at `directory` read with `fetch`, if one is given.
    pub fn new(stations: Vec<Station>, directory: Option<(String, Fetch)>) -> Self {
        Self {
            stations,
            directory: directory.map(|(base, fetch)| Directory {
                base: base.trim_end_matches('/').to_owned(),
                fetch,
                failed: None,
                countries: None,
                stations: HashMap::new(),
            }),
        }
    }

    fn directory(&mut self) -> Result<&mut Directory, Error> {
        self.directory.as_mut().ok_or(Error::NotFound)
    }
}

impl Directory {
    fn json<T: for<'de> Deserialize<'de>>(&mut self, path: &str) -> Result<T, Error> {
        // A directory that just failed is not asked again for a while, so that a node without its network does not
        // wait for each item in turn.
        if let Some(failed) = self.failed
            && failed.elapsed() < AWAY
        {
            return Err(Error::Unreachable(
                "the directory did not answer a moment ago".into(),
            ));
        }
        let url = format!("{}{path}", self.base);
        let body = (self.fetch)(&url).map_err(|reason| {
            self.failed = Some(Instant::now());
            Error::Unreachable(reason)
        })?;
        self.failed = None;
        serde_json::from_slice(&body).map_err(|error| {
            Error::Other(format!(
                "the directory answered {path} with what is not understood: {error}"
            ))
        })
    }

    /// The countries that have stations, the one with most first.
    fn countries(&mut self) -> Result<&[Country], Error> {
        if self.countries.is_none() {
            let mut countries: Vec<Country> =
                self.json("/json/countries?order=stationcount&reverse=true&hidebroken=true")?;
            countries
                .retain(|country| country.stationcount > 0 && country_code(&country.iso_3166_1));
            // The same code twice would be two items with one identifier.
            let mut seen = std::collections::HashSet::new();
            countries.retain(|country| seen.insert(country.iso_3166_1.clone()));
            self.countries = Some(countries);
        }
        Ok(self.countries.as_deref().unwrap_or_default())
    }

    fn country(&mut self, code: &str) -> Result<Country, Error> {
        (self.countries()?.iter())
            .find(|country| country.iso_3166_1 == code)
            .cloned()
            .ok_or(Error::NotFound)
    }

    fn station(&mut self, uuid: &str) -> Result<Listed, Error> {
        if !identifier(uuid) {
            return Err(Error::NotFound);
        }
        if let Some(listed) = self.stations.get(uuid) {
            return Ok(listed.clone());
        }
        let found: Vec<Listed> = self.json(&format!("/json/stations/byuuid?uuids={uuid}"))?;
        let listed = (found.into_iter())
            .find(|listed| listed.stationuuid == uuid)
            .ok_or(Error::NotFound)?;
        self.stations.insert(uuid.to_owned(), listed.clone());
        Ok(listed)
    }

    /// A page of the stations of a country, and whether more follow. One more than asked for is fetched to know.
    fn of_country(
        &mut self,
        code: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Listed>, Option<usize>), Error> {
        let path = format!(
            "/json/stations/bycountrycodeexact/{code}?order=votes&reverse=true&hidebroken=true&offset={offset}&limit={}",
            limit.saturating_add(1)
        );
        let mut found: Vec<Listed> = self.json(&path)?;
        // Whether more follow, by what the directory sent: an entry left out below still takes its place there.
        let more = found.len() > limit;
        found.truncate(limit);
        found.retain(|listed| identifier(&listed.stationuuid));
        // A station listed before is described as it was then.
        let listed = (found.into_iter())
            .map(|listed| {
                (self.stations)
                    .entry(listed.stationuuid.clone())
                    .or_insert(listed)
                    .clone()
            })
            .collect();
        Ok((listed, more.then(|| offset.saturating_add(limit))))
    }
}

impl Source for Radio {
    /// The stations of the configuration, in its order, and the directory if it is used.
    fn roots(&mut self) -> Result<Vec<Item>, Error> {
        let mut roots: Vec<Item> = self.stations.iter().map(configured).collect();
        if self.directory.is_some() {
            roots.push(directory());
        }
        Ok(roots)
    }

    fn get(&mut self, id: ExternalId) -> Result<Item, Error> {
        match parse(&id) {
            Some(Id::Station(key)) => (self.stations.iter())
                .find(|station| station.key == key)
                .map(configured)
                .ok_or(Error::NotFound),
            Some(Id::Directory) => self.directory().map(|_| directory()),
            Some(Id::Country(code)) => Ok(country(&self.directory()?.country(code)?)),
            Some(Id::Listed(uuid)) => Ok(listed(&self.directory()?.station(uuid)?)),
            None => Err(Error::NotFound),
        }
    }

    /// The cursor is the index of the first item of the page.
    fn children(&mut self, id: ExternalId, page: Page) -> Result<ItemPage, Error> {
        let start = match &page.cursor {
            None => 0,
            Some(cursor) => cursor
                .parse::<usize>()
                .map_err(|_| Error::Other(format!("'{cursor}' is not a cursor of this source")))?,
        };
        // A page of none would never move on.
        let limit = (page.limit as usize).max(1);
        let (items, next) = match parse(&id) {
            Some(Id::Station(_) | Id::Listed(_)) => {
                self.get(id)?;
                (Vec::new(), None)
            }
            Some(Id::Directory) => {
                let countries = self.directory()?.countries()?;
                let page: Vec<Item> = countries
                    .iter()
                    .skip(start)
                    .take(limit)
                    .map(country)
                    .collect();
                let end = start.saturating_add(limit);
                (page, (end < countries.len()).then_some(end))
            }
            Some(Id::Country(code)) => {
                let directory = self.directory()?;
                directory.country(code)?;
                let (stations, next) = directory.of_country(code, start, limit)?;
                (stations.iter().map(listed).collect(), next)
            }
            None => return Err(Error::NotFound),
        };
        Ok(ItemPage {
            next: next.map(|next| next.to_string()),
            items,
        })
    }

    fn forms(&mut self, id: ExternalId) -> Result<Vec<PlayableForm>, Error> {
        match parse(&id) {
            Some(Id::Station(key)) => {
                let station = (self.stations.iter())
                    .find(|station| station.key == key)
                    .ok_or(Error::NotFound)?;
                Ok(vec![stream(&station.url, Encoding::default())])
            }
            Some(Id::Listed(uuid)) => {
                let listed = self.directory()?.station(uuid)?;
                Ok(match playable_address(&listed) {
                    Some(url) => vec![stream(url, encoding(&listed))],
                    None => Vec::new(),
                })
            }
            Some(Id::Directory | Id::Country(_)) => {
                self.get(id)?;
                Ok(Vec::new())
            }
            None => Err(Error::NotFound),
        }
    }

    /// A station's picture is at its own address, which the host fetches; none is handed over.
    fn artwork(&mut self, id: ExternalId) -> Result<Picture, Error> {
        match self.get(id) {
            Ok(_) | Err(Error::NotFound) => Err(Error::NotFound),
            Err(error) => Err(error),
        }
    }
}

enum Id<'a> {
    Station(&'a str),
    Directory,
    Country(&'a str),
    Listed(&'a str),
}

fn parse(id: &str) -> Option<Id<'_>> {
    match id.split_once('/') {
        None if id == "directory" => Some(Id::Directory),
        Some(("station", key)) => Some(Id::Station(key)),
        Some(("country", code)) if country_code(code) => Some(Id::Country(code)),
        Some(("radio-browser", uuid)) if identifier(uuid) => Some(Id::Listed(uuid)),
        _ => None,
    }
}

/// Two capital letters, as ISO 3166-1 codes are written.
fn country_code(code: &str) -> bool {
    code.len() == 2 && code.chars().all(|c| c.is_ascii_uppercase())
}

/// A station's identifier in the directory: hexadecimal digits and hyphens, as a UUID, so that it is safe in a URL.
fn identifier(uuid: &str) -> bool {
    (1..=64).contains(&uuid.len()) && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// An absolute `http` or `https` address with something after the scheme and no white space.
pub fn web_address(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn stream(url: &str, encoding: Encoding) -> PlayableForm {
    PlayableForm::HttpStream(HttpStream {
        url: url.to_owned(),
        encoding,
        live: true,
    })
}

fn configured(station: &Station) -> Item {
    Item {
        external: format!("station/{}", station.key),
        title: station.name.trim().to_owned(),
        subtitle: None,
        duration_ms: None,
        artwork: None,
        playable: true,
        has_children: false,
    }
}

fn directory() -> Item {
    Item {
        external: "directory".into(),
        title: "Radio stations of the world".into(),
        subtitle: Some("radio-browser.info".into()),
        duration_ms: None,
        artwork: None,
        playable: false,
        has_children: true,
    }
}

fn country(country: &Country) -> Item {
    Item {
        external: format!("country/{}", country.iso_3166_1),
        title: country.name.trim().to_owned(),
        subtitle: None,
        duration_ms: None,
        artwork: None,
        playable: false,
        has_children: true,
    }
}

fn listed(listed: &Listed) -> Item {
    let name = listed.name.trim();
    Item {
        external: format!("radio-browser/{}", listed.stationuuid),
        title: if name.is_empty() {
            listed.stationuuid.clone()
        } else {
            name.to_owned()
        },
        subtitle: country_code(&listed.countrycode).then(|| listed.countrycode.clone()),
        duration_ms: None,
        artwork: web_address(&listed.favicon).then(|| Artwork::Url(listed.favicon.clone())),
        playable: playable_address(listed).is_some(),
        has_children: false,
    }
}

/// The address a station is played from: the one the directory resolved from a playlist, or else the one given.
fn playable_address(listed: &Listed) -> Option<&str> {
    [&listed.url_resolved, &listed.url]
        .into_iter()
        .map(|url| url.trim())
        .find(|url| web_address(url))
}

/// The encoding of a station's stream as the directory last found it, in the words of `docs/plugin-api.md` section
/// 14; a stream of HLS is a playlist of segments, whatever their codec.
fn encoding(listed: &Listed) -> Encoding {
    let codec = listed
        .codec
        .split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let (container, codec) = match (listed.hls == 1, codec.as_str()) {
        (true, "AAC" | "AAC+") => (Some("hls"), Some("aac")),
        (true, _) => (Some("hls"), None),
        (false, "MP3") => (Some("mp3"), Some("mp3")),
        (false, "AAC" | "AAC+") => (Some("adts"), Some("aac")),
        (false, "OGG") => (Some("ogg"), None),
        (false, "OPUS") => (Some("ogg"), Some("opus")),
        (false, "FLAC") => (None, Some("flac")),
        _ => (None, None),
    };
    Encoding {
        container: container.map(Into::into),
        codec: codec.map(Into::into),
    }
}
