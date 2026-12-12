//! Rules with triggers (ADR 0009, row B2a of the plan for 0.3): the triggers of D100 read and fired, the one-off actions
//! of D101 run through the command gate for the station's active profile, timers of D102 that survive a restart, and
//! schedules under uncertain time with `when-uncertain` and `catch-up` (D103, S-27).

use jukelet_core::announce::{Clip, Request, Strategies};
use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::history;
use jukelet_core::rule_log;
use jukelet_core::schedule::Skipped;
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, SessionOrigin, Setup, StationSetup,
    SurfaceId, Switch, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000b";
const EPISODE: &str = "itm_0000000000000000000000000c";

const SONG_KEY: usize = 0;
const EPISODE_KEY: usize = 1;
const UP_KEY: usize = 2;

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

/// Mia, the default profile, and Dad, who can be chosen; a screen with a song, an episode and a volume key.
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
            "dad": { "name": "Dad", "home": "home" },
            "guest": { "name": "Guest", "home": "home" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "song": { "order": 1, "item": SONG },
                    "episode": { "order": 2, "item": EPISODE },
                    "up": { "order": 3, "action": "volume.step", "with": { "by": 10 } }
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
            item(SONG, "Song", ItemType::Track),
            item(EPISODE, "Episode", ItemType::Episode),
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        rules: config.rules.clone(),
        ..Default::default()
    }
}

fn output() -> ConfigKey {
    key("speaker/one")
}

/// The node with the speaker at 45 and the deck attached, before any reading of the clock.
fn unclocked(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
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

/// The node at noon, with a trusted time.
fn start(config: &Config) -> Core {
    let mut core = unclocked(config);
    clock(&mut core, NOON, true);
    core
}

/// A reading of the clock at `unix_ms`, with running time that moved as much since noon.
fn clock(core: &mut Core, unix_ms: u64, trusted: bool) -> Vec<Output> {
    read(core, unix_ms, unix_ms.saturating_sub(NOON) + 1_000, trusted)
}

fn read(core: &mut Core, unix_ms: u64, running_ms: u64, trusted: bool) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms,
            unix_ms,
            synchronised: trusted,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

fn played(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

fn volumes(outputs: &[Output]) -> Vec<u8> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(*percent),
            _ => None,
        })
        .collect()
}

fn fired(outputs: &[Output]) -> Vec<String> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::RuleFired { rule, station }) => {
                assert_eq!(*station, key("hall"));
                Some(rule.to_string())
            }
            _ => None,
        })
        .collect()
}

fn stopped(outputs: &[Output]) -> bool {
    outputs.contains(&Output::Effect(Effect::Stop { output: output() }))
}

fn transport(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// Presses the key of `item` and the speaker reports that it plays it.
fn play(core: &mut Core, key: usize) -> (PlayId, Vec<Output>) {
    let (play, _) = played(&press(core, key)).expect("the key plays");
    (play, transport(core, play, Transport::Playing))
}

fn writes(outputs: &[Output]) -> Vec<Write> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn what_is_wrong_with_a_trigger_or_an_action_is_said_where_it_is() {
    let at = |rules: Json, path: &str| {
        let problems = problems(rules);
        assert!(
            problems.iter().any(|(at, _)| at == path),
            "a problem at {path}: {problems:?}"
        );
    };
    let set = json!([ { "do": "volume.set", "with": { "percent": 20 } } ]);
    // A trigger with restrictions, and an action without a trigger (F-RULE-7).
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "restrict": { "play": "deny" } } ] } }),
        "rules.r.then.0.restrict",
    );
    at(
        json!({ "r": { "scope": "household", "then": set } }),
        "rules.r.then.0.do",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00", "press": "home/song" }, "then": set } }),
        "rules.r.when",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "25:00" }, "then": set } }),
        "rules.r.when.time",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00", "days": ["mon", "someday"] }, "then": set } }),
        "rules.r.when.days.1",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "press": "home/nothing" }, "then": set } }),
        "rules.r.when.press",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "profile": "switched", "to": "nobody" }, "then": set } }),
        "rules.r.when.to",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "playback": "paused" }, "then": set } }),
        "rules.r.when.playback",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "inactivity": "0m" }, "then": set } }),
        "rules.r.when.inactivity",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "press": "home/song", "days": ["mon"] }, "then": set } }),
        "rules.r.when.days",
    );
    // Actions that need someone at the keys, and those that do not exist.
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "nav.home" } ] } }),
        "rules.r.then.0.do",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "dance" } ] } }),
        "rules.r.then.0.do",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "volume.set", "with": { "percent": 120 } } ] } }),
        "rules.r.then.0.with.percent",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "timer.start", "with": { "timer": "sleep" } } ] } }),
        "rules.r.then.0.with",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "playback.stop", "with": { "percent": 1 } } ] } }),
        "rules.r.then.0.with.percent",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "profile.switch", "with": { "profile": "nobody" } } ] } }),
        "rules.r.then.0.with.profile",
    );
    // The options of schedules go with a schedule.
    at(
        json!({ "r": { "scope": "household", "when": { "press": "home/song" }, "catch-up": "30m", "then": set } }),
        "rules.r.catch-up",
    );
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "when-uncertain": "maybe", "then": set } }),
        "rules.r.when-uncertain",
    );
}

#[test]
fn a_schedule_fires_once_at_its_time_and_on_its_days_only() {
    let config = config(json!({
        "evening": {
            "scope": { "station": "hall" },
            "when": { "time": "20:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        },
        "weekend": {
            "scope": "household",
            "when": { "time": "20:00", "days": ["sat", "sun"] },
            "then": [ { "do": "volume.set", "with": { "percent": 5 } } ]
        }
    }));
    let mut core = start(&config);
    assert_eq!(
        fired(&clock(&mut core, at(19, 59), true)),
        Vec::<String>::new()
    );
    let outputs = clock(&mut core, at(20, 0) + 3_000, true);
    assert_eq!(fired(&outputs), ["evening"]);
    assert_eq!(volumes(&outputs), [20]);
    // What the schedule handled is kept, so that a restart does not fire it again.
    assert!(writes(&outputs).iter().any(|write| matches!(
        write,
        Write::Put { collection, .. } if collection == "schedules"
    )));
    assert_eq!(
        fired(&clock(&mut core, at(20, 1), true)),
        Vec::<String>::new()
    );
    assert_eq!(
        fired(&clock(&mut core, at(23, 0), true)),
        Vec::<String>::new()
    );
    // The next day, a Friday, it fires again; the weekend's does not.
    let friday = at(20, 0) + 24 * 60 * MINUTE + 3_000;
    assert_eq!(
        fired(&clock(&mut core, friday - 2 * MINUTE, true)),
        Vec::<String>::new()
    );
    assert_eq!(fired(&clock(&mut core, friday, true)), ["evening"]);
}

#[test]
fn a_schedule_waits_for_trusted_time_unless_it_fires_when_uncertain() {
    let rules = |uncertain: Option<&str>| {
        let mut rule = json!({
            "scope": "household",
            "when": { "time": "20:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        });
        if let Some(uncertain) = uncertain {
            rule["when-uncertain"] = json!(uncertain);
        }
        config(json!({ "evening": rule }))
    };
    let mut core = unclocked(&rules(None));
    clock(&mut core, at(19, 59), false);
    let outputs = clock(&mut core, at(20, 0) + 3_000, false);
    assert_eq!(fired(&outputs), Vec::<String>::new());
    assert!(outputs.contains(&Output::Event(Event::ScheduleSkipped {
        rule: key("evening"),
        at_ms: at(20, 0),
        why: Skipped::Uncertain,
    })));

    let mut core = unclocked(&rules(Some("fire")));
    clock(&mut core, at(19, 59), false);
    assert_eq!(
        fired(&clock(&mut core, at(20, 0) + 3_000, false)),
        ["evening"]
    );
}

#[test]
fn a_jump_to_trusted_time_fires_what_it_missed_within_its_catch_up_and_skips_the_rest() {
    let rules = |catch_up: Option<&str>| {
        let mut rule = json!({
            "scope": "household",
            "when": { "time": "20:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        });
        if let Some(catch_up) = catch_up {
            rule["catch-up"] = json!(catch_up);
        }
        config(json!({ "evening": rule }))
    };
    // The node starts at 19:50 by a clock it does not trust, and learns at 20:20 by running time a second later.
    let jump = |core: &mut Core| {
        read(core, at(19, 50), 1_000, false);
        read(core, at(20, 20), 2_000, true)
    };
    let mut core = unclocked(&rules(Some("30m")));
    assert_eq!(fired(&jump(&mut core)), ["evening"]);

    let mut core = unclocked(&rules(Some("10m")));
    let outputs = jump(&mut core);
    assert_eq!(fired(&outputs), Vec::<String>::new());
    assert!(outputs.contains(&Output::Event(Event::ScheduleSkipped {
        rule: key("evening"),
        at_ms: at(20, 0),
        why: Skipped::Late,
    })));

    // An uncertain time that passed the schedule says so, and the trusted time finds it all the same.
    let mut core = unclocked(&rules(Some("30m")));
    read(&mut core, at(19, 50), 1_000, false);
    // An uncertain time moves on by running time.
    let outputs = read(&mut core, at(20, 5), 1_000 + 15 * MINUTE, false);
    assert_eq!(fired(&outputs), Vec::<String>::new());
    assert!(outputs.contains(&Output::Event(Event::ScheduleSkipped {
        rule: key("evening"),
        at_ms: at(20, 0),
        why: Skipped::Uncertain,
    })));
    assert_eq!(
        fired(&read(&mut core, at(20, 20), 2_000 + 15 * MINUTE, true)),
        ["evening"]
    );

    // Without a catch-up nothing is made up.
    let mut core = unclocked(&rules(None));
    assert_eq!(fired(&jump(&mut core)), Vec::<String>::new());
}

#[test]
fn a_schedule_missed_while_the_node_was_off_is_caught_up_from_what_the_store_kept() {
    let rules = json!({
        "morning": {
            "scope": "household",
            "when": { "time": "13:00" },
            "catch-up": "30m",
            "then": [ { "do": "volume.set", "with": { "percent": 30 } } ]
        },
        "evening": {
            "scope": "household",
            "when": { "time": "20:00" },
            "catch-up": "30m",
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        }
    });
    let mut written_later = rules.clone();
    // Written while the node was off: it makes up for nothing from before the node saw it.
    written_later["at-seven"] = json!({
        "scope": "household",
        "when": { "time": "19:00" },
        "catch-up": "6h",
        "then": [ { "do": "volume.set", "with": { "percent": 10 } } ]
    });
    let (config, written_later) = (config(rules), config(written_later));
    let mut core = start(&config);
    let kept = writes(&clock(&mut core, at(13, 0) + 1_000, true));
    let records: Vec<Record> = (kept.into_iter())
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == "schedules" => Some(Record { key, value }),
            _ => None,
        })
        .collect();
    assert_eq!(records.len(), 1);
    // The node is off from then until 20:10.
    let mut core = unclocked(&written_later);
    core.step(Input::Restored {
        collection: "schedules".into(),
        records: records.clone(),
    });
    assert_eq!(fired(&clock(&mut core, at(20, 10), true)), ["evening"]);

    // The same when the node reads the clock before the store's records arrive: the rule written meanwhile starts at
    // that first reading, the others from the record.
    let mut core = unclocked(&written_later);
    clock(&mut core, at(20, 10), true);
    let outputs = core.step(Input::Restored {
        collection: "schedules".into(),
        records,
    });
    assert_eq!(fired(&outputs), ["evening"]);
    assert_eq!(
        fired(&clock(&mut core, at(20, 11), true)),
        Vec::<String>::new()
    );
}

#[test]
fn an_action_goes_through_the_gate_for_the_stations_active_profile() {
    let config = config(json!({
        "a-quiet-evening": {
            "scope": "household",
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 25 } } ]
        },
        "b-evening": {
            "scope": "household",
            "when": { "time": "20:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 60 } } ]
        },
        "c-no-episodes-for-mia": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "types": ["episode"] } } ]
        },
        "d-an-episode-at-night": {
            "scope": "household",
            "when": { "time": "21:00" },
            "then": [ { "do": "play", "with": { "item": EPISODE } } ]
        }
    }));
    let mut core = start(&config);
    clock(&mut core, at(19, 59), true);
    // The window of the ceiling opens at the moment the schedule fires: the ceiling holds the action.
    let outputs = clock(&mut core, at(20, 0) + 1_000, true);
    assert_eq!(fired(&outputs), ["b-evening"]);
    assert_eq!(volumes(&outputs), [25]);
    assert!(outputs.contains(&Output::Event(Event::VolumeCapped {
        surface: None,
        output: output(),
        asked: 60,
        ceiling: 25,
        rule: Some(key("a-quiet-evening")),
    })));
    // Mia may not play episodes, and the rule acts for her.
    clock(&mut core, at(20, 59), true);
    let outputs = clock(&mut core, at(21, 0) + 1_000, true);
    assert_eq!(fired(&outputs), ["d-an-episode-at-night"]);
    assert_eq!(played(&outputs), None);
    assert!(outputs.contains(&Output::Event(Event::PlayRefused {
        surface: None,
        item: id(EPISODE),
        reason: Refusal::Restricted {
            rule: key("c-no-episodes-for-mia"),
            feedback: jukelet_core::rules::Feedback {
                badge: jukelet_core::rules::FeedbackBadge::Lock,
                say: Default::default(),
            },
        },
    })));
    // For Dad it plays.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    clock(&mut core, at(20, 59) + 24 * 60 * MINUTE, true);
    let outputs = clock(&mut core, at(21, 0) + 24 * 60 * MINUTE + 1_000, true);
    assert_eq!(played(&outputs).map(|(_, item)| item), Some(id(EPISODE)));
}

#[test]
fn a_rule_of_a_profile_fires_only_where_the_profile_is_active() {
    let config = config(json!({
        "dads-evening": {
            "scope": { "profile": "dad" },
            "when": { "time": "20:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        }
    }));
    let mut core = start(&config);
    clock(&mut core, at(19, 59), true);
    assert_eq!(
        fired(&clock(&mut core, at(20, 0), true)),
        Vec::<String>::new()
    );
}

#[test]
fn a_press_on_a_placement_sets_off_its_rules_after_the_press() {
    let config = config(json!({
        "song-quietly": {
            "scope": "household",
            "when": { "press": "home/song" },
            "then": [ { "do": "volume.set", "with": { "percent": 15 } } ]
        }
    }));
    let mut core = start(&config);
    let outputs = press(&mut core, SONG_KEY);
    assert_eq!(played(&outputs).map(|(_, item)| item), Some(id(SONG)));
    assert_eq!(fired(&outputs), ["song-quietly"]);
    assert_eq!(volumes(&outputs), [15]);
    assert_eq!(fired(&press(&mut core, UP_KEY)), Vec::<String>::new());
}

#[test]
fn a_switch_of_profile_sets_off_the_rules_of_the_profile_switched_to() {
    let config = config(json!({
        "dad-loud": {
            "scope": "household",
            "when": { "profile": "switched", "to": "dad" },
            "then": [ { "do": "volume.set", "with": { "percent": 70 } } ]
        },
        "any-switch": {
            "scope": "household",
            "when": { "profile": "switched" },
            "then": [ { "do": "playback.stop" } ]
        }
    }));
    let mut core = start(&config);
    play(&mut core, SONG_KEY);
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    assert_eq!(fired(&outputs), ["any-switch", "dad-loud"]);
    assert!(stopped(&outputs));
    assert_eq!(volumes(&outputs), [70]);
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    assert_eq!(fired(&outputs), ["any-switch"]);
}

#[test]
fn a_rule_switches_the_profile_and_rules_that_set_one_another_off_are_cut() {
    let config = config(json!({
        "a-to-mia": {
            "scope": "household",
            "when": { "profile": "switched", "to": "dad" },
            "then": [ { "do": "profile.switch", "with": { "profile": "mia" } } ]
        },
        "b-to-dad": {
            "scope": "household",
            "when": { "profile": "switched", "to": "mia" },
            "then": [ { "do": "profile.switch", "with": { "profile": "dad" } } ]
        }
    }));
    let mut core = start(&config);
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    // The first, set off by the switch asked for, and four more in a row; the sixth is cut.
    assert_eq!(
        fired(&outputs),
        ["a-to-mia", "b-to-dad", "a-to-mia", "b-to-dad", "a-to-mia"]
    );
    assert!(outputs.iter().any(|output| matches!(
        output,
        Output::Event(Event::ProfileSwitched {
            why: Switch::Rule,
            ..
        })
    )));
    assert!(outputs.contains(&Output::Event(Event::RuleChainCut {
        rule: key("b-to-dad"),
        station: key("hall"),
    })));
    assert!(logged(&outputs).iter().any(|entry| entry.what
        == rule_log::What::ChainCut {
            rule: key("b-to-dad"),
            station: key("hall"),
        }));
}

#[test]
fn rules_that_set_one_another_off_through_what_plays_are_cut_across_steps() {
    let config = config(json!({
        "a-song-then-episode": {
            "scope": "household",
            "when": { "playback": "started", "items": [SONG] },
            "then": [ { "do": "play", "with": { "item": EPISODE } } ]
        },
        "b-episode-then-song": {
            "scope": "household",
            "when": { "playback": "started", "items": [EPISODE] },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    let mut core = start(&config);
    let (_, mut outputs) = play(&mut core, SONG_KEY);
    let mut all = Vec::new();
    // Each start the output reports is its own step.
    for _ in 0..10 {
        all.extend(fired(&outputs));
        let Some((play, _)) = played(&outputs) else {
            break;
        };
        outputs = transport(&mut core, play, Transport::Playing);
    }
    assert_eq!(all.len(), 5, "{all:?}");
    assert!(outputs.contains(&Output::Event(Event::RuleChainCut {
        rule: key("b-episode-then-song"),
        station: key("hall"),
    })));
}

#[test]
fn a_schedule_written_later_makes_up_for_nothing_from_before_it_was_written() {
    let before = config(json!({}));
    let after = config(json!({
        "noon-and-a-half": {
            "scope": "household",
            "when": { "time": "12:30" },
            "catch-up": "6h",
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        }
    }));
    let mut core = start(&before);
    clock(&mut core, at(13, 0), true);
    core.step(Input::SetupChanged {
        setup: Box::new(setup(&after)),
    });
    assert_eq!(
        fired(&clock(&mut core, at(13, 1), true)),
        Vec::<String>::new()
    );
    // The next day it fires at its time.
    let tomorrow = at(12, 30) + 24 * 60 * MINUTE;
    clock(&mut core, tomorrow - MINUTE, true);
    assert_eq!(
        fired(&clock(&mut core, tomorrow + 1_000, true)),
        ["noon-and-a-half"]
    );
}

#[test]
fn playback_that_starts_ends_or_is_stopped_sets_off_the_rules_that_select_its_item() {
    let config = config(json!({
        "a-episode-started": {
            "scope": { "output": "speaker/one" },
            "when": { "playback": "started", "types": ["episode"] },
            "then": [ { "do": "volume.set", "with": { "percent": 30 } } ]
        },
        "b-song-ended": {
            "scope": "household",
            "when": { "playback": "ended", "items": [SONG] },
            "then": [ { "do": "volume.set", "with": { "percent": 10 } } ]
        },
        "c-stopped": {
            "scope": "household",
            "when": { "playback": "stopped" },
            "then": [ { "do": "volume.set", "with": { "percent": 40 } } ]
        }
    }));
    let mut core = start(&config);
    // The song starts: no rule selects it.
    let (song, outputs) = play(&mut core, SONG_KEY);
    assert_eq!(fired(&outputs), Vec::<String>::new());
    // It comes to its end by itself.
    core.step(Input::PositionChanged {
        output: output(),
        play: song,
        elapsed_ms: 180_000,
        duration_ms: Some(180_000),
    });
    assert_eq!(
        fired(&transport(&mut core, song, Transport::Stopped)),
        ["b-song-ended"]
    );
    // The episode becomes audible, and is then stopped.
    let (episode, outputs) = play(&mut core, EPISODE_KEY);
    assert_eq!(fired(&outputs), ["a-episode-started"]);
    assert_eq!(volumes(&outputs), [30]);
    core.step(Input::StopRequested {
        output: output(),
        user: jukelet_core::User::default(),
    });
    assert_eq!(
        fired(&transport(&mut core, episode, Transport::Stopped)),
        ["c-stopped"]
    );
    // The song is taken over midway on the speaker: that is no end.
    let (song, _) = play(&mut core, SONG_KEY);
    core.step(Input::PositionChanged {
        output: output(),
        play: song,
        elapsed_ms: 10_000,
        duration_ms: Some(180_000),
    });
    assert_eq!(
        fired(&transport(&mut core, song, Transport::Stopped)),
        ["c-stopped"]
    );
    // A press that plays something else stops what played.
    let (_, _) = play(&mut core, SONG_KEY);
    assert_eq!(fired(&press(&mut core, EPISODE_KEY)), ["c-stopped"]);
}

#[test]
fn a_timer_runs_out_in_the_time_services_time_and_survives_a_restart() {
    let config = config(json!({
        "a-sleep": {
            "scope": "household",
            "when": { "press": "home/song" },
            "then": [ { "do": "timer.start", "with": { "timer": "sleep", "after": "20m" } } ]
        },
        "b-stop": {
            "scope": "household",
            "when": { "timer": "sleep" },
            "then": [ { "do": "playback.stop" } ]
        },
        "c-cancel": {
            "scope": "household",
            "when": { "press": "home/up" },
            "then": [ { "do": "timer.cancel", "with": { "timer": "sleep" } } ]
        }
    }));
    let mut core = start(&config);
    let outputs = press(&mut core, SONG_KEY);
    let deadline_ms = NOON + 20 * MINUTE;
    assert!(outputs.contains(&Output::Event(Event::TimerStarted {
        station: key("hall"),
        timer: key("sleep"),
        deadline_ms,
    })));
    let records: Vec<Record> = (writes(&outputs).into_iter())
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == "timers" => Some(Record { key, value }),
            _ => None,
        })
        .collect();
    assert_eq!(
        fired(&clock(&mut core, NOON + 19 * MINUTE, true)),
        Vec::<String>::new()
    );
    let outputs = clock(&mut core, NOON + 20 * MINUTE + 1_000, true);
    assert!(outputs.contains(&Output::Event(Event::TimerRanOut {
        station: key("hall"),
        timer: key("sleep"),
    })));
    assert_eq!(fired(&outputs), ["b-stop"]);
    assert_eq!(
        logged(&outputs)[0].what,
        rule_log::What::TimerRanOut {
            station: key("hall"),
            timer: key("sleep"),
        }
    );

    // A restart: the timer kept runs out when its time has passed, also if the clock moved on further meanwhile.
    let mut core = unclocked(&config);
    core.step(Input::Restored {
        collection: "timers".into(),
        records,
    });
    let outputs = clock(&mut core, NOON + 40 * MINUTE, true);
    assert_eq!(fired(&outputs), ["b-stop"]);
    assert!(writes(&outputs).iter().any(|write| matches!(
        write,
        Write::Delete { collection, .. } if collection == "timers"
    )));

    // A timer cancelled does not run out.
    let mut core = start(&config);
    press(&mut core, SONG_KEY);
    let outputs = press(&mut core, UP_KEY);
    assert!(outputs.contains(&Output::Event(Event::TimerCancelled {
        station: key("hall"),
        timer: key("sleep"),
    })));
    assert_eq!(
        fired(&clock(&mut core, NOON + 30 * MINUTE, true)),
        Vec::<String>::new()
    );
}

#[test]
fn inactivity_counts_running_time_while_the_output_plays_and_a_press_starts_it_again() {
    let config = config(json!({
        "sleep": {
            "scope": { "station": "hall" },
            "when": { "inactivity": "20m" },
            "then": [ { "do": "playback.stop" } ]
        }
    }));
    let pass = |core: &mut Core, minutes: u32| {
        core.step(Input::TimePassed {
            millis: minutes * 60_000,
        })
    };
    let mut core = start(&config);
    // Nothing plays: the time does not count.
    assert_eq!(fired(&pass(&mut core, 30)), Vec::<String>::new());
    play(&mut core, SONG_KEY);
    assert_eq!(fired(&pass(&mut core, 15)), Vec::<String>::new());
    // A press starts the count again.
    press(&mut core, UP_KEY);
    assert_eq!(fired(&pass(&mut core, 15)), Vec::<String>::new());
    let outputs = pass(&mut core, 5);
    assert_eq!(fired(&outputs), ["sleep"]);
    assert!(stopped(&outputs));
    // It fires once until someone presses a key again, also when the configuration is applied again.
    assert!(!core.waits(), "nothing counts once it fired");
    core.step(Input::SetupChanged {
        setup: Box::new(setup(&config)),
    });
    assert_eq!(fired(&pass(&mut core, 30)), Vec::<String>::new());
}

#[test]
fn inactivity_asks_for_running_time_while_it_counts() {
    let config = config(json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "20m" },
            "then": [ { "do": "volume.step", "with": { "by": -10 } } ]
        }
    }));
    let mut core = start(&config);
    assert!(!core.waits(), "nothing plays");
    play(&mut core, SONG_KEY);
    assert!(
        core.waits(),
        "the output plays and the rule has yet to fire"
    );
}

#[test]
fn what_played_before_a_stop_does_not_count_towards_what_plays_next() {
    let config = config(json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "20m" },
            "then": [ { "do": "playback.stop" } ]
        },
        "radio-at-one": {
            "scope": "household",
            "when": { "time": "13:00" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    let pass = |core: &mut Core, minutes: u32| {
        core.step(Input::TimePassed {
            millis: minutes * 60_000,
        })
    };
    let mut core = start(&config);
    let (play, _) = play(&mut core, SONG_KEY);
    pass(&mut core, 15);
    // Stopped through the API, with no key pressed.
    core.step(Input::StopRequested {
        output: output(),
        user: jukelet_core::User::default(),
    });
    transport(&mut core, play, Transport::Stopped);
    clock(&mut core, at(12, 59), true);
    let outputs = clock(&mut core, at(13, 0) + 1_000, true);
    assert_eq!(fired(&outputs), ["radio-at-one"]);
    let (play, _) = played(&outputs).expect("the rule plays");
    transport(&mut core, play, Transport::Playing);
    assert_eq!(fired(&pass(&mut core, 6)), Vec::<String>::new());
    assert_eq!(fired(&pass(&mut core, 14)), ["sleep"]);
}

/// What a rule plays is a session that the rule started, with no surface (ADR 0014). A rule of the household names no
/// profile, so it belongs to the household's profile (F-SES-9).
#[test]
fn a_rule_s_play_is_a_session_the_rule_started() {
    let config = config(json!({
        "song-at-one": {
            "scope": "household",
            "when": { "time": "13:00" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    let mut core = start(&config);
    clock(&mut core, at(12, 59), true);
    let outputs = clock(&mut core, at(13, 0) + 1_000, true);
    assert_eq!(fired(&outputs), ["song-at-one"]);
    let session = core.session(&output()).expect("the rule plays");
    assert_eq!(
        (session.origin, session.surface, session.owner),
        (
            SessionOrigin::Rule {
                rule: key("song-at-one")
            },
            None,
            key("household")
        )
    );
}

/// What a rule plays is in the history of the profile it plays for as started by the rule (F-STAT-2): here Mia's, whose
/// rule it is.
#[test]
fn a_rule_s_play_is_in_the_history_as_the_rule_s() {
    let mut written = document(json!({
        "song-at-one": {
            "scope": { "profile": "mia" },
            "when": { "time": "13:00" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    written["household"] = json!({ "history": true });
    let config =
        validate(&serde_json::from_value(written).unwrap()).expect("the document is valid");
    let mut core = start(&config);
    clock(&mut core, at(12, 59), true);
    let (play, _) = played(&clock(&mut core, at(13, 0) + 1_000, true)).expect("the rule plays");
    let entries: Vec<history::Entry> = writes(&transport(&mut core, play, Transport::Playing))
        .into_iter()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == "history/mia" => {
                Some(serde_json::from_slice(&entry).unwrap())
            }
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            &entries[..],
            [history::Entry { what: history::What::Started { origin: history::Origin::Rule(rule), .. }, .. }]
                if *rule == key("song-at-one")
        ),
        "{entries:?}"
    );
}

#[test]
fn a_schedule_on_some_days_finds_the_last_of_its_days_that_was_missed() {
    let config = config(json!({
        "friday": {
            "scope": "household",
            "when": { "time": "20:00", "days": ["fri"] },
            "catch-up": "30m",
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        }
    }));
    let mut core = start(&config);
    // From Thursday noon to Saturday at 21:00: Friday's moment was missed, Saturday's is not one of its days.
    let saturday = at(21, 0) + 2 * 24 * 60 * MINUTE;
    let outputs = clock(&mut core, saturday, true);
    assert!(outputs.contains(&Output::Event(Event::ScheduleSkipped {
        rule: key("friday"),
        at_ms: at(20, 0) + 24 * 60 * MINUTE,
        why: Skipped::Late,
    })));
}

#[test]
fn inactivity_whose_condition_does_not_hold_yet_fires_once_it_holds() {
    let config = config(json!({
        "sleep": {
            "scope": "household",
            "when": { "inactivity": "20m" },
            "if": { "time-between": ["19:00", "07:00"] },
            "then": [ { "do": "playback.stop" } ]
        }
    }));
    let mut core = start(&config);
    clock(&mut core, at(18, 30), true);
    play(&mut core, SONG_KEY);
    let outputs = core.step(Input::TimePassed {
        millis: 25 * 60_000,
    });
    assert_eq!(fired(&outputs), Vec::<String>::new());
    assert!(core.waits(), "it counts on");
    let outputs = clock(&mut core, at(19, 1), true);
    assert_eq!(fired(&outputs), ["sleep"]);
    assert!(stopped(&outputs));
}

#[test]
fn a_rules_play_of_what_already_plays_goes_on_from_where_it_is() {
    // Mia's rule, so that what it plays is Mia's, as what her press plays is.
    let config = config(json!({
        "song-again": {
            "scope": { "profile": "mia" },
            "when": { "press": "home/up" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    let mut core = start(&config);
    let (play, _) = play(&mut core, SONG_KEY);
    // The progress keeps the first position; the second is where the session is, which is not kept yet.
    for elapsed_ms in [90_000, 100_000] {
        core.step(Input::PositionChanged {
            output: output(),
            play,
            elapsed_ms,
            duration_ms: Some(600_000),
        });
    }
    let outputs = press(&mut core, UP_KEY);
    let start = outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { start_ms, .. }) => Some(*start_ms),
        _ => None,
    });
    assert_eq!(start, Some(100_000));
}

/// A rule that names no profile and that a press sets off plays for the station's active profile (ADR 0043): its play
/// of what Mia's press plays starts it where she is in it. One that says `household` plays for the household's
/// profile: it starts the item where that profile left it, as a session of its own.
#[test]
fn a_rule_a_press_sets_off_goes_on_with_what_the_active_profile_plays() {
    for (with, start_ms, owner) in [
        (json!({ "item": SONG }), 100_000, "mia"),
        (
            json!({ "item": SONG, "profile": "household" }),
            0,
            "household",
        ),
    ] {
        let config = config(json!({
            "song-again": {
                "scope": "household",
                "when": { "press": "home/up" },
                "then": [ { "do": "play", "with": with.clone() } ]
            }
        }));
        let mut core = start(&config);
        let (play, _) = play(&mut core, SONG_KEY);
        core.step(Input::PositionChanged {
            output: output(),
            play,
            elapsed_ms: 100_000,
            duration_ms: Some(600_000),
        });
        let outputs = press(&mut core, UP_KEY);
        let start = outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::Play { start_ms, .. }) => Some(*start_ms),
            _ => None,
        });
        assert_eq!(start, Some(start_ms), "{with} {outputs:?}");
        let (again, _) = played(&outputs).expect("the rule plays the song");
        transport(&mut core, again, Transport::Playing);
        let session = core.session(&output()).expect("the song plays");
        assert_eq!(session.owner, key(owner), "{with}");
    }
}

#[test]
fn a_session_an_announcement_interrupted_is_stopped_for_the_rules_when_it_ends() {
    let config = config(json!({
        "after-a-stop": {
            "scope": "household",
            "when": { "playback": "stopped" },
            "then": [ { "do": "volume.set", "with": { "percent": 10 } } ]
        }
    }));
    let mut core = start(&config);
    core.step(Input::OutputAnnounces {
        output: output(),
        strategies: Strategies {
            native_overlay: false,
            duck: false,
            pause_resume: true,
            when_silent: true,
        },
    });
    play(&mut core, SONG_KEY);
    core.step(Input::Announce {
        request: Request {
            output: output(),
            clip: Clip {
                forms: vec![Form::HttpStream {
                    scheme: Scheme::Http,
                    url: "//node.example/chime.wav".into(),
                    encoding: Encoding::default(),
                    live: false,
                }],
                title: "chime".into(),
            },
            kind: "chime".into(),
            priority: 1,
            within_ms: 10_000,
            surface: None,
        },
    });
    let outputs = core.step(Input::StopRequested {
        output: output(),
        user: jukelet_core::User::default(),
    });
    assert_eq!(fired(&outputs), ["after-a-stop"]);
}

#[test]
fn where_a_rules_action_left_a_session_is_kept_with_the_step() {
    let config = config(json!({
        "episode-instead": {
            "scope": "household",
            "when": { "press": "home/up" },
            "then": [ { "do": "play", "with": { "item": EPISODE } } ]
        }
    }));
    let mut core = start(&config);
    let (play, _) = play(&mut core, EPISODE_KEY);
    for elapsed_ms in [90_000, 100_000] {
        core.step(Input::PositionChanged {
            output: output(),
            play,
            elapsed_ms,
            duration_ms: Some(600_000),
        });
    }
    // The rule plays the episode again; the session it replaces left it at 100 s.
    let outputs = press(&mut core, UP_KEY);
    assert!(
        writes(&outputs).iter().any(|write| matches!(
            write,
            Write::Put { collection, value, .. }
                if collection == "progress" && String::from_utf8_lossy(value).contains("100000")
        )),
        "{:?}",
        writes(&outputs)
    );
}

/// The entries the step appends to the rule log (D104).
fn logged(outputs: &[Output]) -> Vec<rule_log::Entry> {
    (writes(outputs).into_iter())
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == rule_log::JOURNAL => {
                Some(serde_json::from_slice(&entry).expect("an entry of the rule log"))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_rule_log_keeps_what_the_rules_did_with_the_time_and_its_confidence() {
    use jukelet_core::rule_log::{Command, Entry, Outcome, Reason, What};
    use jukelet_core::time::Confidence;
    let config = config(json!({
        "a-quiet-evening": {
            "scope": "household",
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 25 } } ]
        },
        "b-evening": {
            "scope": "household",
            "when": { "time": "20:00" },
            "then": [
                { "do": "volume.set", "with": { "percent": 60 } },
                { "do": "play", "with": { "item": EPISODE } }
            ]
        },
        "c-no-episodes-for-mia": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "types": ["episode"] } } ]
        },
        "d-at-nine": {
            "scope": "household",
            "when": { "time": "21:00" },
            "then": [ { "do": "volume.set", "with": { "percent": 10 } } ]
        }
    }));
    let (hall, evening) = (key("hall"), key("b-evening"));
    let mut core = start(&config);
    assert_eq!(logged(&clock(&mut core, at(19, 59), true)), []);
    let entry = |at_ms: u64, confidence: Confidence, what: What| Entry {
        at: Some(at_ms),
        confidence: Some(confidence),
        what,
    };
    // A rule fires: its actions are held to a ceiling and refused by another rule.
    let now = at(20, 0) + 1_000;
    assert_eq!(
        logged(&clock(&mut core, now, true)),
        [
            entry(
                now,
                Confidence::Trusted,
                What::Fired {
                    rule: evening.clone(),
                    station: hall.clone()
                }
            ),
            entry(
                now,
                Confidence::Trusted,
                What::Acted {
                    rule: evening.clone(),
                    station: hall.clone(),
                    action: "volume.set".into(),
                    outcome: Outcome::Held {
                        to: 25,
                        rule: Some(key("a-quiet-evening"))
                    },
                    scene: None,
                    steps: Vec::new(),
                }
            ),
            entry(
                now,
                Confidence::Trusted,
                What::Acted {
                    rule: evening.clone(),
                    station: hall.clone(),
                    action: "play".into(),
                    outcome: Outcome::Refused {
                        reason: Reason::Restricted,
                        rule: Some(key("c-no-episodes-for-mia"))
                    },
                    scene: None,
                    steps: Vec::new(),
                }
            ),
        ]
    );
    // A press a rule restricts.
    assert_eq!(
        logged(&press(&mut core, EPISODE_KEY)),
        [entry(
            now,
            Confidence::Trusted,
            What::Restricted {
                rule: key("c-no-episodes-for-mia"),
                station: hall.clone(),
                command: Command::Play { item: id(EPISODE) },
            }
        )]
    );
    // A schedule skipped under an uncertain time says so with the uncertain time.
    let later = at(21, 0) + 1_000;
    let outputs = clock(&mut core, later, false);
    assert_eq!(
        logged(&outputs),
        [entry(
            later,
            Confidence::Uncertain,
            What::ScheduleSkipped {
                rule: key("d-at-nine"),
                moment: at(21, 0),
                why: Skipped::Uncertain,
            }
        )]
    );
}

#[test]
fn the_rule_log_says_a_timer_that_could_not_start_before_any_clock() {
    use jukelet_core::rule_log::{Entry, Outcome, Reason, What};
    let config = config(json!({
        "sleep-after-a-song": {
            "scope": "household",
            "when": { "press": "home/song" },
            "then": [ { "do": "timer.start", "with": { "timer": "sleep", "after": "20m" } } ]
        }
    }));
    let mut core = unclocked(&config);
    let entries = logged(&press(&mut core, SONG_KEY));
    assert_eq!(
        entries.last(),
        Some(&Entry {
            at: None,
            confidence: None,
            what: What::Acted {
                rule: key("sleep-after-a-song"),
                station: key("hall"),
                action: "timer.start".into(),
                outcome: Outcome::Refused {
                    reason: Reason::NoClock,
                    rule: None
                },
                scene: None,
                steps: Vec::new(),
            },
        })
    );
}

#[test]
fn the_rule_log_says_what_an_action_could_not_do() {
    use jukelet_core::rule_log::{Outcome, Reason, What};
    let config = config(json!({
        "cancel-and-switch": {
            "scope": "household",
            "when": { "press": "home/up" },
            "then": [
                { "do": "timer.cancel", "with": { "timer": "sleep" } },
                { "do": "profile.switch", "with": { "profile": "guest" } }
            ]
        }
    }));
    let mut core = start(&config);
    let outcomes: Vec<Outcome> = (logged(&press(&mut core, UP_KEY)).into_iter())
        .filter_map(|entry| match entry.what {
            What::Acted { outcome, .. } => Some(outcome),
            _ => None,
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            Outcome::Refused {
                reason: Reason::NotRunning,
                rule: None
            },
            Outcome::Refused {
                reason: Reason::Unselectable,
                rule: None
            },
        ]
    );
}

#[test]
fn a_restricted_press_comes_before_the_rules_it_sets_off_in_the_log() {
    use jukelet_core::rule_log::What;
    let config = config(json!({
        "no-episodes": {
            "scope": "household",
            "then": [ { "restrict": { "play": "deny", "types": ["episode"] } } ]
        },
        "quiet-after-an-episode": {
            "scope": "household",
            "when": { "press": "home/episode" },
            "then": [ { "do": "volume.set", "with": { "percent": 20 } } ]
        }
    }));
    let mut core = start(&config);
    let kinds: Vec<&str> = (logged(&press(&mut core, EPISODE_KEY)).iter())
        .map(|entry| match entry.what {
            What::Restricted { .. } => "restricted",
            What::Fired { .. } => "fired",
            What::Acted { .. } => "acted",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["restricted", "fired", "acted"]);
}

/// A rule of the clock, at a time of day or when a timer runs out, does not play an item whose source does not let it
/// play by itself at a set time (`no-alarm`, ADR 0015, S-29): the rule log says so and nothing plays. A rule that a
/// press sets off plays it, and a configuration is told which rules would be refused (row D6, D204).
#[test]
fn a_rule_of_the_clock_does_not_play_an_item_flagged_no_alarm() {
    use jukelet_core::rule_log::{Outcome, Reason, What};
    let config = config(json!({
        "nap": {
            "scope": "household",
            "when": { "press": "home/episode" },
            "then": [ { "do": "timer.start", "with": { "timer": "nap", "after": "20m" } } ]
        },
        "song-after-nap": {
            "scope": "household",
            "when": { "timer": "nap" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        },
        "song-on-up": {
            "scope": "household",
            "when": { "press": "home/up" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        },
        "wake-up": {
            "scope": "household",
            "when": { "time": "12:30" },
            "then": [ { "do": "play", "with": { "item": SONG } } ]
        }
    }));
    let mut flagged = setup(&config);
    flagged.items[0].policy.no_alarm = true;
    let mut core = Core::new(flagged);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    clock(&mut core, NOON, true);
    assert_eq!(
        core.alarms(&config.rules),
        [
            (key("song-after-nap"), id(SONG)),
            (key("wake-up"), id(SONG))
        ]
    );

    let refused = |outputs: &[Output], rule: &str| {
        assert_eq!(played(outputs), None, "{outputs:?}");
        assert!(
            outputs.contains(&Output::Event(Event::PlayRefused {
                surface: None,
                item: id(SONG),
                reason: Refusal::NoAlarm { rule: key(rule) },
            })),
            "{outputs:?}"
        );
        assert!(
            logged(outputs).iter().any(|entry| entry.what
                == What::Acted {
                    rule: key(rule),
                    station: key("hall"),
                    action: "play".into(),
                    outcome: Outcome::Refused {
                        reason: Reason::NoAlarm,
                        rule: None
                    },
                    scene: None,
                    steps: Vec::new(),
                }),
            "{outputs:?}"
        );
    };
    refused(&clock(&mut core, at(12, 30) + 1_000, true), "wake-up");
    let (episode, _) = play(&mut core, EPISODE_KEY);
    transport(&mut core, episode, Transport::Stopped);
    refused(
        &clock(&mut core, at(12, 30) + 21 * MINUTE, true),
        "song-after-nap",
    );
    assert_eq!(
        played(&press(&mut core, UP_KEY)).map(|(_, item)| item),
        Some(id(SONG))
    );
}

/// The core of [`a_rule_of_the_clock_does_not_play_an_item_flagged_no_alarm`]'s kind: the song flagged `no-alarm`,
/// the speaker attached, the deck at the hall, the clock at noon, with the scenes given beside the rules.
fn flagged(rules: Json, scenes: Json) -> (Config, Core) {
    let mut written = document(rules);
    written["scenes"] = scenes;
    let config =
        validate(&serde_json::from_value(written).unwrap()).expect("the document is valid");
    let mut setup = setup(&config);
    setup.items[0].policy.no_alarm = true;
    let mut core = Core::new(setup);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    clock(&mut core, NOON, true);
    (config, core)
}

/// Whether the outputs refuse the song to the rule as an alarm, and play nothing.
fn refused_as_alarm(outputs: &[Output], rule: &str) -> bool {
    played(outputs).is_none()
        && outputs.contains(&Output::Event(Event::PlayRefused {
            surface: None,
            item: id(SONG),
            reason: Refusal::NoAlarm { rule: key(rule) },
        }))
}

/// A chain of rules that the clock set off does not play a `no-alarm` item further down: through a switch of profile
/// within the step, and through what the clock's rule started, once the output reports that it plays (found by the
/// review of D204).
#[test]
fn a_chain_the_clock_set_off_does_not_play_an_item_flagged_no_alarm() {
    let (_, mut core) = flagged(
        json!({
            "dad-at-half-past": {
                "scope": "household",
                "when": { "time": "12:30" },
                "then": [ { "do": "profile.switch", "with": { "profile": "dad" } } ]
            },
            "song-for-dad": {
                "scope": "household",
                "when": { "profile": "switched", "to": "dad" },
                "then": [ { "do": "play", "with": { "item": SONG } } ]
            }
        }),
        json!({}),
    );
    let outputs = clock(&mut core, at(12, 30) + 1_000, true);
    assert_eq!(fired(&outputs), ["dad-at-half-past", "song-for-dad"]);
    assert!(refused_as_alarm(&outputs, "song-for-dad"), "{outputs:?}");

    let (_, mut core) = flagged(
        json!({
            "episode-at-half-past": {
                "scope": "household",
                "when": { "time": "12:30" },
                "then": [ { "do": "play", "with": { "item": EPISODE } } ]
            },
            "song-after-episode": {
                "scope": "household",
                "when": { "playback": "started", "items": [EPISODE] },
                "then": [ { "do": "play", "with": { "item": SONG } } ]
            }
        }),
        json!({}),
    );
    let (episode, item) =
        played(&clock(&mut core, at(12, 30) + 1_000, true)).expect("the episode plays");
    assert_eq!(item, id(EPISODE));
    let outputs = transport(&mut core, episode, Transport::Playing);
    assert_eq!(fired(&outputs), ["song-after-episode"]);
    assert!(
        refused_as_alarm(&outputs, "song-after-episode"),
        "{outputs:?}"
    );

    // The same chain set off by a press plays the song.
    let (_, mut core) = flagged(
        json!({
            "episode-on-up": {
                "scope": "household",
                "when": { "press": "home/up" },
                "then": [ { "do": "play", "with": { "item": EPISODE } } ]
            },
            "song-after-episode": {
                "scope": "household",
                "when": { "playback": "started", "items": [EPISODE] },
                "then": [ { "do": "play", "with": { "item": SONG } } ]
            }
        }),
        json!({}),
    );
    let (episode, _) = played(&press(&mut core, UP_KEY)).expect("the episode plays");
    let outputs = transport(&mut core, episode, Transport::Playing);
    assert_eq!(played(&outputs).map(|(_, item)| item), Some(id(SONG)));
}

/// A scene's step that plays a `no-alarm` item is refused to a rule of the clock, and the item is among what a
/// configuration with the rule is told of (D204).
#[test]
fn a_scene_of_a_rule_of_the_clock_does_not_play_an_item_flagged_no_alarm() {
    use jukelet_core::rule_log::{Outcome, Reason, Step, What};
    let (config, mut core) = flagged(
        json!({
            "morning": {
                "scope": "household",
                "when": { "time": "12:30" },
                "then": [ { "do": "scene.run", "with": { "scene": "wake" } } ]
            }
        }),
        json!({ "wake": { "steps": [
            { "do": "volume.set", "with": { "percent": 20 } },
            { "do": "play", "with": { "item": SONG } }
        ] } }),
    );
    assert_eq!(core.alarms(&config.rules), [(key("morning"), id(SONG))]);
    let outputs = clock(&mut core, at(12, 30) + 1_000, true);
    assert!(refused_as_alarm(&outputs, "morning"), "{outputs:?}");
    let steps = (logged(&outputs).into_iter())
        .find_map(|entry| match entry.what {
            What::Acted { steps, .. } if !steps.is_empty() => Some(steps),
            _ => None,
        })
        .expect("the scene is logged");
    assert_eq!(
        steps.last(),
        Some(&Step {
            action: "play".into(),
            outcome: Outcome::Refused {
                reason: Reason::NoAlarm,
                rule: None
            },
        })
    );
}

/// What D204 leaves open: a trigger of inactivity fires after a lapse of time without a press, and is not one of the
/// clock's (`time`, `timer`), so its rule plays a `no-alarm` item (found by the review of D204; the question is the
/// owner's, row D6).
#[test]
fn a_rule_of_inactivity_plays_an_item_flagged_no_alarm() {
    let (_, mut core) = flagged(
        json!({
            "song-when-quiet": {
                "scope": { "station": "hall" },
                "when": { "inactivity": "20m" },
                "then": [ { "do": "play", "with": { "item": SONG } } ]
            }
        }),
        json!({}),
    );
    play(&mut core, EPISODE_KEY);
    let outputs = core.step(Input::TimePassed {
        millis: 20 * 60_000,
    });
    assert_eq!(fired(&outputs), ["song-when-quiet"]);
    assert_eq!(played(&outputs).map(|(_, item)| item), Some(id(SONG)));
}

#[test]
fn a_timer_is_named_by_a_word_or_by_a_pack_s_namespace_and_a_word() {
    let rules = |timer: &str| {
        json!({
            "start": { "scope": "household", "when": { "time": "20:00" }, "then": [ { "do": "timer.start", "with": { "timer": timer, "after": "20m" } } ] },
            "end": { "scope": "household", "when": { "timer": timer }, "then": [ { "do": "playback.stop" } ] },
        })
    };
    assert_eq!(problems(rules("sleep")), []);
    assert_eq!(problems(rules("classic-tales/sleep")), []);
    let named = "a timer is named by one lower-case word, or a pack's by its namespace and one, as \
                 `classic-tales/sleep`; found 'Nap Time'";
    assert_eq!(
        problems(rules("Nap Time")),
        [
            ("rules.end.when.timer".to_string(), named.to_string()),
            (
                "rules.start.then.0.with.timer".to_string(),
                named.to_string()
            ),
        ]
    );
}
