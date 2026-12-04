//! The behaviour cascade on a full screen (ADR 0010, `docs/architecture/performance-budgets.md`).
//!
//! A screen of 32 tiles resolves several behaviours per tile when it is shown, so resolution is part of a screen
//! transition. This measures resolving four behaviours for each of the 32 placements of a screen, for one
//! profile, in a configuration that sets a value of every behaviour at every rung the context reaches, for that
//! profile and another, on 20 screens and 640 items. It measures [`Behaviours::value`], which a screen's tiles
//! use, and [`Behaviours::resolve`], which says where the value comes from as well.
//!
//! The run fails if the 95th percentile exceeds the budget of the warm screen transition for the Full variant,
//! which the whole transition has to fit in; the table is the result worth reading.
//!
//! ```sh
//! cargo bench -p jukelet-core --bench behaviours
//! ```

use jukelet_core::behaviour::{
    BehaviourKey, Behaviours, Context, Definition, Definitions, Kind, Places, Value,
};
use jukelet_core::config::{Document, validate_with};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::ItemType;
use serde_json::{Map, Value as Json, json};
use std::hint::black_box;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The warm screen transition of the Full variant for 32 tiles, 95th percentile.
const WARM_TRANSITION: Duration = Duration::from_millis(300);
const TILES: usize = 32;
const SCREENS: usize = 20;
const SAMPLES: usize = 2000;
const BEHAVIOURS: [&str; 4] = [
    "bench.on-enter",
    "bench.next",
    "bench.hidden",
    "bench.label",
];

fn definitions() -> Definitions {
    let choice = |key: &str, words: &[&str]| Definition {
        key: key.parse().unwrap(),
        kind: Kind::OneOf(words.iter().map(|word| word.to_string()).collect()),
        default: Value::Text(words[0].into()),
        applies_to: vec![],
        places: Places::EVERYWHERE,
    };
    Definitions::default()
        .with(choice("bench.on-enter", &["list", "play"]))
        .with(choice(
            "bench.next",
            &["none", "container", "series", "shuffle"],
        ))
        .with(Definition {
            key: "bench.hidden".parse().unwrap(),
            kind: Kind::Boolean,
            default: Value::Boolean(false),
            applies_to: vec![],
            places: Places::EVERYWHERE,
        })
        .with(Definition {
            key: "bench.label".parse().unwrap(),
            kind: Kind::Text,
            default: Value::Text(String::new()),
            applies_to: vec![],
            places: Places::EVERYWHERE,
        })
}

fn item(screen: usize, tile: usize) -> ItemId {
    ItemId::derive(
        &"bench".parse::<Slug>().unwrap(),
        &format!("{screen}/{tile}"),
    )
}

/// Values of every behaviour for everyone and for the profiles `a` and `b`.
fn values() -> Json {
    let mut values = Map::new();
    for (index, behaviour) in BEHAVIOURS.into_iter().enumerate() {
        let value = match index {
            2 => json!(true),
            3 => json!("A label"),
            1 => json!("series"),
            _ => json!("play"),
        };
        values.insert(behaviour.into(), value);
    }
    let values = Json::Object(values);
    let mut audience = values.clone();
    audience["profiles"] = json!({ "a": values.clone(), "b": values.clone() });
    audience
}

fn document() -> Document {
    let values = values();
    let mut plain = values.clone();
    plain.as_object_mut().unwrap().remove("profiles");
    let mut typed = plain.clone();
    for item_type in ItemType::ALL {
        typed[item_type.as_str()] = plain.clone();
    }
    let mut screens = Map::new();
    let mut items = Map::new();
    for screen in 0..SCREENS {
        let mut placements = Map::new();
        for tile in 0..TILES {
            let item = item(screen, tile);
            placements.insert(
                format!("tile-{tile}"),
                json!({ "order": tile, "item": item.to_string(), "behaviours": values.clone() }),
            );
            items.insert(item.to_string(), values.clone());
        }
        screens.insert(
            format!("screen-{screen}"),
            json!({ "name": "Screen", "placements": placements, "behaviours": values.clone() }),
        );
    }
    let document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "a" } },
        "profiles": {
            "a": { "name": "A", "home": "screen-0", "behaviours": typed.clone() },
            "b": { "name": "B", "home": "screen-0", "behaviours": typed.clone() }
        },
        "behaviours": typed,
        "screens": screens,
        "items": items,
    });
    serde_json::from_value(document).unwrap()
}

/// The context of every tile of the screen `screen-7` for the profile `a`.
struct Tiles {
    profile: ConfigKey,
    screen: ConfigKey,
    tiles: Vec<(Slug, ItemId)>,
}

impl Tiles {
    fn new() -> Self {
        Self {
            profile: "a".parse().unwrap(),
            screen: "screen-7".parse().unwrap(),
            tiles: (0..TILES)
                .map(|tile| (format!("tile-{tile}").parse().unwrap(), item(7, tile)))
                .collect(),
        }
    }

    /// Resolves every behaviour of every tile, as `ask` does.
    fn resolve(&self, behaviours: &Behaviours, keys: &[BehaviourKey], ask: Ask) {
        for (placement, item) in &self.tiles {
            let context = Context {
                profile: Some(&self.profile),
                item_type: Some(ItemType::Album),
                screen: Some(&self.screen),
                placement: Some(placement),
                item: Some(*item),
                mode: None,
            };
            for key in keys {
                assert!(black_box(ask(behaviours, key, &context)));
            }
        }
    }
}

type Ask = fn(&Behaviours, &BehaviourKey, &Context) -> bool;

fn measure(behaviours: &Behaviours, ask: Ask) -> Vec<Duration> {
    let keys: Vec<BehaviourKey> = BEHAVIOURS.iter().map(|key| key.parse().unwrap()).collect();
    let tiles = Tiles::new();
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        tiles.resolve(behaviours, &keys, ask);
        samples.push(started.elapsed());
    }
    samples.sort();
    samples
}

fn percentile(samples: &[Duration], percent: usize) -> Duration {
    samples[(samples.len() * percent / 100).min(samples.len() - 1)]
}

fn main() -> ExitCode {
    let config = validate_with(&document(), &definitions()).expect("the document is valid");
    let behaviours = &config.behaviours;
    let value: Ask = |behaviours, key, context| behaviours.value(key.as_str(), context).is_some();
    let resolve: Ask = |behaviours, key, context| behaviours.resolve(key, context).is_some();
    println!(
        "Resolving {} behaviours for each of {TILES} tiles of a screen, {SAMPLES} times; times in milliseconds.\n",
        BEHAVIOURS.len()
    );
    println!("| Metric | p50 | p95 | max | Budget (p95) |");
    println!("|---|---|---|---|---|");
    let mut over = false;
    for (name, ask) in [
        ("Values of a screen", value),
        ("Values and places of a screen", resolve),
    ] {
        let samples = measure(behaviours, ask);
        let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
        let p95 = percentile(&samples, 95);
        println!(
            "| {name} | {:.4} | {:.4} | {:.4} | {:.0} |",
            ms(percentile(&samples, 50)),
            ms(p95),
            ms(*samples.last().unwrap()),
            ms(WARM_TRANSITION)
        );
        over |= p95 > WARM_TRANSITION;
    }
    if over {
        println!("\n**A 95th percentile above exceeds its budget on this machine.**");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
