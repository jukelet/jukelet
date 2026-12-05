//! The radio source (F-SRC-3): stations of the configuration and of a directory, read through a fetch the test gives.

use jukelet_plugin_api::source::Source;
use jukelet_plugin_api::tree_provider::NodeKind;
use jukelet_plugin_api::types::{Artwork, Encoding, Error, HttpStream, Page, PlayableForm};
use jukelet_plugin_radio::{Fetch, Radio, Station};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const BASE: &str = "https://directory.test";

fn station(uuid: &str, name: &str, country: &str, url: &str, codec: &str, hls: u8) -> Value {
    json!({
        "stationuuid": uuid, "name": name, "countrycode": country, "url": url, "url_resolved": url,
        "favicon": if hls == 0 { "https://example.test/icon.png" } else { "" },
        "codec": codec, "bitrate": 128, "hls": hls, "lastcheckok": 1,
        "tags": if hls == 0 { "news,talk" } else { "news,classic rock" },
        "language": match country { "PL" if hls == 0 => "polish", "PL" => "polish,english", _ => "german" },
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
fn directory() -> (Fetch, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let fetch = move |url: &str| -> Result<Vec<u8>, String> {
        seen.lock().unwrap().push(url.to_owned());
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
            "/json/languages" => json!([
                { "name": "polish", "iso_639": "pl", "stationcount": 3 },
                { "name": "german", "iso_639": "de", "stationcount": 1 },
                { "name": "english", "iso_639": null, "stationcount": 1 },
                { "name": "klingon", "iso_639": null, "stationcount": 0 },
                { "name": " padded", "iso_639": null, "stationcount": 2 },
            ]),
            "/json/tags" => {
                assert_eq!(parameter("limit").as_deref(), Some("1000"));
                json!([
                    { "name": "news", "stationcount": 4 },
                    { "name": "talk", "stationcount": 3 },
                    { "name": "classic rock", "stationcount": 1 },
                    { "name": "news", "stationcount": 4 },
                    { "name": "pop/rock", "stationcount": 2 },
                ])
            }
            _ => {
                let by = [
                    ("/json/stations/bycountrycodeexact/", "countrycode"),
                    ("/json/stations/bylanguageexact/", "language"),
                    ("/json/stations/bytagexact/", "tags"),
                ];
                let Some((term, field)) = (by.iter())
                    .find_map(|(prefix, field)| Some((path.strip_prefix(prefix)?, *field)))
                else {
                    return Err(format!("no such path: {path}"));
                };
                let term = term.replace("%20", " ");
                assert!(!term.contains('%'), "{term}");
                let offset: usize = parameter("offset").unwrap().parse().unwrap();
                let limit: usize = parameter("limit").unwrap().parse().unwrap();
                let of: Vec<Value> = (stations().into_iter())
                    .filter(|s| {
                        s[field]
                            .as_str()
                            .unwrap()
                            .split(',')
                            .any(|value| value == term)
                    })
                    .skip(offset)
                    .take(limit)
                    .collect();
                Value::Array(of)
            }
        };
        Ok(answer.to_string().into_bytes())
    };
    (Arc::new(fetch), asked)
}

fn configured() -> Vec<Station> {
    vec![Station {
        key: "trojka".into(),
        name: "Trójka".into(),
        url: "https://stream.test/trojka.aac".into(),
    }]
}

fn radio() -> (Radio, Arc<Mutex<Vec<String>>>) {
    let (fetch, asked) = directory();
    (
        Radio::answering_at_once(configured(), Some((BASE.into(), fetch))),
        asked,
    )
}

fn first_page(source: &mut Radio, id: &str) -> Vec<String> {
    let page = Page {
        cursor: None,
        limit: 10,
    };
    let page = source.children(id.into(), page, None).unwrap();
    page.items.into_iter().map(|item| item.external).collect()
}

#[test]
fn the_radio_source_passes_the_source_suite() {
    let (mut source, _) = radio();
    jukelet_sdk::source::check(&mut source, "radio-browser/ffff");
    let (fetch, _) = directory();
    jukelet_sdk::source::check(
        &mut Radio::answering_at_once(configured(), None),
        "directory",
    );
    jukelet_sdk::source::check(
        &mut Radio::answering_at_once(Vec::new(), Some((BASE.into(), fetch))),
        "station/trojka",
    );
}

#[test]
fn configured_stations_come_first_and_the_directory_after_them() {
    let (mut source, asked) = radio();
    let roots = source.roots(None).unwrap();
    let ids: Vec<&str> = roots.iter().map(|item| item.external.as_str()).collect();
    assert_eq!(ids, ["station/trojka", "directory"]);
    assert_eq!(roots[0].title, "Trójka");
    assert!(
        asked.lock().unwrap().is_empty(),
        "the roots are given without the directory"
    );
    assert_eq!(
        source.forms("station/trojka".into(), None),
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
    let dwa = source.get("radio-browser/0002-bb".into(), None).unwrap();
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
    let encoding = |source: &mut Radio, id: &str| match &source.forms(id.into(), None).unwrap()[..]
    {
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
    source.get("radio-browser/0004-dd".into(), None).unwrap();
    source.forms("radio-browser/0004-dd".into(), None).unwrap();
    source.get("radio-browser/0004-dd".into(), None).unwrap();
    let byuuid = (asked.lock().unwrap().iter())
        .filter(|url| url.contains("/json/stations/byuuid?uuids=0004-dd"))
        .count();
    assert_eq!(byuuid, 1, "{:?}", asked.lock().unwrap());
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
        assert_eq!(source.get(id.into(), None), Err(Error::NotFound), "{id}");
    }
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|url| !url.contains('&') || url.contains("order=")),
        "{:?}",
        asked.lock().unwrap()
    );
}

#[test]
fn a_directory_that_cannot_be_reached_says_so() {
    let fetch: Fetch = Arc::new(|_| Err("no route to host".into()));
    let mut source = Radio::answering_at_once(configured(), Some((BASE.into(), fetch)));
    assert_eq!(
        source.get("radio-browser/0001-aa".into(), None),
        Err(Error::Unreachable("no route to host".into()))
    );
    // The stations of the configuration need no directory.
    assert!(source.get("station/trojka".into(), None).is_ok());
    // An answer that is not understood, as a captive portal's page, is asked for again later.
    let portal: Fetch = Arc::new(|_| Ok(b"<html>Sign in to the Wi-Fi</html>".to_vec()));
    let mut source = Radio::answering_at_once(Vec::new(), Some((BASE.into(), portal)));
    assert!(matches!(
        source.get("radio-browser/0001-aa".into(), None),
        Err(Error::Unreachable(_))
    ));
}

/// The node never waits for the directory: a question is asked on a thread of the source's own, answered
/// `timeout` until its answer comes, and then answered from it (ADR 0031; found by the review of C4).
#[test]
fn the_directory_is_asked_on_a_thread_of_its_own() {
    let (slow, asked) = directory();
    let fetch: Fetch = Arc::new(move |url: &str| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        slow(url)
    });
    let mut source = Radio::new(Vec::new(), Some((BASE.into(), fetch)));
    let started = std::time::Instant::now();
    assert!(matches!(
        source.get("radio-browser/0001-aa".into(), None),
        Err(Error::Timeout)
    ));
    assert!(started.elapsed() < std::time::Duration::from_millis(50));
    // Asked once, however often the node asks meanwhile.
    let _ = source.get("radio-browser/0001-aa".into(), None);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let item = loop {
        match source.get("radio-browser/0001-aa".into(), None) {
            Ok(item) => break item,
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(error) => panic!("{error:?}"),
        }
    };
    assert_eq!(item.title, "Radio Jeden");
    assert_eq!(
        asked.lock().unwrap().len(),
        1,
        "{:?}",
        asked.lock().unwrap()
    );
}

/// A station of the directory whose address names this machine is not offered: anybody can enter one there
/// (threat model 4.11; found by the review of C4).
#[test]
fn a_station_of_the_directory_at_this_machine_is_not_offered() {
    for url in [
        "http://127.0.0.1:7878/api/v1/queries/node.overview",
        "http://localhost/x",
        "http://radio.localhost./x",
        "https://[::1]:7878/",
        "http://user@[::ffff:127.0.0.1]/",
        "http://0.0.0.0/",
        "http://127.1:7878/",
        "http://2130706433/",
        "http://0x7f.0.0.1/",
        "http://0177.0.0.1/",
        "http://0/",
    ] {
        assert!(jukelet_plugin_radio::this_machine(url), "{url}");
    }
    for url in [
        "http://stream.test/a",
        "http://192.168.1.10:8000/live",
        "https://[2001:db8::1]/",
        "http://1.2.3.4/",
        "http://128.1/",
        "http://radio357.pl/",
    ] {
        assert!(!jukelet_plugin_radio::this_machine(url), "{url}");
    }
    let near = json!([station(
        "0009-ff",
        "Near",
        "PL",
        "http://127.0.0.1:7878/api",
        "MP3",
        0
    )]);
    let fetch: Fetch = Arc::new(move |_| Ok(near.to_string().into_bytes()));
    let mut source = Radio::answering_at_once(Vec::new(), Some((BASE.into(), fetch)));
    let item = source.get("radio-browser/0009-ff".into(), None).unwrap();
    assert!(!item.playable);
    assert_eq!(
        source.forms("radio-browser/0009-ff".into(), None),
        Ok(vec![])
    );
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
    let fetch: Fetch = Arc::new(move |url: &str| {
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
    let mut source = Radio::answering_at_once(Vec::new(), Some((BASE.into(), fetch)));
    for limit in [1, 2, 3, 10] {
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let page = source
                .children("country/PL".into(), Page { cursor, limit }, None)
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
            None,
        )
        .unwrap();
    assert_eq!(page.items.len(), 1);
}

#[test]
fn the_radio_tree_passes_the_tree_suite() {
    let (mut source, _) = radio();
    jukelet_sdk::tree::check(&mut source, "country/XX");
    let (fetch, _) = directory();
    jukelet_sdk::tree::check(
        &mut Radio::answering_at_once(Vec::new(), Some((BASE.into(), fetch))),
        "stations",
    );
    jukelet_sdk::tree::check(
        &mut Radio::answering_at_once(configured(), None),
        "countries",
    );
}

fn tree_of(source: &mut Radio) -> &mut dyn jukelet_plugin_api::tree_provider::TreeProvider {
    source.tree().expect("the radio offers a tree")
}

fn nodes(source: &mut Radio, key: &str) -> Vec<(String, String)> {
    let page = Page {
        cursor: None,
        limit: 50,
    };
    let nodes = tree_of(source)
        .child_nodes(key.into(), page, None)
        .unwrap()
        .nodes;
    nodes
        .into_iter()
        .map(|node| (node.key, node.name))
        .collect()
}

fn entries(source: &mut Radio, key: &str) -> Vec<String> {
    let page = Page {
        cursor: None,
        limit: 50,
    };
    let items = tree_of(source)
        .entries(key.into(), page, None)
        .unwrap()
        .items;
    items.into_iter().map(|item| item.title).collect()
}

#[test]
fn the_tree_has_the_configured_stations_and_the_directory_by_country_language_and_tag() {
    let (mut source, asked) = radio();
    let roots: Vec<(String, NodeKind)> = (tree_of(&mut source).roots(None).unwrap().into_iter())
        .map(|node| (node.key, node.kind))
        .collect();
    assert_eq!(
        roots,
        [
            ("stations".into(), NodeKind::Listing),
            ("countries".into(), NodeKind::Category),
            ("languages".into(), NodeKind::Category),
            ("tags".into(), NodeKind::Category),
        ]
    );
    assert!(
        asked.lock().unwrap().is_empty(),
        "the roots ask the directory nothing"
    );
    assert_eq!(entries(&mut source, "stations"), ["Trójka"]);

    let pair = |key: &str, name: &str| (key.to_owned(), name.to_owned());
    assert_eq!(
        nodes(&mut source, "countries"),
        [pair("country/PL", "Poland"), pair("country/DE", "Germany")]
    );
    assert_eq!(
        nodes(&mut source, "languages"),
        [
            pair("language/polish", "Polish"),
            pair("language/german", "German"),
            pair("language/english", "English")
        ],
        "a language without stations, or with a name a key cannot hold, is left out"
    );
    assert_eq!(
        nodes(&mut source, "tags"),
        [
            pair("tag/news", "news"),
            pair("tag/talk", "talk"),
            pair("tag/classic rock", "classic rock")
        ]
    );
    assert_eq!(entries(&mut source, "country/DE"), ["Radio Vier"]);
    assert_eq!(entries(&mut source, "language/english"), ["Radio Trzy"]);
    assert_eq!(
        entries(&mut source, "tag/talk"),
        ["Radio Jeden", "Radio Dwa", "Radio Vier"]
    );
    assert_eq!(entries(&mut source, "tag/classic rock"), ["Radio Trzy"]);
    assert!(
        (asked.lock().unwrap().iter())
            .any(|url| url.contains("/json/stations/bytagexact/classic%20rock?")),
        "a term is escaped in the path"
    );
    // A tag the tree does not offer, as one with few stations, is listed when a placement names it.
    assert_eq!(entries(&mut source, "tag/jazz"), Vec::<String>::new());
    let unknown = tree_of(&mut source).entries(
        "language/klingon".into(),
        Page {
            cursor: None,
            limit: 5,
        },
        None,
    );
    assert_eq!(unknown.unwrap_err(), Error::NotFound);
}

#[test]
fn an_hls_station_of_the_tree_says_it_is_hls() {
    // D46: the output that cannot play it marks it not playable, with the reason, as it does a configured one.
    let (mut source, _) = radio();
    let page = Page {
        cursor: None,
        limit: 50,
    };
    let trzy = (tree_of(&mut source)
        .entries("language/english".into(), page, None)
        .unwrap()
        .items)
        .remove(0);
    let forms = source.forms(trzy.external, None).unwrap();
    let [PlayableForm::HttpStream(HttpStream { encoding, .. })] = &forms[..] else {
        panic!("{forms:?}");
    };
    assert_eq!(encoding.container.as_deref(), Some("hls"));
}

#[test]
fn a_tree_without_a_directory_has_only_the_configured_stations() {
    let mut source = Radio::answering_at_once(configured(), None);
    let roots: Vec<String> = (tree_of(&mut source).roots(None).unwrap().into_iter())
        .map(|node| node.key)
        .collect();
    assert_eq!(roots, ["stations"]);
    let page = Page {
        cursor: None,
        limit: 5,
    };
    assert_eq!(
        tree_of(&mut source)
            .child_nodes("countries".into(), page, None)
            .unwrap_err(),
        Error::NotFound
    );
}
