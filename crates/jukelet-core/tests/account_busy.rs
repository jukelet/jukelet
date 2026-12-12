//! One account of a service streams in one place at a time (F-OUT-6, S-21): a start that would stream an item of
//! a source with an account that a session of Jukelet's streams with on another output is refused, and that session
//! goes on. The account is the one whoever listens hears the item with on a device that plays with the request's
//! account, and the one the output's configuration names on a device that holds its own (contract 0.15). A paused
//! session holds none.

use jukelet_core::config::{Config, validate};
use jukelet_core::rule_log;
use jukelet_core::storage::Write;
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, SourceSignIns, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const KIDS: SurfaceId = SurfaceId(1);
const LIVING: SurfaceId = SurfaceId(2);
const SONG: &str = "itm_0000000000000000000000001a";
const ALBUM: &str = "itm_0000000000000000000000001b";
const RADIO: &str = "itm_0000000000000000000000001c";
const TUNE: &str = "itm_0000000000000000000000001d";
const FOLDER: &str = "itm_0000000000000000000000001e";
const ONE: &str = "itm_0000000000000000000000002a";
const TWO: &str = "itm_0000000000000000000000002b";
const SONG_KEY: usize = 0;
const ALBUM_KEY: usize = 1;
const RADIO_KEY: usize = 2;
const TUNE_KEY: usize = 3;
const FOLDER_KEY: usize = 4;
const TOGGLE_KEY: usize = 5;

/// Thursday at noon in the household, whose zone is an hour ahead of UTC.
const NOON: u64 = 1_796_295_600_000;
const MINUTE: u64 = 60_000;

/// The household's time of day `hours`:`minutes` on the day of [`NOON`].
fn at(hours: u64, minutes: u64) -> u64 {
    NOON - 12 * 60 * MINUTE + (hours * 60 + minutes) * MINUTE
}

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn slug(text: &str) -> Slug {
    text.parse().unwrap()
}

fn service(uri: &str) -> Form {
    Form::ServiceUri {
        service: slug("spotify"),
        uri: uri.into(),
    }
}

fn stream(title: &str, live: bool) -> Form {
    Form::HttpStream {
        scheme: Scheme::Http,
        url: format!("http://stream.example/{title}.mp3"),
        encoding: Encoding::default(),
        live,
    }
}

fn item(item: &str, title: &str, item_type: ItemType, forms: Vec<Form>) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms,
        item_type: Some(item_type),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A household with a music service of two accounts, `family` the default, and two rooms: Mia's, where she hears the
/// service with `kids`, and the living room, where Dad hears it with `family`. Each room plays on a device of the
/// output instance named: `connect`, whose devices play with the account a request names; `speakers`, `upstairs` and
/// `downstairs`, whose devices play the service with an account they hold; `browser`, which only fetches streams.
fn document(kids: &str, living: &str) -> Json {
    json!({
        "schema": 1,
        "sources": {
            "spotify": {
                "plugin": "simulated-source",
                "accounts": { "family": {}, "kids": {} },
                "default-account": "family"
            }
        },
        "outputs": {
            "connect": { "plugin": "simulated-output" },
            "speakers": { "plugin": "simulated-output" },
            "upstairs": { "plugin": "simulated-output" },
            "downstairs": { "plugin": "simulated-output" },
            "browser": { "plugin": "simulated-output" }
        },
        "stations": {
            "kids": { "output": format!("{kids}/kids-room"), "default-profile": "mia" },
            "living": { "output": format!("{living}/living-room"), "default-profile": "dad" }
        },
        "profiles": {
            "mia": { "name": "Mia", "home": "home", "behaviours": { "core.account.spotify": "kids" } },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": { "home": {
            "name": "Home",
            "placements": {
                "song": { "order": 1, "item": SONG },
                "album": { "order": 2, "item": ALBUM },
                "radio": { "order": 3, "item": RADIO },
                "tune": { "order": 4, "item": TUNE },
                "folder": { "order": 5, "item": FOLDER },
                "toggle": { "order": 6, "action": "playback.play-pause" }
            }
        } }
    })
}

/// Mia hears the service with the family's account too.
fn shared(mut document: Json) -> Json {
    document["profiles"]["mia"]["behaviours"] = json!({});
    document
}

fn config(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

/// What a device of the output instance accepts.
fn accepts(instance: &str) -> Accepts {
    let services = match instance {
        "browser" => Vec::new(),
        _ => vec![slug("spotify")],
    };
    let own_accounts = match instance {
        "connect" | "browser" => Vec::new(),
        _ => vec![slug("spotify")],
    };
    Accepts {
        services,
        schemes: vec![Scheme::Http],
        own_accounts,
        ..Accepts::default()
    }
}

struct Home {
    core: Core,
    kids: ConfigKey,
    living: ConfigKey,
}

/// The node of `document` with both rooms' outputs and decks attached, and the service's items named as its own.
fn start(document: Json) -> Home {
    let config = config(document);
    let outputs: Vec<ConfigKey> = (config.stations.iter())
        .map(|station| key(&format!("{}/{}", station.output, station.device)))
        .collect();
    let mut folder = item(FOLDER, "Songs", ItemType::Folder, Vec::new());
    folder.has_children = true;
    let mut core = Core::new(Setup {
        stations: (config.stations.iter().zip(&outputs))
            .map(|(station, output)| {
                StationSetup::new(
                    station.key.clone(),
                    station.profiles.clone(),
                    output.clone(),
                )
            })
            .collect(),
        screens: config.screens.clone(),
        items: vec![
            item(
                SONG,
                "Song",
                ItemType::Track,
                vec![service("spotify:track:madeUpSong")],
            ),
            item(
                ALBUM,
                "Album",
                ItemType::Album,
                vec![service("spotify:album:madeUpAlbum")],
            ),
            item(
                RADIO,
                "Radio",
                ItemType::Station,
                vec![stream("radio", true)],
            ),
            item(
                TUNE,
                "Tune",
                ItemType::Track,
                vec![service("spotify:track:madeUpTune"), stream("tune", false)],
            ),
            folder,
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        modes: config.modes.clone(),
        rules: config.rules.clone(),
        output_accounts: config.output_accounts.clone(),
        ..Default::default()
    });
    for output in &outputs {
        core.step(Input::OutputAttached {
            output: output.clone(),
            accepts: accepts(output.namespace().unwrap().as_str()),
        });
    }
    // The stations are in the order of their keys: `kids`, then `living`.
    for (surface, station) in [(KIDS, "kids"), (LIVING, "living")] {
        core.step(Input::SurfaceAttached {
            surface,
            grid: Grid::new(2, 5).unwrap(),
            name: station.into(),
            station: key(station),
        });
    }
    core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("spotify"),
            unsigned: Vec::new(),
            refuses: false,
            refused: Vec::new(),
            items: [SONG, ALBUM, TUNE, FOLDER, ONE, TWO].map(id).to_vec(),
        }],
    });
    let (kids, living) = (outputs[0].clone(), outputs[1].clone());
    Home { core, kids, living }
}

impl Home {
    /// A trusted reading of the clock at `unix_ms`.
    fn clock(&mut self, unix_ms: u64) -> Vec<Output> {
        self.core.step(Input::ClockRead {
            reading: Reading {
                running_ms: unix_ms.saturating_sub(at(0, 0)) + 1_000,
                unix_ms,
                synchronised: true,
                offset_s: 3600,
            },
        })
    }

    fn press(&mut self, surface: SurfaceId, key: usize) -> Vec<Output> {
        self.core.step(Input::KeyPressed { surface, key })
    }

    /// A press that plays: the request the output is asked for, which it makes audible.
    fn plays(&mut self, surface: SurfaceId, key: usize) -> PlayId {
        let pressed = self.press(surface, key);
        let (output, play) = asked(&pressed).unwrap_or_else(|| panic!("it plays: {pressed:?}"));
        self.report(&output, play, Transport::Playing);
        play
    }

    fn report(&mut self, output: &ConfigKey, play: PlayId, state: Transport) -> Vec<Output> {
        self.core.step(Input::TransportChanged {
            output: output.clone(),
            play,
            state,
        })
    }
}

/// The output and the request a step asked to play.
fn asked(outputs: &[Output]) -> Option<(ConfigKey, PlayId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { output, play, .. }) => Some((output.clone(), *play)),
        _ => None,
    })
}

fn refused(outputs: &[Output]) -> Option<&Refusal> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused { reason, .. }) => Some(reason),
        _ => None,
    })
}

fn busy(account: &str, output: &ConfigKey) -> Refusal {
    Refusal::AccountBusy {
        source: key("spotify"),
        account: slug(account),
        output: output.clone(),
    }
}

/// The tiles a step showed on `surface` last.
fn tiles(outputs: &[Output], surface: SurfaceId) -> Vec<Tile> {
    (outputs.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles {
                surface: shown,
                tiles,
                ..
            }) if *shown == surface => Some(tiles.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the tiles of {surface:?} are made again"))
}

/// Whether the step asked an output to stop, pause, or play anything.
fn touched(outputs: &[Output], output: &ConfigKey) -> bool {
    outputs.iter().any(|said| match said {
        Output::Effect(
            Effect::Play { output: o, .. }
            | Effect::Stop { output: o }
            | Effect::Pause { output: o }
            | Effect::Resume { output: o },
        ) => o == output,
        _ => false,
    })
}

#[test]
fn two_rooms_with_two_accounts_play_at_once() {
    let mut home = start(document("connect", "connect"));
    home.plays(KIDS, SONG_KEY);
    let pressed = home.press(LIVING, ALBUM_KEY);
    assert!(asked(&pressed).is_some(), "{pressed:?}");
    assert_eq!(refused(&pressed), None);
}

/// S-21 with one account: the second start is refused at once and the first stream goes on untouched. The key is
/// marked as refused, as for any refusal. Before the first is audible it holds the account already.
#[test]
fn a_start_on_an_account_that_streams_elsewhere_is_refused_and_that_stream_goes_on() {
    let mut home = start(shared(document("connect", "connect")));
    let kids = home.kids.clone();
    let pressed = home.press(KIDS, SONG_KEY);
    let (_, song) = asked(&pressed).expect("the song plays");

    let starting = home.press(LIVING, ALBUM_KEY);
    assert_eq!(
        refused(&starting),
        Some(&busy("family", &kids)),
        "{starting:?}"
    );
    assert!(asked(&starting).is_none(), "{starting:?}");
    assert_eq!(tiles(&starting, LIVING)[ALBUM_KEY].live, Live::Refused);

    home.report(&kids, song, Transport::Playing);
    let pressed = home.press(LIVING, ALBUM_KEY);
    assert_eq!(
        refused(&pressed),
        Some(&busy("family", &kids)),
        "{pressed:?}"
    );
    assert!(
        !touched(&pressed, &kids),
        "the first stream goes on: {pressed:?}"
    );
    // The key says why while it shows the refusal, for the API (F-OUT-5); the next press takes both away.
    assert_eq!(
        home.core.refusal(LIVING),
        Some((ALBUM_KEY, &busy("family", &kids)))
    );
    assert_eq!(home.core.refusal(KIDS), None);
    // What needs no account plays.
    assert!(asked(&home.press(LIVING, RADIO_KEY)).is_some());
    assert_eq!(home.core.refusal(LIVING), None);
}

/// An item that is offline says so, and not that its account streams elsewhere: it would not play anyway.
#[test]
fn an_item_that_is_offline_says_that_rather_than_that_its_account_is_busy() {
    let mut home = start(shared(document("connect", "connect")));
    home.plays(KIDS, SONG_KEY);
    home.core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: vec![id(ALBUM)],
    });
    let pressed = home.press(LIVING, ALBUM_KEY);
    assert_eq!(refused(&pressed), Some(&Refusal::Offline), "{pressed:?}");
}

/// A paused session holds no account: another room plays with it, and going on with the paused one is then a start
/// like any other, which is refused while the other streams.
#[test]
fn a_paused_session_holds_no_account_and_going_on_with_it_passes_the_same_check() {
    let mut home = start(shared(document("connect", "connect")));
    let (kids, living) = (home.kids.clone(), home.living.clone());
    let song = home.plays(KIDS, SONG_KEY);
    home.press(KIDS, TOGGLE_KEY);
    home.report(&kids, song, Transport::Paused);

    let album = home.plays(LIVING, ALBUM_KEY);
    let on = home.press(KIDS, TOGGLE_KEY);
    assert_eq!(refused(&on), Some(&busy("family", &living)), "{on:?}");
    assert!(!touched(&on, &kids) && !touched(&on, &living), "{on:?}");
    // Also when the song is offline by now: going on asks the output to go on with it, with the account.
    home.core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: vec![id(SONG)],
    });
    let on = home.press(KIDS, TOGGLE_KEY);
    assert_eq!(refused(&on), Some(&busy("family", &living)), "{on:?}");
    home.core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: Vec::new(),
    });

    // Paused in its turn, the album lets the song go on.
    home.press(LIVING, TOGGLE_KEY);
    home.report(&living, album, Transport::Paused);
    let on = home.press(KIDS, TOGGLE_KEY);
    assert!(
        (on.iter()).any(|output| matches!(output, Output::Effect(Effect::Resume { .. }))),
        "{on:?}"
    );
}

/// A stop and an end let the account go, and a session Jukelet was asked to stop holds it no more.
#[test]
fn a_stop_and_an_end_let_the_account_go() {
    let mut home = start(shared(document("connect", "connect")));
    let (kids, living) = (home.kids.clone(), home.living.clone());
    home.plays(KIDS, SONG_KEY);
    home.core.step(Input::StopRequested {
        output: kids.clone(),
        user: jukelet_core::User::default(),
    });
    let album = home.plays(LIVING, ALBUM_KEY);
    home.report(&living, album, Transport::Stopped);
    home.plays(KIDS, SONG_KEY);
}

/// An output that streams with the account plays another of the account's items in the place of its own.
#[test]
fn an_output_plays_another_item_of_the_account_in_the_place_of_its_own() {
    let mut home = start(shared(document("connect", "connect")));
    home.plays(KIDS, SONG_KEY);
    let pressed = home.press(KIDS, ALBUM_KEY);
    assert!(asked(&pressed).is_some(), "{pressed:?}");
}

/// An item of the source that an output fetches as a stream does not stream from the service with the account.
#[test]
fn what_an_output_fetches_as_a_stream_holds_no_account() {
    let mut home = start(shared(document("connect", "browser")));
    home.plays(KIDS, SONG_KEY);
    home.plays(LIVING, TUNE_KEY);
    // Nor does it hold one against a start of the service, also once the output says it plays the service too: it
    // goes on with the stream it fetches.
    let living = home.living.clone();
    home.core.step(Input::OutputDeclared {
        output: living,
        accepts: accepts("connect"),
    });
    home.plays(KIDS, ALBUM_KEY);
}

/// Speakers that play the service with an account of their own play with the one their output names, the source's
/// account for nobody in particular without it, whoever listens: two speakers of the household's account are refused
/// as two devices of one listener's are, and a speaker and a device that plays the listener's account are compared by
/// what each streams with.
#[test]
fn speakers_that_hold_their_own_account_stream_with_the_one_their_output_names() {
    // Mia hears the service with `kids`, but both speakers play with `family`.
    let mut home = start(document("speakers", "speakers"));
    let kids = home.kids.clone();
    home.plays(KIDS, SONG_KEY);
    let pressed = home.press(LIVING, ALBUM_KEY);
    assert_eq!(
        refused(&pressed),
        Some(&busy("family", &kids)),
        "{pressed:?}"
    );

    // A speaker of `family` and Dad's device of `family`.
    let mut home = start(document("speakers", "connect"));
    let kids = home.kids.clone();
    home.plays(KIDS, SONG_KEY);
    let pressed = home.press(LIVING, ALBUM_KEY);
    assert_eq!(
        refused(&pressed),
        Some(&busy("family", &kids)),
        "{pressed:?}"
    );

    // Speakers of two outputs that name two accounts.
    let mut written = document("upstairs", "downstairs");
    written["outputs"]["upstairs"]["accounts"] = json!({ "spotify": "kids" });
    written["outputs"]["downstairs"]["accounts"] = json!({ "spotify": "family" });
    let mut home = start(written);
    home.plays(KIDS, SONG_KEY);
    home.plays(LIVING, ALBUM_KEY);

    // A speaker that names `kids`, and Mia's own device, which plays with `kids` too.
    let mut written = document("connect", "upstairs");
    written["outputs"]["upstairs"]["accounts"] = json!({ "spotify": "kids" });
    let mut home = start(written);
    let living = home.living.clone();
    home.plays(LIVING, ALBUM_KEY);
    let pressed = home.press(KIDS, SONG_KEY);
    assert_eq!(
        refused(&pressed),
        Some(&busy("kids", &living)),
        "{pressed:?}"
    );
}

/// A queue that goes on by itself ends at an entry whose account streams elsewhere, as at one that waits for a
/// sign-in.
#[test]
fn a_queue_ends_at_an_entry_whose_account_streams_elsewhere() {
    let mut home = start(shared(document("connect", "connect")));
    let (kids, living) = (home.kids.clone(), home.living.clone());
    // A folder of a stream that needs no account, then a song of the service.
    home.press(KIDS, FOLDER_KEY);
    let list = home.core.step(Input::EntriesListed {
        surface: KIDS,
        item: id(FOLDER),
        entries: vec![
            item(ONE, "One", ItemType::Track, vec![stream("one", false)]),
            item(
                TWO,
                "Two",
                ItemType::Track,
                vec![service("spotify:track:madeUpTwo")],
            ),
        ],
        released: Default::default(),
    });
    let one = (tiles(&list, KIDS).iter())
        .position(|tile| tile.label == "One")
        .expect("the folder shows its entries");
    let one = home.plays(KIDS, one);
    home.plays(LIVING, SONG_KEY);

    home.core.step(Input::PositionChanged {
        output: kids.clone(),
        play: one,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    let ended = home.report(&kids, one, Transport::Stopped);
    assert_eq!(refused(&ended), Some(&busy("family", &living)), "{ended:?}");
    assert!(
        ended.contains(&Output::Event(Event::QueueEnded {
            output: kids.clone(),
            item: id(TWO),
            reason: busy("family", &living),
        })),
        "{ended:?}"
    );
    assert!(home.core.session(&kids).is_none(), "the queue ended");
}

/// A queue goes on with the account its session started with (ADR 0014): a mode that names another account once the
/// session plays does not make its next entry busy on that account, which streams elsewhere.
#[test]
fn a_queue_checks_the_account_its_session_started_with() {
    let mut written = document("connect", "connect");
    written["modes"] = json!({ "together": {
        "name": "Together",
        "behaviours": { "core.account.spotify": "family" }
    } });
    let mut home = start(written);
    let (kids, living) = (home.kids.clone(), home.living.clone());
    // Mia's folder: a stream, then a song of the service; her session takes her account.
    home.press(KIDS, FOLDER_KEY);
    let list = home.core.step(Input::EntriesListed {
        surface: KIDS,
        item: id(FOLDER),
        entries: vec![
            item(ONE, "One", ItemType::Track, vec![stream("one", false)]),
            item(
                TWO,
                "Two",
                ItemType::Track,
                vec![service("spotify:track:madeUpTwo")],
            ),
        ],
        released: Default::default(),
    });
    let one = (tiles(&list, KIDS).iter())
        .position(|tile| tile.label == "One")
        .expect("the folder shows its entries");
    let one = home.plays(KIDS, one);
    // The mode starts in her room, and Dad streams the family's account in his.
    home.core.step(Input::StartMode {
        station: key("kids"),
        mode: key("together"),
        end: jukelet_core::rules::ModeEnd::Never,
    });
    home.plays(LIVING, SONG_KEY);

    home.core.step(Input::PositionChanged {
        output: kids.clone(),
        play: one,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    let ended = home.report(&kids, one, Transport::Stopped);
    assert_eq!(refused(&ended), None, "{ended:?}");
    assert_eq!(
        asked(&ended).map(|(output, _)| output),
        Some(kids.clone()),
        "{ended:?}"
    );
    assert!(!touched(&ended, &living), "{ended:?}");
    // A press in the mode starts a session of its own, with the account the mode names, which streams elsewhere. The
    // list's first key leads back home first.
    home.press(KIDS, 0);
    let pressed = home.press(KIDS, ALBUM_KEY);
    assert_eq!(
        refused(&pressed),
        Some(&busy("family", &living)),
        "{pressed:?}"
    );
}

/// A rule's play on an account that streams elsewhere is refused, and the rule log says why.
#[test]
fn a_rule_s_play_on_a_busy_account_is_in_the_rule_log() {
    let mut written = shared(document("connect", "connect"));
    written["rules"] = json!({
        "radio-then-song": {
            "scope": { "station": "living" },
            "when": { "press": "home/radio" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    });
    let mut home = start(written);
    home.plays(KIDS, ALBUM_KEY);
    let pressed = home.press(LIVING, RADIO_KEY);
    let logged: Vec<rule_log::Entry> = (pressed.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == rule_log::JOURNAL => {
                Some(serde_json::from_slice(&entry).expect("an entry of the rule log"))
            }
            _ => None,
        })
        .collect();
    let outcomes: Vec<&rule_log::Outcome> = (logged.iter())
        .filter_map(|entry| match &entry.what {
            rule_log::What::Acted { outcome, .. } => Some(outcome),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [&rule_log::Outcome::Refused {
            reason: rule_log::Reason::AccountBusy,
            rule: None,
        }],
        "{logged:?}"
    );
    assert_eq!(
        serde_json::to_value(rule_log::Reason::AccountBusy).unwrap(),
        json!("account-busy")
    );
}

/// A rule that names no profile plays for the household's profile (ADR 0014) on every station it fires on, and so
/// streams with that profile's account on each, whichever profile is active there: on devices that play with the
/// account a request names, the first station plays and the second is refused, as two presses with one account are.
#[test]
fn a_household_rule_streams_with_the_household_s_account_on_every_station() {
    let mut written = document("connect", "connect");
    written["rules"] = json!({
        "evening-song": {
            "scope": "household",
            "when": { "time": "19:00" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    });
    let mut home = start(written);
    let kids = home.kids.clone();
    home.clock(at(18, 59));
    let outputs = home.clock(at(19, 0) + 30_000);
    let asked: Vec<ConfigKey> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Play { output, .. }) => Some(output.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(asked, std::slice::from_ref(&kids), "{outputs:?}");
    assert_eq!(refused(&outputs), Some(&busy("family", &kids)));
}

/// A rule's play for the profile its `play` names streams with that profile's account, and is refused where that
/// account streams on another output, as a press of that profile's would be.
#[test]
fn a_rule_s_play_for_a_profile_whose_account_streams_elsewhere_is_refused() {
    let mut written = document("connect", "connect");
    written["rules"] = json!({
        "radio-then-mia-s-album": {
            "scope": { "station": "living" },
            "when": { "press": "home/radio" },
            "then": [ { "do": "play", "with": { "item": ALBUM, "profile": "mia" } } ]
        }
    });
    let mut home = start(written);
    let kids = home.kids.clone();
    home.plays(KIDS, SONG_KEY);
    let pressed = home.press(LIVING, RADIO_KEY);
    assert_eq!(refused(&pressed), Some(&busy("kids", &kids)), "{pressed:?}");
    assert!(!touched(&pressed, &kids), "Mia's song goes on: {pressed:?}");
}
