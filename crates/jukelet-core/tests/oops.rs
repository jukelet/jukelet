//! "Oops" (F-ACT-3, D70 to D73, row E3 of the plan for 0.2): the state before a press that started something, kept for
//! the household's time, and the action `playback.oops` that restores it: what played, its position, its volume, and
//! the progress of the item started by mistake.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const PARTY: &str = "itm_0000000000000000000000000a";
const LULLABY: &str = "itm_0000000000000000000000000b";
/// An item the speaker cannot play.
const FAR: &str = "itm_0000000000000000000000000c";
/// The keys of the deck of 1 × 5.
const PARTY_KEY: usize = 0;
const QUIET_KEY: usize = 1;
const FAR_KEY: usize = 2;
const OOPS_KEY: usize = 3;
const MINUTE: u64 = 60_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn item(id: &str, title: &str, scheme: Scheme) -> Item {
    Item {
        id: id.parse::<ItemId>().unwrap(),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: None,
        has_children: false,
    }
}

/// S-31's household: Mia, with a ceiling of 60; a party song; "quiet lullabies", which set the volume to 20 and play
/// the lullaby; an item the speaker cannot play, after the same volume; and a key of `playback.oops`.
fn document() -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home", "volume": { "max": 60 } } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "party": { "order": 1, "item": PARTY },
                    "quiet": {
                        "order": 2,
                        "item": LULLABY,
                        "gestures": {
                            "press": [
                                { "do": "volume.set", "with": { "percent": 20 } },
                                { "do": "tile.default" }
                            ]
                        }
                    },
                    "far": {
                        "order": 3,
                        "item": FAR,
                        "gestures": {
                            "press": [
                                { "do": "volume.set", "with": { "percent": 20 } },
                                { "do": "tile.default" }
                            ]
                        }
                    },
                    "oops": { "order": 4, "action": "playback.oops" }
                }
            }
        }
    })
}

fn config(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn problems(document: Json) -> Vec<(String, String)> {
    match validate(&serde_json::from_value(document).unwrap()) {
        Ok(_) => Vec::new(),
        Err(problems) => (problems.into_iter())
            .map(|Problem { path, message }| (path, message))
            .collect(),
    }
}

fn setup(config: &Config) -> Setup {
    Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            item(PARTY, "Party", Scheme::Http),
            item(LULLABY, "Lullaby", Scheme::Http),
            item(FAR, "Far away", Scheme::Https),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
    }
}

/// The node with the speaker at 45.
fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: speaker(),
        percent: 45,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 5).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    core
}

fn speaker() -> ConfigKey {
    key("speaker")
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyDown { surface: DECK, key });
    core.step(Input::KeyUp { surface: DECK, key })
}

/// What a step asked the output for, in order: a volume, a play from a position, or a stop.
#[derive(Debug, PartialEq)]
enum Asked {
    Volume(u8),
    Play(ItemId, u64),
    Stop,
}

fn asked(outputs: &[Output]) -> Vec<Asked> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(Asked::Volume(*percent)),
            Output::Effect(Effect::Play { item, start_ms, .. }) => {
                Some(Asked::Play(*item, *start_ms))
            }
            Output::Effect(Effect::Stop { .. }) => Some(Asked::Stop),
            _ => None,
        })
        .collect()
}

fn play_of(outputs: &[Output]) -> PlayId {
    (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("something plays")
}

/// The speaker plays `play` and is at `at` of an item of ten minutes.
fn plays(core: &mut Core, play: PlayId, at: u64) {
    core.step(Input::TransportChanged {
        output: speaker(),
        play,
        state: Transport::Playing,
    });
    core.step(Input::PositionChanged {
        output: speaker(),
        play,
        elapsed_ms: at,
        duration_ms: Some(10 * MINUTE),
    });
}

/// The speaker answers a volume call.
fn volume(core: &mut Core, percent: u8) {
    core.step(Input::VolumeChanged {
        output: speaker(),
        percent,
    });
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

/// S-31's oops criterion: the party song plays at 45, "quiet lullabies" is pressed by mistake, and oops brings back the
/// song where it was and the volume 45. The lullaby begun by mistake leaves no progress.
#[test]
fn oops_after_an_accidental_press_returns_the_track_its_position_and_its_volume() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);

    let outputs = press(&mut core, QUIET_KEY);
    assert_eq!(
        asked(&outputs),
        [Asked::Volume(20), Asked::Play(id(LULLABY), 0)]
    );
    let lullaby = play_of(&outputs);
    volume(&mut core, 20);
    plays(&mut core, lullaby, 40_000);
    // A pause keeps where the lullaby is.
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Paused,
    });
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Playing,
    });
    assert!(core.progress(&key("mia"), id(LULLABY)).is_some());

    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(
        asked(&outputs),
        [Asked::Volume(45), Asked::Play(id(PARTY), 2 * MINUTE)]
    );
    assert!(outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
    assert_eq!(
        core.progress(&key("mia"), id(LULLABY)),
        None,
        "the lullaby begun by mistake is not begun"
    );
    // The lullaby's end, which the speaker reports later, is no progress either.
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Stopped,
    });
    assert_eq!(core.progress(&key("mia"), id(LULLABY)), None);

    // An oops keeps nothing: a second one has nothing to undo, and marks its key.
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
    assert_eq!(
        tiles(&outputs).expect("the key is marked")[OOPS_KEY].live,
        Live::Refused
    );
}

/// What played nothing before plays nothing after: the output stops, and the volume goes back.
#[test]
fn oops_after_a_press_in_silence_stops_the_output() {
    let config = config(document());
    let mut core = start(&config);
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Stop]
    );
}

/// A paused item is not played again: the output stops.
#[test]
fn oops_after_a_press_on_a_paused_item_stops_the_output() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    core.step(Input::TransportChanged {
        output: speaker(),
        play: party,
        state: Transport::Paused,
    });
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    volume(&mut core, 20);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Stop]
    );
}

/// The state is kept for the household's time, 5 minutes unless it says.
#[test]
fn oops_is_refused_once_the_households_time_has_passed() {
    let config = config(document());
    let mut core = start(&config);
    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 300_000 });
    assert!(press(&mut core, OOPS_KEY).contains(&Output::Event(Event::Undone { surface: DECK })));

    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 300_001 });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK }))
    );

    let mut written = document();
    written["household"] = json!({ "oops-within": "30s" });
    let mut core = start(&self::config(written));
    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 30_001 });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK }))
    );
}

/// A press that was refused changed nothing, and leaves what an earlier press changed to be undone.
#[test]
fn a_refused_press_keeps_the_state_before_the_last_press_that_was_not() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    let refused = press(&mut core, FAR_KEY);
    assert!(
        refused
            .iter()
            .any(|output| matches!(output, Output::Event(Event::StepsRefused { .. })))
    );
    // Undoing the party song's press: nothing played before it.
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Stop],
        "the volume was 45 before, and is"
    );
}

#[test]
fn the_time_of_oops_and_its_place_in_a_list_are_checked() {
    for (written, found) in [
        ("90s", None),
        ("30m", None),
        ("10s", Some("10s")),
        ("1h", Some("1h")),
        ("soon", Some("soon")),
    ] {
        let mut document = document();
        document["household"] = json!({ "oops-within": written });
        let expected: Vec<(String, String)> = found
            .map(|found| {
                (
                    "household.oops-within".to_owned(),
                    format!("a time from 30s to 30m, written as '90s' or '5m'; found '{found}'"),
                )
            })
            .into_iter()
            .collect();
        assert_eq!(problems(document), expected, "{written}");
    }
    let mut document = document();
    document["screens"]["home"]["placements"]["quiet"]["gestures"]["press"] = json!([
        { "do": "playback.oops" },
        { "do": "tile.default" }
    ]);
    document["screens"]["home"]["placements"]["oops"]["gestures"] = json!({
        "press": [{ "do": "tile.default" }, { "do": "volume.set", "with": { "percent": 10 } }]
    });
    let message = "a step that switches the profile or undoes a press is the last of its list: every step of a press \
                   acts for one profile, and an oops undoes the steps before it";
    assert_eq!(
        problems(document),
        [
            (
                "screens.home.placements.oops.gestures.press[0].do".to_owned(),
                message.to_owned()
            ),
            (
                "screens.home.placements.quiet.gestures.press[0].do".to_owned(),
                message.to_owned()
            ),
        ]
    );
}

/// The volume goes back within the ceiling of now: a speaker turned up past it on its own comes back to the ceiling.
#[test]
fn oops_returns_the_volume_within_the_ceiling() {
    let config = config(document());
    let mut core = start(&config);
    volume(&mut core, 80);
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    volume(&mut core, 20);
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), [Asked::Volume(60), Asked::Stop]);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::VolumeCapped { .. })))
    );
}
