//! Limits of time and the fade (row B4b of the plan for 0.3, D132 to D134): a counter of time counts the minutes its
//! items are heard; a `play: deny` with an overrun lets what plays go on for it, then fades it out and stops it; a fade
//! lowers the volume in steps, stops and sets the volume back, and a press ends it; `playback.stop` with
//! `from: last-press` starts its timer again at every press. A call of the API does not put off a sleep timer; one
//! during its fade ends it, and the sleep timer counts again from the call.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::storage::Record;
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Gesture, Input, Output, PlayId, RESTORED, Refusal, Setup, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const WOLF: &str = "itm_0000000000000000000000001a";
const BEAR: &str = "itm_0000000000000000000000001b";
const SONG: &str = "itm_0000000000000000000000000b";
const FOLDER: &str = "itm_0000000000000000000000002a";
const WOLF_KEY: usize = 0;
const BEAR_KEY: usize = 1;
const SONG_KEY: usize = 2;
const TOGGLE_KEY: usize = 4;

/// 2026-12-03 in Warsaw (UTC+1), 12:00.
const NOON: u64 = 1_796_295_600_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn mia() -> ConfigKey {
    key("mia")
}

fn minutes() -> Slug {
    "story-minutes".parse().unwrap()
}

fn item(item: &str, title: &str) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(ItemType::Track),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A minute of stories a day for Mia; what plays at the limit goes on for two minutes, then fades out over 6 s.
fn limit() -> Json {
    json!({
        "story-time": {
            "scope": { "profile": "mia" },
            "counter": {
                "name": "story-minutes",
                "window": "day",
                "counts-time": true,
                "counts": { "items": [WOLF, BEAR] }
            },
            "if": { "counter": "story-minutes", "at-least-minutes": 1 },
            "then": [ {
                "restrict": { "play": "deny", "items": [WOLF, BEAR], "overrun": "2m", "fade": "6s" },
                "feedback": { "badge": "limit" }
            } ]
        }
    })
}

fn document(rules: Json) -> Json {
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
            "home": {
                "name": "Home",
                "placements": {
                    "wolf": { "order": 1, "item": WOLF },
                    "bear": { "order": 2, "item": BEAR },
                    "song": { "order": 3, "item": SONG },
                    "oops": { "order": 4, "action": "playback.oops" },
                    "toggle": { "order": 5, "action": "playback.play-pause" },
                    "folder": { "order": 6, "item": FOLDER }
                }
            }
        },
        "rules": rules
    })
}

fn config(rules: Json) -> Config {
    validate(&serde_json::from_value(document(rules)).unwrap()).expect("the document is valid")
}

fn problems(rules: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document(rules)) {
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
            item(WOLF, "Wolf"),
            item(BEAR, "Bear"),
            item(SONG, "Song"),
            Item {
                forms: Vec::new(),
                item_type: Some(ItemType::Folder),
                has_children: true,
                ..item(FOLDER, "Folder")
            },
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        rules: config.rules.clone(),
        scenes: config.scenes.clone(),
        ..Default::default()
    }
}

fn output() -> ConfigKey {
    key("speaker/one")
}

/// A node at noon, restored with `kept` as the store's counts.
fn start_with(config: &Config, kept: Vec<Record>) -> Core {
    let mut core = Core::new(setup(config));
    for collection in RESTORED {
        let records = match *collection == jukelet_core::counter::COLLECTION {
            true => kept.clone(),
            false => Vec::new(),
        };
        core.step(Input::Restored {
            collection: (*collection).into(),
            records,
        });
    }
    clock(&mut core, NOON, true);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 40,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 6).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

fn start(config: &Config) -> Core {
    start_with(config, Vec::new())
}

/// A reading of the clock, with as much running time gone by since noon as the clock says.
fn clock(core: &mut Core, unix_ms: u64, synchronised: bool) -> Vec<Output> {
    read(core, unix_ms - NOON + 1_000, unix_ms, synchronised)
}

fn read(core: &mut Core, running_ms: u64, unix_ms: u64, synchronised: bool) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms,
            unix_ms,
            synchronised,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

fn played(outputs: &[Output]) -> Option<PlayId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, .. }) => Some(*play),
        _ => None,
    })
}

fn reported(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// Presses a key and lets the output make its item audible.
fn playing(core: &mut Core, key: usize) -> PlayId {
    let play = played(&press(core, key)).expect("the item plays");
    reported(core, play, Transport::Playing);
    play
}

fn pass(core: &mut Core, millis: u32) -> Vec<Output> {
    core.step(Input::TimePassed { millis })
}

fn counted(outputs: &[Output]) -> Vec<u32> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::Counted { count, .. }) => Some(*count),
            _ => None,
        })
        .collect()
}

fn refused(outputs: &[Output]) -> bool {
    outputs.iter().any(|output| {
        matches!(
            output,
            Output::Event(Event::PlayRefused {
                reason: Refusal::Restricted { .. },
                ..
            })
        )
    })
}

fn asked(outputs: &[Output]) -> Vec<u8> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(*percent),
            _ => None,
        })
        .collect()
}

fn stopped(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Stop { .. })))
}

fn event(outputs: &[Output], wanted: impl Fn(&Event) -> bool) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Event(event) if wanted(event)))
}

fn fade_started(outputs: &[Output]) -> bool {
    event(outputs, |event| matches!(event, Event::FadeStarted { .. }))
}

/// Answers the volume the core asked for, as an output does.
fn answer(core: &mut Core, outputs: &[Output]) {
    if let Some(percent) = asked(outputs).last() {
        core.step(Input::VolumeChanged {
            output: output(),
            percent: *percent,
        });
    }
}

/// Lets `millis` go by in steps of a second, answering what the core asks of the volume; all that it said.
fn go_by(core: &mut Core, millis: u32) -> Vec<Output> {
    let mut all = Vec::new();
    for _ in 0..millis / 1_000 {
        let outputs = pass(core, 1_000);
        answer(core, &outputs);
        all.extend(outputs);
    }
    all
}

/// A counter of time counts the minutes heard, without the time paused; at the limit the stories are refused, what
/// plays goes on for the overrun, then fades out in steps, stops and gets its volume back (D132, D133).
#[test]
fn a_time_limit_overruns_then_fades_out_and_stops() {
    let config = config(limit());
    let mut core = start(&config);
    let play = playing(&mut core, WOLF_KEY);
    assert_eq!(counted(&pass(&mut core, 30_000)), Vec::<u32>::new());
    // Time paused is not heard.
    reported(&mut core, play, Transport::Paused);
    assert_eq!(counted(&pass(&mut core, 60_000)), Vec::<u32>::new());
    reported(&mut core, play, Transport::Playing);
    let outputs = pass(&mut core, 30_000);
    assert_eq!(counted(&outputs), [1], "a minute heard");
    let counts = core.counts(&mia());
    assert!(counts[0].minutes && counts[0].count == 1 && counts[0].at_least == [1]);
    assert!(
        event(
            &outputs,
            |event| matches!(event, Event::OverrunStarted { deadline_ms, .. }
            if *deadline_ms == NOON + 120_000)
        ),
        "what plays goes on for the overrun: {outputs:?}"
    );
    assert!(refused(&press(&mut core, BEAR_KEY)), "the limit is reached");
    // The overrun runs in the time service's time.
    assert!(!stopped(&clock(&mut core, NOON + 119_000, true)));
    let outputs = clock(&mut core, NOON + 120_000, true);
    assert!(event(&outputs, |event| matches!(
        event,
        Event::OverrunOver { .. }
    )));
    assert!(fade_started(&outputs) && !stopped(&outputs));
    // Every 2 s a step down, from 40 towards 0 over 6 s; then the output stops.
    let outputs = go_by(&mut core, 6_000);
    assert_eq!(asked(&outputs), [26, 13], "{outputs:?}");
    assert!(stopped(&outputs));
    // While the output has not stopped yet, nothing begins again and nothing is said twice.
    let outputs = clock(&mut core, NOON + 130_000, true);
    assert!(
        !fade_started(&outputs) && asked(&outputs).is_empty(),
        "{outputs:?}"
    );
    assert!(!event(&outputs, |event| matches!(
        event,
        Event::OverrunOver { .. }
    )));
    // Once it has stopped, it gets its 40 back.
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert_eq!(asked(&outputs), [40], "{outputs:?}");
    assert!(!event(&outputs, |event| matches!(
        event,
        Event::FadeCancelled { .. }
    )));
}

/// An overrun of 0 fades out at once, and what the limit denies fades out again whenever it plays after the overrun:
/// a press, or a pause and a resume, does not give it more time.
#[test]
fn what_the_limit_denies_fades_out_whenever_it_plays_after_the_overrun() {
    let mut rules = limit();
    rules["story-time"]["then"][0]["restrict"]["overrun"] = json!("0s");
    let config = config(rules);
    let mut core = start(&config);
    let play = playing(&mut core, WOLF_KEY);
    let outputs = pass(&mut core, 60_000);
    assert!(fade_started(&outputs), "{outputs:?}");
    // A press does not end the fade of a limit: a refused one, again and again.
    go_by(&mut core, 2_000);
    for _ in 0..2 {
        let outputs = press(&mut core, BEAR_KEY);
        assert!(!event(&outputs, |event| matches!(
            event,
            Event::FadeCancelled { .. }
        )));
        assert!(asked(&outputs).is_empty(), "{outputs:?}");
    }
    // Paused, it does not fade; resumed, it fades again.
    press(&mut core, TOGGLE_KEY);
    let outputs = reported(&mut core, play, Transport::Paused);
    assert!(event(&outputs, |event| matches!(
        event,
        Event::FadeCancelled { .. }
    )));
    assert!(!fade_started(&outputs));
    press(&mut core, TOGGLE_KEY);
    let outputs = reported(&mut core, play, Transport::Playing);
    assert!(fade_started(&outputs), "{outputs:?}");
    assert!(stopped(&go_by(&mut core, 6_000)));
}

/// A press during a fade ends it and sets the volume back; what plays goes on (D133).
#[test]
fn a_press_ends_a_fade_and_sets_the_volume_back() {
    let rules = json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "1m" },
            "then": [ { "do": "playback.stop", "with": { "fade": "10s" } } ]
        }
    });
    let config = config(rules);
    let mut core = start(&config);
    playing(&mut core, WOLF_KEY);
    let outputs = pass(&mut core, 60_000);
    assert!(fade_started(&outputs), "{outputs:?}");
    let outputs = go_by(&mut core, 2_000);
    assert_eq!(asked(&outputs), [32]);
    let outputs = press(&mut core, SONG_KEY);
    assert!(event(&outputs, |event| matches!(
        event,
        Event::FadeCancelled { .. }
    )));
    assert_eq!(asked(&outputs).first(), Some(&40), "{outputs:?}");
    assert!(!stopped(&go_by(&mut core, 10_000)));
}

/// A fade whose output stops meanwhile is over, also before the node has read a clock: the output gets its volume
/// back at once.
#[test]
fn a_fade_ends_when_its_output_stops() {
    let rules = json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "1m" },
            "then": [ { "do": "playback.stop", "with": { "fade": "10s" } } ]
        }
    });
    let config = config(rules);
    let mut core = Core::new(setup(&config));
    for collection in RESTORED {
        core.step(Input::Restored {
            collection: (*collection).into(),
            records: Vec::new(),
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
        percent: 40,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 6).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    let play = playing(&mut core, WOLF_KEY);
    assert!(fade_started(&pass(&mut core, 60_000)));
    go_by(&mut core, 2_000);
    let outputs = reported(&mut core, play, Transport::Stopped);
    assert!(event(&outputs, |event| matches!(
        event,
        Event::FadeCancelled { .. }
    )));
    assert_eq!(asked(&outputs), [40], "{outputs:?}");
    assert!(!stopped(&go_by(&mut core, 10_000)));
}

/// An output whose volume is not known cannot fade: it stops at once (D133).
#[test]
fn an_output_of_unknown_volume_stops_at_once() {
    let rules = json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "1m" },
            "then": [ { "do": "playback.stop", "with": { "fade": "10s" } } ]
        }
    });
    let config = config(rules);
    let mut core = start(&config);
    core.step(Input::OutputDetached { output: output() });
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    playing(&mut core, WOLF_KEY);
    let outputs = pass(&mut core, 60_000);
    assert!(stopped(&outputs) && !fade_started(&outputs), "{outputs:?}");
}

/// With `from: last-press`, every press on the station starts the sleep timer again, a refused one too (D134).
#[test]
fn every_press_starts_a_sleep_timer_from_the_last_press_again() {
    let rules = json!({
        "no-songs": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        },
        "sleep": {
            "scope": "household",
            "when": { "press": "home/wolf" },
            "then": [ {
                "do": "playback.stop",
                "with": { "after": "10m", "from": "last-press", "fade": "5s" }
            } ]
        }
    });
    let config = config(rules);
    let mut core = start(&config);
    playing(&mut core, WOLF_KEY);
    clock(&mut core, NOON + 9 * 60_000, true);
    let outputs = press(&mut core, SONG_KEY);
    assert!(refused(&outputs));
    assert!(
        event(
            &outputs,
            |event| matches!(event, Event::TimerStarted { deadline_ms, .. }
            if *deadline_ms == NOON + 19 * 60_000)
        ),
        "the timer says it moved: {outputs:?}"
    );
    let outputs = clock(&mut core, NOON + 11 * 60_000, true);
    assert!(!fade_started(&outputs) && !stopped(&outputs));
    let outputs = clock(&mut core, NOON + 19 * 60_000, true);
    assert!(fade_started(&outputs), "{outputs:?}");
    assert!(stopped(&go_by(&mut core, 5_000)));
}

/// The sleep timer as the template `sleep-timer` writes it: a rule of inactivity whose stop fades out.
fn sleep_after_inactivity() -> Json {
    json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "10m" },
            "then": [ { "do": "playback.stop", "with": { "fade": "10s" } } ]
        }
    })
}

/// The sleep timer as `playback.stop` with `from: last-press`, started by the key of the wolf.
fn sleep_from_the_last_press() -> Json {
    json!({
        "sleep": {
            "scope": "household",
            "when": { "press": "home/wolf" },
            "then": [ {
                "do": "playback.stop",
                "with": { "after": "10m", "from": "last-press", "fade": "10s" }
            } ]
        }
    })
}

/// The household with `rules`, the scene `softer`, and a key that turns the volume up in place of the folder's.
fn calling(rules: Json) -> Config {
    let mut document = document(rules);
    document["scenes"] =
        json!({ "softer": { "steps": [ { "do": "volume.set", "with": { "percent": 20 } } ] } });
    let placements = document["screens"]["home"]["placements"]
        .as_object_mut()
        .unwrap();
    placements.remove("folder");
    placements.insert(
        "louder".into(),
        json!({ "order": 6, "action": "volume.step", "with": { "by": 5 } }),
    );
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

const LOUDER_KEY: usize = 5;

/// The calls of the API that act on what plays at the station, by the names of their operations: a volume set, a
/// scene run, and a key of the station's surface chosen in a browser.
fn calls() -> [(&'static str, Input); 3] {
    [
        (
            "playback.set-volume",
            Input::SetVolume {
                output: output(),
                percent: 30,
            },
        ),
        (
            "scene.run",
            Input::RunScene {
                station: key("hall"),
                scene: key("softer"),
                user: None,
            },
        ),
        (
            "surface.press",
            Input::KeyChosen {
                surface: DECK,
                key: LOUDER_KEY,
                gesture: Gesture::Press,
            },
        ),
    ]
}

/// Lets `millis` of what plays go by in steps of at most a minute; all that the core said.
fn quiet(core: &mut Core, millis: u32) -> Vec<Output> {
    let mut all = Vec::new();
    let mut left = millis;
    while left > 0 {
        let step = left.min(60_000);
        all.extend(pass(core, step));
        left -= step;
    }
    all
}

fn fade_cancelled(outputs: &[Output]) -> bool {
    event(outputs, |event| {
        matches!(event, Event::FadeCancelled { .. })
    })
}

fn timer_started(outputs: &[Output]) -> Option<u64> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::TimerStarted { deadline_ms, .. }) => Some(*deadline_ms),
        _ => None,
    })
}

fn fired(outputs: &[Output]) -> Vec<String> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::RuleFired { rule, .. }) => Some(rule.to_string()),
            _ => None,
        })
        .collect()
}

/// A call of the API is nobody at the station's devices: it does not put off the sleep timer that counts since the
/// last press, in either of the ways it is written (F-RULE-2).
#[test]
fn a_call_does_not_put_off_a_sleep_timer_that_counts() {
    for (call, input) in calls() {
        let mut core = start(&calling(sleep_after_inactivity()));
        playing(&mut core, WOLF_KEY);
        quiet(&mut core, 9 * 60_000);
        let outputs = core.step(input.clone());
        answer(&mut core, &outputs);
        let outputs = quiet(&mut core, 59_000);
        assert!(!fade_started(&outputs), "{call}: {outputs:?}");
        let outputs = quiet(&mut core, 1_000);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        assert!(stopped(&go_by(&mut core, 10_000)), "{call}");

        let mut core = start(&calling(sleep_from_the_last_press()));
        playing(&mut core, WOLF_KEY);
        clock(&mut core, NOON + 9 * 60_000, true);
        let outputs = core.step(input);
        assert_eq!(timer_started(&outputs), None, "{call}: {outputs:?}");
        answer(&mut core, &outputs);
        let outputs = clock(&mut core, NOON + 10 * 60_000, true);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        assert!(stopped(&go_by(&mut core, 10_000)), "{call}");
    }
}

/// A call during the fade of a sleep timer written as a rule of inactivity ends the fade, as whoever called wants what
/// plays now, and the rule counts again from the call: what plays fades out and stops again after its time.
#[test]
fn a_call_during_the_fade_of_a_rule_of_inactivity_lets_it_count_again() {
    for (call, input) in calls() {
        let mut core = start(&calling(sleep_after_inactivity()));
        playing(&mut core, WOLF_KEY);
        assert!(fade_started(&quiet(&mut core, 10 * 60_000)), "{call}");
        assert_eq!(asked(&go_by(&mut core, 2_000)), [32], "{call}");
        let outputs = core.step(input);
        assert!(fade_cancelled(&outputs), "{call}: {outputs:?}");
        assert_eq!(asked(&outputs).first(), Some(&40), "{call}: {outputs:?}");
        answer(&mut core, &outputs);
        let outputs = quiet(&mut core, 10 * 60_000 - 1_000);
        assert!(
            !fade_started(&outputs) && !stopped(&outputs),
            "{call}: {outputs:?}"
        );
        let outputs = quiet(&mut core, 1_000);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        assert!(stopped(&go_by(&mut core, 10_000)), "{call}");
    }
}

/// A call during the fade of a sleep timer from the last press that ran out ends the fade and starts the timer again
/// from the call: what plays fades out and stops again after its time.
#[test]
fn a_call_during_the_fade_of_a_timer_from_the_last_press_starts_it_again() {
    for (call, input) in calls() {
        let mut core = start(&calling(sleep_from_the_last_press()));
        playing(&mut core, WOLF_KEY);
        let outputs = clock(&mut core, NOON + 10 * 60_000, true);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        go_by(&mut core, 2_000);
        let outputs = core.step(input);
        assert!(fade_cancelled(&outputs), "{call}: {outputs:?}");
        assert_eq!(
            timer_started(&outputs),
            Some(NOON + 20 * 60_000),
            "{call}: {outputs:?}"
        );
        answer(&mut core, &outputs);
        let outputs = clock(&mut core, NOON + 19 * 60_000, true);
        assert!(
            !fade_started(&outputs) && !stopped(&outputs),
            "{call}: {outputs:?}"
        );
        let outputs = clock(&mut core, NOON + 20 * 60_000, true);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        assert!(stopped(&go_by(&mut core, 10_000)), "{call}");
    }
}

/// A press at the station during the fade of a sleep timer ends the fade. The rule of inactivity counts again from
/// the press; the timer from the last press, which ran out, does not start again, and what plays goes on.
#[test]
fn a_press_during_the_fade_of_a_sleep_timer_ends_it() {
    let mut core = start(&calling(sleep_after_inactivity()));
    playing(&mut core, WOLF_KEY);
    assert!(fade_started(&quiet(&mut core, 10 * 60_000)));
    go_by(&mut core, 2_000);
    let outputs = press(&mut core, LOUDER_KEY);
    assert!(fade_cancelled(&outputs), "{outputs:?}");
    answer(&mut core, &outputs);
    assert!(!fade_started(&quiet(&mut core, 10 * 60_000 - 1_000)));
    assert!(fade_started(&quiet(&mut core, 1_000)));

    let mut core = start(&calling(sleep_from_the_last_press()));
    playing(&mut core, WOLF_KEY);
    assert!(fade_started(&clock(&mut core, NOON + 10 * 60_000, true)));
    go_by(&mut core, 2_000);
    let outputs = press(&mut core, LOUDER_KEY);
    assert!(fade_cancelled(&outputs), "{outputs:?}");
    assert_eq!(timer_started(&outputs), None, "{outputs:?}");
    answer(&mut core, &outputs);
    let outputs = clock(&mut core, NOON + 60 * 60_000, true);
    assert!(!fade_started(&outputs) && !stopped(&outputs), "{outputs:?}");
    assert!(!stopped(&go_by(&mut core, 10_000)));
}

/// The stop of a sleep timer that comes while another fade goes on joins that fade, which carries on: a call that ends
/// it lets the sleep timer count again from the call, whether the fade was begun by a stop at a time of day, by a
/// timer from its start, or by the other form of a sleep timer.
#[test]
fn a_call_ending_a_fade_that_a_sleep_timer_joined_lets_it_count_again() {
    // A stop at 12:20 fades over five minutes; the rule of inactivity comes 10 s into it.
    let mut rules = sleep_after_inactivity();
    rules["bedtime"] = json!({
        "scope": "household",
        "when": { "time": "12:20" },
        "then": [ { "do": "playback.stop", "with": { "fade": "5m" } } ]
    });
    for (call, input) in calls() {
        let mut core = start(&calling(rules.clone()));
        playing(&mut core, WOLF_KEY);
        quiet(&mut core, 9 * 60_000 + 50_000);
        let outputs = clock(&mut core, NOON + 20 * 60_000, true);
        assert_eq!(fired(&outputs), ["bedtime"], "{call}: {outputs:?}");
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
        let outputs = go_by(&mut core, 10_000);
        assert_eq!(fired(&outputs), ["sleep"], "{call}: {outputs:?}");
        assert!(
            !fade_started(&outputs),
            "one fade goes on: {call}: {outputs:?}"
        );
        let outputs = core.step(input);
        assert!(fade_cancelled(&outputs), "{call}: {outputs:?}");
        answer(&mut core, &outputs);
        let outputs = quiet(&mut core, 10 * 60_000 - 1_000);
        assert!(
            !fade_started(&outputs) && !stopped(&outputs),
            "{call}: {outputs:?}"
        );
        let outputs = quiet(&mut core, 1_000);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
    }

    // A timer from its start fades from 12:09 over five minutes; the timer from the last press runs out at 12:10.
    let rules = json!({
        "sleep": {
            "scope": "household",
            "when": { "press": "home/wolf" },
            "then": [
                {
                    "do": "playback.stop",
                    "with": { "timer": "bedtime", "after": "9m", "fade": "5m" }
                },
                {
                    "do": "playback.stop",
                    "with": { "after": "10m", "from": "last-press", "fade": "10s" }
                }
            ]
        }
    });
    for (call, input) in calls() {
        let mut core = start(&calling(rules.clone()));
        playing(&mut core, WOLF_KEY);
        assert!(fade_started(&clock(&mut core, NOON + 9 * 60_000, true)));
        go_by(&mut core, 2_000);
        let outputs = clock(&mut core, NOON + 10 * 60_000, true);
        assert!(
            !fade_started(&outputs),
            "one fade goes on: {call}: {outputs:?}"
        );
        let outputs = core.step(input);
        assert!(fade_cancelled(&outputs), "{call}: {outputs:?}");
        assert_eq!(
            timer_started(&outputs),
            Some(NOON + 20 * 60_000),
            "{call}: {outputs:?}"
        );
        answer(&mut core, &outputs);
        let outputs = clock(&mut core, NOON + 20 * 60_000, true);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
    }

    // The fade of the rule of inactivity goes on when the timer from the last press runs out: a call lets both count
    // again.
    let mut rules = sleep_after_inactivity();
    rules["sleep"]["then"][0]["with"]["fade"] = json!("1m");
    rules["timer"] = sleep_from_the_last_press()["sleep"].clone();
    for (call, input) in calls() {
        let mut core = start(&calling(rules.clone()));
        playing(&mut core, WOLF_KEY);
        assert!(fade_started(&quiet(&mut core, 10 * 60_000)), "{call}");
        go_by(&mut core, 2_000);
        let outputs = clock(&mut core, NOON + 10 * 60_000, true);
        assert!(
            !fade_started(&outputs),
            "one fade goes on: {call}: {outputs:?}"
        );
        let outputs = core.step(input);
        assert!(fade_cancelled(&outputs), "{call}: {outputs:?}");
        assert_eq!(
            timer_started(&outputs),
            Some(NOON + 20 * 60_000),
            "{call}: {outputs:?}"
        );
        answer(&mut core, &outputs);
        let outputs = quiet(&mut core, 10 * 60_000 - 1_000);
        assert!(
            !fade_started(&outputs) && !stopped(&outputs),
            "{call}: {outputs:?}"
        );
        let outputs = quiet(&mut core, 1_000);
        assert!(fade_started(&outputs), "{call}: {outputs:?}");
    }
}

/// A call that ends the fade of a rule of inactivity lets only that rule count again: another rule of inactivity of
/// the station counts on from the last press.
#[test]
fn a_call_during_a_fade_puts_off_no_other_rule_of_inactivity() {
    let mut rules = sleep_after_inactivity();
    rules["later"] = json!({
        "scope": "household",
        "when": { "inactivity": "15m" },
        "then": [ { "do": "volume.set", "with": { "percent": 10 } } ]
    });
    let mut core = start(&calling(rules));
    playing(&mut core, WOLF_KEY);
    assert!(fade_started(&quiet(&mut core, 10 * 60_000)));
    go_by(&mut core, 2_000);
    let outputs = core.step(Input::SetVolume {
        output: output(),
        percent: 30,
    });
    assert!(fade_cancelled(&outputs), "{outputs:?}");
    answer(&mut core, &outputs);
    let outputs = quiet(&mut core, 5 * 60_000 - 3_000);
    assert!(fired(&outputs).is_empty(), "{outputs:?}");
    let outputs = quiet(&mut core, 1_000);
    assert_eq!(fired(&outputs), ["later"], "{outputs:?}");
}

/// A scene that a user of the remote runs on Mia's station acts as the station, as a key of it would: what it plays is
/// hers and counts for her, her limit holds it as it holds her own press, so that it goes on only for the overrun and
/// then fades out and stops, and once her minute is used up the scene is refused (ADR 0013).
#[test]
fn a_scene_the_api_runs_plays_no_further_than_the_station_s_profile_s_limit() {
    let mut document = document(limit());
    document["scenes"] =
        json!({ "story": { "steps": [ { "do": "play", "with": { "item": WOLF } } ] } });
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut core = start(&config);
    let run = |core: &mut Core| {
        core.step(Input::RunScene {
            station: key("hall"),
            scene: key("story"),
            user: Some("anna".into()),
        })
    };
    let play = played(&run(&mut core)).expect("the story plays");
    reported(&mut core, play, Transport::Playing);
    let outputs = pass(&mut core, 60_000);
    assert_eq!(counted(&outputs), [1], "a minute heard, of Mia's");
    assert_eq!(core.counts(&mia())[0].count, 1);
    assert!(
        event(
            &outputs,
            |event| matches!(event, Event::OverrunStarted { deadline_ms, .. }
            if *deadline_ms == NOON + 120_000)
        ),
        "her limit holds what the scene plays: {outputs:?}"
    );
    let outputs = clock(&mut core, NOON + 120_000, true);
    assert!(fade_started(&outputs), "{outputs:?}");
    assert!(stopped(&go_by(&mut core, 6_000)));
    reported(&mut core, play, Transport::Stopped);
    let outputs = run(&mut core);
    assert!(refused(&outputs), "{outputs:?}");
    assert!(event(&outputs, |event| matches!(
        event,
        Event::SceneRefused { .. }
    )));
    assert_eq!(played(&outputs), None);
}

/// What is wrong with a limit of time or a fade is said where it is written.
#[test]
fn what_is_wrong_with_a_time_limit_or_a_fade_is_said() {
    let mut rules = limit();
    rules["story-time"]["if"] = json!({ "counter": "story-minutes", "at-least": 1 });
    rules["story-time"]["grace"] = json!("60s");
    let found = problems(rules);
    assert!(found.contains(&(
        "rules.story-time.if.at-least".into(),
        "the counter 'story-minutes' counts minutes heard: the condition reads it with at-least-minutes".into()
    )), "{found:?}");
    assert!(
        found
            .iter()
            .any(|(path, _)| path == "rules.story-time.counter.counts-time"),
        "{found:?}"
    );

    let mut rules = limit();
    rules["story-time"]["then"][0]["restrict"]["fade"] = json!("2s");
    rules["story-time"]["then"][0]["restrict"]["overrun"] = json!("2h");
    let found = problems(rules);
    assert!(
        found
            .iter()
            .any(|(path, _)| path == "rules.story-time.then.0.restrict.fade"),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|(path, _)| path == "rules.story-time.then.0.restrict.overrun"),
        "{found:?}"
    );

    let found = problems(json!({ "quiet": {
        "scope": "household",
        "then": [ { "restrict": { "volume.max": 20, "overrun": "5m" } } ]
    } }));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "rules.quiet.then.0.restrict.overrun");

    for from in ["last-press", "start"] {
        let found = problems(json!({ "sleep": {
            "scope": "household",
            "when": { "inactivity": "1m" },
            "then": [ { "do": "playback.stop", "with": { "from": from } } ]
        } }));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "rules.sleep.then.0.with.from");
    }
}

/// The time heard is kept with the count, so that a restart goes on from it.
#[test]
fn the_time_heard_is_kept() {
    let config = config(limit());
    let mut core = start(&config);
    playing(&mut core, WOLF_KEY);
    let outputs = pass(&mut core, 59_000);
    assert_eq!(counted(&outputs), Vec::<u32>::new());
    let outputs = pass(&mut core, 1_000);
    let kept: Vec<Record> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            jukelet_core::storage::Write::Put {
                collection,
                key,
                value,
            } if collection == jukelet_core::counter::COLLECTION => Some(Record { key, value }),
            _ => None,
        })
        .collect();
    assert_eq!(kept.len(), 1);
    let restarted = start_with(&config, kept);
    let counts = restarted.counts(&mia());
    assert_eq!((&counts[0].counter, counts[0].count), (&minutes(), 1));
}
