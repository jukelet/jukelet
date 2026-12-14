//! Interaction records (ADR 0017, F-STAT-2, F-STAT-3): with statistics on, presses on placements, presses a rule
//! refused, switching that wrong PINs locked and the count of each counter when its date ended go to the active
//! profile's records; nothing with statistics off; and the fold counts them in the totals of their days.

use jukelet_core::config::{Config, validate};
use jukelet_core::history::{
    self, Asked, Day, Did, Interaction, Limit, PLACEMENTS_A_DAY, Switching,
};
use jukelet_core::profile::{Lockout, Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::{Date, Reading};
use jukelet_core::{
    Core, Effect, Input, Output, PinOutcome, PlayId, RESTORED, Setup, StationSetup, SurfaceId,
    Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Screen, Target};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const WOLF: &str = "itm_0000000000000000000000001a";
const BEAR: &str = "itm_0000000000000000000000001b";
const WOLF_KEY: usize = 0;
const BEAR_KEY: usize = 1;
/// 2026-12-03 in Warsaw (UTC+1), 12:00.
const NOON: u64 = 1_796_295_600_000;
const DAY: u64 = 24 * 3_600_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn slug(text: &str) -> Slug {
    text.parse().unwrap()
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn item(id: &str, title: &str) -> Item {
    Item {
        id: id.parse::<ItemId>().unwrap(),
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

/// Mia's home with a wolf and a bear, one story a day, and the household's switches as `household` writes them; Mia's
/// profile has `statistics` where it is given.
fn config(household: Json, statistics: Option<bool>) -> Config {
    let mut document = json!({
        "schema": 1,
        "household": household,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": {
            "wolf": { "order": 1, "item": WOLF },
            "bear": { "order": 2, "item": BEAR }
        } } },
        "rules": { "story-limit": {
            "scope": { "profile": "mia" },
            "counter": { "name": "stories-today", "window": "day", "counts": { "items": [WOLF, BEAR] } },
            "if": { "counter": "stories-today", "at-least": 1 },
            "then": [ { "restrict": { "play": "deny", "items": [WOLF, BEAR] } } ]
        } }
    });
    if let Some(statistics) = statistics {
        document["profiles"]["mia"]["statistics"] = json!(statistics);
    }
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn statistics() -> Config {
    config(json!({ "history": true, "statistics": true }), None)
}

/// A node of `config` at `now`, restored with `kept` as the store's counts.
fn start(config: &Config, kept: Vec<Record>, now: u64) -> Core {
    started(config, kept, now, true)
}

/// A node of `config` whose clock reads `now` as it starts, synchronised or not, with `kept` as the store's counts.
fn started(config: &Config, kept: Vec<Record>, now: u64, synchronised: bool) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            config.stations[0].profiles.clone(),
            key("speaker/one"),
        )],
        screens: config.screens.clone(),
        items: vec![item(WOLF, "Wolf"), item(BEAR, "Bear")],
        rules: config.rules.clone(),
        ..Default::default()
    });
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
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: 1_000,
            unix_ms: now,
            synchronised,
            offset_s: 3600,
        },
    });
    core.step(Input::OutputAttached {
        output: key("speaker/one"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

fn clock(core: &mut Core, unix_ms: u64) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms - NOON + 1_000,
            unix_ms,
            synchronised: true,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// The interaction records the outputs give the host's buffer, by journal.
fn buffered(outputs: &[Output]) -> Vec<(String, Interaction)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::StoreSoon { writes }) => Some(writes),
            _ => None,
        })
        .flatten()
        .map(|write| match write {
            Write::Append { journal, entry } => {
                (journal.clone(), serde_json::from_slice(entry).unwrap())
            }
            other => panic!("the buffer is given appends only, not {other:?}"),
        })
        .collect()
}

/// The writes of the step's batch.
fn batch(outputs: &[Output]) -> Vec<Write> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn pressed(placement: &str) -> Did {
    Did::Pressed {
        station: key("hall"),
        screen: key("home"),
        placement: slug(placement),
    }
}

/// Plays the wolf until the counter counts it, which reaches the limit.
fn wolf_counted(core: &mut Core) -> Vec<Output> {
    let play = (press(core, WOLF_KEY).iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the wolf plays");
    reported(core, play)
}

fn reported(core: &mut Core, play: PlayId) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: key("speaker/one"),
        play,
        state: Transport::Playing,
    })
}

/// A press on a placement goes to the active profile's records through the buffer, dated as the household's date;
/// the first names the profile among those with a history, in the step's batch, so that the host folds it.
#[test]
fn a_press_is_recorded_through_the_buffer() {
    let mut core = start(&statistics(), Vec::new(), NOON);
    let outputs = press(&mut core, BEAR_KEY);
    let records = buffered(&outputs);
    assert_eq!(records.len(), 1);
    let (journal, record) = &records[0];
    assert_eq!(journal, "interactions/mia");
    assert_eq!(record.what, pressed("bear"));
    assert_eq!(record.date.as_deref(), Some("2026-12-03"));
    assert_eq!(record.at, Some(NOON));
    assert!(batch(&outputs).contains(&Write::Put {
        collection: history::PROFILES.into(),
        key: "mia".into(),
        value: Vec::new(),
    }));
    // The profile is named once.
    let outputs = press(&mut core, BEAR_KEY);
    assert_eq!(buffered(&outputs).len(), 1);
    assert!(
        !(batch(&outputs).iter()).any(|write| matches!(write, Write::Put { collection, .. }
        if collection == history::PROFILES))
    );
}

/// Without statistics nothing of what a profile does is recorded, also where its history is kept, and nothing names
/// it for them.
#[test]
fn without_statistics_nothing_is_recorded() {
    let off = [
        (json!({}), None),
        (json!({ "history": true }), None),
        (json!({ "history": true, "statistics": true }), Some(false)),
    ];
    for (household, statistics) in off {
        let config = config(household.clone(), statistics);
        let mut core = start(&config, Vec::new(), NOON);
        let outputs = press(&mut core, BEAR_KEY);
        assert!(buffered(&outputs).is_empty(), "{household}");
        let outputs = wolf_counted(&mut core);
        assert!(buffered(&outputs).is_empty());
        assert!(
            buffered(&press(&mut core, BEAR_KEY)).is_empty(),
            "the refusal is not recorded either"
        );
    }
}

/// A press that a rule refused is recorded with the rule and what it asked for, as well as the press itself; the
/// count of the day is recorded when its date ends, in the batch that drops it.
#[test]
fn a_refusal_names_its_rule_and_a_count_is_recorded_when_its_date_ends() {
    let mut core = start(&statistics(), Vec::new(), NOON);
    wolf_counted(&mut core);
    let outputs = press(&mut core, BEAR_KEY);
    let records: Vec<Did> = (buffered(&outputs).into_iter())
        .map(|(_, record)| record.what)
        .collect();
    assert_eq!(
        records,
        [
            pressed("bear"),
            Did::Blocked {
                station: key("hall"),
                rule: key("story-limit"),
                asked: Asked::Play,
            }
        ]
    );

    let outputs = clock(&mut core, NOON + DAY);
    let batch = batch(&outputs);
    let counted: Vec<Interaction> = (batch.iter())
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == "interactions/mia" => {
                Some(serde_json::from_slice(entry).unwrap())
            }
            _ => None,
        })
        .collect();
    assert_eq!(counted.len(), 1);
    assert_eq!(
        counted[0].date.as_deref(),
        Some("2026-12-03"),
        "the date counted"
    );
    assert_eq!(
        counted[0].what,
        Did::Counted {
            counter: slug("stories-today"),
            count: 1,
            minutes: false,
            limit: Some(1),
        }
    );
    assert!(
        (batch.iter()).any(|write| matches!(write, Write::Delete { collection, .. }
            if collection == jukelet_core::counter::COLLECTION)),
        "the count goes in the same batch"
    );
}

/// A count of a date that ended while the node was off is recorded as the node starts on a later date, once.
#[test]
fn a_count_of_a_date_that_ended_while_the_node_was_off_is_recorded_at_the_start() {
    let config = statistics();
    let mut core = start(&config, Vec::new(), NOON);
    let kept: Vec<Record> = (batch(&wolf_counted(&mut core)).into_iter())
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == jukelet_core::counter::COLLECTION => Some(Record { key, value }),
            _ => None,
        })
        .collect();
    assert_eq!(kept.len(), 1);
    let mut tomorrow = Core::new(Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            config.stations[0].profiles.clone(),
            key("speaker/one"),
        )],
        rules: config.rules.clone(),
        ..Default::default()
    });
    tomorrow.step(Input::Restored {
        collection: jukelet_core::counter::COLLECTION.into(),
        records: kept,
    });
    let outputs = clock(&mut tomorrow, NOON + 2 * DAY);
    let appended = (batch(&outputs).into_iter())
        .filter(
            |write| matches!(write, Write::Append { journal, .. } if journal == "interactions/mia"),
        )
        .count();
    assert_eq!(appended, 1);
    assert!(batch(&clock(&mut tomorrow, NOON + 2 * DAY + 1_000)).is_empty());
}

/// Wrong PINs that lock the switching, and a press that asks for the profile while it is locked, go to the records
/// of the profile active at the station; which profile was asked for is not said.
#[test]
fn locked_switching_is_recorded_for_the_active_profile() {
    let family = Profile::new(key("family"), "Family", key("home")).keeping_history(true);
    let mia = Profile::new(key("mia"), "Mia", key("home")).with_pin();
    let home = [Placement {
        key: slug("to-mia"),
        order: 0,
        label: String::new(),
        icon: None,
        target: Some(Target::Profile(key("mia"))),
        gestures: Default::default(),
    }];
    let back = [Placement {
        key: slug("back"),
        order: 0,
        label: String::new(),
        icon: None,
        target: Some(Target::Action(Action::Back)),
        gestures: Default::default(),
    }];
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            Profiles::new(vec![family, mia], &key("family"))
                .unwrap()
                .with_lockout(Lockout {
                    failures: 1,
                    seconds: 60,
                }),
            key("speaker/one"),
        )],
        screens: BTreeMap::from([
            (key("home"), Screen::new(key("home"), "Home", home).unwrap()),
            (key("back"), Screen::new(key("back"), "Back", back).unwrap()),
        ]),
        ..Default::default()
    });
    clock(&mut core, NOON);
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    press(&mut core, 0);
    let mut asked = Vec::new();
    for _ in 0..4 {
        asked = press(&mut core, 2);
    }
    let check = (asked.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::CheckPin { check, .. }) => Some(*check),
            _ => None,
        })
        .expect("the PIN is checked");
    let outputs = core.step(Input::PinChecked {
        profile: key("mia"),
        check,
        outcome: PinOutcome::Wrong,
    });
    let records: Vec<(String, Did)> = (buffered(&outputs).into_iter())
        .map(|(journal, record)| (journal, record.what))
        .collect();
    assert_eq!(
        records,
        [(
            "interactions/family".into(),
            Did::Locked {
                station: key("hall")
            }
        )]
    );
    let records: Vec<Did> = (buffered(&press(&mut core, 0)).into_iter())
        .map(|(_, record)| record.what)
        .collect();
    assert_eq!(
        records,
        [
            Did::Pressed {
                station: key("hall"),
                screen: key("home"),
                placement: slug("to-mia"),
            },
            Did::SwitchRefused {
                station: key("hall")
            }
        ]
    );
}

fn record(date: Option<&str>, what: Did) -> Interaction {
    Interaction {
        version: history::INTERACTIONS_VERSION,
        at: None,
        confidence: None,
        date: date.map(Into::into),
        what,
    }
}

/// The fold counts each record to its date: presses by placement, refusals by rule, the locks, and the largest count
/// of a counter that a day's records name; a record without a date counts to no day.
#[test]
fn the_fold_counts_the_records_of_each_day() {
    let counted = |count| Did::Counted {
        counter: slug("stories-today"),
        count,
        minutes: false,
        limit: Some(1),
    };
    let records: Vec<(u64, Interaction)> = [
        record(Some("2026-12-03"), pressed("wolf")),
        record(Some("2026-12-03"), pressed("wolf")),
        record(Some("2026-12-03"), pressed("bear")),
        record(
            Some("2026-12-03"),
            Did::Blocked {
                station: key("hall"),
                rule: key("story-limit"),
                asked: Asked::Play,
            },
        ),
        record(
            Some("2026-12-03"),
            Did::SwitchRefused {
                station: key("hall"),
            },
        ),
        record(
            Some("2026-12-03"),
            Did::Locked {
                station: key("hall"),
            },
        ),
        record(Some("2026-12-03"), counted(2)),
        record(Some("2026-12-03"), counted(1)),
        record(Some("2026-12-04"), pressed("bear")),
        record(None, pressed("bear")),
    ]
    .into_iter()
    .enumerate()
    .map(|(position, record)| (position as u64 + 1, record))
    .collect();
    assert_eq!(
        history::interaction_dates(&records),
        [date("2026-12-03"), date("2026-12-04")].into()
    );
    let mut days = BTreeMap::from([(
        date("2026-12-04"),
        Day {
            version: 1,
            presses: BTreeMap::from([(key("home"), BTreeMap::from([(slug("bear"), 4)]))]),
            ..Day::default()
        },
    )]);
    let changed = history::fold_interactions(&mut days, &records);
    assert_eq!(changed, [date("2026-12-03"), date("2026-12-04")].into());
    let third = &days[&date("2026-12-03")];
    assert_eq!(
        third.presses[&key("home")],
        BTreeMap::from([(slug("wolf"), 2), (slug("bear"), 1)])
    );
    assert_eq!(third.blocked, BTreeMap::from([(key("story-limit"), 1)]));
    assert_eq!(
        third.switching,
        Switching {
            locked: 1,
            refused: 1
        }
    );
    assert_eq!(
        third.limits[&slug("stories-today")],
        Limit {
            count: 2,
            minutes: false,
            limit: Some(1),
        }
    );
    assert_eq!(third.all.plays, 0, "the plays are not the records'");
    assert_eq!(
        days[&date("2026-12-04")].presses[&key("home")][&slug("bear")],
        5
    );
    // As the journal keeps them, and so the totals: a day without records writes nothing of them.
    let written = serde_json::to_value(&days[&date("2026-12-03")]).unwrap();
    assert_eq!(written["switching"], json!({ "locked": 1, "refused": 1 }));
    assert_eq!(
        written["limits"]["stories-today"],
        json!({ "count": 2, "limit": 1 })
    );
    assert_eq!(
        serde_json::to_value(Day::default()).unwrap().get("presses"),
        None
    );
}

/// A day counts presses of at most so many placements; those of more count to its other presses.
#[test]
fn a_day_names_a_bounded_number_of_placements() {
    let records: Vec<(u64, Interaction)> = (0..=PLACEMENTS_A_DAY)
        .map(|n| {
            (
                n as u64 + 1,
                record(Some("2026-12-03"), pressed(&format!("p{n}"))),
            )
        })
        .collect();
    let mut days = BTreeMap::new();
    history::fold_interactions(&mut days, &records);
    let day = &days[&date("2026-12-03")];
    assert_eq!(day.presses[&key("home")].len(), PLACEMENTS_A_DAY);
    assert_eq!(day.other.presses, 1);
}

/// The interaction records of Mia's profile appended in `outputs`, buffered or in the step's batch, by what they say.
fn appended(outputs: &[Output]) -> Vec<Did> {
    let buffered = buffered(outputs).into_iter();
    let batched = (batch(outputs).into_iter()).filter_map(|write| match write {
        Write::Append { journal, entry } => Some((
            journal,
            serde_json::from_slice::<Interaction>(&entry).unwrap(),
        )),
        _ => None,
    });
    (buffered.chain(batched))
        .filter(|(journal, _)| journal == "interactions/mia")
        .map(|(_, record)| record.what)
        .collect()
}

fn is_counted(did: &Did) -> bool {
    matches!(did, Did::Counted { .. })
}

/// Mia's profile is private, kept from the station, with her history and statistics; the family's is the station's.
fn private_mia() -> Config {
    let document = json!({
        "schema": 1,
        "household": { "history": true, "statistics": true },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one", "default-profile": "family"
        } },
        "profiles": {
            "family": { "name": "Family", "home": "home" },
            "mia": {
                "name": "Mia", "home": "home", "visibility": "private", "history": true,
                "allow-switch-back-on-device": true
            }
        },
        "screens": { "home": { "name": "Home", "placements": {
            "wolf": { "order": 1, "item": WOLF },
            "family": { "order": 2, "action": "profile.switch", "with": { "profile": "family" } }
        } } },
        "rules": { "story-limit": {
            "scope": { "profile": "mia" },
            "counter": { "name": "stories-today", "window": "day", "counts": { "items": [WOLF, BEAR] } },
            "if": { "counter": "stories-today", "at-least": 1 },
            "then": [ { "restrict": { "play": "deny", "items": [WOLF, BEAR] } } ]
        } }
    });
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

/// What a private profile does goes to her records also where she is active nowhere when they are written: the press
/// that switches the station away from her, and the count of her day, recorded when it ends.
#[test]
fn a_private_profile_keeps_what_she_did_after_the_station_left_her() {
    let config = private_mia();
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            config.stations[0].profiles.clone(),
            key("speaker/one"),
        )],
        profiles: config.profiles.clone(),
        screens: config.screens.clone(),
        items: vec![item(WOLF, "Wolf"), item(BEAR, "Bear")],
        rules: config.rules.clone(),
        ..Default::default()
    });
    clock(&mut core, NOON);
    core.step(Input::OutputAttached {
        output: key("speaker/one"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    wolf_counted(&mut core);
    let outputs = press(&mut core, 1);
    assert_eq!(
        core.active_profile(&key("hall")).unwrap().key,
        key("family"),
        "the press switched away from her"
    );
    assert_eq!(appended(&outputs), [pressed("family")]);
    let outputs = clock(&mut core, NOON + DAY);
    assert_eq!(
        (appended(&outputs).iter())
            .filter(|did| is_counted(did))
            .count(),
        1,
        "her count is recorded"
    );
}

/// A deletion of a profile's history takes the count of the dates it deletes: it is not recorded when the date
/// ends, which would bring the date's totals back. A deletion of other dates leaves it.
#[test]
fn a_deleted_date_records_no_count() {
    let erased = |from: Option<&str>| Input::HistoryErased {
        profile: key("mia"),
        from: from.map(date),
        to: from.map(date),
        gone: false,
    };
    for (deleted, recorded) in [(None, 0), (Some("2026-12-03"), 0), (Some("2026-12-02"), 1)] {
        let mut core = start(&statistics(), Vec::new(), NOON);
        wolf_counted(&mut core);
        let outputs = core.step(erased(deleted));
        assert_eq!(
            !batch(&outputs).is_empty(),
            recorded == 0,
            "the count is kept as withheld: {deleted:?}"
        );
        let outputs = clock(&mut core, NOON + DAY);
        let counted = (appended(&outputs).iter())
            .filter(|did| is_counted(did))
            .count();
        assert_eq!(counted, recorded, "{deleted:?}");
    }
}

/// A clock put back to an earlier date drops the counts of the later one without recording them: that date has not
/// ended, and its count would stay in its totals as the largest.
#[test]
fn a_clock_put_back_records_no_count() {
    // A clock that is not synchronised as the node starts, a day ahead, and then is.
    let mut core = started(&statistics(), Vec::new(), NOON + DAY, false);
    wolf_counted(&mut core);
    let outputs = core.step(Input::ClockRead {
        reading: Reading {
            running_ms: 10_000,
            unix_ms: NOON,
            synchronised: true,
            offset_s: 3600,
        },
    });
    assert_eq!(
        core.now().map(|now| now.date),
        Some(date("2026-12-03")),
        "the date went back"
    );
    assert!(!(appended(&outputs).iter()).any(is_counted));
}
