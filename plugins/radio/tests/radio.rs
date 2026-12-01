//! The radio source (F-SRC-3): stations of the configuration and of a directory, read through a fetch the test gives.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::types::{Artwork, Encoding, Error, HttpStream, Page, PlayableForm};
use jukelet_plugin_radio::{Fetch, Radio, Station};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

const BASE: &str = "https://directory.test";

fn station(uuid: &str, name: &str, country: &str, url: &str, codec: &str, hls: u8) -> Value {
    json!({
        "stationuuid": uuid, "name": name, "countrycode": country, "url": url, "url_resolved": url,
        "favicon": if hls == 0 { "https://example.test/icon.png" } else { "" },
        "codec": codec, "bitrate": 128, "hls": hls, "lastcheckok": 1, "tags": "news,talk",
    })
}

/// A directory of two countries: Poland with three stations, one of them HLS, and Germany with one.
fn stations() -> Vec<Value> {
    vec![
        station(
            "0001-aa",
            "Radio Jeden",
            "PL",
            "http://stream.test/jeden.mp3",
            "MP3",
            0,
        ),
        station(
            "0002-bb",
            " Radio Dwa ",
            "PL",
            "https://stream.test/dwa",
            "AAC+",
            0,
        ),
        station(
            "0003-cc",
            "Radio Trzy",
            "PL",
            "https://stream.test/trzy.m3u8",
            "AAC",
            1,
        ),
        station(
            "0004-dd",
            "Radio Vier",
            "DE",
            "http://stream.test/vier.ogg",
            "OGG",
            0,
        ),
    ]
}

/// A directory that answers as radio-browser does, and the URLs it was asked for.
fn directory() -> (Fetch, Rc<RefCell<Vec<String>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let fetch = move |url: &str| -> Result<Vec<u8>, String> {
        seen.borrow_mut().push(url.to_owned());
        let path = url.strip_prefix(BASE).ok_or("another server")?;
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parameter = |name: &str| {
            (query.split('&'))
                .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
                .map(str::to_owned)
        };
        let answer = match path {
            "/json/countries" => json!([
                { "name": "Poland", "iso_3166_1": "PL", "stationcount": 3 },
                { "name": "Germany", "iso_3166_1": "DE", "stationcount": 1 },
                { "name": "Nowhere", "iso_3166_1": "XX", "stationcount": 0 },
                { "name": "Broken", "iso_3166_1": "pl1", "stationcount": 4 },
            ]),
            "/json/stations/byuuid" => {
                let uuid = parameter("uuids").unwrap_or_default();
                Value::Array(
                    stations()
                        .into_iter()
                        .filter(|s| s["stationuuid"] == uuid)
                        .collect(),
                )
            }
            _ => match path.strip_prefix("/json/stations/bycountrycodeexact/") {
                Some(code) => {
                    let offset: usize = parameter("offset").unwrap().parse().unwrap();
                    let limit: usize = parameter("limit").unwrap().parse().unwrap();
                    let of: Vec<Value> = (stations().into_iter())
                        .filter(|s| s["countrycode"] == code)
                        .skip(offset)
                        .take(limit)
                        .collect();
                    Value::Array(of)
                }
                None => return Err(format!("no such path: {path}")),
            },
        };
        Ok(answer.to_string().into_bytes())
    };
    (Box::new(fetch), asked)
}

fn configured() -> Vec<Station> {
    vec![Station {
        key: "trojka".into(),
        name: "Trójka".into(),
        url: "https://stream.test/trojka.aac".into(),
    }]
}

fn radio() -> (Radio, Rc<RefCell<Vec<String>>>) {
    let (fetch, asked) = directory();
    (Radio::new(configured(), Some((BASE.into(), fetch))), asked)
}

fn first_page(source: &mut Radio, id: &str) -> Vec<String> {
    let page = Page {
        cursor: None,
        limit: 10,
    };
    let page = source.children(id.into(), page).unwrap();
    page.items.into_iter().map(|item| item.external).collect()
}

#[test]
fn the_radio_source_passes_the_source_suite() {
    let (mut source, _) = radio();
    jukelet_sdk::source::check(&mut source, "radio-browser/ffff");
    let (fetch, _) = directory();
    jukelet_sdk::source::check(&mut Radio::new(configured(), None), "directory");
    jukelet_sdk::source::check(
        &mut Radio::new(Vec::new(), Some((BASE.into(), fetch))),
        "station/trojka",
    );
}

#[test]
fn configured_stations_come_first_and_the_directory_after_them() {
    let (mut source, asked) = radio();
    let roots = source.roots().unwrap();
    let ids: Vec<&str> = roots.iter().map(|item| item.external.as_str()).collect();
    assert_eq!(ids, ["station/trojka", "directory"]);
    assert_eq!(roots[0].title, "Trójka");
    assert!(
        asked.borrow().is_empty(),
        "the roots are given without the directory"
    );
    assert_eq!(
        source.forms("station/trojka".into()),
        Ok(vec![PlayableForm::HttpStream(HttpStream {
            url: "https://stream.test/trojka.aac".into(),
            encoding: Encoding::default(),
            live: true,
        })])
    );
}

#[test]
fn the_directory_lists_countries_with_stations_and_their_stations() {
    let (mut source, _) = radio();
    assert_eq!(
        first_page(&mut source, "directory"),
        ["country/PL", "country/DE"]
    );
    assert_eq!(
        first_page(&mut source, "country/PL"),
        [
            "radio-browser/0001-aa",
            "radio-browser/0002-bb",
            "radio-browser/0003-cc"
        ]
    );
    let dwa = source.get("radio-browser/0002-bb".into()).unwrap();
    assert_eq!(dwa.title, "Radio Dwa");
    assert_eq!(dwa.subtitle.as_deref(), Some("PL"));
    assert_eq!(
        dwa.artwork,
        Some(Artwork::Url("https://example.test/icon.png".into()))
    );
    assert!(dwa.playable && !dwa.has_children);
}

#[test]
fn a_station_is_offered_in_the_encoding_the_directory_found() {
    let (mut source, _) = radio();
    let encoding = |source: &mut Radio, id: &str| match &source.forms(id.into()).unwrap()[..] {
        [PlayableForm::HttpStream(stream)] => {
            assert!(stream.live);
            (
                stream.encoding.container.clone(),
                stream.encoding.codec.clone(),
            )
        }
        forms => panic!("{id}: {forms:?}"),
    };
    let named = |container: Option<&str>, codec: Option<&str>| {
        (container.map(String::from), codec.map(String::from))
    };
    assert_eq!(
        encoding(&mut source, "radio-browser/0001-aa"),
        named(Some("mp3"), Some("mp3"))
    );
    assert_eq!(
        encoding(&mut source, "radio-browser/0002-bb"),
        named(Some("adts"), Some("aac"))
    );
    assert_eq!(
        encoding(&mut source, "radio-browser/0003-cc"),
        named(Some("hls"), Some("aac"))
    );
    assert_eq!(
        encoding(&mut source, "radio-browser/0004-dd"),
        named(Some("ogg"), None)
    );
}

#[test]
fn a_station_once_described_is_not_fetched_again() {
    let (mut source, asked) = radio();
    source.get("radio-browser/0004-dd".into()).unwrap();
    source.forms("radio-browser/0004-dd".into()).unwrap();
    source.get("radio-browser/0004-dd".into()).unwrap();
    let byuuid = (asked.borrow().iter())
        .filter(|url| url.contains("/json/stations/byuuid?uuids=0004-dd"))
        .count();
    assert_eq!(byuuid, 1, "{:?}", asked.borrow());
}

#[test]
fn identifiers_that_would_change_the_url_are_not_asked_for() {
    let (mut source, asked) = radio();
    for id in [
        "radio-browser/0001&x=1",
        "radio-browser/../json",
        "country/pl",
        "country/POL",
        "station/",
    ] {
        assert_eq!(source.get(id.into()), Err(Error::NotFound), "{id}");
    }
    assert!(
        asked
            .borrow()
            .iter()
            .all(|url| !url.contains('&') || url.contains("order=")),
        "{:?}",
        asked.borrow()
    );
}

#[test]
fn a_directory_that_cannot_be_reached_says_so() {
    let tried = Rc::new(RefCell::new(0));
    let counted = tried.clone();
    let fetch: Fetch = Box::new(move |_| {
        *counted.borrow_mut() += 1;
        Err("no route to host".into())
    });
    let mut source = Radio::new(configured(), Some((BASE.into(), fetch)));
    assert_eq!(
        source.get("radio-browser/0001-aa".into()),
        Err(Error::Unreachable("no route to host".into()))
    );
    // Not asked again at once, so that a node without its network does not wait for each item in turn.
    assert!(matches!(
        source.get("radio-browser/0002-bb".into()),
        Err(Error::Unreachable(_))
    ));
    assert_eq!(*tried.borrow(), 1);
    // The stations of the configuration need no directory.
    assert!(source.get("station/trojka".into()).is_ok());
}

#[test]
fn stations_of_the_configuration_are_checked() {
    let good = |key: &str, name: &str, url: &str| {
        Station {
            key: key.into(),
            name: name.into(),
            url: url.into(),
        }
        .check()
    };
    assert_eq!(good("trojka", "Trójka", "http://a.test/x"), Ok(()));
    assert!(good("Trójka", "Trójka", "http://a.test/x").is_err());
    assert!(good("trojka", " ", "http://a.test/x").is_err());
    assert!(good("trojka", "Trójka", "ftp://a.test/x").is_err());
    assert!(good("trojka", "Trójka", "https://").is_err());
}

/// An entry of the directory that is left out still takes its place in the directory's pages, so that pages neither
/// stop early nor repeat (found by the review of C4).
#[test]
fn an_entry_left_out_does_not_upset_the_pages() {
    let all = [
        station("0001-aa", "A", "PL", "http://s.test/a", "MP3", 0),
        station("not a uuid", "Bad", "PL", "http://s.test/x", "MP3", 0),
        station("0002-bb", "B", "PL", "http://s.test/b", "MP3", 0),
        station("0003-cc", "C", "PL", "http://s.test/c", "MP3", 0),
        station("0004-dd", "D", "PL", "http://s.test/d", "MP3", 0),
    ];
    let fetch: Fetch = Box::new(move |url: &str| {
        let answer = if url.contains("/json/countries") {
            json!([{ "name": "Poland", "iso_3166_1": "PL", "stationcount": 5 }])
        } else {
            let number = |name: &str| -> usize {
                let at = url.find(&format!("{name}=")).unwrap() + name.len() + 1;
                url[at..].split('&').next().unwrap().parse().unwrap()
            };
            Value::Array(
                all.iter()
                    .skip(number("offset"))
                    .take(number("limit"))
                    .cloned()
                    .collect(),
            )
        };
        Ok(answer.to_string().into_bytes())
    });
    let mut source = Radio::new(Vec::new(), Some((BASE.into(), fetch)));
    for limit in [1, 2, 3, 10] {
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let page = source
                .children("country/PL".into(), Page { cursor, limit })
                .unwrap();
            seen.extend(page.items.into_iter().map(|item| item.title));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(seen, ["A", "B", "C", "D"], "pages of {limit}");
    }
    // A page of none is a page of one, so that it moves on.
    let page = source
        .children(
            "directory".into(),
            Page {
                cursor: None,
                limit: 0,
            },
        )
        .unwrap();
    assert_eq!(page.items.len(), 1);
}
