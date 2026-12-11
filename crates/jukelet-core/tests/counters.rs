//! Counters (F-RULE-1, row B3 of the plan for 0.3, D105 to D108): a rule keeps a counter of the items a profile played
//! today, counted once an item has been heard for the rule's grace period (D107); a condition reads it, so that a limit
//! such as "one story a day" closes the stories when it is reached; counts kept in the store with the household date,
//! reset when the date moves and by a command.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::counter::Count;
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, RESTORED, Refusal, Setup, StationSetup, SurfaceId,
    Transport,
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
const ZEBRA: &str = "itm_0000000000000000000000002b";
const APPLE: &str = "itm_0000000000000000000000002c";
const WOLF_KEY: usize = 0;
const BEAR_KEY: usize = 1;
const SONG_KEY: usize = 2;
const OOPS_KEY: usize = 3;
const TOGGLE_KEY: usize = 4;
const FOLDER_KEY: usize = 5;

/// 2026-12-03 in Warsaw (UTC+1), 12:00.
const NOON: u64 = 1_796_295_600_000;
const DAY: u64 = 24 * 3_600_000;
const GRACE: u32 = 180_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn mia() -> ConfigKey {
    key("mia")
}

fn stories() -> Slug {
    "stories-today".parse().unwrap()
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

/// The PoC's story limit: one story a day for Mia, a story counting after 180 s.
fn limit() -> Json {
    json!({
        "story-limit": {
            "scope": { "profile": "mia" },
            "counter": { "name": "stories-today", "window": "day", "counts": { "items": [WOLF, BEAR] } },
            "grace": "180s",
            "if": { "counter": "stories-today", "at-least": 1 },
            "then": [ {
                "restrict": { "play": "deny", "items": [WOLF, BEAR] },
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
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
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
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Event(Event::Counted { count, .. }) => Some(*count),
            _ => None,
        })
        .collect()
}

fn count(core: &Core) -> u32 {
    let counts = core.counts(&mia());
    counts
        .iter()
        .find(|count| count.counter == stories())
        .map_or(0, |count| count.count)
}

fn writes(outputs: &[Output]) -> Vec<Write> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter(|write| match write {
            Write::Put { collection, .. } | Write::Delete { collection, .. } => {
                collection == jukelet_core::counter::COLLECTION
            }
            _ => false,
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

/// The PoC's limit: a story counts after it was heard for 180 s, and then the stories are closed for the day.
#[test]
fn a_story_counts_after_its_grace_period_and_then_the_stories_are_closed() {
    let mut core = start(&config(limit()));
    playing(&mut core, WOLF_KEY);
    assert_eq!(counted(&pass(&mut core, GRACE - 1)), Vec::<u32>::new());
    assert_eq!(count(&core), 0);
    let outputs = pass(&mut core, 1);
    assert_eq!(counted(&outputs), [1]);
    assert_eq!(writes(&outputs).len(), 1, "the count is kept");
    assert_eq!(
        core.counts(&mia()),
        [Count {
            counter: stories(),
            rule: key("story-limit"),
            count: 1,
            at_least: vec![1],
            minutes: false,
        }]
    );
    assert!(refused(&press(&mut core, BEAR_KEY)), "the limit is reached");
    // A song is not a story, and a counter of a rule that binds Mia only is not Dad's.
    assert!(played(&press(&mut core, SONG_KEY)).is_some());
    assert_eq!(core.counts(&key("dad")), []);
}

/// A story replaced within the grace period, a mistake, costs nothing, also when the limit is one: the next story may
/// still start.
#[test]
fn a_story_replaced_within_its_grace_period_does_not_count() {
    let mut core = start(&config(limit()));
    playing(&mut core, WOLF_KEY);
    pass(&mut core, 10_000);
    let bear = played(&press(&mut core, BEAR_KEY)).expect("the mistake is corrected");
    reported(&mut core, bear, Transport::Playing);
    assert_eq!(counted(&pass(&mut core, GRACE)), [1]);
    assert_eq!(count(&core), 1);
}

/// A story that is stopped, or ends by itself, before its grace period is over does not count.
#[test]
fn a_story_that_ends_within_its_grace_period_does_not_count() {
    let mut core = start(&config(limit()));
    let play = playing(&mut core, WOLF_KEY);
    pass(&mut core, 60_000);
    reported(&mut core, play, Transport::Stopped);
    assert_eq!(counted(&pass(&mut core, GRACE)), Vec::<u32>::new());
    assert_eq!(count(&core), 0);
}

/// Time paused is not heard.
#[test]
fn time_paused_is_not_heard() {
    let mut core = start(&config(limit()));
    let play = playing(&mut core, WOLF_KEY);
    pass(&mut core, 100_000);
    reported(&mut core, play, Transport::Paused);
    assert_eq!(counted(&pass(&mut core, GRACE)), Vec::<u32>::new());
    reported(&mut core, play, Transport::Playing);
    assert_eq!(counted(&pass(&mut core, 79_999)), Vec::<u32>::new());
    assert_eq!(counted(&pass(&mut core, 1)), [1]);
}

/// Without a grace period an item counts when it becomes audible, and every listening counts, a repeat too (D106).
#[test]
fn without_a_grace_period_every_listening_counts_when_it_is_heard() {
    let mut rules = limit();
    rules["story-limit"]
        .as_object_mut()
        .unwrap()
        .remove("grace");
    rules["story-limit"]["if"]["at-least"] = json!(3);
    let mut core = start(&config(rules));
    let play = played(&press(&mut core, WOLF_KEY)).unwrap();
    assert_eq!(count(&core), 0, "not before it is heard");
    assert_eq!(counted(&reported(&mut core, play, Transport::Playing)), [1]);
    let again = played(&press(&mut core, WOLF_KEY)).unwrap();
    assert_eq!(
        counted(&reported(&mut core, again, Transport::Playing)),
        [2]
    );
}

/// "Oops" plays again what the mistake replaced, which goes on counting from the time it was heard.
#[test]
fn oops_goes_on_counting_from_where_the_story_was() {
    let mut core = start(&config(limit()));
    playing(&mut core, WOLF_KEY);
    pass(&mut core, 100_000);
    let song = played(&press(&mut core, SONG_KEY)).unwrap();
    reported(&mut core, song, Transport::Playing);
    pass(&mut core, 5_000);
    let wolf = played(&press(&mut core, OOPS_KEY)).expect("the story plays again");
    reported(&mut core, wolf, Transport::Playing);
    assert_eq!(counted(&pass(&mut core, 79_999)), Vec::<u32>::new());
    assert_eq!(counted(&pass(&mut core, 1)), [1]);
}

/// A story that counted and is played again by "oops" does not count again.
#[test]
fn oops_does_not_count_a_story_again() {
    let mut rules = limit();
    rules["story-limit"]["if"]["at-least"] = json!(3);
    let mut core = start(&config(rules));
    playing(&mut core, WOLF_KEY);
    assert_eq!(counted(&pass(&mut core, GRACE)), [1]);
    let song = played(&press(&mut core, SONG_KEY)).unwrap();
    reported(&mut core, song, Transport::Playing);
    let wolf = played(&press(&mut core, OOPS_KEY)).unwrap();
    reported(&mut core, wolf, Transport::Playing);
    assert_eq!(counted(&pass(&mut core, GRACE)), Vec::<u32>::new());
    assert_eq!(count(&core), 1);
}

/// S-27: under an uncertain time the date does not move and the count stays; a trusted time of the next day resets it
/// once, and drops the count kept.
#[test]
fn the_count_resets_once_when_a_trusted_time_brings_the_next_day() {
    let mut core = start(&config(limit()));
    playing(&mut core, WOLF_KEY);
    pass(&mut core, GRACE);
    assert_eq!(count(&core), 1);
    // A clock not synchronised that jumped a day ahead, while the node ran for ten seconds.
    read(&mut core, 11_000, NOON + DAY, false);
    assert_eq!(count(&core), 1, "an uncertain time does not move the date");
    let outputs = clock(&mut core, NOON + DAY, true);
    assert_eq!(count(&core), 0);
    assert!(matches!(writes(&outputs)[..], [Write::Delete { .. }]));
    assert!(!refused(&press(&mut core, BEAR_KEY)));
}

/// S-16: a restart keeps the count of the day, and drops one of another day.
#[test]
fn a_restart_keeps_the_count_of_the_day() {
    let config = config(limit());
    let mut core = start(&config);
    playing(&mut core, WOLF_KEY);
    let kept: Vec<Record> = (writes(&pass(&mut core, GRACE)).into_iter())
        .filter_map(|write| match write {
            Write::Put { key, value, .. } => Some(Record { key, value }),
            _ => None,
        })
        .collect();
    let mut restarted = start_with(&config, kept.clone());
    assert_eq!(count(&restarted), 1);
    assert!(refused(&press(&mut restarted, BEAR_KEY)));
    // The next day, the count kept is of another date.
    let mut tomorrow = Core::new(setup(&config));
    tomorrow.step(Input::Restored {
        collection: jukelet_core::counter::COLLECTION.into(),
        records: kept,
    });
    clock(&mut tomorrow, NOON + DAY, true);
    assert_eq!(count(&tomorrow), 0);
}

/// A user allows one more: the count is set to 0, and the stories open again.
#[test]
fn a_reset_sets_the_count_to_zero() {
    let mut core = start(&config(limit()));
    playing(&mut core, WOLF_KEY);
    pass(&mut core, GRACE);
    let outputs = core.step(Input::ResetCounter {
        profile: mia(),
        counter: stories(),
    });
    assert!(outputs.contains(&Output::Event(Event::CounterReset {
        counter: stories(),
        profile: mia(),
    })));
    assert!(matches!(writes(&outputs)[..], [Write::Delete { .. }]));
    assert_eq!(count(&core), 0);
    assert!(!refused(&press(&mut core, BEAR_KEY)));
    // A counter the household does not have changes nothing.
    let outputs = core.step(Input::ResetCounter {
        profile: mia(),
        counter: "none".parse().unwrap(),
    });
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::CounterReset { .. })))
    );
}

/// A press on play and pause that resumes a story goes on with its time heard: no new listening.
#[test]
fn a_resume_is_the_same_listening() {
    let mut core = start(&config(limit()));
    let play = playing(&mut core, WOLF_KEY);
    pass(&mut core, 100_000);
    press(&mut core, TOGGLE_KEY);
    reported(&mut core, play, Transport::Paused);
    press(&mut core, TOGGLE_KEY);
    reported(&mut core, play, Transport::Playing);
    assert_eq!(counted(&pass(&mut core, 80_000)), [1]);
}

#[test]
fn counters_written_wrong_are_refused_where_they_are() {
    let found = problems(json!({
        "first": {
            "scope": "household",
            "counter": { "name": "stories", "window": "week" },
            "grace": "3 minutes",
            "then": [ { "restrict": { "volume.max": 50 } } ]
        },
        "second": {
            "scope": "household",
            "counter": { "name": "stories", "window": "day", "counts": { "types": ["tale"] } },
            "if": { "all": [
                { "counter": "elsewhere", "at-least": 1 },
                { "counter": "stories", "at-least": -1 },
                { "counter": "stories" }
            ] },
            "then": [ { "restrict": { "volume.max": 50 } } ]
        },
        "third": {
            "scope": "household",
            "grace": "60s",
            "if": { "time-between": ["20:00", "07:00"], "at-least": 2 },
            "then": [ { "restrict": { "volume.max": 50 } } ]
        }
    }));
    for (path, expected) in [
        (
            "rules.first.grace",
            "a grace period is a whole number of milliseconds, seconds or minutes",
        ),
        (
            "rules.first.counter.window",
            "its window is 'day'; found 'week'",
        ),
        (
            "rules.second.counter.name",
            "another rule keeps a counter named 'stories'",
        ),
        (
            "rules.second.counter.counts.types.0",
            "there is no item type 'tale'",
        ),
        (
            "rules.second.if.all.0.counter",
            "no rule keeps a counter named 'elsewhere'",
        ),
        (
            "rules.second.if.all.1.at-least",
            "at-least is a whole number from 0, which always holds; found -1",
        ),
        (
            "rules.second.if.all.2",
            "says how many items it needs: at-least",
        ),
        ("rules.third.grace", "this rule keeps no counter"),
        ("rules.third.if.at-least", "this condition names no counter"),
    ] {
        assert!(
            found
                .iter()
                .any(|(at, message)| at == path && message.contains(expected)),
            "'{expected}' at {path} among {found:#?}"
        );
    }
}

/// A folder of stories that plays as a queue: the story pressed counts, and the next, which starts by itself, counts
/// unless the counter says `automatic-starts: false`.
#[test]
fn a_story_that_starts_by_itself_counts_unless_the_counter_says_otherwise() {
    for (automatic, expected) in [(None, 2), (Some(false), 1)] {
        let mut counts = json!({ "items": [FOLDER] });
        if let Some(automatic) = automatic {
            counts["automatic-starts"] = json!(automatic);
        }
        let mut rules = limit();
        rules["story-limit"]["counter"]["counts"] = counts;
        rules["story-limit"]["if"]["at-least"] = json!(3);
        let mut core = start(&config(rules));
        press(&mut core, FOLDER_KEY);
        core.step(Input::EntriesListed {
            surface: DECK,
            item: id(FOLDER),
            entries: vec![item(ZEBRA, "Zebra"), item(APPLE, "Apple")],
            released: Default::default(),
        });
        // The list shows its entries after its back key.
        let zebra = playing(&mut core, 1);
        pass(&mut core, GRACE);
        core.step(Input::PositionChanged {
            output: output(),
            play: zebra,
            elapsed_ms: 300_000,
            duration_ms: Some(300_000),
        });
        let next =
            played(&reported(&mut core, zebra, Transport::Stopped)).expect("the queue goes on");
        reported(&mut core, next, Transport::Playing);
        pass(&mut core, GRACE);
        assert_eq!(count(&core), expected, "automatic-starts {automatic:?}");
    }
}
