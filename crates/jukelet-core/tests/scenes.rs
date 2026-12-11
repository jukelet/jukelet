//! Scenes (F-ACT-5, row C1 of the plan for 0.3): named lists of the actions a rule does (D126), with `playback.stop`
//! after a time as a timer of the station (D127), run by a press as its steps, checked and refused as a whole, and by
//! a rule step by step, as one entry of the rule log (D128, D130); a step does not wait for what fails later
//! (ADR 0035).

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::rule_log;
use jukelet_core::storage::Write;
use jukelet_core::time::Reading;
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000b";
const EPISODE: &str = "itm_0000000000000000000000000c";

const NIGHT_KEY: usize = 3;

/// Thursday at noon in the household, whose zone is an hour ahead of UTC.
const NOON: u64 = 1_796_295_600_000;
const MINUTE: u64 = 60_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn slug(text: &str) -> Slug {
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

/// Mia, the default profile, and Dad; a screen with a song, an episode, a volume key and the key `night`, whose press
/// does what `night` says.
fn document(scenes: Json, night: Json, rules: Json) -> Json {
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
                    "song": { "order": 1, "item": SONG },
                    "episode": { "order": 2, "item": EPISODE },
                    "up": { "order": 3, "action": "volume.step", "with": { "by": 10 } },
                    "night": { "order": 4, "label": "Night", "gestures": { "press": night } }
                }
            }
        },
        "http-requests": {
            "dim-lights": { "method": "POST", "url": "http://lights.example/dim" }
        },
        "scenes": scenes,
        "rules": rules
    })
}

/// The scene `good-night`: the lights dimmed, the volume at 20, the song, and a stop in 20 minutes.
fn good_night() -> Json {
    json!({
        "good-night": { "steps": [
            { "do": "http.request", "with": { "request": "dim-lights" } },
            { "do": "volume.set", "with": { "percent": 20 } },
            { "do": "play", "with": { "item": SONG } },
            { "do": "playback.stop", "with": { "after": "20m" } }
        ] }
    })
}

fn run(scene: &str) -> Json {
    json!({ "action": "scene.run", "with": { "scene": scene } })
}

fn config(scenes: Json, night: Json, rules: Json) -> Config {
    let document = serde_json::from_value(document(scenes, night, rules)).unwrap();
    validate(&document).expect("the document is valid")
}

fn problems(scenes: Json, night: Json, rules: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document(scenes, night, rules)) {
        Err(error) => vec![(String::new(), error.to_string())],
        Ok(document) => match validate(&document) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|Problem { path, message }| (path, message))
                .collect(),
        },
    }
}

fn output() -> ConfigKey {
    key("speaker/one")
}

/// The node at noon with a trusted time, the speaker at 45 and the deck attached.
fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            item(SONG, "Song", ItemType::Track),
            item(EPISODE, "Episode", ItemType::Episode),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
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
    clock(&mut core, NOON);
    core
}

fn clock(core: &mut Core, unix_ms: u64) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms.saturating_sub(NOON) + 1_000,
            unix_ms,
            synchronised: true,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// What a press or a step asked the host to do, in its order, as words: `request`, `volume 20`, `play`, `stop`; and
/// the timers started, which are events, and come before the effects of a step.
fn done(outputs: &[Output]) -> Vec<String> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SendRequest { request, .. }) => {
                Some(format!("request {request}"))
            }
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(format!("volume {percent}")),
            Output::Effect(Effect::Play { item, .. }) if *item == id(SONG) => {
                Some("play song".into())
            }
            Output::Effect(Effect::Play { .. }) => Some("play".into()),
            Output::Effect(Effect::Stop { .. }) => Some("stop".into()),
            Output::Event(Event::TimerStarted { timer, .. }) => Some(format!("timer {timer}")),
            _ => None,
        })
        .collect()
}

fn logged(outputs: &[Output]) -> Vec<rule_log::What> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == rule_log::JOURNAL => Some(
                serde_json::from_slice::<rule_log::Entry>(&entry)
                    .unwrap()
                    .what,
            ),
            _ => None,
        })
        .collect()
}

#[test]
fn what_is_wrong_with_a_scene_is_said_where_it_is() {
    let at = |scenes: Json, night: Json, path: &str, says: &str| {
        let problems = problems(scenes, night, json!({}));
        assert!(
            (problems.iter()).any(|(at, message)| at == path && message.contains(says)),
            "a problem at {path} that says '{says}': {problems:?}"
        );
    };
    let volume = json!({ "action": "volume.step", "with": { "by": 5 } });
    let one = |steps: Json| json!({ "s": { "steps": steps } });
    // A scene that runs itself through another, said with its path.
    at(
        json!({
            "a": { "steps": [ { "do": "scene.run", "with": { "scene": "b" } } ] },
            "b": { "steps": [ { "do": "scene.run", "with": { "scene": "a" } } ] }
        }),
        volume.clone(),
        "scenes.b.steps[0].with.scene",
        "a → b → a",
    );
    // A scene that is not there, from a scene and from a press.
    at(
        one(json!([ { "do": "scene.run", "with": { "scene": "nothing" } } ])),
        volume.clone(),
        "scenes.s.steps[0].with.scene",
        "there is no scene 'nothing'",
    );
    at(
        json!({}),
        run("nothing"),
        "screens.home.placements.night.gestures.press.with.scene",
        "there is no scene 'nothing'",
    );
    // Seventeen steps with those of the scene it runs.
    let nine = json!(vec![
        json!({ "do": "volume.set", "with": { "percent": 20 } });
        9
    ]);
    let mut seventeen = nine.as_array().unwrap().clone();
    seventeen.truncate(8);
    seventeen.push(json!({ "do": "scene.run", "with": { "scene": "nine" } }));
    at(
        json!({ "nine": { "steps": nine }, "s": { "steps": seventeen } }),
        volume.clone(),
        "scenes.s.steps",
        "from 1 to 16 steps",
    );
    // What needs a screen, `on-error`, and a timer to stop with no time.
    at(
        one(json!([ { "do": "nav.back" } ])),
        volume.clone(),
        "scenes.s.steps[0].do",
        "needs someone at a station's keys",
    );
    at(
        one(json!([ { "do": "playback.stop", "on-error": "continue" } ])),
        volume.clone(),
        "scenes.s.steps[0].on-error",
        "ADR 0035",
    );
    at(
        one(json!([ { "do": "playback.stop", "with": { "timer": "sleep" } } ])),
        volume.clone(),
        "scenes.s.steps[0].with.timer",
        "with `after`",
    );
    // A press whose scene switches the profile before its last step.
    at(
        one(json!([
            { "do": "profile.switch", "with": { "profile": "dad" } },
            { "do": "volume.set", "with": { "percent": 20 } }
        ])),
        run("s"),
        "screens.home.placements.night.gestures.press.with.scene",
        "switches the profile at step 1",
    );
    // A placement does a rule's action on a gesture, not as its own.
    let problems = {
        let mut document = document(good_night(), volume, json!({}));
        document["screens"]["home"]["placements"]["night"]["action"] = json!("scene.run");
        document["screens"]["home"]["placements"]["night"]["with"] =
            json!({ "scene": "good-night" });
        match validate(&serde_json::from_value(document).unwrap()) {
            Err(problems) => problems,
            Ok(_) => Vec::new(),
        }
    };
    assert!(
        (problems.iter()).any(
            |problem| problem.path == "screens.home.placements.night.action"
                && problem.message.contains("on a gesture")
        ),
        "{problems:?}"
    );
}

/// A press runs the scene's steps in their order, for the active profile, and a request of a press is no rule's.
#[test]
fn a_press_runs_a_scene_in_its_order() {
    let config = config(good_night(), run("good-night"), json!({}));
    let mut core = start(&config);
    let outputs = press(&mut core, NIGHT_KEY);
    assert_eq!(
        done(&outputs),
        [
            "timer sleep",
            "request dim-lights",
            "volume 20",
            "play song"
        ]
    );
    assert!(outputs.contains(&Output::Effect(Effect::SendRequest {
        rule: None,
        station: key("hall"),
        request: key("dim-lights"),
    })));
    // A press is not in the rule log.
    assert_eq!(logged(&outputs), []);
}

/// A press whose scene has a step a rule denies is refused as a whole: the lights stay, and so does the volume (D128).
#[test]
fn a_press_of_a_scene_with_a_step_a_rule_denies_does_nothing() {
    let rules = json!({
        "no-songs-for-mia": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        }
    });
    let config = config(good_night(), run("good-night"), rules);
    let mut core = start(&config);
    let outputs = press(&mut core, NIGHT_KEY);
    assert_eq!(done(&outputs), Vec::<String>::new());
    assert!(outputs.contains(&Output::Event(Event::StepsRefused {
        surface: DECK,
        step: 2
    })));
}

/// `playback.stop` with `after` stops what plays when its timer runs out, whatever plays then, and the rules of the
/// timer fire (D127); `timer.cancel` takes the stop away.
#[test]
fn a_scene_stops_playback_when_its_timer_runs_out() {
    let rules = json!({
        "after-sleep": {
            "scope": "household",
            "when": { "timer": "sleep" },
            "then": [ { "do": "volume.set", "with": { "percent": 30 } } ]
        }
    });
    let night = config(good_night(), run("good-night"), rules);
    let mut core = start(&night);
    press(&mut core, NIGHT_KEY);
    // The episode plays meanwhile; it is stopped as well.
    let (play, _) = (press(&mut core, 1).iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
            _ => None,
        })
        .expect("the episode plays");
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state: jukelet_core::Transport::Playing,
    });
    assert_eq!(
        done(&clock(&mut core, NOON + 19 * MINUTE)),
        Vec::<String>::new()
    );
    let outputs = clock(&mut core, NOON + 20 * MINUTE + 1_000);
    assert_eq!(done(&outputs), ["stop", "volume 30"]);
    assert!(outputs.contains(&Output::Event(Event::TimerRanOut {
        station: key("hall"),
        timer: slug("sleep"),
    })));

    // Cancelled, the timer stops nothing.
    let scenes = json!({
        "good-night": { "steps": [ { "do": "playback.stop", "with": { "after": "20m", "timer": "night" } } ] },
        "awake": { "steps": [ { "do": "timer.cancel", "with": { "timer": "night" } } ] }
    });
    let rules = json!({
        "morning": {
            "scope": "household",
            "when": { "time": "12:05" },
            "then": [ { "do": "scene.run", "with": { "scene": "awake" } } ]
        }
    });
    let cancelled = config(scenes, run("good-night"), rules);
    let mut core = start(&cancelled);
    assert_eq!(done(&press(&mut core, NIGHT_KEY)), ["timer night"]);
    clock(&mut core, NOON + 5 * MINUTE + 1_000);
    assert_eq!(
        done(&clock(&mut core, NOON + 21 * MINUTE)),
        Vec::<String>::new()
    );
}

/// A rule runs a scene step by step: a step a rule denies does not keep the others from running, and the rule log has
/// one entry with the steps (D128, D130).
#[test]
fn a_rule_runs_a_scene_step_by_step_as_one_entry_of_the_log() {
    use rule_log::{Outcome, Reason, Step, What};
    let rules = json!({
        "evening": {
            "scope": "household",
            "when": { "time": "12:05" },
            "then": [ { "do": "scene.run", "with": { "scene": "good-night" } } ]
        },
        "no-songs-for-mia": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        }
    });
    let volume = json!({ "action": "volume.step", "with": { "by": 5 } });
    let config = config(good_night(), volume, rules);
    let mut core = start(&config);
    let outputs = clock(&mut core, NOON + 5 * MINUTE + 1_000);
    assert_eq!(
        done(&outputs),
        ["timer sleep", "request dim-lights", "volume 20"]
    );
    assert!(outputs.contains(&Output::Effect(Effect::SendRequest {
        rule: Some(key("evening")),
        station: key("hall"),
        request: key("dim-lights"),
    })));
    let step = |action: &str, outcome| Step {
        action: action.into(),
        outcome,
    };
    assert_eq!(
        logged(&outputs),
        [
            What::Fired {
                rule: key("evening"),
                station: key("hall"),
            },
            What::Acted {
                rule: key("evening"),
                station: key("hall"),
                action: "scene.run".into(),
                outcome: Outcome::Done,
                scene: Some(key("good-night")),
                steps: vec![
                    step("http.request", Outcome::Done),
                    step("volume.set", Outcome::Done),
                    step(
                        "play",
                        Outcome::Refused {
                            reason: Reason::Restricted,
                            rule: Some(key("no-songs-for-mia")),
                        }
                    ),
                    step("playback.stop", Outcome::Done),
                ],
            },
        ]
    );
}

/// A timer a press would start before the node read a clock is refused with its press, which marks the key.
#[test]
fn a_press_that_starts_a_timer_waits_for_a_clock() {
    let night = json!({ "action": "timer.start", "with": { "timer": "sleep", "after": "20m" } });
    let config = config(json!({}), night, json!({}));
    let mut core = start(&config);
    // A press with the clock read starts it.
    assert_eq!(done(&press(&mut core, NIGHT_KEY)), ["timer sleep"]);
    let mut unclocked = Core::new(Setup {
        stations: vec![StationSetup {
            key: key("hall"),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    unclocked.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    let outputs = press(&mut unclocked, NIGHT_KEY);
    assert!(outputs.contains(&Output::Event(Event::TimerNotStarted {
        station: key("hall"),
        timer: slug("sleep"),
    })));
}

/// A rule sends a request as often as its scene's steps ask for it, and a scene whose every step was refused is
/// refused in the log.
#[test]
fn a_rule_sends_each_request_its_scene_asks_for() {
    use rule_log::{Outcome, Reason, What};
    let scenes = json!({
        "blink": { "steps": [
            { "do": "http.request", "with": { "request": "dim-lights" } },
            { "do": "volume.set", "with": { "percent": 20 } },
            { "do": "http.request", "with": { "request": "dim-lights" } }
        ] },
        "song": { "steps": [ { "do": "play", "with": { "item": SONG } } ] }
    });
    let rules = json!({
        "evening": {
            "scope": "household",
            "when": { "time": "12:05" },
            "then": [
                { "do": "scene.run", "with": { "scene": "blink" } },
                { "do": "scene.run", "with": { "scene": "song" } }
            ]
        },
        "no-songs-for-mia": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        }
    });
    let volume = json!({ "action": "volume.step", "with": { "by": 5 } });
    let config = config(scenes, volume, rules);
    let mut core = start(&config);
    let outputs = clock(&mut core, NOON + 5 * MINUTE + 1_000);
    assert_eq!(
        done(&outputs),
        ["request dim-lights", "volume 20", "request dim-lights"]
    );
    let outcomes: Vec<Outcome> = (logged(&outputs).into_iter())
        .filter_map(|what| match what {
            What::Acted { outcome, .. } => Some(outcome),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            Outcome::Done,
            Outcome::Refused {
                reason: Reason::Restricted,
                rule: Some(key("no-songs-for-mia")),
            },
        ]
    );
}
