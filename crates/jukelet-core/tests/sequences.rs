//! Lists of steps under one press (F-ACT-15, ADR 0009, row E2 of the plan for 0.2): checked when the configuration is
//! applied, refused as a whole before any step runs, a ceiling that clamps and lets the steps go on, the step
//! `tile.default` and the action `volume.set`.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::{
    Core, Effect, Event, Input, Output, Setup, StationSetup, SurfaceId, VolumeRefusal,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const LULLABY: &str = "itm_0000000000000000000000000a";
const PARTY: &str = "itm_0000000000000000000000000b";
/// An item that the speaker cannot play: its only form is one the speaker does not take.
const FAR: &str = "itm_0000000000000000000000000c";
/// The keys of the deck of 1 × 5.
const QUIET_KEY: usize = 0;
const LOUD_KEY: usize = 1;
const FAR_KEY: usize = 2;
const SET_KEY: usize = 3;
const HOME_KEY: usize = 4;

fn key(text: &str) -> ConfigKey {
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
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// The household: Mia, with a ceiling of 50, and a screen of a lullaby whose press sets the volume to 20 and plays it,
/// a party song whose press sets 80 and plays it, an item the speaker cannot play whose press sets 20 and plays it, a
/// key of `volume.set` to 30 alone, and a slot of the template that goes home.
fn document() -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home", "volume": { "max": 50 } } },
        "templates": {
            "deck": { "slots": { "home": { "anchor": "row 1, last", "action": "nav.home" } } }
        },
        "screens": {
            "home": {
                "name": "Home",
                "template": "deck",
                "placements": {
                    "quiet": {
                        "order": 1,
                        "item": LULLABY,
                        "gestures": {
                            "press": [
                                { "do": "volume.set", "with": { "percent": 20 } },
                                { "do": "tile.default" }
                            ]
                        }
                    },
                    "loud": {
                        "order": 2,
                        "item": PARTY,
                        "gestures": {
                            "press": [
                                { "do": "volume.set", "with": { "percent": 80 } },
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
                    "set": { "order": 4, "action": "volume.set", "with": { "percent": 30 } }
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

/// The problems of the household with these gestures on the lullaby's placement.
fn problems_of(gestures: Json) -> Vec<(String, String)> {
    let mut document = document();
    document["screens"]["home"]["placements"]["quiet"]["gestures"] = gestures;
    problems(document)
}

fn setup(config: &Config) -> Setup {
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            item(LULLABY, "Lullaby", Scheme::Http),
            item(PARTY, "Party", Scheme::Http),
            item(FAR, "Far away", Scheme::Https),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

/// The node with the speaker at 45.
fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
    let output = config.stations[0].output.clone();
    core.step(Input::OutputAttached {
        output: output.clone(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::VolumeChanged {
        output,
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

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyDown { surface: DECK, key });
    core.step(Input::KeyUp { surface: DECK, key })
}

/// What the press asked the output for, in order: `Some(percent)` for a volume, `None` for a play.
fn asked(outputs: &[Output]) -> Vec<(Option<u8>, Option<ItemId>)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some((Some(*percent), None)),
            Output::Effect(Effect::Play { item, .. }) => Some((None, Some(*item))),
            _ => None,
        })
        .collect()
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

/// S-31's first criteria: the volume is set before the item plays, and the key looks as any key of its item does.
#[test]
fn a_list_sets_the_volume_before_it_plays_and_the_key_keeps_its_item() {
    let config = config(document());
    let mut core = start(&config);
    let outputs = press(&mut core, QUIET_KEY);
    assert_eq!(
        asked(&outputs),
        [(Some(20), None), (None, Some(id(LULLABY)))]
    );
    let tile = &tiles(&outputs).expect("the keys change")[QUIET_KEY];
    assert_eq!(tile.label, "Lullaby", "the key is named after its item");
}

/// S-31's ceiling criterion, with the profile's ceiling: the volume goes as far as it allows, which is said, and the
/// item plays.
#[test]
fn a_ceiling_clamps_the_volume_and_the_steps_go_on() {
    let config = config(document());
    let mut core = start(&config);
    let outputs = press(&mut core, LOUD_KEY);
    assert_eq!(asked(&outputs), [(Some(50), None), (None, Some(id(PARTY)))]);
    assert!(outputs.contains(&Output::Event(Event::VolumeCapped {
        surface: Some(DECK),
        output: key("speaker"),
        asked: 80,
        ceiling: 50,
        rule: None,
    })));
}

/// A step that would be refused refuses the press as a whole, with its own feedback, and no step runs: the volume
/// stays at 45.
#[test]
fn a_step_that_would_be_refused_refuses_the_press_before_any_step_runs() {
    let config = config(document());
    let mut core = start(&config);
    let outputs = press(&mut core, FAR_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::PlayRefused { .. }))),
        "{outputs:?}"
    );
    assert!(outputs.contains(&Output::Event(Event::StepsRefused {
        surface: DECK,
        step: 1,
    })));
    // The volume was not asked for: a key that sets it now asks from 45, as the speaker last said.
    let outputs = press(&mut core, SET_KEY);
    assert_eq!(asked(&outputs), [(Some(30), None)]);
}

/// `volume.set` as a placement's own action sets the volume, and changes nothing where it already is.
#[test]
fn a_key_of_its_own_sets_the_volume() {
    let config = config(document());
    let mut core = start(&config);
    assert_eq!(asked(&press(&mut core, SET_KEY)), [(Some(30), None)]);
    core.step(Input::VolumeChanged {
        output: key("speaker"),
        percent: 30,
    });
    assert_eq!(asked(&press(&mut core, SET_KEY)), []);
}

/// A volume key at the ceiling is no refusal of a list: the steps after it run.
#[test]
fn a_volume_step_at_the_ceiling_does_not_stop_a_list() {
    let mut document = document();
    document["screens"]["home"]["placements"]["quiet"]["gestures"] = json!({
        "press": [
            { "do": "volume.step", "with": { "by": 10 } },
            { "do": "tile.default" }
        ]
    });
    let config = config(document);
    let mut core = start(&config);
    core.step(Input::VolumeChanged {
        output: key("speaker"),
        percent: 50,
    });
    let outputs = press(&mut core, QUIET_KEY);
    assert!(outputs.contains(&Output::Event(Event::VolumeRefused {
        surface: Some(DECK),
        output: key("speaker"),
        reason: VolumeRefusal::Ceiling,
        rule: None,
    })));
    assert_eq!(asked(&outputs), [(None, Some(id(LULLABY)))]);
}

/// A list on a slot of the template: `tile.default` does the slot's action, and steps that move the surface run.
#[test]
fn a_list_on_a_slot_does_the_slots_action_among_its_steps() {
    let mut document = document();
    document["templates"]["deck"]["slots"]["home"]["gestures"] = json!({
        "press": [
            { "do": "volume.set", "with": { "percent": 10 } },
            { "do": "tile.default" }
        ]
    });
    let config = config(document);
    let mut core = start(&config);
    let outputs = press(&mut core, HOME_KEY);
    assert_eq!(asked(&outputs), [(Some(10), None)]);
}

#[test]
fn a_list_is_checked_when_the_configuration_is_applied() {
    let at = "screens.home.placements.quiet.gestures.press";
    let seventeen: Vec<Json> = (0..17).map(|_| json!({ "do": "nav.home" })).collect();
    assert_eq!(
        problems_of(json!({ "press": seventeen })),
        [(at.into(), "a list has from 1 to 16 steps; found 17".into())]
    );
    assert_eq!(
        problems_of(json!({ "press": [] })),
        [(at.into(), "a list has from 1 to 16 steps; found 0".into())]
    );
    assert_eq!(
        problems_of(json!({
            "press": [
                { "do": "profile.switcher" },
                { "do": "volume.set", "with": { "percent": 120 } },
                { "do": "tile.default", "with": { "by": 1 } }
            ]
        })),
        [
            (
                format!("{at}[0].do"),
                "a step that switches the profile or undoes a press is the last of its list: every step of a press acts for one profile, and an oops undoes the steps before it"
                    .into()
            ),
            (
                format!("{at}[1].with.percent"),
                "a volume is from 0 to 100 per cent; found 120".into()
            ),
            (format!("{at}[2].with"), "`tile.default` takes no `with`".into()),
        ]
    );
    assert_eq!(
        problems_of(json!({ "long-press": { "action": "volume.set" } })),
        [(
            "screens.home.placements.quiet.gestures.long-press.with".into(),
            "`volume.set` takes the volume in `with`, as `with: { percent: 20 }`, and nothing else"
                .into()
        )]
    );

    // `tile.default` on a key that does nothing of its own, and as a placement's own action.
    let mut written = document();
    written["screens"]["home"]["placements"]["label"] = json!({
        "order": 5,
        "label": "Hello",
        "gestures": { "press": [{ "do": "tile.default" }] }
    });
    written["screens"]["home"]["placements"]["odd"] =
        json!({ "order": 6, "action": "tile.default" });
    assert_eq!(
        problems(written),
        [
            (
                "screens.home.placements.label.gestures.press[0].do".into(),
                "`tile.default` does what the key does without its gestures, and this key does nothing of its own"
                    .into()
            ),
            (
                "screens.home.placements.odd.action".into(),
                "`tile.default` is a step of a gesture: what the key does without it".into()
            ),
        ]
    );

    // A step names a known action, and a step takes no field the steps do not have; a step's failure at run time is
    // not handled yet (`on-error`).
    for wrong in [
        json!({ "press": [{ "do": "lights.dim" }] }),
        json!({ "press": [{ "do": "nav.home", "on-error": "continue" }] }),
        json!({ "press": "nav.home" }),
    ] {
        let mut document = document();
        document["screens"]["home"]["placements"]["quiet"]["gestures"] = wrong.clone();
        assert!(
            serde_json::from_value::<jukelet_core::config::Document>(document).is_err(),
            "{wrong}"
        );
    }
}

/// A single action may be written as a one-step list, and `tile.default` alone does what the key does.
#[test]
fn a_one_step_list_is_one_action() {
    let mut document = document();
    document["screens"]["home"]["placements"]["quiet"]["gestures"] =
        json!({ "press": [{ "do": "tile.default" }], "long-press": { "action": "tile.default" } });
    let config = config(document);
    let mut core = start(&config);
    assert_eq!(
        asked(&press(&mut core, QUIET_KEY)),
        [(None, Some(id(LULLABY)))]
    );
}

/// A `volume.set` while an earlier call waits for its answer asks at once, so that the volume goes out before the play.
#[test]
fn a_volume_set_while_a_call_waits_asks_before_the_play() {
    let config = config(document());
    let mut core = start(&config);
    assert_eq!(asked(&press(&mut core, SET_KEY)), [(Some(30), None)]);
    let outputs = press(&mut core, QUIET_KEY);
    assert_eq!(
        asked(&outputs),
        [(Some(20), None), (None, Some(id(LULLABY)))]
    );
    // The answer to the first call is no answer to the second.
    let outputs = core.step(Input::VolumeChanged {
        output: key("speaker"),
        percent: 30,
    });
    assert_eq!(asked(&outputs), []);
}

/// `tile.default` on a key that switches the profile switches it, and is therefore the last step.
#[test]
fn tile_default_of_a_key_that_switches_the_profile_is_the_last_step() {
    let mut written = document();
    written["profiles"]["tom"] = json!({ "name": "Tom", "home": "home" });
    written["stations"]["hall"]["selectable-profiles"] = json!(["mia", "tom"]);
    written["screens"]["home"]["placements"]["set"] = json!({
        "order": 4,
        "action": "profile.switch",
        "with": { "profile": "tom" },
        "gestures": {
            "press": [{ "do": "tile.default" }, { "do": "volume.set", "with": { "percent": 80 } }]
        }
    });
    assert_eq!(
        problems(written),
        [(
            "screens.home.placements.set.gestures.press[0].do".into(),
            "a step that switches the profile or undoes a press is the last of its list: every step of a press acts for one profile, and an oops undoes the steps before it"
                .into()
        )]
    );
}

/// A wrong action of a key's own is said once: `tile.default` in its gestures is not said to do nothing.
#[test]
fn a_wrong_action_of_a_key_is_said_once() {
    let mut written = document();
    written["screens"]["home"]["placements"]["set"] = json!({
        "order": 4,
        "action": "volume.set",
        "with": { "percent": 120 },
        "gestures": { "press": [{ "do": "tile.default" }] }
    });
    assert_eq!(
        problems(written),
        [(
            "screens.home.placements.set.with.percent".into(),
            "a volume is from 0 to 100 per cent; found 120".into()
        )]
    );
}

/// A list that moves the surface leaves no mark of the ceiling on a key of the screen it moved to.
#[test]
fn a_list_that_moves_the_surface_marks_no_key_it_did_not_press() {
    let mut written = document();
    written["screens"]["home"]["placements"]["set"] = json!({
        "order": 4,
        "screen": "more",
        "gestures": { "press": [{ "do": "tile.default" }, { "do": "volume.step", "with": { "by": 10 } }] }
    });
    let placements: serde_json::Map<String, Json> = (0..4)
        .map(|index| {
            (
                format!("song-{index}"),
                json!({ "order": index, "item": LULLABY }),
            )
        })
        .collect();
    written["screens"]["more"] =
        json!({ "name": "More", "template": "deck", "placements": placements });
    let config = config(written);
    let mut core = start(&config);
    core.step(Input::VolumeChanged {
        output: key("speaker"),
        percent: 50,
    });
    let outputs = press(&mut core, SET_KEY);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::ScreenShown { .. }))),
        "{outputs:?}"
    );
    let tiles = tiles(&outputs).expect("the surface shows the other screen");
    assert_ne!(tiles[SET_KEY].live, Live::Refused);
}
