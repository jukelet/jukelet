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
    Artwork, Encoding, Error, ExternalId, HttpStream, Item, ItemKind, ItemPage, Page, Picture,
    PlayableForm,
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

/// How the directory is asked.
#[derive(Debug, Clone, Copy)]
enum Asking {
    Background,
    AtOnce,
}

/// The questions to the directory that are asked, and the answers that came and are not taken yet.
#[derive(Default)]
struct Answers {
    asked: HashSet<String>,
    came: HashMap<String, Result<Vec<u8>, String>>,
}

fn broken() -> Error {
    Error::Other("a thread that asked the directory failed".into())
}

/// The directory that radio-browser's documentation names for clients: every server of it, by DNS.
pub const RADIO_BROWSER: &str = "https://all.api.radio-browser.info";

/// Fetches a URL and gives its body, or says why it could not. It is called on a thread of the source's own.
pub type Fetch = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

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
    asking: Asking,
    answers: Arc<Mutex<Answers>>,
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
    ///
    /// The directory is asked on threads of the source's own (ADR 0031), so that the node never waits for it: a
    /// question whose answer has not come yet is answered `timeout`, and asked again by the host a moment later,
    /// when the answer is there.
    pub fn new(stations: Vec<Station>, directory: Option<(String, Fetch)>) -> Self {
        Self::asking(stations, directory, Asking::Background)
    }

    /// As [`new`](Self::new), with the directory asked at once, on the caller's thread: for tests.
    pub fn answering_at_once(stations: Vec<Station>, directory: Option<(String, Fetch)>) -> Self {
        Self::asking(stations, directory, Asking::AtOnce)
    }

    fn asking(stations: Vec<Station>, directory: Option<(String, Fetch)>, asking: Asking) -> Self {
        Self {
            stations,
            directory: directory.map(|(base, fetch)| Directory {
                base: base.trim_end_matches('/').to_owned(),
                fetch,
                asking,
                answers: Arc::default(),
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
    /// The directory's answer to `path`, if it has come; else the question is asked, once, and the answer is
    /// `timeout` until it comes. A failed answer, or one that is not understood, as a captive portal's page, is
    /// `unreachable`, and the question is asked again at once.
    fn json<T: for<'de> Deserialize<'de>>(&mut self, path: &str) -> Result<T, Error> {
        let url = format!("{}{path}", self.base);
        let came = self.answers.lock().map_err(|_| broken())?.came.remove(&url);
        let body = match came {
            Some(body) => body,
            None => {
                self.ask(url.clone())?;
                let came = self.answers.lock().map_err(|_| broken())?.came.remove(&url);
                // Not come yet: the host asks again in a moment, without taking it for a failure.
                came.ok_or(Error::Timeout)?
            }
        };
        let understood = body.map_err(Error::Unreachable).and_then(|body| {
            serde_json::from_slice(&body).map_err(|error| {
                Error::Unreachable(format!(
                    "the directory answered {path} with what is not understood: {error}"
                ))
            })
        });
        // A failed answer is asked for again at once, so that the next question finds a fresh one.
        if understood.is_err() {
            self.ask(url)?;
        }
        understood
    }

    /// Asks for `url`, unless it is asked already, on a thread of its own or at once.
    fn ask(&mut self, url: String) -> Result<(), Error> {
        if !self
            .answers
            .lock()
            .map_err(|_| broken())?
            .asked
            .insert(url.clone())
        {
            return Ok(());
        }
        let (fetch, answers) = (self.fetch.clone(), self.answers.clone());
        let job = move || {
            // A fetch that panics is a failed one, so that the question is not left asked for ever.
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetch(&url)))
                .unwrap_or_else(|_| Err("the fetch failed".into()));
            if let Ok(mut answers) = answers.lock() {
                answers.asked.remove(&url);
                answers.came.insert(url, answer);
            }
        };
        match self.asking {
            Asking::AtOnce => job(),
            Asking::Background => {
                std::thread::Builder::new()
                    .name("jukelet-radio".into())
                    .spawn(job)
                    .map_err(|error| {
                        Error::Other(format!("no thread to ask the directory: {error}"))
                    })?;
            }
        }
        Ok(())
    }

    /// The countries that have stations, the one with most first.
    fn countries(&mut self) -> Result<&[Country], Error> {
        if self.countries.is_none() {
            let mut countries: Vec<Country> =
                self.json("/json/countries?order=stationcount&reverse=true&hidebroken=true")?;
            countries
                .retain(|country| country.stationcount > 0 && country_code(&country.iso_3166_1));
            // An empty list is not kept: it is a directory that answered badly, not a world without radio.
            if countries.is_empty() {
                return Err(Error::Unreachable(
                    "the directory listed no countries".into(),
                ));
            }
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

    /// A station's picture is at its own address, given as its artwork; none is handed over. The host does not fetch
    /// pictures at addresses yet (D12), so a station shows none for now.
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
        kind: Some(ItemKind::Station),
        number: None,
        released: None,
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
        // A category of the directory, which is none of the kinds of the domain model.
        kind: None,
        number: None,
        released: None,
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
        // A category of the directory, which is none of the kinds of the domain model.
        kind: None,
        number: None,
        released: None,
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
        kind: Some(ItemKind::Station),
        number: None,
        released: None,
    }
}

/// The address a station is played from: the one the directory resolved from a playlist, or else the one given; not
/// one of this machine, which anybody's entry in the directory could name to make the node fetch its own API (threat
/// model 4.11). A name that resolves to this machine is not seen here.
fn playable_address(listed: &Listed) -> Option<&str> {
    [&listed.url_resolved, &listed.url]
        .into_iter()
        .map(|url| url.trim())
        .find(|url| web_address(url) && !this_machine(url))
}

/// Whether an address names this machine: `localhost`, a name under it, or a loopback or unspecified address.
pub fn this_machine(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let address = host.parse::<IpAddr>().ok().map(|address| match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    });
    host == "localhost"
        || host.ends_with(".localhost")
        || address.is_some_and(|address| address.is_loopback() || address.is_unspecified())
        || numeric(&host).is_some_and(|address| address >> 24 == 127 || address == 0)
}

/// An IPv4 address in any of the forms a system's resolver takes besides the usual one: one to four parts,
/// each decimal, octal with a leading 0 or hexadecimal with 0x, the last filling the bytes left (`127.1`,
/// `2130706433`, `0x7f.0.0.1`).
fn numeric(host: &str) -> Option<u32> {
    let parts: Vec<u64> = (host.split('.'))
        .map(|part| {
            let (digits, radix) = match part {
                _ if part.starts_with("0x") || part.starts_with("0X") => (&part[2..], 16),
                _ if part.len() > 1 && part.starts_with('0') => (&part[1..], 8),
                _ => (part, 10),
            };
            match digits.is_empty() {
                true if radix == 16 => Some(0),
                true => None,
                false => u64::from_str_radix(digits, radix).ok(),
            }
        })
        .collect::<Option<_>>()?;
    let (last, front) = parts.split_last()?;
    if front.len() > 3 || front.iter().any(|part| *part > 255) {
        return None;
    }
    let room = 8 * (4 - front.len() as u32);
    if *last >= 1u64 << room {
        return None;
    }
    let mut address = 0u64;
    for (index, part) in front.iter().enumerate() {
        address |= part << (24 - 8 * index);
    }
    u32::try_from(address | last).ok()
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
