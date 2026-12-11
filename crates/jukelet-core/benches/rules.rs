//! The command gate with many rules (ADR 0009, row B1 of 0.3, `docs/architecture/performance-budgets.md`).
//!
//! Every command that plays is checked against the rules: the core finds the restrictions that apply to the command's
//! context and checks the item against every `play: deny`, and it settles the ceilings of the volume keys at the end of
//! every step. This measures a press on a tile that plays, from the press to the play effect, which is the whole step
//! of the core, in a household of 200 rules: each with a scope that binds the press, a condition of `all`, `any`,
//! `not` and windows of the time of day three levels deep, and a `play: deny` of 50 items and two types that the item
//! pressed is not among, or a `volume.max`, so that the gate evaluates every rule and finds nothing to refuse. The same
//! press without rules is measured beside it, and with 100 rules with triggers besides (row B2, D100): a press on one
//! of the tiles with the condition of the others, which sets its `volume.set` off where the condition holds, a
//! schedule of the time of day, which the end of every step looks at, and a playback event with an item filter.
//!
//! The run fails if the 95th percentile exceeds the budget of a command accept for the Full variant; the table is the
//! result worth reading.
//!
//! ```sh
//! cargo bench -p jukelet-core --bench rules
//! ```

use jukelet_core::config::{Config, Document, validate};
use jukelet_core::time::Reading;
use jukelet_core::{Core, Effect, Input, Output, Setup, StationSetup, SurfaceId};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Map, Value as Json, json};
use std::hint::black_box;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The command accept of the Full variant, 95th percentile.
const COMMAND_ACCEPT: Duration = Duration::from_millis(50);
const TILES: usize = 32;
const RULES: usize = 200;
const TRIGGERED: usize = 100;
const DENIED_ITEMS: usize = 50;
const SAMPLES: usize = 2000;
const DECK: SurfaceId = SurfaceId(1);
/// 2026-12-03 12:00 in Warsaw.
const NOON: u64 = 1_796_295_600_000;

fn item(name: &str) -> ItemId {
    ItemId::derive(&"bench".parse::<Slug>().unwrap(), name)
}

/// The condition of the rule `index`: windows of the time of day under `all`, `any` and `not`, three levels deep. Those of
/// every other group of four hold at noon, so that rules of both kinds apply.
fn condition(index: usize) -> Json {
    let window = |from: &str, to: &str| json!({ "time-between": [from, to] });
    let holds = json!({ "all": [
        { "any": [ window("08:00", "18:00"), { "not": window("11:00", "13:00") } ] },
        { "not": { "all": [ window("20:00", "07:00"), window("21:00", "06:00") ] } }
    ] });
    match (index / 4) % 2 {
        0 => holds,
        _ => json!({ "not": holds }),
    }
}

fn document(rules: usize, triggered: usize) -> Document {
    let mut placements = Map::new();
    for tile in 0..TILES {
        let id = item(&format!("tile-{tile}"));
        placements.insert(
            format!("tile-{tile}"),
            json!({ "order": tile, "item": id.to_string() }),
        );
    }
    let scopes = [
        json!("household"),
        json!({ "profile": "a" }),
        json!({ "station": "hall" }),
        json!({ "output": "speaker/one" }),
    ];
    let mut written = Map::new();
    for index in 0..rules {
        let restriction = match index % 4 {
            3 => json!({ "volume.max": 60 + index % 40 }),
            _ => {
                let denied: Vec<String> = (0..DENIED_ITEMS)
                    .map(|denied| item(&format!("denied-{index}-{denied}")).to_string())
                    .collect();
                json!({ "play": "deny", "items": denied, "types": ["episode", "podcast"] })
            }
        };
        written.insert(
            format!("rule-{index:03}"),
            json!({
                "scope": scopes[index % scopes.len()],
                "if": condition(index),
                "then": [ { "restrict": restriction } ]
            }),
        );
    }
    for index in 0..triggered {
        let (when, then) = match index % 3 {
            0 => (
                json!({ "press": format!("home/tile-{}", index % TILES) }),
                json!({ "do": "volume.set", "with": { "percent": 30 } }),
            ),
            1 => (
                json!({ "time": "20:00" }),
                json!({ "do": "volume.set", "with": { "percent": 20 } }),
            ),
            _ => {
                let items: Vec<String> = (0..DENIED_ITEMS)
                    .map(|selected| item(&format!("selected-{index}-{selected}")).to_string())
                    .collect();
                (
                    json!({ "playback": "stopped", "items": items }),
                    json!({ "do": "playback.stop" }),
                )
            }
        };
        written.insert(
            format!("trigger-{index:03}"),
            json!({
                "scope": scopes[index % scopes.len()],
                "if": condition(index),
                "when": when,
                "then": [ then ]
            }),
        );
    }
    let document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "a" } },
        "profiles": { "a": { "name": "A", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": placements } },
        "rules": written,
    });
    serde_json::from_value(document).unwrap()
}

fn output() -> ConfigKey {
    "speaker/one".parse().unwrap()
}

fn core(config: &Config) -> Core {
    let items = (0..TILES)
        .map(|tile| Item {
            id: item(&format!("tile-{tile}")),
            title: format!("Tile {tile}"),
            forms: vec![Form::HttpStream {
                scheme: Scheme::Http,
                url: format!("http://files.example/{tile}.mp3"),
                encoding: Encoding::default(),
                live: false,
            }],
            item_type: Some(ItemType::Track),
            has_children: false,
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        })
        .collect();
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items,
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
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: 1_000,
            unix_ms: NOON,
            synchronised: true,
            offset_s: 3600,
        },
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
        percent: 30,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 8).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    core
}

/// Presses the tiles in turn, each a play of another item, and times every step after as many presses unmeasured.
fn measure(core: &mut Core) -> Vec<Duration> {
    for sample in 0..SAMPLES {
        black_box(core.step(Input::KeyPressed {
            surface: DECK,
            key: sample % TILES,
        }));
    }
    let mut samples = Vec::with_capacity(SAMPLES);
    for sample in 0..SAMPLES {
        let key = sample % TILES;
        let started = Instant::now();
        let outputs = black_box(core.step(Input::KeyPressed { surface: DECK, key }));
        samples.push(started.elapsed());
        assert!(
            (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. }))),
            "every press plays"
        );
    }
    samples.sort();
    samples
}

fn percentile(samples: &[Duration], percent: usize) -> Duration {
    samples[(samples.len() * percent / 100).min(samples.len() - 1)]
}

fn main() -> ExitCode {
    println!(
        "A press that plays, from the press to the play effect, {SAMPLES} times, with {RULES} rules of {DENIED_ITEMS} \
         denied items each, with {TRIGGERED} rules with triggers besides, and without rules; times in milliseconds.\n"
    );
    println!("| Metric | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|");
    let mut over = false;
    for (name, rules, triggered) in [
        ("Press, no rules", 0, 0),
        ("Press, 200 rules", RULES, 0),
        ("Press, 200 rules and 100 triggers", RULES, TRIGGERED),
    ] {
        let config = validate(&document(rules, triggered)).expect("the document is valid");
        assert_eq!(config.rules.iter().count(), rules + triggered);
        let mut core = core(&config);
        let station = &config.stations[0].key;
        let explained = (core.explain_rules(station, &"a".parse().unwrap(), None)).unwrap();
        // Half the rules hold at noon: the gate evaluates them all, and a ceiling of a rule holds.
        assert_eq!(explained.applying.len(), rules / 2);
        assert_eq!(explained.ceiling_rule.is_some(), rules > 0);
        let samples = measure(&mut core);
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {:.4} | {:.4} | {:.4} | {:.0} |",
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(COMMAND_ACCEPT)
        );
        over |= p95 > COMMAND_ACCEPT;
    }
    if over {
        println!("\n**A 95th percentile above exceeds its budget on this machine.**");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
