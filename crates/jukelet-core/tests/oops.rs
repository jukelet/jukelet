//! "Oops" (F-ACT-3, D70 to D73, row E3 of the plan for 0.2): the state before a press that started something, kept for
//! the household's time, and the action `playback.oops` that restores it: what played, its position, its volume, and
//! the progress of the item started by mistake.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const PARTY: &str = "itm_0000000000000000000000000a";
const LULLABY: &str = "itm_0000000000000000000000000b";
/// An item the speaker cannot play.
const FAR: &str = "itm_0000000000000000000000000c";
/// A folder with no form of its own, and a file in it.
const FOLDER: &str = "itm_0000000000000000000000000d";
const STORY: &str = "itm_0000000000000000000000000e";
/// The keys of the deck of 1 × 6.
const PARTY_KEY: usize = 0;
const QUIET_KEY: usize = 1;
const FAR_KEY: usize = 2;
const OOPS_KEY: usize = 3;
const SOFTER_KEY: usize = 4;
const MINUTE: u64 = 60_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn id(text: &str) -> ItemId {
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

/// S-31's household: Mia, with a ceiling of 60; a party song; "quiet lullabies", which set the volume to 20 and play
/// the lullaby; an item the speaker cannot play, after the same volume; and a key of `playback.oops`.
fn document() -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home", "volume": { "max": 60 } } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "party": { "order": 1, "item": PARTY },
                    "quiet": {
                        "order": 2,
                        "item": LULLABY,
                        "gestures": {
                            "press": [
                                { "do": "volume.set", "with": { "percent": 20 } },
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
                    "oops": { "order": 4, "action": "playback.oops" },
                    "softer": {
                        "order": 5,
                        "label": "Softer",
                        "gestures": { "press": [{ "do": "volume.set", "with": { "percent": 30 } }] }
                    }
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
            item(PARTY, "Party", Scheme::Http),
            item(LULLABY, "Lullaby", Scheme::Http),
            item(FAR, "Far away", Scheme::Https),
            Item {
                id: id(FOLDER),
                title: "Stories".into(),
                forms: Vec::new(),
                item_type: Some(ItemType::Folder),
                has_children: true,
                artwork: false,
                policy: Default::default(),
                ancestors: Vec::new(),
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
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

/// The node with the speaker at 45.
fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
    core.step(Input::OutputAttached {
        output: speaker(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::VolumeChanged {
        output: speaker(),
        percent: 45,
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 6).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    core
}

fn speaker() -> ConfigKey {
    key("speaker")
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyDown { surface: DECK, key });
    core.step(Input::KeyUp { surface: DECK, key })
}

/// What a step asked the output for, in order: a volume, a play from a position, or a stop.
#[derive(Debug, PartialEq)]
enum Asked {
    Volume(u8),
    Play(ItemId, u64),
    Stop,
}

fn asked(outputs: &[Output]) -> Vec<Asked> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::SetVolume { percent, .. }) => Some(Asked::Volume(*percent)),
            Output::Effect(Effect::Play { item, start_ms, .. }) => {
                Some(Asked::Play(*item, *start_ms))
            }
            Output::Effect(Effect::Stop { .. }) => Some(Asked::Stop),
            _ => None,
        })
        .collect()
}

fn play_of(outputs: &[Output]) -> PlayId {
    (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("something plays")
}

/// The speaker plays `play` and is at `at` of an item of ten minutes.
fn plays(core: &mut Core, play: PlayId, at: u64) {
    core.step(Input::TransportChanged {
        output: speaker(),
        play,
        state: Transport::Playing,
    });
    core.step(Input::PositionChanged {
        output: speaker(),
        play,
        elapsed_ms: at,
        duration_ms: Some(10 * MINUTE),
    });
}

/// The speaker answers a volume call.
fn volume(core: &mut Core, percent: u8) {
    core.step(Input::VolumeChanged {
        output: speaker(),
        percent,
    });
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

/// S-31's oops criterion: the party song plays at 45, "quiet lullabies" is pressed by mistake, and oops brings back the
/// song where it was and the volume 45. The lullaby begun by mistake leaves no progress.
#[test]
fn oops_after_an_accidental_press_returns_the_track_its_position_and_its_volume() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);

    let outputs = press(&mut core, QUIET_KEY);
    assert_eq!(
        asked(&outputs),
        [Asked::Volume(20), Asked::Play(id(LULLABY), 0)]
    );
    let lullaby = play_of(&outputs);
    volume(&mut core, 20);
    plays(&mut core, lullaby, 40_000);
    // A pause keeps where the lullaby is.
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Paused,
    });
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Playing,
    });
    assert!(core.progress(&key("mia"), id(LULLABY)).is_some());

    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(
        asked(&outputs),
        [Asked::Volume(45), Asked::Play(id(PARTY), 2 * MINUTE)]
    );
    assert!(outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
    assert_eq!(
        core.progress(&key("mia"), id(LULLABY)),
        None,
        "the lullaby begun by mistake is not begun"
    );
    // The lullaby's end, which the speaker reports later, is no progress either.
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Stopped,
    });
    assert_eq!(core.progress(&key("mia"), id(LULLABY)), None);

    // An oops keeps nothing: a second one has nothing to undo, and marks its key.
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
    assert_eq!(
        tiles(&outputs).expect("the key is marked")[OOPS_KEY].live,
        Live::Refused
    );
}

/// What played nothing before plays nothing after: the output stops, and the volume goes back.
#[test]
fn oops_after_a_press_in_silence_stops_the_output() {
    let config = config(document());
    let mut core = start(&config);
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Stop]
    );
}

/// A paused item is not played again: the output stops.
#[test]
fn oops_after_a_press_on_a_paused_item_stops_the_output() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    core.step(Input::TransportChanged {
        output: speaker(),
        play: party,
        state: Transport::Paused,
    });
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    volume(&mut core, 20);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Stop]
    );
}

/// The state is kept for the household's time, 5 minutes unless it says.
#[test]
fn oops_is_refused_once_the_households_time_has_passed() {
    let config = config(document());
    let mut core = start(&config);
    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 300_000 });
    assert!(press(&mut core, OOPS_KEY).contains(&Output::Event(Event::Undone { surface: DECK })));

    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 300_001 });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK }))
    );

    let mut written = document();
    written["household"] = json!({ "oops-within": "30s" });
    let mut core = start(&self::config(written));
    press(&mut core, PARTY_KEY);
    core.step(Input::TimePassed { millis: 30_001 });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK }))
    );
}

/// A press that was refused changed nothing, and leaves what an earlier press changed to be undone.
#[test]
fn a_refused_press_keeps_the_state_before_the_last_press_that_was_not() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    let refused = press(&mut core, FAR_KEY);
    assert!(
        refused
            .iter()
            .any(|output| matches!(output, Output::Event(Event::StepsRefused { .. })))
    );
    // Undoing the party song's press: nothing played before it.
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Stop],
        "the volume was 45 before, and is"
    );
}

#[test]
fn the_time_of_oops_and_its_place_in_a_list_are_checked() {
    for (written, found) in [
        ("90s", None),
        ("30m", None),
        ("10s", Some("10s")),
        ("1h", Some("1h")),
        ("soon", Some("soon")),
    ] {
        let mut document = document();
        document["household"] = json!({ "oops-within": written });
        let expected: Vec<(String, String)> = found
            .map(|found| {
                (
                    "household.oops-within".to_owned(),
                    format!("a time from 30s to 30m, written as '90s' or '5m'; found '{found}'"),
                )
            })
            .into_iter()
            .collect();
        assert_eq!(problems(document), expected, "{written}");
    }
    let mut document = document();
    document["screens"]["home"]["placements"]["quiet"]["gestures"]["press"] = json!([
        { "do": "playback.oops" },
        { "do": "tile.default" }
    ]);
    document["screens"]["home"]["placements"]["oops"]["gestures"] = json!({
        "press": [{ "do": "tile.default" }, { "do": "volume.set", "with": { "percent": 10 } }]
    });
    let message = "a step that switches the profile or undoes a press is the last of its list: every step of a press \
                   acts for one profile, and an oops undoes the steps before it";
    assert_eq!(
        problems(document),
        [
            (
                "screens.home.placements.oops.gestures.press[0].do".to_owned(),
                message.to_owned()
            ),
            (
                "screens.home.placements.quiet.gestures.press[0].do".to_owned(),
                message.to_owned()
            ),
        ]
    );
}

/// The volume goes back within the ceiling of now: a speaker turned up past it on its own comes back to the ceiling.
#[test]
fn oops_returns_the_volume_within_the_ceiling() {
    let config = config(document());
    let mut core = start(&config);
    volume(&mut core, 80);
    let outputs = press(&mut core, QUIET_KEY);
    plays(&mut core, play_of(&outputs), 10_000);
    volume(&mut core, 20);
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), [Asked::Volume(60), Asked::Stop]);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::VolumeCapped { .. })))
    );
}

/// A list that ends in an oops with nothing to undo is refused as a whole: its volume step does not run (ADR 0009).
/// With a press kept, the list runs and the oops undoes that press.
#[test]
fn a_list_that_ends_in_oops_is_refused_as_a_whole_with_nothing_to_undo() {
    let mut written = document();
    written["screens"]["home"]["placements"]["oops"]["gestures"] = json!({
        "press": [{ "do": "volume.set", "with": { "percent": 20 } }, { "do": "tile.default" }]
    });
    let config = config(written);
    let mut core = start(&config);
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::StepsRefused { .. })))
    );

    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    let outputs = press(&mut core, OOPS_KEY);
    assert!(outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
    assert!(asked(&outputs).contains(&Asked::Stop));
}

/// A key of `playback.oops` in a household template's slot undoes as one on a placement does.
#[test]
fn a_slot_of_oops_undoes_the_last_press() {
    let mut written = document();
    written["templates"] = json!({ "keys": { "slots": {
        "oops": { "anchor": "row 1, last", "action": "playback.oops" }
    } } });
    written["household"] = json!({ "layout-template": "keys" });
    let config = config(written);
    let mut core = start(&config);
    const SLOT: usize = 5;
    let outputs = press(&mut core, SLOT);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    assert_eq!(asked(&press(&mut core, SLOT)), [Asked::Stop]);
}

/// What played before that cannot play again is not undone: the oops is refused, the item started by mistake goes on
/// with its progress noted, and the press stays kept.
#[test]
fn an_oops_whose_item_cannot_play_again_changes_nothing() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    let lullaby = play_of(&press(&mut core, QUIET_KEY));
    volume(&mut core, 20);
    plays(&mut core, lullaby, 40_000);
    core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: vec![id(PARTY)],
    });

    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
    assert!(!outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Paused,
    });
    assert!(
        core.progress(&key("mia"), id(LULLABY)).is_some(),
        "the lullaby's progress is still noted"
    );

    core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: Vec::new(),
    });
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Play(id(PARTY), 2 * MINUTE)]
    );
}

/// What another client plays after the item started in silence has ended is left alone: no stop is sent.
#[test]
fn an_oops_after_the_started_item_ended_does_not_stop_the_output() {
    let config = config(document());
    let mut core = start(&config);
    let lullaby = play_of(&press(&mut core, QUIET_KEY));
    plays(&mut core, lullaby, 40_000);
    core.step(Input::TransportChanged {
        output: speaker(),
        play: lullaby,
        state: Transport::Stopped,
    });
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), [Asked::Volume(45)]);
    assert!(outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
    assert!(
        core.progress(&key("mia"), id(LULLABY)).is_some(),
        "an item that has ended keeps its record, which another station may have changed since"
    );
}

/// A list that started nothing leaves what plays alone: an oops puts back only the volume.
#[test]
fn an_oops_after_a_list_that_only_set_the_volume_leaves_what_plays() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    assert_eq!(asked(&press(&mut core, SOFTER_KEY)), [Asked::Volume(30)]);
    volume(&mut core, 30);
    plays(&mut core, party, 6 * MINUTE);
    assert_eq!(asked(&press(&mut core, OOPS_KEY)), [Asked::Volume(45)]);
}

/// A list that starts nothing and moves no volume keeps nothing (D70, narrowed by the owner on 2026-12-03):
/// marking the item started by mistake as a favourite leaves that press kept, and an oops still undoes it.
#[test]
fn a_list_that_starts_nothing_and_moves_no_volume_keeps_the_press_before_it() {
    let mut document = document();
    document["screens"]["home"]["placements"]["heart"] = json!({ "order": 6, "label": "Heart", "gestures": { "press": [{ "do": "favourite.toggle" }] } });
    let config = config(document);
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    let lullaby = play_of(&press(&mut core, QUIET_KEY));
    volume(&mut core, 20);
    plays(&mut core, lullaby, 10_000);

    let outputs = press(&mut core, 5);
    assert_eq!(asked(&outputs), []);
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::StepsRefused { .. })))
    );

    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(
        asked(&outputs),
        [Asked::Volume(45), Asked::Play(id(PARTY), 2 * MINUTE)]
    );
    assert!(outputs.contains(&Output::Event(Event::Undone { surface: DECK })));
}

/// A list that sets the volume the output already heads for moves nothing, and keeps nothing: an oops after it
/// undoes the list before it.
#[test]
fn a_list_that_sets_the_volume_it_has_keeps_the_press_before_it() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    assert_eq!(asked(&press(&mut core, SOFTER_KEY)), [Asked::Volume(30)]);
    volume(&mut core, 30);
    assert_eq!(asked(&press(&mut core, SOFTER_KEY)), []);
    assert_eq!(asked(&press(&mut core, OOPS_KEY)), [Asked::Volume(45)]);
}

/// What an oops would restore belongs to the station's output: a station given another output keeps none.
#[test]
fn a_station_given_another_output_keeps_no_press() {
    let config = config(document());
    let mut core = start(&config);
    press(&mut core, PARTY_KEY);
    let mut moved = setup(&config);
    moved.stations[0].output = key("kitchen");
    core.step(Input::SetupChanged {
        setup: Box::new(moved),
    });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK }))
    );
}

/// A kept press is something the core waits for, so that the host tells it the time and the press ages: without that,
/// an oops could undo a press long after the household's time.
#[test]
fn a_kept_press_makes_the_core_wait_for_time() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, MINUTE);
    assert!(core.waits());
    core.step(Input::TimePassed { millis: 300_001 });
    assert!(!core.waits(), "nothing else waits here");
}

/// A press that started the same item again, in a new request, replaced what played: an oops plays it again from
/// where it was.
#[test]
fn an_oops_after_the_same_item_was_started_again_plays_it_from_where_it_was() {
    let config = config(document());
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 4 * MINUTE);
    core.step(Input::TimePassed { millis: 300_001 });
    let again = play_of(&press(&mut core, PARTY_KEY));
    assert_ne!(again, party);
    plays(&mut core, again, 4 * MINUTE + 10_000);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Play(id(PARTY), 4 * MINUTE)],
        "the volume did not change"
    );
}

/// A folder whose files play at the press (D74) starts one only once its source lists them: the state before the press
/// is kept then, and oops brings back what played.
#[test]
fn oops_after_a_folder_that_plays_its_files_returns_what_played() {
    let mut document = document();
    document["screens"]["home"]["placements"]["folder"] = json!({ "order": 6, "item": FOLDER });
    document["behaviours"] = json!({ "folder": { "core.on-enter": "play" } });
    let config = config(document);
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);

    let asked_for = press(&mut core, 5);
    assert!(asked_for.contains(&Output::Effect(Effect::ListEntries {
        surface: DECK,
        item: id(FOLDER)
    })));
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(STORY, "Story", Scheme::Http)],
        released: Default::default(),
    });
    assert_eq!(asked(&listed), [Asked::Play(id(STORY), 0)]);
    plays(&mut core, play_of(&listed), 10_000);

    // The volume did not change; had the press kept nothing, oops would undo the party song's own press and stop.
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Play(id(PARTY), 2 * MINUTE)]
    );
}

/// A list of steps whose `tile.default` enters a folder to play its files waits for the first file as a press does:
/// with the volume left as it was it keeps nothing at once, and the state before it once the file starts. One that
/// moved the volume is kept at once too, so that an oops undoes the volume when no file starts.
#[test]
fn oops_after_a_list_that_plays_a_folder_returns_what_played() {
    for (moves, plays_a_file, asked_after) in [
        (false, true, vec![Asked::Play(id(PARTY), 2 * MINUTE)]),
        (
            true,
            true,
            vec![Asked::Volume(45), Asked::Play(id(PARTY), 2 * MINUTE)],
        ),
        (true, false, vec![Asked::Volume(45)]),
    ] {
        let steps = if moves {
            json!([{ "do": "volume.set", "with": { "percent": 20 } }, { "do": "tile.default" }])
        } else {
            json!([{ "do": "tile.default" }])
        };
        let (mut core, party) = with_folder(steps);
        let asked_for = press(&mut core, 5);
        assert!(asked_for.contains(&Output::Effect(Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER)
        })));
        assert_eq!(
            asked(&asked_for),
            if moves {
                vec![Asked::Volume(20)]
            } else {
                vec![]
            }
        );
        if moves {
            volume(&mut core, 20);
        }
        let entries = if plays_a_file {
            vec![item(STORY, "Story", Scheme::Http)]
        } else {
            vec![]
        };
        let listed = core.step(Input::EntriesListed {
            surface: DECK,
            item: id(FOLDER),
            entries,
            released: Default::default(),
        });
        if plays_a_file {
            assert_eq!(asked(&listed), [Asked::Play(id(STORY), 0)]);
            plays(&mut core, play_of(&listed), 10_000);
        } else {
            // With no file to play the deck shows the folder's list: the oops is pressed on another surface.
            assert_eq!(asked(&listed), []);
            plays(&mut core, party, 2 * MINUTE + 10_000);
            attach_other(&mut core);
        }
        let surface = if plays_a_file { DECK } else { OTHER };
        core.step(Input::KeyDown {
            surface,
            key: OOPS_KEY,
        });
        let outputs = core.step(Input::KeyUp {
            surface,
            key: OOPS_KEY,
        });
        assert_eq!(asked(&outputs), asked_after);
    }
}

/// A station with the party song playing, the deck and a placement of a folder whose files play, with `steps` as its
/// press.
fn with_folder(steps: Json) -> (Core, PlayId) {
    let mut document = document();
    document["screens"]["home"]["placements"]["folder"] =
        json!({ "order": 6, "item": FOLDER, "gestures": { "press": steps } });
    document["behaviours"] = json!({ "folder": { "core.on-enter": "play" } });
    let config = config(document);
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    (core, party)
}

/// A second surface of the station.
const OTHER: SurfaceId = SurfaceId(2);

fn attach_other(core: &mut Core) {
    core.step(Input::SurfaceAttached {
        surface: OTHER,
        grid: Grid::new(1, 6).unwrap(),
        name: "other".into(),
        station: key("hall"),
    });
}

/// A press that waits for a container's entries does not keep its state once they start if a later press on another
/// surface of the station kept a state or undid one meanwhile.
#[test]
fn a_press_that_waited_for_entries_keeps_nothing_after_a_later_oops() {
    let (mut core, _) = with_folder(json!([
        { "do": "volume.set", "with": { "percent": 20 } },
        { "do": "tile.default" }
    ]));
    attach_other(&mut core);
    press(&mut core, 5);
    volume(&mut core, 20);
    core.step(Input::KeyDown {
        surface: OTHER,
        key: OOPS_KEY,
    });
    let undone = core.step(Input::KeyUp {
        surface: OTHER,
        key: OOPS_KEY,
    });
    assert_eq!(asked(&undone), [Asked::Volume(45)]);
    volume(&mut core, 45);

    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(STORY, "Story", Scheme::Http)],
        released: Default::default(),
    });
    plays(&mut core, play_of(&listed), 10_000);
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), [], "the folder's press was undone already");
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
}

/// A press that waits for a container's entries does not replace, once they start, the state that a later press on
/// another surface of the station kept.
#[test]
fn a_press_that_waited_for_entries_keeps_nothing_after_a_later_press() {
    let (mut core, party) = with_folder(json!([{ "do": "tile.default" }]));
    attach_other(&mut core);
    press(&mut core, 5);
    plays(&mut core, party, 3 * MINUTE);
    core.step(Input::KeyDown {
        surface: OTHER,
        key: QUIET_KEY,
    });
    let quiet = core.step(Input::KeyUp {
        surface: OTHER,
        key: QUIET_KEY,
    });
    assert_eq!(
        asked(&quiet),
        [Asked::Volume(20), Asked::Play(id(LULLABY), 0)]
    );
    volume(&mut core, 20);

    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(STORY, "Story", Scheme::Http)],
        released: Default::default(),
    });
    plays(&mut core, play_of(&listed), 10_000);
    assert_eq!(
        asked(&press(&mut core, OOPS_KEY)),
        [Asked::Volume(45), Asked::Play(id(PARTY), 3 * MINUTE)],
        "what played before the later press, not before the folder's"
    );
}

/// The household's time for an oops runs from the press, also while the press waits for a container's entries.
#[test]
fn the_time_of_oops_runs_from_a_press_that_waited_for_entries() {
    let (mut core, _) = with_folder(json!([{ "do": "tile.default" }]));
    press(&mut core, 5);
    core.step(Input::TimePassed { millis: 240_000 });
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(STORY, "Story", Scheme::Http)],
        released: Default::default(),
    });
    plays(&mut core, play_of(&listed), 10_000);
    core.step(Input::TimePassed { millis: 120_000 });
    assert!(
        press(&mut core, OOPS_KEY).contains(&Output::Event(Event::OopsRefused { surface: DECK })),
        "six minutes after the press"
    );
}

/// A press that waits for a container's entries while the station is given another output keeps nothing of the
/// output it had.
#[test]
fn a_press_that_waited_for_entries_keeps_nothing_of_an_output_the_station_left() {
    let mut document = document();
    document["screens"]["home"]["placements"]["folder"] =
        json!({ "order": 6, "item": FOLDER, "gestures": { "press": [{ "do": "tile.default" }] } });
    document["behaviours"] = json!({ "folder": { "core.on-enter": "play" } });
    let config = config(document);
    let mut core = start(&config);
    let party = play_of(&press(&mut core, PARTY_KEY));
    plays(&mut core, party, 2 * MINUTE);
    press(&mut core, 5);
    let mut moved = setup(&config);
    moved.stations[0].output = key("kitchen");
    core.step(Input::SetupChanged {
        setup: Box::new(moved),
    });
    core.step(Input::OutputAttached {
        output: key("kitchen"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(STORY, "Story", Scheme::Http)],
        released: Default::default(),
    });
    assert_eq!(asked(&listed), [Asked::Play(id(STORY), 0)]);
    let outputs = press(&mut core, OOPS_KEY);
    assert_eq!(asked(&outputs), []);
    assert!(outputs.contains(&Output::Event(Event::OopsRefused { surface: DECK })));
}
