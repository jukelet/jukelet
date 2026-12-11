//! Rules as standing restrictions in the command gate (ADR 0009, row B1 of the plan for 0.3): the section `rules` checked
//! when the configuration is applied; `play: deny` with an item filter (D95) and `volume.max`, which takes over a
//! profile's ceiling and shows the "max" badge (D97); the scope that says whom a rule binds; a condition on the time
//! of day (D98); a list of steps refused as a whole or clamped (S-31's ceiling criterion); what the rules say, for the
//! API (D96).

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::rules::{Feedback, FeedbackBadge};
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, StationSetup, SurfaceId, Transport,
    VolumeRefusal,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const STORIES: &str = "itm_0000000000000000000000000a";
const SONG: &str = "itm_0000000000000000000000000b";
const EPISODE: &str = "itm_0000000000000000000000000c";
const WOLF: &str = "itm_0000000000000000000000001a";
const BEAR: &str = "itm_0000000000000000000000001b";
const INNER: &str = "itm_0000000000000000000000001c";
const OWL: &str = "itm_0000000000000000000000002a";
/// The keys of the deck of 1 × 8: the folder of stories, a song, an episode, a volume key up, a key that sets the volume
/// to 60, a key that sets 20 and plays the song, the folder inside the stories, and play and pause that always plays
/// the last item again.
const STORIES_KEY: usize = 0;
const SONG_KEY: usize = 1;
const EPISODE_KEY: usize = 2;
const UP_KEY: usize = 3;
const SET_KEY: usize = 4;
const QUIET_SONG_KEY: usize = 5;
const INNER_KEY: usize = 6;
const TOGGLE_KEY: usize = 7;

/// 2026-12-03 in Warsaw (UTC+1): 12:00 and 20:30.
const NOON: u64 = 1_796_295_600_000;
const EVENING: u64 = NOON + 8 * 3_600_000 + 30 * 60_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn stream(name: &str) -> Vec<Form> {
    vec![Form::HttpStream {
        scheme: Scheme::Http,
        url: format!("http://files.example/{name}.mp3"),
        encoding: Encoding::default(),
        live: false,
    }]
}

fn item(item: &str, title: &str, item_type: ItemType, children: bool) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: match children {
            true => Vec::new(),
            false => stream(title),
        },
        item_type: Some(item_type),
        has_children: children,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// Mia, the default profile, with a ceiling of 50, and Dad, who can be chosen; a screen with the keys of the deck.
/// `rules` are the document's rules.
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
            "mia": { "name": "Mia", "home": "home", "volume": { "max": 50 } },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "stories": { "order": 1, "item": STORIES },
                    "song": { "order": 2, "item": SONG },
                    "episode": { "order": 3, "item": EPISODE },
                    "up": { "order": 4, "action": "volume.step", "with": { "by": 10 } },
                    "set": { "order": 5, "action": "volume.set", "with": { "percent": 60 } },
                    "quiet-song": {
                        "order": 6,
                        "item": SONG,
                        "gestures": { "press": [
                            { "do": "volume.set", "with": { "percent": 20 } },
                            { "do": "tile.default" }
                        ] }
                    },
                    "inner": { "order": 7, "item": INNER },
                    "toggle": { "order": 8, "action": "playback.play-pause", "with": { "replay": "always" } }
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
            // As the host names it: the output instance and its device (`speaker/one`), which a rule's scope writes.
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            item(STORIES, "Stories", ItemType::Folder, true),
            item(SONG, "Song", ItemType::Track, false),
            item(EPISODE, "Episode", ItemType::Episode, false),
            item(INNER, "Inner", ItemType::Folder, true),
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

/// The node at noon with the speaker at 45.
fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
    clock(&mut core, NOON);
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
        grid: Grid::new(1, 8).unwrap(),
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

fn refusal(outputs: &[Output]) -> Option<&Refusal> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused { reason, .. }) => Some(reason),
        _ => None,
    })
}

fn restricted(rule: &str, badge: FeedbackBadge) -> Refusal {
    Refusal::Restricted {
        rule: key(rule),
        feedback: Feedback {
            badge,
            say: Default::default(),
        },
    }
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn max() -> Badge {
    Badge {
        kind: BadgeKind::Max,
        corner: Corner::TopRight,
    }
}

/// Enters the folder of stories and answers with its entries: the wolf, the bear and a folder inside it. Returns the
/// list's tiles: "back" first, then the entries.
fn enter_stories(core: &mut Core) -> Vec<Tile> {
    let asked = press(core, STORIES_KEY);
    assert!(asked.contains(&Output::Effect(Effect::ListEntries {
        surface: DECK,
        item: id(STORIES),
    })));
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(STORIES),
        entries: vec![
            item(WOLF, "Wolf", ItemType::File, false),
            item(BEAR, "Bear", ItemType::File, false),
            item(INNER, "Inner", ItemType::Folder, true),
        ],
        released: Default::default(),
    });
    tiles(&listed).expect("the list is shown")
}

fn key_of(tiles: &[Tile], label: &str) -> usize {
    (tiles.iter().position(|tile| tile.label == label)).unwrap_or_else(|| panic!("no key {label}"))
}

#[test]
fn a_document_with_rules_is_read_in_the_order_of_their_keys() {
    let config = config(json!({
        "quiet-hours": {
            "scope": { "output": "speaker/one" },
            "if": { "any": [ { "time-between": ["20:00", "07:00"] }, { "not": { "all": [] } } ] },
            "then": [ { "restrict": { "volume.max": 25 }, "feedback": { "badge": "max" } } ]
        },
        "mia-no-stories": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [STORIES], "types": ["episode"] } } ]
        },
        "everything": { "scope": "household", "then": [ { "restrict": { "play": "deny" } } ] },
        "hall": { "scope": { "station": "hall" }, "then": [ { "restrict": { "volume.max": 0 } } ] }
    }));
    let keys: Vec<String> = config
        .rules
        .iter()
        .map(|rule| rule.key.to_string())
        .collect();
    assert_eq!(
        keys,
        ["everything", "hall", "mia-no-stories", "quiet-hours"]
    );
}

#[test]
fn what_is_wrong_with_a_rule_is_said_where_it_is() {
    let found = |rules: Json| {
        let problems = problems(rules);
        assert!(!problems.is_empty(), "the rule is refused");
        problems
    };
    let at = |rules: Json, path: &str| {
        let problems = found(rules);
        assert!(
            problems.iter().any(|(at, _)| at == path),
            "a problem at {path}: {problems:?}"
        );
    };
    let deny = json!([ { "restrict": { "play": "deny" } } ]);
    at(
        json!({ "r": { "scope": { "profile": "nobody" }, "then": deny } }),
        "rules.r.scope.profile",
    );
    at(
        json!({ "r": { "scope": { "station": "attic" }, "then": deny } }),
        "rules.r.scope.station",
    );
    at(
        json!({ "r": { "scope": { "output": "speaker/two" }, "then": deny } }),
        "rules.r.scope.output",
    );
    at(
        json!({ "r": { "scope": "everyone", "then": deny } }),
        "rules.r.scope",
    );
    at(
        json!({ "r": { "scope": { "profile": "mia", "station": "hall" }, "then": deny } }),
        "rules.r.scope",
    );
    at(
        json!({ "r": { "scope": "household", "then": [] } }),
        "rules.r.then",
    );
    let with_if =
        |condition: Json| json!({ "r": { "scope": "household", "if": condition, "then": deny } });
    at(
        with_if(json!({ "time-between": ["8:00", "20:00"] })),
        "rules.r.if.time-between",
    );
    at(
        with_if(json!({ "time-between": ["24:00", "07:00"] })),
        "rules.r.if.time-between",
    );
    at(
        with_if(json!({ "time-between": ["20:00", "20:00"] })),
        "rules.r.if.time-between",
    );
    at(
        with_if(json!({ "time-between": ["20:00"] })),
        "rules.r.if.time-between",
    );
    at(
        with_if(json!({ "all": [ { "any": [ { "time-between": ["x", "y"] } ] } ] })),
        "rules.r.if.all.0.any.0.time-between",
    );
    at(with_if(json!({ "all": [], "any": [] })), "rules.r.if");
    let mut deep = json!({ "all": [] });
    for _ in 0..8 {
        deep = json!({ "not": deep });
    }
    at(with_if(deep), "rules.r.if.not.not.not.not.not.not.not.not");
    let restrict = |restrict: Json| json!({ "r": { "scope": "household", "then": [ { "restrict": restrict } ] } });
    at(
        restrict(json!({ "play": "deny", "volume.max": 20 })),
        "rules.r.then.0.restrict",
    );
    at(restrict(json!({})), "rules.r.then.0.restrict");
    at(
        restrict(json!({ "volume.max": 101 })),
        "rules.r.then.0.restrict.volume.max",
    );
    at(
        restrict(json!({ "volume.max": 20, "types": ["track"] })),
        "rules.r.then.0.restrict",
    );
    at(
        restrict(json!({ "play": "deny", "types": ["story"] })),
        "rules.r.then.0.restrict.types.0",
    );
    at(
        restrict(json!({ "play": "deny", "items": [ { "source": "nowhere", "path": "x" } ] })),
        "rules.r.then.0.restrict.items.0.source",
    );
    at(
        json!({ "r": { "scope": "household", "then": [ { "restrict": { "play": "deny" }, "feedback": { "badge": "moon" } } ] } }),
        "rules.r.then.0.feedback.badge",
    );
    // A trigger does actions, not restrictions, and an action needs a trigger (F-RULE-7, D100); `tests/triggers.rs`
    // checks the triggers themselves. What is written in a shape the rows do not read is refused rather than
    // ignored: a spoken message that is not words by language (D4), a template beside the rule's own `then` (B4).
    at(
        json!({ "r": { "scope": "household", "when": { "time": "20:00" }, "then": deny } }),
        "rules.r.then.0.restrict",
    );
    at(
        json!({ "r": { "scope": "household", "then": [ { "do": "volume.set", "with": { "percent": 20 } } ] } }),
        "rules.r.then.0.do",
    );
    found(
        json!({ "r": { "scope": "household", "then": [ { "restrict": { "play": "deny" }, "feedback": { "badge": "lock", "say": "core.limit" } } ] } }),
    );
    found(json!({ "r": { "template": "daily-count-limit", "scope": "household", "then": deny } }));
    found(
        json!({ "r": { "scope": "household", "then": [ { "restrict": { "play": "allow" } } ] } }),
    );
}

#[test]
fn a_denied_item_is_refused_with_its_rule_and_its_key_is_marked() {
    let config = config(json!({
        "mia-no-songs": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] }, "feedback": { "badge": "limit" } } ]
        }
    }));
    let mut core = start(&config);
    let outputs = press(&mut core, SONG_KEY);
    assert_eq!(played(&outputs), None);
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("mia-no-songs", FeedbackBadge::Limit))
    );
    assert_eq!(tiles(&outputs).unwrap()[SONG_KEY].live, Live::Refused);
    // What the rule does not name plays.
    assert!(played(&press(&mut core, EPISODE_KEY)).is_some());
}

#[test]
fn a_rule_of_a_profile_binds_while_the_profile_acts_on_the_station() {
    let config = config(json!({
        "mia-no-songs": { "scope": { "profile": "mia" }, "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ] }
    }));
    let mut core = start(&config);
    assert_eq!(
        refusal(&press(&mut core, SONG_KEY)),
        Some(&restricted("mia-no-songs", FeedbackBadge::Lock)),
        "without feedback written, a lock",
    );
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    assert_eq!(
        played(&press(&mut core, SONG_KEY)).map(|(_, item)| item),
        Some(id(SONG))
    );
}

#[test]
fn rules_of_the_household_the_station_and_the_output_bind_every_profile() {
    for scope in [
        json!("household"),
        json!({ "station": "hall" }),
        json!({ "output": "speaker/one" }),
    ] {
        let config = config(json!({
            "no-songs": { "scope": scope, "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ] }
        }));
        let mut core = start(&config);
        core.step(Input::SwitchProfile {
            station: key("hall"),
            profile: key("dad"),
        });
        assert_eq!(
            refusal(&press(&mut core, SONG_KEY)),
            Some(&restricted("no-songs", FeedbackBadge::Lock)),
            "{scope}",
        );
    }
}

/// D95: a folder named by a rule denies what is listed through it, at any depth, and a type denies every item of it.
#[test]
fn a_filter_selects_what_was_listed_through_its_items_and_its_types() {
    let config = config(json!({
        "no-stories": { "scope": "household", "then": [ { "restrict": { "play": "deny", "items": [STORIES] } } ] },
        "no-episodes": { "scope": "household", "then": [ { "restrict": { "play": "deny", "types": ["episode"] } } ] }
    }));
    let mut core = start(&config);
    let list = enter_stories(&mut core);
    let outputs = press(&mut core, key_of(&list, "Wolf"));
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
    // The folder inside: its entries are listed through it and through the stories.
    press(&mut core, key_of(&list, "Inner"));
    let inner = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(INNER),
        entries: vec![item(OWL, "Owl", ItemType::File, false)],
        released: Default::default(),
    });
    let inner = tiles(&inner).expect("the inner list is shown");
    let outputs = press(&mut core, key_of(&inner, "Owl"));
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
    // Back home: the episode is of a denied type, the song is not.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    assert_eq!(
        refusal(&press(&mut core, EPISODE_KEY)),
        Some(&restricted("no-episodes", FeedbackBadge::Lock))
    );
    assert!(played(&press(&mut core, SONG_KEY)).is_some());
}

/// F-RULE-1: what a rule denies does not start by itself either; the queue ends there.
#[test]
fn a_queue_does_not_go_on_to_a_denied_entry() {
    let config = config(json!({
        "no-bear": { "scope": { "profile": "mia" }, "then": [ { "restrict": { "play": "deny", "items": [BEAR] } } ] }
    }));
    let mut core = start(&config);
    let list = enter_stories(&mut core);
    let (play, item) = played(&press(&mut core, key_of(&list, "Wolf"))).expect("the wolf plays");
    assert_eq!(item, id(WOLF));
    report(&mut core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: output(),
        play,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    let ended = report(&mut core, play, Transport::Stopped);
    assert_eq!(played(&ended), None, "the bear does not start");
    assert_eq!(
        refusal(&ended),
        Some(&restricted("no-bear", FeedbackBadge::Lock))
    );
    // The rule log says the rule ended the queue, and no press (D104).
    let logged: Vec<jukelet_core::rule_log::What> = (ended.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            jukelet_core::storage::Write::Append { journal, entry } if journal == "rules" => {
                serde_json::from_slice::<jukelet_core::rule_log::Entry>(&entry).ok()
            }
            _ => None,
        })
        .map(|entry| entry.what)
        .collect();
    assert_eq!(
        logged,
        [jukelet_core::rule_log::What::QueueRefused {
            rule: key("no-bear"),
            station: key("hall"),
            item: id(BEAR),
        }]
    );
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// "Oops" and play and pause play again only what the rules let the profile acting now play.
#[test]
fn what_plays_again_passes_the_gate() {
    let config = config(json!({
        "mia-no-songs": { "scope": { "profile": "mia" }, "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ] }
    }));
    let mut core = start(&config);
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    let (play, _) = played(&press(&mut core, SONG_KEY)).expect("Dad plays the song");
    report(&mut core, play, Transport::Playing);
    report(&mut core, play, Transport::Stopped);
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    // The song was the last asked for; play and pause would play it again for Mia.
    let outputs = press(&mut core, TOGGLE_KEY);
    assert_eq!(played(&outputs), None);
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("mia-no-songs", FeedbackBadge::Lock))
    );
}

/// Found by the review of B1: play and pause resumes what is paused only if the rules still let it play, as when quiet
/// hours begin while it is paused.
#[test]
fn a_paused_item_that_a_rule_denies_since_is_not_resumed() {
    let config = config(json!({
        "no-songs-at-night": {
            "scope": "household",
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        }
    }));
    let mut core = start(&config);
    let (play, _) = played(&press(&mut core, SONG_KEY)).expect("at noon the song plays");
    report(&mut core, play, Transport::Playing);
    report(&mut core, play, Transport::Paused);
    clock(&mut core, EVENING);
    let outputs = press(&mut core, TOGGLE_KEY);
    assert!(!outputs.contains(&Output::Effect(Effect::Resume { output: output() })));
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-songs-at-night", FeedbackBadge::Lock))
    );
    // Pausing what plays is never refused: at noon the next day it resumes.
    clock(&mut core, EVENING + 16 * 3_600_000);
    let outputs = press(&mut core, TOGGLE_KEY);
    assert!(outputs.contains(&Output::Effect(Effect::Resume { output: output() })));
}

/// Found by the review of B1: a folder remembers what it was listed through after its list is gone, so that what is
/// listed through it again, from a key of its own, is still selected by a rule on a folder above it (D95).
#[test]
fn a_folder_entered_again_from_its_own_key_keeps_the_folder_it_was_listed_through() {
    let config = config(json!({
        "no-stories": { "scope": "household", "then": [ { "restrict": { "play": "deny", "items": [STORIES] } } ] }
    }));
    let mut core = start(&config);
    let list = enter_stories(&mut core);
    // Back home: the list of the stories, and the folder inside it as its entry, are forgotten, and stay so through
    // the changes after.
    assert_eq!(list[0].label, "", "\"back\" is the first key");
    press(&mut core, 0);
    for _ in 0..3 {
        core.step(Input::SetupChanged {
            setup: Box::new(setup(&config)),
        });
    }
    press(&mut core, INNER_KEY);
    let inner = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(INNER),
        entries: vec![item(OWL, "Owl", ItemType::File, false)],
        released: Default::default(),
    });
    let inner = tiles(&inner).expect("the inner list is shown");
    let outputs = press(&mut core, key_of(&inner, "Owl"));
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
}

/// D99: what its source keeps inside a folder that a rule names is selected however the node reaches it, also when it
/// never listed the folder: from a key of its own, as a favourite or after a restart.
#[test]
fn what_the_source_keeps_inside_a_denied_folder_is_denied_without_the_folder_being_listed() {
    let config = config(json!({
        "no-stories": { "scope": "household", "then": [ { "restrict": { "play": "deny", "items": [STORIES] } } ] }
    }));
    let mut setup = setup(&config);
    // The song and the folder inside the stories are kept in the stories, as the source says.
    for item in &mut setup.items {
        if [id(SONG), id(INNER)].contains(&item.id) {
            item.ancestors = vec![id(STORIES)];
        }
    }
    let mut core = Core::new(setup);
    clock(&mut core, NOON);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 8).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    let outputs = press(&mut core, SONG_KEY);
    assert_eq!(played(&outputs), None);
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
    // The folder inside, entered from its own key: its entry is inside it and inside the stories.
    press(&mut core, INNER_KEY);
    let mut owl = item(OWL, "Owl", ItemType::File, false);
    owl.ancestors = vec![id(INNER), id(STORIES)];
    let inner = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(INNER),
        entries: vec![owl],
        released: Default::default(),
    });
    let inner = tiles(&inner).expect("the inner list is shown");
    assert_eq!(
        refusal(&press(&mut core, key_of(&inner, "Owl"))),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
    // What is not inside the stories plays.
    press(&mut core, 0);
    assert!(played(&press(&mut core, EPISODE_KEY)).is_some());
}

/// Found by the review of D99: a folder that the source keeps an item in counts with what the node listed the folder
/// through, as a collection that lists a folder; and every description of an item counts, also one listed beside a
/// configured copy that names no containers, as one read from a cache written before.
#[test]
fn the_containers_of_an_items_folder_and_of_any_copy_of_it_count() {
    let config = config(json!({
        "no-stories": { "scope": "household", "then": [ { "restrict": { "play": "deny", "items": [STORIES] } } ] }
    }));
    let mut setup = setup(&config);
    for item in &mut setup.items {
        if item.id == id(SONG) {
            item.ancestors = vec![id(INNER)];
        }
    }
    let mut core = Core::new(setup.clone());
    clock(&mut core, NOON);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 8).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    // Before the stories are listed, nothing says that the folder of the song is inside them.
    assert!(played(&press(&mut core, SONG_KEY)).is_some());
    core.step(Input::StopRequested { output: output() });
    // Listed through the stories, the folder takes the song in with it.
    enter_stories(&mut core);
    press(&mut core, 0);
    assert_eq!(
        refusal(&press(&mut core, SONG_KEY)),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );

    // A node whose configured episode names no containers, while a list describes it inside the stories.
    let mut core = start(&config);
    press(&mut core, INNER_KEY);
    let mut episode = item(EPISODE, "Episode", ItemType::Episode, false);
    episode.ancestors = vec![id(STORIES)];
    let inner = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(INNER),
        entries: vec![episode],
        released: Default::default(),
    });
    let inner = tiles(&inner).expect("the inner list is shown");
    assert_eq!(
        refusal(&press(&mut core, key_of(&inner, "Episode"))),
        Some(&restricted("no-stories", FeedbackBadge::Lock))
    );
}

#[test]
fn a_lower_volume_max_of_a_rule_takes_over_the_profiles_ceiling_and_names_its_rule() {
    let config = config(json!({
        "low": { "scope": { "output": "speaker/one" }, "then": [ { "restrict": { "volume.max": 40 } } ] },
        "high": { "scope": "household", "then": [ { "restrict": { "volume.max": 90 } } ] }
    }));
    let mut core = start(&config);
    // At 45, above 40: up changes nothing, and says which rule holds it.
    let outputs = press(&mut core, UP_KEY);
    assert!(outputs.contains(&Output::Event(Event::VolumeRefused {
        surface: Some(DECK),
        output: output(),
        reason: VolumeRefusal::Ceiling,
        rule: Some(key("low")),
    })));
    // A rule's ceiling above the profile's leaves the profile's: Dad has none, so 90 holds for him.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    let outputs = press(&mut core, SET_KEY);
    assert_eq!(volumes(&outputs), [40]);
    assert!(outputs.contains(&Output::Event(Event::VolumeCapped {
        surface: Some(DECK),
        output: output(),
        asked: 60,
        ceiling: 40,
        rule: Some(key("low")),
    })));
}

/// F-RULE-5, D97: a volume key that goes no higher shows "max", whichever ceiling holds it.
#[test]
fn the_volume_keys_show_max_at_the_ceiling() {
    let config = config(json!({}));
    let mut core = start(&config);
    let shown = |outputs: &[Output]| tiles(outputs).expect("the keys change");
    // Mia's ceiling is 50: at it, up goes no higher; 60 would be capped whatever the volume.
    let at_ceiling = core.step(Input::VolumeChanged {
        output: output(),
        percent: 50,
    });
    let tiles_now = shown(&at_ceiling);
    assert_eq!(tiles_now[UP_KEY].badges, [max()]);
    assert_eq!(tiles_now[SET_KEY].badges, [max()]);
    let below = core.step(Input::VolumeChanged {
        output: output(),
        percent: 44,
    });
    let tiles_now = shown(&below);
    assert!(tiles_now[UP_KEY].badges.is_empty());
    assert_eq!(tiles_now[SET_KEY].badges, [max()]);
    // Dad has no ceiling: neither key shows it.
    let switched = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    let tiles_now = shown(&switched);
    assert!(tiles_now[UP_KEY].badges.is_empty());
    assert!(tiles_now[SET_KEY].badges.is_empty());
}

/// D98 and ADR 0018: a condition on the time of day follows the time service; the ceiling and its badge change when
/// the evening comes, without a press.
#[test]
fn quiet_hours_hold_in_their_window_of_the_households_time() {
    let config = config(json!({
        "quiet-hours": {
            "scope": { "output": "speaker/one" },
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 25 } } ]
        },
        "no-songs-at-night": {
            "scope": "household",
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] }, "feedback": { "badge": "limit" } } ]
        }
    }));
    let mut core = start(&config);
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 30,
    });
    assert!(
        played(&press(&mut core, SONG_KEY)).is_some(),
        "at noon the song plays"
    );
    // At 30 under Mia's 50, up goes on; at 20:30 the ceiling is 25, and up shows that it goes no higher. The volume is
    // not lowered (F-RULE-3).
    let evening = clock(&mut core, EVENING);
    let tiles_now = tiles(&evening).expect("the keys change with the ceiling");
    assert_eq!(tiles_now[UP_KEY].badges, [max()]);
    assert!(volumes(&evening).is_empty());
    let outputs = press(&mut core, SET_KEY);
    assert_eq!(volumes(&outputs), [25]);
    assert_eq!(
        refusal(&press(&mut core, SONG_KEY)),
        Some(&restricted("no-songs-at-night", FeedbackBadge::Limit))
    );
}

#[test]
fn before_any_clock_a_condition_on_the_time_does_not_hold() {
    let config = config(json!({
        "always-quiet": {
            "scope": "household",
            "if": { "not": { "time-between": ["07:00", "20:00"] } },
            "then": [ { "restrict": { "play": "deny" } } ]
        },
        "night": {
            "scope": "household",
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 10 } } ]
        }
    }));
    let mut core = Core::new(setup(&config));
    let explained = core.explain_rules(&key("hall"), &key("mia"), None).unwrap();
    assert_eq!(explained.minute, None);
    assert_eq!((explained.ceiling, explained.ceiling_rule), (50, None));
    // `not` of a condition that does not hold, holds: no time denies everything here.
    assert_eq!(explained.applying.len(), 1);
    clock(&mut core, NOON);
    let explained = core.explain_rules(&key("hall"), &key("mia"), None).unwrap();
    assert_eq!(explained.minute, Some(12 * 60));
    assert!(explained.applying.is_empty());
}

/// S-31's criteria with rules: a ceiling clamps a step and the steps go on; a denied step refuses the press as a whole,
/// and the volume stays.
#[test]
fn a_list_of_steps_is_clamped_by_a_ceiling_or_refused_as_a_whole_by_a_denial() {
    let low = config(json!({
        "low": { "scope": "household", "then": [ { "restrict": { "volume.max": 15 } } ] }
    }));
    let mut core = start(&low);
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 10,
    });
    let outputs = press(&mut core, QUIET_SONG_KEY);
    assert_eq!(volumes(&outputs), [15]);
    assert_eq!(played(&outputs).map(|(_, item)| item), Some(id(SONG)));
    assert!(outputs.iter().any(|output| matches!(
        output,
        Output::Event(Event::VolumeCapped { rule: Some(rule), .. }) if *rule == key("low")
    )));

    let no_songs = config(json!({
        "no-songs": { "scope": "household", "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ] }
    }));
    let mut core = start(&no_songs);
    let outputs = press(&mut core, QUIET_SONG_KEY);
    assert!(volumes(&outputs).is_empty(), "the volume stays at 45");
    assert_eq!(played(&outputs), None);
    assert_eq!(
        refusal(&outputs),
        Some(&restricted("no-songs", FeedbackBadge::Lock))
    );
    assert!(outputs.contains(&Output::Event(Event::StepsRefused {
        surface: DECK,
        step: 1,
    })));
}

/// D96: what the rules say now, for a profile and an item, as the API's `rules.explain` answers.
#[test]
fn the_rules_explain_what_holds_and_what_an_item_would_meet() {
    let config = config(json!({
        "low": { "scope": { "output": "speaker/one" }, "then": [ { "restrict": { "volume.max": 30 } } ] },
        "mia-no-songs": { "scope": { "profile": "mia" }, "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ] }
    }));
    let core = start(&config);
    let mia = core
        .explain_rules(&key("hall"), &key("mia"), Some(id(SONG)))
        .unwrap();
    assert_eq!(mia.minute, Some(12 * 60));
    let applying: Vec<String> = mia
        .applying
        .iter()
        .map(|(rule, _)| rule.to_string())
        .collect();
    assert_eq!(applying, ["low", "mia-no-songs"]);
    assert_eq!((mia.ceiling, mia.ceiling_rule), (30, Some(key("low"))));
    assert_eq!(
        mia.denial.map(|denial| denial.rule),
        Some(key("mia-no-songs"))
    );
    let dad = core
        .explain_rules(&key("hall"), &key("dad"), Some(id(SONG)))
        .unwrap();
    assert_eq!(dad.denial, None);
    assert_eq!(dad.applying.len(), 1);
    assert!(
        core.explain_rules(&key("attic"), &key("mia"), None)
            .is_none()
    );
    assert!(
        core.explain_rules(&key("hall"), &key("nobody"), None)
            .is_none()
    );
}

/// An announcement that began under Mia's ceiling of 50 at 30 is held to quiet hours' 25 when they begin while it plays,
/// and the volume comes back to 30 after it.
#[test]
fn quiet_hours_that_begin_during_an_announcement_hold_it() {
    use jukelet_core::announce::{Clip, Request, Strategies};
    let config = config(json!({
        "quiet-hours": {
            "scope": { "output": "speaker/one" },
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 25 } } ]
        }
    }));
    let mut core = start(&config);
    core.step(Input::OutputAnnounces {
        output: output(),
        strategies: Strategies {
            duck: true,
            ..Strategies::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 30,
    });
    let (song, _) = played(&press(&mut core, SONG_KEY)).expect("the song plays");
    core.step(Input::TransportChanged {
        output: output(),
        play: song,
        state: Transport::Playing,
    });
    let outputs = core.step(Input::Announce {
        request: Request {
            output: output(),
            clip: Clip {
                forms: stream("chime"),
                title: "chime".into(),
            },
            kind: "chime".into(),
            priority: 1,
            within_ms: 10_000,
            surface: None,
        },
    });
    assert!(
        volumes(&outputs).is_empty(),
        "30 is under the ceiling of 50"
    );
    let clip = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Overlay { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the clip is overlaid");
    assert_eq!(volumes(&clock(&mut core, EVENING)), [25]);
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 25,
    });
    core.step(Input::TransportChanged {
        output: output(),
        play: clip,
        state: Transport::Playing,
    });
    let outputs = core.step(Input::TransportChanged {
        output: output(),
        play: clip,
        state: Transport::Stopped,
    });
    assert_eq!(volumes(&outputs), [30]);
}

/// A volume set during an announcement under no hold is lowered too when quiet hours begin while it plays, and comes
/// back after it: quiet hours hold the announcement, and a ceiling that falls does not lower what plays (F-RULE-3).
#[test]
fn quiet_hours_lower_a_volume_set_during_an_announcement() {
    use jukelet_core::announce::{Clip, Request, Strategies};
    let config = config(json!({
        "quiet-hours": {
            "scope": { "output": "speaker/one" },
            "if": { "time-between": ["20:00", "07:00"] },
            "then": [ { "restrict": { "volume.max": 25 } } ]
        }
    }));
    let mut core = start(&config);
    core.step(Input::OutputAnnounces {
        output: output(),
        strategies: Strategies {
            duck: true,
            ..Strategies::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 30,
    });
    let (song, _) = played(&press(&mut core, SONG_KEY)).expect("the song plays");
    core.step(Input::TransportChanged {
        output: output(),
        play: song,
        state: Transport::Playing,
    });
    let clip = (core
        .step(Input::Announce {
            request: Request {
                output: output(),
                clip: Clip {
                    forms: stream("chime"),
                    title: "chime".into(),
                },
                kind: "chime".into(),
                priority: 1,
                within_ms: 10_000,
                surface: None,
            },
        })
        .into_iter())
    .find_map(|output| match output {
        Output::Effect(Effect::Overlay { play, .. }) => Some(play),
        _ => None,
    })
    .expect("the clip is overlaid");
    // Set to 60, capped to Mia's ceiling of 50, while the chime plays; then quiet hours hold it to 25.
    assert_eq!(volumes(&press(&mut core, SET_KEY)), [50]);
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 50,
    });
    assert_eq!(volumes(&clock(&mut core, EVENING)), [25]);
    core.step(Input::VolumeChanged {
        output: output(),
        percent: 25,
    });
    core.step(Input::TransportChanged {
        output: output(),
        play: clip,
        state: Transport::Playing,
    });
    let outputs = core.step(Input::TransportChanged {
        output: output(),
        play: clip,
        state: Transport::Stopped,
    });
    assert_eq!(volumes(&outputs), [50]);
}
