//! What an output plays of what a source offers (F-OUT-5, ADR 0015): the tile of an item that the station's output
//! plays in none of its forms says so before a press, the refusal of a press carries the reason, and
//! `node.compatibility` gives the matrix of sources and outputs, made from what the plugins declare.

mod common;

use common::*;
use jukelet_api::node::{
    Cell, Compatible, NotPlayableBecause, OutputAccepts, Plays, SourceOffers, Unplayable,
};
use jukelet_core::{Event, Refusal};
use jukelet_domain::playback::NotPlayable;
use jukelet_domain::tile::Live;
use jukelet_host::caller::Caller;
use jukelet_plugin_simulators::{Node as Entry, SimulatedSource};
use serde_json::json;

fn key(name: &str) -> jukelet_domain::id::ConfigKey {
    name.parse().unwrap()
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// The household with a speaker that has a client of the service the album is at.
fn with_the_service() -> String {
    HOUSEHOLD.replace(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { services: [spotify] } }",
    )
}

/// The album is at a service that the browser tab has no client of: its tile says "unavailable" from the first
/// image on, as the tile of the item its source does not have does; a press plays nothing and is refused with the
/// reason, which the log does not repeat: the press's refusal is on its key.
#[test]
fn an_item_the_output_plays_in_no_form_is_unavailable_before_the_press_and_refused_on_it() {
    let mut home = household(HOUSEHOLD);
    assert_eq!(home.key(0, 2), unavailable("Kind of Blue", Live::Idle));
    assert_eq!(home.key(0, 1), drawn(None, "Radio", Live::Idle));
    home.node.take_log();
    home.node.take_events();

    let pressed = home.press(0, 2);
    let service = "spotify".parse().unwrap();
    assert_eq!(
        pressed,
        [Event::PlayRefused {
            surface: Some(jukelet_core::SurfaceId(1)),
            item: item("album"),
            reason: Refusal::NotPlayable(NotPlayable::ServiceNotSupported { service }),
        }]
    );
    assert_eq!(home.key(0, 2), unavailable("Kind of Blue", Live::Refused));
    assert_eq!(home.node.take_log(), Vec::<String>::new());
}

/// On a speaker that declares the service, the same item has no mark and plays, handed over as the service's URI.
#[test]
fn an_item_of_a_service_plays_where_the_output_declares_the_service() {
    let mut home = household(&with_the_service());
    assert_eq!(home.key(0, 2), drawn(None, "Kind of Blue", Live::Idle));
    home.node.take_events();
    let pressed = home.press(0, 2);
    assert!(
        matches!(pressed[..], [Event::PlayRequested { .. }]),
        "{pressed:?}"
    );
    let taken = home.output.borrow().taken("tab").cloned();
    let form = taken.expect("the speaker was handed the album").form;
    assert!(
        matches!(&form, jukelet_plugin_api::types::PlayableForm::ServiceUri(uri)
            if uri.service == "spotify" && uri.uri == "spotify:album:1"),
        "{form:?}"
    );
}

/// The matrix of the household: one source, of which the node knows three items with forms and a fourth, placed,
/// that the source does not have, and one output. Without
/// the service the output plays the two streams and not the album, with the reason; with it, everything.
#[test]
fn the_matrix_is_made_of_what_sources_offer_and_outputs_declare() {
    let home = household(HOUSEHOLD);
    let offers = SourceOffers {
        source: key("catalogue"),
        items: 3,
        undescribed: 1,
        forms: words(&[
            "http-stream/http",
            "http-stream/https",
            "service-uri/spotify",
        ]),
    };
    let tab = |services: &[&str]| OutputAccepts {
        output: key("browser/tab"),
        services: words(services),
        schemes: words(&["http", "https"]),
        local_files: false,
        containers: Vec::new(),
        codecs: Vec::new(),
    };
    assert_eq!(
        home.node.compatibility(&Caller::local()).unwrap(),
        Compatible {
            sources: vec![offers.clone()],
            outputs: vec![tab(&[])],
            transformers: Vec::new(),
            cells: vec![Cell {
                source: key("catalogue"),
                output: key("browser/tab"),
                plays: Plays::Some,
                playable: 2,
                opened: 0,
                through: Vec::new(),
                unplayable: vec![Unplayable {
                    because: NotPlayableBecause::ServiceNotSupported,
                    reason: "the output cannot play content of the service 'spotify'".into(),
                    items: 1,
                }],
            }],
        }
    );

    let home = household(&with_the_service());
    assert_eq!(
        home.node.compatibility(&Caller::local()).unwrap(),
        Compatible {
            sources: vec![offers],
            outputs: vec![tab(&["spotify"])],
            transformers: Vec::new(),
            cells: vec![Cell {
                source: key("catalogue"),
                output: key("browser/tab"),
                plays: Plays::All,
                playable: 3,
                opened: 0,
                through: Vec::new(),
                unplayable: Vec::new(),
            }],
        }
    );
}

/// A speaker that fetches plain HTTP only and names what it plays: the stream over HTTPS reaches it through the
/// stream proxy, when the node runs its transformers, and what is stored in a way it does not play is counted with
/// that reason. A source the node knows no playable item of has a cell that says nothing.
#[test]
fn the_matrix_names_transformers_and_encodings_and_what_it_cannot_say() {
    let document = HOUSEHOLD
        .replace(
            "browser: { plugin: simulated-output }",
            "browser: { plugin: simulated-output, settings: { https: false } }",
        )
        .replace(
            "  catalogue: { plugin: simulated-source }",
            "  catalogue: { plugin: simulated-source }\n  empty: { plugin: simulated-source }",
        );
    let config = jukelet_host::config::parse(&document, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let node = jukelet_host::node::Node::start(&config, &plugins, Some("http://127.0.0.1:9"))
        .expect("the node starts");
    let matrix = node.compatibility(&Caller::local()).unwrap();
    assert_eq!(matrix.transformers, ["file-server", "stream-proxy"]);
    assert_eq!(
        matrix.sources[1],
        SourceOffers {
            source: key("empty"),
            items: 0,
            undescribed: 0,
            forms: Vec::new(),
        }
    );
    let [catalogue, empty] = &matrix.cells[..] else {
        panic!("{:?}", matrix.cells);
    };
    assert_eq!(
        (catalogue.plays, catalogue.playable, &catalogue.through[..]),
        (Plays::Some, 2, &["stream-proxy".to_owned()][..])
    );
    assert_eq!(
        (empty.plays, empty.playable, empty.unplayable.len()),
        (Plays::Unknown, 0, 0)
    );

    // As the API writes it.
    let written = serde_json::to_value(&matrix.cells[0]).unwrap();
    assert_eq!(
        written,
        json!({
            "source": "catalogue", "output": "browser/tab", "plays": "some", "playable": 2, "opened": 0,
            "through": ["stream-proxy"],
            "unplayable": [{
                "because": "service-not-supported",
                "reason": "the output cannot play content of the service 'spotify'",
                "items": 1,
            }],
        })
    );
}

/// The catalogue with the album as a container: its source offers it whole at a service and lists its two tracks,
/// which are plain streams.
fn album_with_tracks() -> SimulatedSource {
    let whole = jukelet_plugin_api::types::PlayableForm::ServiceUri(
        jukelet_plugin_api::types::ServiceUri {
            service: "spotify".into(),
            uri: "spotify:album:1".into(),
        },
    );
    SimulatedSource::new(vec![
        Entry::track("sam/1", "Wielki pożar", stream("http://files/sam-1.mp3")),
        Entry::track(
            "trojka",
            "Trójka",
            stream("http://stream.example/trojka.mp3"),
        ),
        Entry::folder(
            "album",
            "Kind of Blue",
            vec![
                Entry::track("album/1", "So What", stream("http://files/album-1.mp3")),
                Entry::track(
                    "album/2",
                    "Freddie Freeloader",
                    stream("http://files/album-2.mp3"),
                ),
            ],
        )
        .offered_as(whole),
    ])
}

/// A container that its source also offers whole, at a service the output has no client of, is not unavailable: a
/// press on it plays its entries where `core.on-enter` says `play` (D74), and the matrix counts it as opened, neither
/// played nor refused. On an output with the service it plays whole.
#[test]
fn a_container_the_output_does_not_play_whole_is_entered_and_not_unavailable() {
    let playing = HOUSEHOLD.replace("screens:", "behaviours:\n  core.on-enter: play\nscreens:");
    let start = |document: &str| {
        let plugins = Simulators::default();
        plugins.changed.set(Some(album_with_tracks));
        household_with(document, plugins)
    };
    let mut home = start(&playing);
    assert_eq!(home.key(0, 2), drawn(None, "Kind of Blue", Live::Idle));
    let cell = |home: &Household| {
        let cell = home
            .node
            .compatibility(&Caller::local())
            .unwrap()
            .cells
            .remove(0);
        (
            cell.plays,
            cell.playable,
            cell.opened,
            cell.unplayable.len(),
        )
    };
    assert_eq!(cell(&home), (Plays::All, 2, 1, 0));

    home.node.take_events();
    let pressed = home.press(0, 2);
    assert!(
        !pressed
            .iter()
            .any(|event| matches!(event, Event::PlayRefused { .. })),
        "{pressed:?}"
    );
    let taken = home.output.borrow().taken("tab").cloned();
    let form = taken.expect("the first track was handed over").form;
    assert!(
        matches!(&form, jukelet_plugin_api::types::PlayableForm::HttpStream(stream)
            if stream.url == "http://files/album-1.mp3"),
        "{form:?}"
    );
    // Its entries are known now and counted with the rest.
    assert_eq!(cell(&home), (Plays::All, 4, 1, 0));

    // With a client of the service the album plays whole, and nothing is opened in its place.
    let with_client = playing.replace(
        "browser: { plugin: simulated-output }",
        "browser: { plugin: simulated-output, settings: { services: [spotify] } }",
    );
    let mut home = start(&with_client);
    assert_eq!(cell(&home), (Plays::All, 3, 0, 0));
    home.press(0, 2);
    let taken = home.output.borrow().taken("tab").cloned();
    assert!(matches!(
        taken.expect("the album was handed over").form,
        jukelet_plugin_api::types::PlayableForm::ServiceUri(_)
    ));
}

/// A source of which items are placed that it does not have is told from one of which nothing is placed: both have a
/// cell that says nothing, and the first says how many placed items stand behind it.
#[test]
fn a_source_whose_placed_items_are_not_described_is_told_from_one_with_nothing_placed() {
    let document = HOUSEHOLD
        .replace(
            "  catalogue: { plugin: simulated-source }",
            "  catalogue: { plugin: simulated-source }\n  empty: { plugin: simulated-source }\n  \
             lost: { plugin: simulated-source }",
        )
        .replace(
            "      gone:",
            "      away: { order: 50, item: { source: lost, path: nowhere }, label: \"Away\" }\n      gone:",
        );
    let home = household(&document);
    let matrix = home.node.compatibility(&Caller::local()).unwrap();
    let said: Vec<_> = (matrix.sources.iter())
        .map(|source| (source.source.to_string(), source.items, source.undescribed))
        .collect();
    assert_eq!(
        said,
        [
            ("catalogue".to_owned(), 3, 1),
            ("empty".to_owned(), 0, 0),
            ("lost".to_owned(), 0, 1)
        ]
    );
    assert!(
        matrix.cells[1..]
            .iter()
            .all(|cell| cell.plays == Plays::Unknown),
        "{:?}",
        matrix.cells
    );
}
