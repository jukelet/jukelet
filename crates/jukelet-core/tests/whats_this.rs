//! "What's this song?" and "what's this?" (F-ACT-8, F-ACT-9, row D4 of the plan for 0.3): a key of `say.now-playing`
//! says what the station's output plays, by what the output says it plays, as the song a radio station names, else
//! by the item's title, and of a live stream that names nothing that the station does not tell; a long press under
//! `core.gesture.long-press: speak-name`, and a gesture bound to `say.tile-name`, say the key's name and do not do what
//! the key does. Each is said in the language and the voice of the station's active profile.

use jukelet_core::config::{Config, validate};
use jukelet_core::message::{
    Language, Message, NOW_PLAYING, NOW_PLAYING_ARTIST, NOW_PLAYING_BY, STATION_DOES_NOT_SAY,
};
use jukelet_core::message::{TILE_NAME, Value as MessageValue};
use jukelet_core::{
    ANSWER_PRIORITY, Core, Effect, Event, Input, NOW_PLAYING_KIND, Output, PlayId, Setup,
    StationSetup, SurfaceId, TILE_NAME_KIND, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000a";
const RADIO: &str = "itm_0000000000000000000000000b";
const ALBUM: &str = "itm_0000000000000000000000000c";

const SONG_KEY: usize = 0;
const RADIO_KEY: usize = 1;
const WHAT_KEY: usize = 2;
const NAMED_KEY: usize = 4;
const STEPS_KEY: usize = 5;
const ALBUM_KEY: usize = 6;
/// The slot of the template, last in the first row.
const SLOT_KEY: usize = 7;
const SAID_KEY: usize = 8;
/// A key no placement takes.
const EMPTY_KEY: usize = 12;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn output() -> ConfigKey {
    key("speaker/one")
}

fn item(item: &str, title: &str, live: bool, item_type: ItemType) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live,
        }],
        item_type: Some(item_type),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// Mia speaks Polish in the voice `fake`; her home has a song, a radio station, the key of "what's this song?", the key
/// back, and a key named "Kołysanki" whose long press says its name.
fn document() -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home", "language": "pl", "voice": "fake" } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "song": { "order": 1, "item": SONG },
                    "radio": { "order": 2, "item": RADIO, "label": "Radio" },
                    "what": { "order": 3, "action": "say.now-playing" },
                    "back": { "order": 4, "action": "nav.back" },
                    "named": {
                        "order": 5,
                        "item": SONG,
                        "label": "Kołysanki",
                        "gestures": { "double-press": { "action": "say.tile-name" } }
                    },
                    "steps": {
                        "order": 6,
                        "label": "Steps",
                        "gestures": { "press": [
                            { "do": "say.now-playing" },
                            { "do": "volume.set", "with": { "percent": 20 } }
                        ] }
                    },
                    "album": { "order": 7, "item": ALBUM },
                    "said": { "order": 8, "action": "say.tile-name", "label": "Bajki" }
                }
            }
        },
        "templates": { "keys": { "slots": {
            "what": { "anchor": "row 1, last", "action": "say.now-playing" }
        } } },
        "household": { "layout-template": "keys" },
        "speech": { "voices": { "fake": { "command": ["fake", "{output}"] } } }
    })
}

fn config(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        // The song is a file, as the local files give every sound; the radio a live stream; the album a service's,
        // played as one request.
        items: vec![
            item(SONG, "Kołysanka", false, ItemType::File),
            item(RADIO, "Radio Zet", true, ItemType::Track),
            item(ALBUM, "Kind of Blue", false, ItemType::Album),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: config.collections.clone(),
        trees: Vec::new(),
        modes: Vec::new(),
        rules: config.rules.clone(),
        output_accounts: Default::default(),
    });
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 8).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// Presses the key of an item and lets the output play it; the request.
fn play(core: &mut Core, key: usize) -> PlayId {
    let play = press(core, key)
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the key plays");
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state: Transport::Playing,
    });
    play
}

fn told(core: &mut Core, play: PlayId, title: Option<&str>, artist: Option<&str>) {
    core.step(Input::MetadataChanged {
        output: output(),
        play,
        title: title.map(String::from),
        artist: artist.map(String::from),
    });
}

/// What a step said, of which kind, in which language and voice.
fn said(outputs: &[Output]) -> Vec<(Message, String, Language, Option<ConfigKey>)> {
    (outputs.iter())
        .filter_map(|step| match step {
            Output::Effect(Effect::Speak {
                message,
                kind,
                language,
                voice,
                priority,
                surface,
                output: speaker,
                ..
            }) => {
                assert_eq!((*priority, *surface), (ANSWER_PRIORITY, Some(DECK)));
                assert_eq!(speaker, &self::output());
                Some((message.clone(), kind.clone(), *language, voice.clone()))
            }
            _ => None,
        })
        .collect()
}

fn text(text: &str) -> MessageValue {
    MessageValue::Text(text.into())
}

fn song(message: Message) -> Vec<(Message, String, Language, Option<ConfigKey>)> {
    vec![(
        message,
        NOW_PLAYING_KIND.into(),
        Language::Pl,
        Some(key("fake")),
    )]
}

fn refused(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| {
        matches!(
            output,
            Output::Event(Event::SayRefused { surface: DECK, .. })
        )
    })
}

#[test]
fn whats_this_song_says_the_title_and_the_artist_the_output_names() {
    let mut core = start(&config(document()));
    let play = play(&mut core, RADIO_KEY);
    told(
        &mut core,
        play,
        Some("Dziewczyna z Ipanemy"),
        Some("Astrud Gilberto"),
    );
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(
            Message::new(NOW_PLAYING_BY)
                .with("title", text("Dziewczyna z Ipanemy"))
                .with("artist", text("Astrud Gilberto"))
        )
    );

    // A title alone is said alone, and so is an artist alone, as an artist.
    told(&mut core, play, Some("Dziewczyna z Ipanemy"), None);
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(NOW_PLAYING).with("title", text("Dziewczyna z Ipanemy")))
    );
    told(&mut core, play, None, Some("Astrud Gilberto"));
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(NOW_PLAYING_ARTIST).with("artist", text("Astrud Gilberto")))
    );

    // Names of spaces are none: the station does not say.
    told(&mut core, play, Some("  "), Some(" "));
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(STATION_DOES_NOT_SAY))
    );
}

#[test]
fn a_live_stream_that_names_nothing_does_not_tell_and_a_track_says_its_title_in_the_library() {
    let mut core = start(&config(document()));
    let play = play(&mut core, RADIO_KEY);
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(STATION_DOES_NOT_SAY))
    );

    // The station names a song and then stops naming one.
    told(&mut core, play, Some("Dziewczyna z Ipanemy"), None);
    told(&mut core, play, None, None);
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(STATION_DOES_NOT_SAY))
    );

    // What the output said of the radio is not said of the song that replaced it.
    told(&mut core, play, Some("Dziewczyna z Ipanemy"), None);
    let song_play = self::play(&mut core, SONG_KEY);
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(NOW_PLAYING).with("title", text("Kołysanka")))
    );
    // And what is said of a request that was replaced changes nothing.
    told(&mut core, play, Some("Dziewczyna z Ipanemy"), None);
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(Message::new(NOW_PLAYING).with("title", text("Kołysanka")))
    );
    // A file keeps the title the household knows it by, whatever its tags say, and takes the artist they name.
    told(&mut core, song_play, Some("Track 01"), Some("Brahms"));
    assert_eq!(
        said(&press(&mut core, WHAT_KEY)),
        song(
            Message::new(NOW_PLAYING_BY)
                .with("title", text("Kołysanka"))
                .with("artist", text("Brahms"))
        )
    );
}

#[test]
fn an_album_played_as_one_request_is_named_by_the_output_and_a_slot_asks_too() {
    let mut core = start(&config(document()));
    let play = play(&mut core, ALBUM_KEY);
    assert_eq!(
        said(&press(&mut core, SLOT_KEY)),
        song(Message::new(NOW_PLAYING).with("title", text("Kind of Blue")))
    );
    told(&mut core, play, Some("So What"), Some("Miles Davis"));
    assert_eq!(
        said(&press(&mut core, SLOT_KEY)),
        song(
            Message::new(NOW_PLAYING_BY)
                .with("title", text("So What"))
                .with("artist", text("Miles Davis"))
        )
    );
}

#[test]
fn whats_this_song_with_nothing_to_say_refuses_the_list_it_is_a_step_of() {
    let mut core = start(&config(document()));
    let outputs = press(&mut core, STEPS_KEY);
    assert_eq!(said(&outputs), []);
    assert!(
        outputs.contains(&Output::Event(Event::StepsRefused {
            surface: DECK,
            step: 0,
        })),
        "{outputs:?}"
    );
    let volume =
        (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::SetVolume { .. })));
    assert!(!volume, "the step after it did not run");
}

#[test]
fn whats_this_song_with_nothing_playing_says_nothing_and_marks_its_key() {
    let mut core = start(&config(document()));
    let outputs = press(&mut core, WHAT_KEY);
    assert_eq!(said(&outputs), []);
    assert!(refused(&outputs), "{outputs:?}");
}

fn long_press(core: &mut Core, key: usize) -> Vec<Output> {
    let mut outputs = core.step(Input::KeyDown { surface: DECK, key });
    outputs.extend(core.step(Input::TimePassed { millis: 700 }));
    outputs.extend(core.step(Input::KeyUp { surface: DECK, key }));
    outputs
}

fn plays(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
}

fn name(name: &str) -> Vec<(Message, String, Language, Option<ConfigKey>)> {
    vec![(
        Message::new(TILE_NAME).with("name", text(name)),
        TILE_NAME_KIND.into(),
        Language::Pl,
        Some(key("fake")),
    )]
}

#[test]
fn a_long_press_under_speak_name_says_the_keys_name_and_does_not_do_what_it_does() {
    let mut written = document();
    written["profiles"]["mia"]["behaviours"] = json!({ "core.gesture.long-press": "speak-name" });
    let mut core = start(&config(written));

    // An item's key without a label is named by the item's title, and one with a label by its label.
    let outputs = long_press(&mut core, SONG_KEY);
    assert_eq!(said(&outputs), name("Kołysanka"));
    assert!(!plays(&outputs));
    let outputs = long_press(&mut core, RADIO_KEY);
    assert_eq!(said(&outputs), name("Radio"));
    assert!(!plays(&outputs));

    // A key drawn with an icon alone has no name to say: it is marked as refused.
    let outputs = long_press(&mut core, WHAT_KEY);
    assert_eq!(said(&outputs), []);
    assert!(refused(&outputs), "{outputs:?}");

    // A key that shows nothing does nothing, as a press on it does.
    let outputs = long_press(&mut core, EMPTY_KEY);
    assert_eq!(said(&outputs), []);
    assert!(!refused(&outputs), "{outputs:?}");

    // A press still does what the key does.
    assert!(plays(&press(&mut core, SONG_KEY)));
}

#[test]
fn a_long_press_does_what_a_press_does_unless_the_household_says_speak_name() {
    let mut core = start(&config(document()));
    let outputs = long_press(&mut core, SONG_KEY);
    assert_eq!(said(&outputs), []);
    assert!(plays(&outputs));
}

#[test]
fn a_gesture_bound_to_say_tile_name_says_the_keys_name() {
    let mut core = start(&config(document()));
    let mut outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: NAMED_KEY,
    });
    outputs.extend(core.step(Input::KeyPressed {
        surface: DECK,
        key: NAMED_KEY,
    }));
    assert_eq!(said(&outputs), name("Kołysanki"), "{outputs:?}");
    assert!(!plays(&outputs));

    // And a placement's own action.
    assert_eq!(said(&press(&mut core, SAID_KEY)), name("Bajki"));
}
