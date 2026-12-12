//! Modes (F-PRF-13, D157, D158; S-04, S-23): a mode is an overlay on a station, started by a rule's `mode.start` or the
//! API, with the screens it shows, behaviour values above all others and rules of its own. It ends at its end, when it
//! is stopped or when another mode starts, and keeps the active profile, its counters and its progress as they were.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::rule_log;
use jukelet_core::rules::ModeEnd;
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, ModeEnding, Output, PlayId, RESTORED, Refusal, Setup, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{BadgeKind, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000b";
const STORY: &str = "itm_0000000000000000000000001a";
const LULLABY: &str = "itm_0000000000000000000000003a";
/// The keys of the home screen.
const SONG_KEY: usize = 0;
const STORY_KEY: usize = 1;
/// The keys of the lullabies' screen under the evening, which leaves out the key to the music: the keys after it close
/// up, as for a screen a profile does not see.
const LULLABY_KEY: usize = 0;
const LULLABY_STORY_KEY: usize = 1;
const UP_KEY: usize = 2;

/// Thursday at noon in the household, whose zone is an hour ahead of UTC.
const NOON: u64 = 1_796_295_600_000;
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;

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

fn item(item: &str, title: &str, item_type: ItemType) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(item_type),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// Mia, the default profile, and Dad; a home screen with a song, a story and keys to the music and to the lullabies,
/// and the lullabies' screen, with a lullaby, the story, a key to the music and a volume key. The mode "evening" shows
/// the lullabies alone; "night" changes no screen.
fn document(rules: Json, modes: Json) -> Json {
    let mut modes_written = json!({
        "evening": { "name": "Evening", "screens": ["lullabies"] },
        "night": { "name": "Night" }
    });
    merge(&mut modes_written, modes);
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "mia",
            "selectable-profiles": ["mia", "dad"]
        } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": {
            "home": { "name": "Home", "placements": {
                "song": { "order": 1, "item": SONG },
                "story": { "order": 2, "item": STORY },
                "music": { "order": 3, "screen": "music", "label": "Music" },
                "lullabies": { "order": 4, "screen": "lullabies", "label": "Lullabies" }
            } },
            "music": { "name": "Music", "placements": { "song": { "order": 1, "item": SONG } } },
            "lullabies": { "name": "Lullabies", "placements": {
                "lullaby": { "order": 1, "item": LULLABY },
                "story": { "order": 2, "item": STORY },
                "music": { "order": 3, "screen": "music", "label": "Music" },
                "up": { "order": 4, "action": "volume.step", "with": { "by": 10 }, "label": "Louder" }
            } }
        },
        "modes": modes_written,
        "rules": rules
    })
}

fn merge(into: &mut Json, from: Json) {
    match (into, from) {
        (Json::Object(into), Json::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Json::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

fn config(rules: Json, modes: Json) -> Config {
    validate(&serde_json::from_value(document(rules, modes)).unwrap())
        .expect("the document is valid")
}

fn problems(rules: Json, modes: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document(rules, modes)) {
        Err(error) => vec![(String::new(), error.to_string())],
        Ok(document) => match validate(&document) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|Problem { path, message }| (path, message))
                .collect(),
        },
    }
}

fn setup(config: &Config) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            config.stations[0].key.clone(),
            config.stations[0].profiles.clone(),
            output(),
        )],
        screens: config.screens.clone(),
        items: vec![
            item(SONG, "Song", ItemType::Track),
            item(STORY, "Story", ItemType::Episode),
            item(LULLABY, "Lullaby", ItemType::Track),
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        rules: config.rules.clone(),
        modes: config.modes.clone(),
        ..Default::default()
    }
}

fn output() -> ConfigKey {
    key("speaker/one")
}

/// The node with the store's records `kept` of `collection`, the speaker at 45 and the deck attached, before any
/// reading of the clock.
fn unclocked_with(config: &Config, collection: &str, kept: Vec<Record>) -> Core {
    let mut core = Core::new(setup(config));
    for restored in RESTORED {
        let records = match *restored == collection {
            true => kept.clone(),
            false => Vec::new(),
        };
        core.step(Input::Restored {
            collection: (*restored).into(),
            records,
        });
    }
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 45,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

fn unclocked(config: &Config) -> Core {
    unclocked_with(config, "", Vec::new())
}

/// The node at noon, with a trusted time.
fn start(config: &Config) -> Core {
    let mut core = unclocked(config);
    clock(&mut core, NOON);
    core
}

/// A trusted reading of the clock at `unix_ms`, with running time that moved as much since noon.
fn clock(core: &mut Core, unix_ms: u64) -> Vec<Output> {
    clock_offset(core, unix_ms, 3600)
}

/// As [`clock`], with the household `offset_s` seconds ahead of UTC.
fn clock_offset(core: &mut Core, unix_ms: u64, offset_s: i32) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms.saturating_sub(NOON) + 1_000,
            unix_ms,
            synchronised: true,
            offset_s,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

fn start_mode(core: &mut Core, mode: &str, end: ModeEnd) -> Vec<Output> {
    core.step(Input::StartMode {
        station: key("hall"),
        mode: key(mode),
        end,
    })
}

fn stop_mode(core: &mut Core) -> Vec<Output> {
    core.step(Input::StopMode {
        station: key("hall"),
    })
}

/// The screen the deck was last sent in these outputs, with the labels of its tiles.
fn sent(outputs: &[Output]) -> Option<(ScreenId, Vec<String>)> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => {
            Some((screen.clone(), labels(tiles)))
        }
        _ => None,
    })
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn labels(tiles: &[Tile]) -> Vec<String> {
    (tiles.iter())
        .map(|tile| tile.label.clone())
        .filter(|label| !label.is_empty())
        .collect()
}

fn library(screen: &str) -> ScreenId {
    ScreenId::Library(key(screen))
}

fn played(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

fn transport(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// Presses the key and the speaker reports that it plays what the key asked for.
fn play(core: &mut Core, key: usize) -> PlayId {
    let (play, _) = played(&press(core, key)).expect("the key plays");
    transport(core, play, Transport::Playing);
    play
}

fn volumes(outputs: &[Output]) -> Vec<u8> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(*percent),
            _ => None,
        })
        .collect()
}

fn stopped(outputs: &[Output]) -> bool {
    outputs.contains(&Output::Effect(Effect::Stop { output: output() }))
}

fn fired(outputs: &[Output]) -> Vec<String> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::RuleFired { rule, .. }) => Some(rule.to_string()),
            _ => None,
        })
        .collect()
}

fn refused(outputs: &[Output]) -> Option<&ConfigKey> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused {
            reason: Refusal::Restricted { rule, .. },
            ..
        }) => Some(rule),
        _ => None,
    })
}

fn writes(outputs: &[Output], collection: &str) -> Vec<Write> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter(|write| match write {
            Write::Put { collection: to, .. } | Write::Delete { collection: to, .. } => {
                to == collection
            }
            _ => false,
        })
        .collect()
}

fn logged(outputs: &[Output]) -> Vec<rule_log::Entry> {
    (outputs.iter())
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
        .collect()
}

fn records(writes: Vec<Write>) -> Vec<Record> {
    (writes.into_iter())
        .filter_map(|write| match write {
            Write::Put { key, value, .. } => Some(Record { key, value }),
            _ => None,
        })
        .collect()
}

fn ended(outputs: &[Output]) -> Option<(ConfigKey, ModeEnding)> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::ModeEnded { mode, why, .. }) => Some((mode.clone(), *why)),
        _ => None,
    })
}

/// A rule of the time of day that starts the evening on the station, at 20:00 until 07:00.
fn evening_at_eight() -> Json {
    json!({
        "evening": {
            "scope": { "station": "hall" },
            "when": { "time": "20:00" },
            "then": [
                { "do": "volume.set", "with": { "percent": 20 } },
                { "do": "mode.start", "with": { "mode": "evening", "until": "07:00" } }
            ]
        }
    })
}

#[test]
fn a_rule_starts_a_mode_that_shows_only_its_screens_until_its_end() {
    let config = config(evening_at_eight(), json!({}));
    let mut core = start(&config);
    let (screen, home) =
        sent(&clock(&mut core, at(19, 59))).unwrap_or((library("home"), Vec::new()));
    assert_eq!(screen, library("home"));
    assert!(home.is_empty() || home.contains(&"Lullabies".to_string()));

    let outputs = clock(&mut core, at(20, 0) + 1_000);
    assert_eq!(fired(&outputs), ["evening"]);
    assert!(volumes(&outputs).contains(&20));
    let until_ms = at(7, 0) + DAY;
    assert!(outputs.contains(&Output::Event(Event::ModeStarted {
        station: key("hall"),
        mode: key("evening"),
        from: None,
        until_ms: Some(until_ms),
    })));
    // Only the mode's screen is shown: its home is the lullabies, and the key to the music, which the mode does not
    // show, is dark.
    let (screen, labels) = sent(&outputs).expect("the deck goes to the mode's home");
    assert_eq!(screen, library("lullabies"));
    assert!(labels.contains(&"Lullaby".to_string()), "{labels:?}");
    assert!(!labels.contains(&"Music".to_string()), "{labels:?}");
    assert_eq!(
        core.mode(&key("hall"))
            .map(|(mode, until)| (mode.key.clone(), until)),
        Some((key("evening"), Some(until_ms)))
    );
    // The active profile is still Mia.
    assert_eq!(
        core.active_profile(&key("hall"))
            .map(|profile| profile.key.clone()),
        Some(key("mia"))
    );

    // The mode ends at 07:00, and the deck goes home to Mia's screens.
    assert_eq!(ended(&clock(&mut core, until_ms - 1_000)), None);
    let outputs = clock(&mut core, until_ms + 1_000);
    assert_eq!(ended(&outputs), Some((key("evening"), ModeEnding::RanOut)));
    let (screen, labels) = sent(&outputs).expect("the deck goes home");
    assert_eq!(screen, library("home"));
    assert!(labels.contains(&"Music".to_string()), "{labels:?}");
    assert_eq!(core.mode(&key("hall")), None);
}

/// S-23 in the core: Mia heard her story for today; under the evening the story stays closed with 🌙 on the mode's
/// screen, the lullaby plays, and the counts before and after the mode are the same.
#[test]
fn a_mode_does_not_reset_a_limit_or_change_the_profile() {
    let limit = json!({
        "story-limit": {
            "scope": { "profile": "mia" },
            "counter": { "name": "stories-today", "window": "day", "counts": { "items": [STORY] } },
            "if": { "counter": "stories-today", "at-least": 1 },
            "then": [ { "restrict": { "play": "deny", "items": [STORY] }, "feedback": { "badge": "limit" } } ]
        }
    });
    let config = config(limit, json!({}));
    let mut core = start(&config);
    let story = play(&mut core, STORY_KEY);
    transport(&mut core, story, Transport::Stopped);
    let before = core.counts(&key("mia"));
    assert_eq!(
        before.iter().map(|count| count.count).collect::<Vec<_>>(),
        [1]
    );

    let outputs = start_mode(&mut core, "evening", ModeEnd::Never);
    let shown = tiles(&outputs).expect("the deck shows the mode's screen");
    let badge = shown[LULLABY_STORY_KEY]
        .badges
        .iter()
        .map(|badge| badge.kind.clone())
        .collect::<Vec<_>>();
    assert!(
        badge.contains(&BadgeKind::Limit),
        "the story keeps its 🌙: {badge:?}"
    );
    assert_eq!(
        refused(&press(&mut core, LULLABY_STORY_KEY)),
        Some(&key("story-limit"))
    );
    let (_, lullaby) = played(&press(&mut core, LULLABY_KEY)).expect("the lullaby plays");
    assert_eq!(lullaby, id(LULLABY));
    assert_eq!(core.counts(&key("mia")), before);

    let outputs = stop_mode(&mut core);
    assert_eq!(ended(&outputs), Some((key("evening"), ModeEnding::Stopped)));
    assert_eq!(core.counts(&key("mia")), before);
    assert_eq!(
        core.active_profile(&key("hall"))
            .map(|profile| profile.key.clone()),
        Some(key("mia"))
    );
}

#[test]
fn a_modes_own_rules_bind_only_while_it_is_active() {
    let quiet = json!({ "evening": { "rules": {
        "evening-ceiling": { "scope": "household", "then": [ { "restrict": { "volume.max": 20 } } ] },
        "evening-sleep": {
            "scope": "household",
            "when": { "inactivity": "1m" },
            "then": [ { "do": "playback.stop" } ]
        }
    } } });
    // A rule of the household reads the mode as a condition.
    let household = json!({
        "night-song": {
            "scope": "household",
            "if": { "mode": "night" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        }
    });
    let config = config(household, quiet);
    let mut core = start(&config);
    // Without the mode, nothing stops what plays.
    let song = play(&mut core, SONG_KEY);
    let outputs = core.step(Input::TimePassed { millis: 120_000 });
    assert!(
        fired(&outputs).is_empty() && !stopped(&outputs),
        "{outputs:?}"
    );
    transport(&mut core, song, Transport::Stopped);

    // Under the evening, its ceiling holds and its timer of inactivity fires.
    let outputs = start_mode(&mut core, "evening", ModeEnd::Never);
    assert!(
        volumes(&outputs).iter().all(|percent| *percent <= 20),
        "{outputs:?}"
    );
    let outputs = press(&mut core, UP_KEY);
    assert!(
        volumes(&outputs).iter().all(|percent| *percent <= 20),
        "{outputs:?}"
    );
    let lullaby = play(&mut core, LULLABY_KEY);
    let outputs = core.step(Input::TimePassed { millis: 61_000 });
    assert_eq!(fired(&outputs), ["evening-sleep"]);
    assert!(stopped(&outputs));
    transport(&mut core, lullaby, Transport::Stopped);

    // Under the night, the household's rule on the mode denies the song; the evening's ceiling is gone.
    start_mode(&mut core, "night", ModeEnd::Never);
    assert_eq!(
        refused(&press(&mut core, SONG_KEY)),
        Some(&key("night-song"))
    );
    stop_mode(&mut core);
    assert_eq!(refused(&press(&mut core, SONG_KEY)), None);
}

#[test]
fn a_mode_started_by_the_api_ends_after_its_time_and_survives_a_restart() {
    let config = config(json!({}), json!({}));
    let mut core = start(&config);
    let outputs = start_mode(&mut core, "evening", ModeEnd::After(2 * 60 * MINUTE));
    let until_ms = NOON + 2 * 60 * MINUTE;
    assert!(outputs.contains(&Output::Event(Event::ModeStarted {
        station: key("hall"),
        mode: key("evening"),
        from: None,
        until_ms: Some(until_ms),
    })));
    let kept = records(writes(&outputs, "modes"));
    assert_eq!(kept.len(), 1);

    // After a restart the station shows the mode's screen again, and the mode ends once its time has passed, also when
    // the clock moved on further meanwhile.
    let mut core = unclocked_with(&config, "modes", kept);
    assert_eq!(
        core.mode(&key("hall")).map(|(mode, _)| mode.key.clone()),
        Some(key("evening"))
    );
    let (screen, _) = sent(
        &core
            .step(Input::SurfaceDetached { surface: DECK })
            .into_iter()
            .chain(core.step(Input::SurfaceAttached {
                surface: DECK,
                grid: Grid::new(1, 4).unwrap(),
                name: "deck".into(),
                station: key("hall"),
            }))
            .collect::<Vec<_>>(),
    )
    .expect("the deck is shown");
    assert_eq!(screen, library("lullabies"));
    let outputs = clock(&mut core, until_ms + 30 * MINUTE);
    assert_eq!(ended(&outputs), Some((key("evening"), ModeEnding::RanOut)));
    assert!(matches!(
        &writes(&outputs, "modes")[..],
        [Write::Delete { key: station, .. }] if station == "hall"
    ));
}

#[test]
fn a_mode_with_an_end_waits_for_the_clock_and_one_started_again_takes_the_new_end() {
    let config = config(json!({}), json!({}));
    let mut core = unclocked(&config);
    let outputs = start_mode(&mut core, "evening", ModeEnd::At(7 * 60));
    assert!(outputs.contains(&Output::Event(Event::ModeNotStarted {
        station: key("hall"),
        mode: key("evening"),
    })));
    assert_eq!(core.mode(&key("hall")), None);
    // One without an end needs no clock.
    let outputs = start_mode(&mut core, "evening", ModeEnd::Never);
    assert_eq!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(library("lullabies"))
    );

    // Started again, it only takes the new end: the deck stays where it is.
    clock(&mut core, NOON);
    let outputs = start_mode(&mut core, "evening", ModeEnd::After(60_000));
    assert!(outputs.contains(&Output::Event(Event::ModeStarted {
        station: key("hall"),
        mode: key("evening"),
        from: Some(key("evening")),
        until_ms: Some(NOON + 60_000),
    })));
    assert_eq!(sent(&outputs), None);
    // Another mode takes its place, and the one before ends.
    let outputs = start_mode(&mut core, "night", ModeEnd::Never);
    assert_eq!(
        ended(&outputs),
        Some((key("evening"), ModeEnding::Replaced))
    );
    assert!(outputs.contains(&Output::Event(Event::ModeStarted {
        station: key("hall"),
        mode: key("night"),
        from: Some(key("evening")),
        until_ms: None,
    })));
    assert_eq!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(library("home"))
    );
}

#[test]
fn mode_stop_with_a_mode_ends_only_that_one() {
    let rules = json!({
        "stop-night": {
            "scope": "household",
            "when": { "press": "lullabies/up" },
            "then": [ { "do": "mode.stop", "with": { "mode": "night" } } ]
        },
        "stop-any": {
            "scope": "household",
            "when": { "press": "home/music" },
            "then": [ { "do": "mode.stop" } ]
        }
    });
    let config = config(rules, json!({}));
    let mut core = start(&config);
    start_mode(&mut core, "evening", ModeEnd::Never);
    let outputs = press(&mut core, UP_KEY);
    assert_eq!(fired(&outputs), ["stop-night"]);
    assert_eq!(ended(&outputs), None);
    let outcome = (logged(&outputs).into_iter()).find_map(|entry| match entry.what {
        rule_log::What::Acted { outcome, .. } => Some(outcome),
        _ => None,
    });
    assert!(
        matches!(
            outcome,
            Some(rule_log::Outcome::Refused {
                reason: rule_log::Reason::NotRunning,
                ..
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(
        core.mode(&key("hall")).map(|(mode, _)| mode.key.clone()),
        Some(key("evening"))
    );
    stop_mode(&mut core);
    // Without the mode, "music" of the home screen stops any mode; with none active it changes nothing.
    start_mode(&mut core, "night", ModeEnd::Never);
    let outputs = press(&mut core, 2);
    assert_eq!(ended(&outputs), Some((key("night"), ModeEnding::Stopped)));
}

/// What became of an overrun when the mode whose rule started it ends: the overrun is forgotten, so what plays goes on
/// (D158).
#[test]
fn the_end_of_a_mode_ends_the_overrun_of_its_limit() {
    let modes = json!({ "night": { "rules": { "night-song": {
        "scope": "household",
        "then": [ { "restrict": { "play": "deny", "items": [SONG], "overrun": "2m", "fade": "6s" } } ]
    } } } });
    let config = config(json!({}), modes);
    let mut core = start(&config);
    play(&mut core, SONG_KEY);
    let outputs = start_mode(&mut core, "night", ModeEnd::Never);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::OverrunStarted { .. }))),
        "the song overruns: {outputs:?}"
    );
    let outputs = stop_mode(&mut core);
    assert!(
        writes(&outputs, "overruns")
            .iter()
            .any(|write| matches!(write, Write::Delete { .. }))
    );
    let outputs = clock(&mut core, NOON + 3 * MINUTE);
    assert!(!stopped(&outputs), "{outputs:?}");
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::OverrunOver { .. })))
    );
}

/// What a configuration changes: a mode it no longer has ends where it was active.
#[test]
fn a_mode_the_configuration_no_longer_has_ends() {
    let config = config(json!({}), json!({}));
    let mut core = start(&config);
    start_mode(&mut core, "evening", ModeEnd::Never);
    let mut written = document(json!({}), json!({}));
    written["modes"].as_object_mut().unwrap().remove("evening");
    let without = validate(&serde_json::from_value(written).unwrap()).unwrap();
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(&without)),
    });
    assert_eq!(ended(&outputs), Some((key("evening"), ModeEnding::Removed)));
    assert_eq!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(library("home"))
    );
}

#[test]
fn what_is_wrong_with_a_mode_is_said_where_it_is() {
    let start = |with: Json| {
        json!({ "starts": { "scope": "household", "when": { "time": "20:00" }, "then": [
        { "do": "mode.start", "with": with }
    ] } })
    };
    let cases = [
        (
            json!({}),
            json!({ "evening": { "screens": ["nowhere"] } }),
            (
                "modes.evening.screens.0",
                "there is no screen 'nowhere' in screens",
            ),
        ),
        (
            json!({}),
            json!({ "evening": { "screens": ["lullabies", "lullabies"] } }),
            (
                "modes.evening.screens.1",
                "the mode names the screen 'lullabies' twice",
            ),
        ),
        (
            start(json!({ "mode": "dusk" })),
            json!({}),
            (
                "rules.starts.then.0.with.mode",
                "there is no mode 'dusk' in modes",
            ),
        ),
        (
            start(json!({ "mode": "evening", "until": "7" })),
            json!({}),
            (
                "rules.starts.then.0.with.until",
                "a time of day is written as `HH:MM`; found '7'",
            ),
        ),
        (
            start(json!({ "mode": "evening", "for": "0m" })),
            json!({}),
            (
                "rules.starts.then.0.with.for",
                "a time is written as `90s`, `20m` or `2h`, and is not 0; found '0m'",
            ),
        ),
        (
            start(json!({ "mode": "evening", "until": "07:00", "for": "2h" })),
            json!({}),
            (
                "rules.starts.then.0.with",
                "a mode ends `until` a time of day or after a time (`for`), not both",
            ),
        ),
        (
            json!({ "on": { "scope": "household", "if": { "mode": "dusk" }, "then": [ { "restrict": { "volume.max": 20 } } ] } }),
            json!({}),
            ("rules.on.if.mode", "there is no mode 'dusk' in modes"),
        ),
        (
            json!({ "on": { "scope": "household", "if": { "mode": "evening", "at-least": 3 }, "then": [ { "restrict": { "volume.max": 20 } } ] } }),
            json!({}),
            (
                "rules.on.if.at-least",
                "at-least says how much of a counter; this condition names no counter",
            ),
        ),
        (
            json!({ "twice": { "scope": "household", "then": [ { "restrict": { "volume.max": 20 } } ] } }),
            json!({ "evening": { "rules": { "twice": { "scope": "household", "then": [ { "restrict": { "volume.max": 20 } } ] } } } }),
            (
                "modes.evening.rules.twice",
                "another rule has the key 'twice'; a rule's key is unique among the household's and the modes'",
            ),
        ),
        (
            json!({}),
            json!({ "evening": { "rules": { "counting": {
                "scope": "household",
                "counter": { "name": "evening-songs", "window": "day", "counts": { "items": [SONG] } },
                "then": [ { "restrict": { "volume.max": 20 } } ]
            } } } }),
            (
                "modes.evening.rules.counting.counter",
                "a mode's rule keeps no counter: it reads the household's, which a mode does not reset",
            ),
        ),
    ];
    for (rules, modes, (path, message)) in cases {
        let found = problems(rules.clone(), modes.clone());
        assert!(
            found.contains(&(path.into(), message.into())),
            "{rules} {modes}: {found:?}"
        );
    }
}

/// A press does not start or stop a mode (D158): a scene that does is refused where a key runs it.
#[test]
fn a_press_does_not_start_a_mode() {
    let mut written = document(json!({}), json!({}));
    written["scenes"] =
        json!({ "dusk": { "steps": [ { "do": "mode.start", "with": { "mode": "evening" } } ] } });
    written["screens"]["home"]["placements"]["dusk"] = json!({ "order": 5, "gestures": { "press": {
        "action": "scene.run", "with": { "scene": "dusk" }
    } } });
    let found = match validate(&serde_json::from_value(written).unwrap()) {
        Ok(_) => Vec::new(),
        Err(problems) => problems,
    };
    assert!(
        found
            .iter()
            .any(|problem| problem.path.ends_with("with.scene")
                && problem.message.contains("a press does not do `mode.start`")),
        "{found:?}"
    );
}

/// An end at a time of day is the household's: when the clocks change overnight, the mode still ends at 07:00 as the
/// household reads it then.
#[test]
fn an_end_at_a_time_of_day_follows_a_change_of_the_clocks() {
    let config = config(json!({}), json!({}));
    for (offset_s, ends_at) in [
        (7200, at(7, 0) + DAY - 60 * MINUTE),
        (0, at(7, 0) + DAY + 60 * MINUTE),
    ] {
        let mut core = start(&config);
        clock(&mut core, at(20, 0));
        start_mode(&mut core, "evening", ModeEnd::At(7 * 60));
        assert_eq!(
            ended(&clock_offset(&mut core, ends_at - 1_000, offset_s)),
            None
        );
        assert_eq!(
            core.mode(&key("hall")).and_then(|(_, until_ms)| until_ms),
            Some(ends_at),
            "the end the API reports moves with the clocks"
        );
        let outputs = clock_offset(&mut core, ends_at + 1_000, offset_s);
        assert_eq!(
            ended(&outputs),
            Some((key("evening"), ModeEnding::RanOut)),
            "offset {offset_s}"
        );
    }
}

#[test]
fn a_mode_may_last_longer_than_a_month() {
    let hours = 1200;
    assert_eq!(
        jukelet_core::config::mode_end(None, Some(&format!("{hours}h"))),
        Ok(ModeEnd::After(hours * 60 * MINUTE))
    );
}

/// The inactivity of a mode's rule counts from when the mode started, if no press came after: what played unpressed
/// before does not stop at once when the evening begins (D158).
#[test]
fn a_modes_inactivity_counts_from_its_start() {
    let sleep = json!({ "evening": { "rules": { "evening-sleep": {
        "scope": "household",
        "when": { "inactivity": "1m" },
        "then": [ { "do": "playback.stop" } ]
    } } } });
    let config = config(json!({}), sleep);
    let mut core = start(&config);
    play(&mut core, SONG_KEY);
    core.step(Input::TimePassed {
        millis: 30 * 60_000,
    });
    let outputs = start_mode(&mut core, "evening", ModeEnd::Never);
    assert!(
        fired(&outputs).is_empty() && !stopped(&outputs),
        "{outputs:?}"
    );
    let outputs = core.step(Input::TimePassed { millis: 59_000 });
    assert!(fired(&outputs).is_empty(), "{outputs:?}");
    let outputs = core.step(Input::TimePassed { millis: 2_000 });
    assert_eq!(fired(&outputs), ["evening-sleep"]);
    assert!(stopped(&outputs));
}

/// A call of the API during the fade of a mode's sleep timer ends the fade, and the mode's rule counts again from the
/// call, not from the start of the mode: what plays fades out and stops again after its time.
#[test]
fn a_call_during_the_fade_of_a_modes_sleep_timer_lets_it_count_again() {
    let sleep = json!({ "evening": { "rules": { "evening-sleep": {
        "scope": "household",
        "when": { "inactivity": "1m" },
        "then": [ { "do": "playback.stop", "with": { "fade": "10s" } } ]
    } } } });
    let config = config(json!({}), sleep);
    let mut core = start(&config);
    start_mode(&mut core, "evening", ModeEnd::Never);
    play(&mut core, LULLABY_KEY);
    let outputs = core.step(Input::TimePassed { millis: 60_000 });
    assert_eq!(fired(&outputs), ["evening-sleep"]);
    assert!(outputs.contains(&Output::Event(Event::FadeStarted {
        output: output(),
        fade_ms: 10_000,
    })));
    let outputs = core.step(Input::SetVolume {
        output: output(),
        percent: 30,
    });
    assert!(
        outputs.contains(&Output::Event(Event::FadeCancelled { output: output() })),
        "{outputs:?}"
    );
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 30,
    });
    let outputs = core.step(Input::TimePassed { millis: 59_000 });
    assert!(fired(&outputs).is_empty(), "{outputs:?}");
    let outputs = core.step(Input::TimePassed { millis: 1_000 });
    assert_eq!(fired(&outputs), ["evening-sleep"]);
}

/// A mode without screens of its own leaves every surface where it is, when it starts and when it ends (D157).
#[test]
fn a_mode_without_screens_leaves_the_surfaces_where_they_are() {
    let config = config(json!({}), json!({}));
    let mut core = start(&config);
    let (screen, _) = sent(&press(&mut core, 2)).expect("the key opens the music");
    assert_eq!(screen, library("music"));
    let outputs = start_mode(&mut core, "night", ModeEnd::Never);
    assert_ne!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(library("home"))
    );
    let outputs = stop_mode(&mut core);
    assert_eq!(ended(&outputs), Some((key("night"), ModeEnding::Stopped)));
    assert_ne!(
        sent(&outputs).map(|(screen, _)| screen),
        Some(library("home"))
    );
    // The surface is still on the music: its first key plays the song.
    let (_, song) = played(&press(&mut core, 0)).expect("the key plays");
    assert_eq!(song, id(SONG));
}
