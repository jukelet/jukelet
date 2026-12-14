//! The queue of a session (row D3; F-ACT-3, F-BEH-2, D24, D32): an entry pressed in a container's list plays, and
//! after it the next playable entries, as `core.next` says; the keys of next and previous move through them.

use jukelet_core::config::{Config, validate};
use jukelet_core::history;
use jukelet_core::storage::Write;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, SessionOrigin, Setup, StationSetup, SurfaceId,
    Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const ALBUM: &str = "itm_0000000000000000000000000a";
const FOLDER: &str = "itm_0000000000000000000000000b";
const TRACK: &str = "itm_0000000000000000000000000c";
const ZEBRA: &str = "itm_00000000000000000000000001";
const APPLE: &str = "itm_00000000000000000000000002";
const MANGO: &str = "itm_00000000000000000000000003";
const INNER: &str = "itm_00000000000000000000000004";
const SECURE: &str = "itm_00000000000000000000000005";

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

fn item(
    item: &str,
    title: &str,
    item_type: Option<ItemType>,
    children: bool,
    forms: Vec<Form>,
) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms,
        item_type,
        has_children: children,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// The entries of the folder, in the source's order: Zebra, Apple, one over HTTPS, which the speaker does not play,
/// Mango and a folder inside it.
fn entries() -> Vec<Item> {
    let secure = vec![Form::HttpStream {
        scheme: Scheme::Https,
        url: "https://files.example/secure.mp3".into(),
        encoding: Encoding::default(),
        live: false,
    }];
    vec![
        item(ZEBRA, "Zebra", Some(ItemType::File), false, stream("zebra")),
        item(APPLE, "apple", Some(ItemType::File), false, stream("apple")),
        item(SECURE, "Secure", Some(ItemType::File), false, secure),
        item(MANGO, "Mango", Some(ItemType::File), false, stream("mango")),
        item(INNER, "Inner", Some(ItemType::Folder), true, Vec::new()),
    ]
}

/// A home screen with an album that can be played as a whole, a folder that cannot, and a track; `extra` is merged
/// into the document.
fn config(extra: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "album": { "order": 1, "item": ALBUM },
                    "folder": { "order": 2, "item": FOLDER },
                    "track": { "order": 3, "item": TRACK }
                }
            }
        }
    });
    merge(&mut document, extra);
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn merge(into: &mut Json, from: Json) {
    match (into, from) {
        (Json::Object(into), Json::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Json::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

fn setup(config: &Config) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            "home".parse().unwrap(),
            config.stations[0].profiles.clone(),
            config.stations[0].output.clone(),
        )],
        screens: config.screens.clone(),
        items: vec![
            item(ALBUM, "Album", Some(ItemType::Album), true, stream("album")),
            item(FOLDER, "Folder", Some(ItemType::Folder), true, Vec::new()),
            item(
                TRACK,
                "Track",
                Some(ItemType::Track),
                false,
                stream("track"),
            ),
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        rules: config.rules.clone(),
        ..Default::default()
    }
}

fn start(config: &Config) -> Core {
    attached(Core::new(setup(config)))
}

/// The core with the deck and the speaker attached.
fn attached(mut core: Core) -> Core {
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core
}

fn press(key: usize) -> Input {
    Input::KeyPressed { surface: DECK, key }
}

fn effects(outputs: &[Output]) -> Vec<&Effect> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::ShowTiles { .. }) => None,
            Output::Effect(effect) => Some(effect),
            Output::Event(_) => None,
        })
        .collect()
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            Output::Effect(_) => None,
        })
        .collect()
}

/// Enters the folder, the second key, and answers with its entries; returns what the answer led to.
fn enter_folder(core: &mut Core) -> Vec<Output> {
    let asked = core.step(press(1));
    assert_eq!(
        effects(&asked),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER)
        }]
    );
    core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: entries(),
        released: Default::default(),
    })
}

/// A household template with previous, next and back on the bottom row, and `extra`.
fn with_keys(extra: Json) -> Config {
    let mut document = json!({
        "templates": { "player": { "slots": {
            "back": { "anchor": "bottom-left", "action": "nav.back" },
            "previous": { "anchor": "row -1, column -2", "action": "playback.previous" },
            "next": { "anchor": "bottom-right", "action": "playback.next" }
        } } },
        "household": { "layout-template": "player" }
    });
    merge(&mut document, extra);
    config(document)
}

/// The key that shows `label` (or the icon of a key without a label).
fn key_of(outputs: &[Output], label: &str) -> usize {
    let tiles = outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles),
        _ => None,
    });
    let tiles = tiles.expect("the deck is shown its tiles");
    (tiles.iter())
        .position(|tile| match (&tile.icon, tile.label.as_str()) {
            (Some(jukelet_domain::tile::Icon::Emoji(icon)), "") => icon == label,
            (_, shown) => shown == label,
        })
        .unwrap_or_else(|| panic!("no key shows {label}"))
}

/// What a step asked the speaker to play, and from where.
fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId, u64)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play {
            play,
            item,
            start_ms,
            ..
        }) => Some((*play, *item, *start_ms)),
        _ => None,
    })
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    })
}

fn at(core: &mut Core, play: PlayId, elapsed_ms: u64) -> Vec<Output> {
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms,
        duration_ms: Some(60_000),
    })
}

/// Plays the entry shown as `label` from the folder's list; returns its request and the list's tiles.
fn play_entry(core: &mut Core, label: &str) -> (PlayId, Vec<Output>) {
    let list = enter_folder(core);
    let outputs = core.step(press(key_of(&list, label)));
    let (play, _, _) = asked(&outputs).expect("the entry was asked to play");
    report(core, play, Transport::Playing);
    (play, list)
}

/// The item ends by itself; returns what came of it.
fn ends(core: &mut Core, play: PlayId) -> Vec<Output> {
    at(core, play, 59_000);
    report(core, play, Transport::Stopped)
}

#[test]
fn the_next_entry_plays_when_one_comes_to_its_end_and_the_list_ends_with_its_last() {
    let mut core = start(&with_keys(json!({})));
    let (play, _) = play_entry(&mut core, "apple");
    // After apple comes Mango: the entry over HTTPS is one the speaker does not play, the inner folder is no item to
    // play, and Zebra came before.
    let (play, item, start) = asked(&ends(&mut core, play)).expect("the next entry plays");
    assert_eq!((item, start), (id(MANGO), 0));
    report(&mut core, play, Transport::Playing);
    assert_eq!(asked(&ends(&mut core, play)), None);
}

/// What a press started carries its mark (ADR 0043): the first entry of a folder that plays once its source has listed
/// it, and what the queue plays after that by itself. A rule of the household that what plays sets off, and that names
/// no profile, so plays for the station's active profile.
#[test]
fn a_rule_set_off_by_what_a_press_s_queue_plays_plays_for_the_active_profile() {
    for entry in [ZEBRA, APPLE] {
        let config = config(json!({
            "behaviours": { "folder": { "core.on-enter": "play" } },
            "rules": { "after": {
                "scope": "household",
                "when": { "playback": "started", "items": [entry] },
                "then": [ { "do": "play", "with": { "item": TRACK } } ]
            } }
        }));
        let mut core = start(&config);
        let (play, item, _) = asked(&enter_folder(&mut core)).expect("the first entry plays");
        assert_eq!(item, id(ZEBRA));
        let mut reported = report(&mut core, play, Transport::Playing);
        if entry == APPLE {
            let (next, item, _) = asked(&ends(&mut core, play)).expect("the queue goes on");
            assert_eq!(item, id(APPLE));
            reported = report(&mut core, next, Transport::Playing);
        }
        let (track, item, _) = asked(&reported).expect("the rule plays the track");
        assert_eq!(item, id(TRACK));
        report(&mut core, track, Transport::Playing);
        let session = core.session(&key("speaker")).expect("the track plays");
        assert_eq!(session.owner, key("family"), "after {entry}");
    }
}

/// A press on next that waits for the node to describe the entry it goes on to is a press all the same (ADR 0043): a
/// rule of the household that the entry sets off once it plays, and that names no profile, plays for the station's
/// active profile.
#[test]
fn a_press_on_next_that_waits_for_its_entry_carries_its_mark() {
    let config = with_keys(json!({
        "screens": { "home": {
            "behaviours": { "core.next": "group" },
            "placements": { "mango": { "order": 4, "item": MANGO } }
        } },
        "rules": { "after-mango": {
            "scope": "household",
            "when": { "playback": "started", "items": [MANGO] },
            "then": [ { "do": "play", "with": { "item": TRACK } } ]
        } }
    }));
    let mut core = Core::new(setup(&config));
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let (play, item_asked, _) = asked(&core.step(press(key_of(&home, "Track")))).unwrap();
    assert_eq!(item_asked, id(TRACK));
    report(&mut core, play, Transport::Playing);
    // Mango, placed on the screen out of the node's sight, is not known yet: next waits for it.
    let waits = core.step(press(key_of(&home, "⏭")));
    assert!(
        effects(&waits).contains(&&Effect::DescribeNext {
            output: key("speaker"),
            item: id(MANGO),
        }),
        "{waits:?}"
    );
    assert_eq!(asked(&waits), None);
    core.step(Input::ItemsDescribed {
        items: vec![item(
            MANGO,
            "Mango",
            Some(ItemType::File),
            false,
            stream("mango"),
        )],
        gone: Vec::new(),
    });
    let went_on = core.step(Input::NextDescribed {
        output: key("speaker"),
        item: id(MANGO),
        refused: None,
    });
    let (mango, item_asked, _) = asked(&went_on).expect("next plays the entry once it is known");
    assert_eq!(item_asked, id(MANGO));
    let reported = report(&mut core, mango, Transport::Playing);
    let (track, item_asked, _) = asked(&reported).expect("the rule plays the track");
    assert_eq!(item_asked, id(TRACK));
    report(&mut core, track, Transport::Playing);
    let session = core.session(&key("speaker")).expect("the track plays");
    assert_eq!(session.owner, key("family"));
}

/// The entries a step adds to the history of the family.
fn recorded(outputs: &[Output]) -> Vec<history::Entry> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == "history/family" => {
                Some(serde_json::from_slice(entry).unwrap())
            }
            _ => None,
        })
        .collect()
}

/// What the queue plays after an entry is in the history as started by the queue (F-STAT-2), and the entry that came to
/// its end as finished.
#[test]
fn what_the_queue_plays_next_is_in_the_history_as_the_queue_s() {
    let mut core = start(&with_keys(json!({ "household": { "history": true } })));
    let list = enter_folder(&mut core);
    let outputs = core.step(press(key_of(&list, "apple")));
    let mut entries = recorded(&outputs);
    let (play, _, _) = asked(&outputs).expect("apple plays");
    entries.extend(recorded(&report(&mut core, play, Transport::Playing)));
    entries.extend(recorded(&at(&mut core, play, 59_000)));
    let outputs = report(&mut core, play, Transport::Stopped);
    entries.extend(recorded(&outputs));
    let (next, item, _) = asked(&outputs).expect("the next entry plays");
    assert_eq!(item, id(MANGO));
    entries.extend(recorded(&report(&mut core, next, Transport::Playing)));
    let whats: Vec<&history::What> = entries.iter().map(|entry| &entry.what).collect();
    assert!(
        matches!(
            whats[..],
            [
                history::What::Started { origin: history::Origin::Device, .. },
                history::What::Ended { finished: true, .. },
                history::What::Started { origin: history::Origin::Queue, item, .. },
            ] if *item == id(MANGO)
        ),
        "{whats:?}"
    );
}

#[test]
fn an_entry_stopped_by_jukelet_or_failed_is_not_followed() {
    let mut core = start(&with_keys(json!({})));
    let (play, _) = play_entry(&mut core, "Zebra");
    at(&mut core, play, 10_000);
    core.step(Input::StopRequested {
        output: key("speaker"),
        user: jukelet_core::User::default(),
    });
    assert_eq!(asked(&report(&mut core, play, Transport::Stopped)), None);
}

#[test]
fn core_next_none_plays_only_the_entry_pressed() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "none" } } }),
    ));
    let (play, _) = play_entry(&mut core, "Zebra");
    assert_eq!(asked(&ends(&mut core, play)), None);
}

#[test]
fn the_order_of_the_list_is_the_order_of_the_queue() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.sort": "title" } } }),
    ));
    // Sorted by title: apple, Mango, Zebra.
    let (play, _) = play_entry(&mut core, "Mango");
    let (_, item, _) = asked(&ends(&mut core, play)).unwrap();
    assert_eq!(item, id(ZEBRA));
}

#[test]
fn next_and_previous_move_through_the_queue_and_are_refused_at_its_ends() {
    let mut core = start(&with_keys(json!({})));
    let (play, list) = play_entry(&mut core, "Zebra");
    let (next, previous) = (key_of(&list, "⏭"), key_of(&list, "⏮"));
    // Previous on the first entry plays it again from its start.
    at(&mut core, play, 2_000);
    let (play, item, start) = asked(&core.step(press(previous))).unwrap();
    assert_eq!((item, start), (id(ZEBRA), 0));
    report(&mut core, play, Transport::Playing);
    let (play, item, _) = asked(&core.step(press(next))).unwrap();
    assert_eq!(item, id(APPLE));
    report(&mut core, play, Transport::Playing);
    // Early in an item, previous goes to the one before; later, it plays the item again from its start.
    at(&mut core, play, 3_000);
    let (play, item, start) = asked(&core.step(press(previous))).unwrap();
    assert_eq!((item, start), (id(ZEBRA), 0));
    report(&mut core, play, Transport::Playing);
    at(&mut core, play, 20_000);
    let (play, item, start) = asked(&core.step(press(previous))).unwrap();
    assert_eq!((item, start), (id(ZEBRA), 0));
    report(&mut core, play, Transport::Playing);
    // To the last entry, and past it: refused.
    let (play, _, _) = asked(&core.step(press(next))).unwrap();
    report(&mut core, play, Transport::Playing);
    let (play, item, _) = asked(&core.step(press(next))).unwrap();
    assert_eq!(item, id(MANGO));
    report(&mut core, play, Transport::Playing);
    let refused = core.step(press(next));
    assert_eq!(asked(&refused), None);
    assert!(events(&refused).contains(&&Event::SkipRefused {
        surface: Some(DECK),
        output: key("speaker"),
    }));
}

/// The queue's entries play in the session that the press on an entry started (ADR 0014): it keeps the station and the
/// surface it came from when another surface of the station presses next and when the queue goes on by itself, while
/// the surface of the latest request is the one that asked for it.
#[test]
fn a_queue_goes_on_in_the_session_its_first_press_started() {
    let mut core = start(&with_keys(json!({})));
    let remote = SurfaceId(2);
    let shown = core.step(Input::SurfaceAttached {
        surface: remote,
        grid: Grid::new(3, 5).unwrap(),
        name: "remote".into(),
        station: "home".parse().unwrap(),
    });
    let (play, _) = play_entry(&mut core, "Zebra");
    let pressed = SessionOrigin::Station {
        station: key("home"),
        surface: DECK,
    };
    let session = core.session(&key("speaker")).expect("the entry plays");
    assert_eq!(
        (session.origin, session.surface),
        (pressed.clone(), Some(DECK))
    );

    report(&mut core, play, Transport::Playing);
    let next = core.step(Input::KeyPressed {
        surface: remote,
        key: key_of(&shown, "⏭"),
    });
    let (play, item, _) = asked(&next).expect("next plays the entry after");
    assert_eq!(item, id(APPLE));
    let session = core.session(&key("speaker")).unwrap();
    assert_eq!(
        (session.origin, session.surface),
        (pressed.clone(), Some(remote))
    );

    report(&mut core, play, Transport::Playing);
    let (_, item, _) = asked(&ends(&mut core, play)).expect("the queue goes on");
    assert_eq!(item, id(MANGO));
    assert_eq!(core.session(&key("speaker")).unwrap().origin, pressed);
}

#[test]
fn next_is_refused_for_an_item_pressed_outside_a_list() {
    let mut core = start(&with_keys(json!({})));
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let (play, _, _) = asked(&core.step(press(key_of(&home, "Track")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let refused = core.step(press(key_of(&home, "⏭")));
    assert_eq!(asked(&refused), None);
    assert!(
        events(&refused)
            .iter()
            .any(|event| matches!(event, Event::SkipRefused { .. }))
    );
}

#[test]
fn shuffle_plays_the_entry_pressed_first_and_then_every_other_once() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "shuffle" } } }),
    ));
    let (mut play, _) = play_entry(&mut core, "Mango");
    let mut played = vec![id(MANGO)];
    while let Some((next, item, _)) = asked(&ends(&mut core, play)) {
        played.push(item);
        report(&mut core, next, Transport::Playing);
        play = next;
    }
    assert_eq!(played[0], id(MANGO));
    let mut sorted = played.clone();
    sorted.sort();
    let mut all = vec![id(ZEBRA), id(APPLE), id(MANGO)];
    all.sort();
    assert_eq!(sorted, all);
}

/// The folder is set to go on where its listener left each entry (D234).
fn resuming() -> Config {
    with_keys(json!({ "behaviours": { "folder": { "core.resume": true } } }))
}

#[test]
fn the_next_entry_goes_on_where_its_owner_left_it() {
    let mut core = start(&resuming());
    let (play, list) = play_entry(&mut core, "apple");
    at(&mut core, play, 40_000);
    // Zebra is pressed while apple plays; next from Zebra goes on with apple at 40 s.
    let (play, item, _) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
    assert_eq!(item, id(ZEBRA));
    report(&mut core, play, Transport::Playing);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "⏭")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 40_000));
}

/// By default an entry left midway starts from its start when it is played again, by next as by a press (D234); the
/// entry that plays, pressed again, goes on from where it is.
#[test]
fn by_default_an_entry_left_midway_starts_from_its_start() {
    let mut core = start(&with_keys(json!({})));
    let (play, list) = play_entry(&mut core, "apple");
    at(&mut core, play, 40_000);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "apple")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 40_000));
    let (play, _, _) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let (play, item, start) = asked(&core.step(press(key_of(&list, "⏭")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 0));
    report(&mut core, play, Transport::Playing);
    at(&mut core, play, 20_000);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
    assert_eq!(item, id(ZEBRA));
    assert_eq!(start, 0);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "apple")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 0));
}

/// A value set on the folder itself, or on its placement, decides over the household's and its type's (D234).
#[test]
fn the_folder_s_own_value_of_core_resume_decides() {
    let left_at_40_s = |core: &mut Core| {
        let (play, list) = play_entry(core, "apple");
        at(core, play, 40_000);
        let (play, _, _) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
        report(core, play, Transport::Playing);
        asked(&core.step(press(key_of(&list, "apple")))).unwrap().2
    };
    let mut core = start(&with_keys(json!({
        "behaviours": { "core.resume": false },
        "items": { FOLDER: { "core.resume": true } }
    })));
    assert_eq!(left_at_40_s(&mut core), 40_000);
    let mut core = start(&with_keys(json!({
        "behaviours": { "folder": { "core.resume": true } },
        "screens": { "home": { "placements": { "folder": { "behaviours": { "core.resume": false } } } } }
    })));
    assert_eq!(left_at_40_s(&mut core), 0);
}

/// A value set on the screen the folder was entered from holds for next too, which keeps to what the press decided
/// (D234; found by the review of the change).
#[test]
fn next_keeps_to_the_value_of_the_screen_the_folder_was_entered_from() {
    let mut core = start(&with_keys(json!({
        "screens": { "home": { "behaviours": { "core.resume": true } } }
    })));
    let (play, list) = play_entry(&mut core, "apple");
    at(&mut core, play, 40_000);
    let (play, _, _) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "⏭")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 40_000));
}

/// A folder's own value holds for the folders in it, where nothing nearer is set (D234; found by the review of the
/// change).
#[test]
fn a_folder_s_own_value_holds_for_the_folders_in_it() {
    const ONE: &str = "itm_00000000000000000000000006";
    const TWO: &str = "itm_00000000000000000000000007";
    let mut core = start(&with_keys(json!({
        "items": { FOLDER: { "core.resume": true } }
    })));
    core.step(press(1));
    let mut listed = entries();
    listed[4].ancestors = vec![id(FOLDER)];
    let list = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: listed,
        released: Default::default(),
    });
    core.step(press(key_of(&list, "Inner")));
    let inner = |external: &str, title: &str| Item {
        ancestors: vec![id(INNER), id(FOLDER)],
        ..item(external, title, Some(ItemType::File), false, stream(title))
    };
    let list = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(INNER),
        entries: vec![inner(ONE, "One"), inner(TWO, "Two")],
        released: Default::default(),
    });
    let (play, _, _) = asked(&core.step(press(key_of(&list, "One")))).unwrap();
    report(&mut core, play, Transport::Playing);
    at(&mut core, play, 40_000);
    let (play, _, _) = asked(&core.step(press(key_of(&list, "Two")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "One")))).unwrap();
    assert_eq!((item, start), (id(ONE), 40_000));
}

/// Found by the review of D3: an entry that the speaker stopped midway, as when someone plays something else on it or
/// presses its stop button, is not followed; one stopped near its end is.
#[test]
fn an_entry_stopped_on_the_speaker_midway_is_not_followed() {
    let mut core = start(&with_keys(json!({})));
    let (play, _) = play_entry(&mut core, "Zebra");
    at(&mut core, play, 30_000);
    assert_eq!(asked(&report(&mut core, play, Transport::Stopped)), None);
}

/// Found by the review of D3: previous counts the seconds an item has played since it started, not its position, so
/// an item that went on from where it was left goes back to the one before within its first seconds.
#[test]
fn previous_soon_after_an_item_went_on_from_where_it_was_left_goes_back() {
    let mut core = start(&resuming());
    let (play, list) = play_entry(&mut core, "apple");
    at(&mut core, play, 40_000);
    let (play, _, _) = asked(&core.step(press(key_of(&list, "Zebra")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let (play, item, start) = asked(&core.step(press(key_of(&list, "⏭")))).unwrap();
    assert_eq!((item, start), (id(APPLE), 40_000));
    report(&mut core, play, Transport::Playing);
    at(&mut core, play, 42_000);
    let (_, item, start) = asked(&core.step(press(key_of(&list, "⏮")))).unwrap();
    assert_eq!((item, start), (id(ZEBRA), 0));
}

#[test]
fn a_refused_skip_marks_its_key() {
    let mut core = start(&with_keys(json!({})));
    let (play, list) = play_entry(&mut core, "Mango");
    let next = key_of(&list, "⏭");
    let _ = play;
    let refused = core.step(press(next));
    let tiles = refused.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles),
        _ => None,
    });
    assert_eq!(
        tiles.expect("the key changed")[next].live,
        jukelet_domain::tile::Live::Refused
    );
}

#[test]
fn series_follows_as_container_until_series_are_built() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "series" } } }),
    ));
    let (play, _) = play_entry(&mut core, "Zebra");
    let (_, item, _) = asked(&ends(&mut core, play)).expect("the next entry plays");
    assert_eq!(item, id(APPLE));
}

/// Found by the review of D3: an entry whose length the output never says is not followed when it stops, since its
/// end cannot be told from someone else's playback.
#[test]
fn an_entry_of_unknown_length_is_not_followed() {
    let mut core = start(&with_keys(json!({})));
    let (play, _) = play_entry(&mut core, "Zebra");
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 30_000,
        duration_ms: None,
    });
    assert_eq!(asked(&report(&mut core, play, Transport::Stopped)), None);
}

/// "Oops" (D72) plays the entry again with its queue: after it, the next of the list follows.
#[test]
fn oops_plays_an_entry_again_with_its_queue() {
    let mut core = start(&with_keys(json!({ "templates": { "player": { "slots": {
        "oops": { "anchor": "row 1, last", "action": "playback.oops" }
    } } } })));
    let (apple, list) = play_entry(&mut core, "apple");
    at(&mut core, apple, 10_000);
    let outputs = core.step(press(key_of(&list, "Zebra")));
    let (zebra, item, _) = asked(&outputs).expect("Zebra was asked to play");
    assert_eq!(item, id(ZEBRA));
    report(&mut core, zebra, Transport::Playing);

    let outputs = core.step(press(key_of(&list, "⏪")));
    let (again, item, start_ms) = asked(&outputs).expect("apple plays again");
    assert_eq!((item, start_ms), (id(APPLE), 10_000));
    report(&mut core, again, Transport::Playing);
    let (_, item, _) = asked(&ends(&mut core, again)).expect("the next of the queue follows");
    assert_eq!(item, id(MANGO));
}

/// An entry started in silence whose queue has gone on to the next is still what the press started: "oops" stops it.
#[test]
fn oops_stops_the_queue_that_a_press_in_silence_started() {
    let mut core = start(&with_keys(json!({ "templates": { "player": { "slots": {
        "oops": { "anchor": "row 1, last", "action": "playback.oops" }
    } } } })));
    let (apple, list) = play_entry(&mut core, "apple");
    let (mango, item, _) = asked(&ends(&mut core, apple)).expect("the next of the queue follows");
    assert_eq!(item, id(MANGO));
    report(&mut core, mango, Transport::Playing);
    at(&mut core, mango, 20_000);
    report(&mut core, mango, Transport::Paused);
    let family = key("family");
    assert!(
        core.progress(&family, id(APPLE))
            .is_some_and(|record| record.finished)
    );
    assert!(core.progress(&family, id(MANGO)).is_some());
    let outputs = core.step(press(key_of(&list, "⏪")));
    assert!(
        effects(&outputs).contains(&&Effect::Stop {
            output: key("speaker")
        }),
        "{outputs:?}"
    );
    // Neither the entry begun by mistake nor the one its queue went on to keeps what it played.
    assert_eq!(core.progress(&family, id(APPLE)), None);
    assert_eq!(core.progress(&family, id(MANGO)), None);
}

#[test]
fn group_plays_the_entries_after_the_one_pressed_and_then_those_before_it() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "group" } } }),
    ));
    let (mut play, _) = play_entry(&mut core, "apple");
    let mut played = vec![id(APPLE)];
    while let Some((next, item, _)) = asked(&ends(&mut core, play)) {
        played.push(item);
        report(&mut core, next, Transport::Playing);
        play = next;
    }
    // Mango after apple, then round to Zebra, and no more: each once.
    assert_eq!(played, [id(APPLE), id(MANGO), id(ZEBRA)]);
}

#[test]
fn artist_plays_the_entry_pressed_and_asks_for_the_albums_of_its_artist() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "artist" } } }),
    ));
    // The entries of the folder are inside it, as a source's entries are inside their album and its artist.
    core.step(press(1));
    let inside = (entries().into_iter())
        .map(|entry| Item {
            ancestors: vec![id(FOLDER)],
            ..entry
        })
        .collect();
    let list = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: inside,
        released: Default::default(),
    });
    let outputs = core.step(press(key_of(&list, "Mango")));
    let (play, item, _) = asked(&outputs).expect("the entry plays");
    assert_eq!(item, id(MANGO));
    let listed = |outputs: &[Output]| {
        (effects(outputs).into_iter())
            .filter(|effect| matches!(effect, Effect::ListArtist { .. }))
            .count()
    };
    assert!(
        effects(&outputs).contains(&&Effect::ListArtist {
            output: key("speaker"),
            profile: key("family"),
            mode: None,
            item: id(MANGO),
            of: None,
        }),
        "{outputs:?}"
    );
    // A press on it again while it starts asks for nothing more: no play was asked.
    let again = core.step(press(key_of(&list, "Mango")));
    assert_eq!(asked(&again), None);
    assert_eq!(listed(&again), 0, "{again:?}");
    // Nor does a press that is refused: the entry over HTTPS, which the speaker does not play.
    let refused = core.step(press(key_of(&list, "Secure")));
    assert_eq!(listed(&refused), 0, "{refused:?}");
    report(&mut core, play, Transport::Playing);
    // What the host lists is what follows, in its order, the entry that plays passed over.
    let albums = vec![
        item_of(ZEBRA, "Zebra"),
        item_of(MANGO, "Mango"),
        item_of(APPLE, "apple"),
    ];
    core.step(Input::ArtistListed {
        output: key("speaker"),
        item: id(MANGO),
        entries: albums.clone(),
    });
    let (play, item, _) = asked(&ends(&mut core, play)).expect("the artist goes on");
    assert_eq!(item, id(ZEBRA));
    report(&mut core, play, Transport::Playing);
    // An answer that comes for what no longer waits for it changes nothing.
    core.step(Input::ArtistListed {
        output: key("speaker"),
        item: id(MANGO),
        entries: albums,
    });
    let (play, item, _) = asked(&ends(&mut core, play)).expect("the artist goes on");
    assert_eq!(item, id(APPLE));
    report(&mut core, play, Transport::Playing);
    assert_eq!(asked(&ends(&mut core, play)), None);
}

fn item_of(external: &str, title: &str) -> Item {
    item(
        external,
        title,
        Some(ItemType::File),
        false,
        stream(external),
    )
}

/// A press on an artist entered to play is answered by the first tracks its source lists. The tracks of its albums
/// are asked for once one plays, for the artist itself, and follow when they come, also when the queue has gone on
/// meanwhile.
#[test]
fn an_artist_plays_from_its_first_tracks_and_the_others_follow_when_they_come() {
    let config = with_keys(json!({ "behaviours": { "artist": { "core.on-enter": "play" } } }));
    let mut setup = setup(&config);
    setup.items[1].item_type = Some(ItemType::Artist);
    let mut core = attached(Core::new(setup));
    let pressed = core.step(press(1));
    assert_eq!(
        effects(&pressed),
        [&Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER)
        }]
    );
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item_of(ZEBRA, "Zebra"), item_of(APPLE, "apple")],
        released: Default::default(),
    });
    let (play, item, _) = asked(&outputs).expect("the artist plays");
    assert_eq!(item, id(ZEBRA));
    assert!(
        effects(&outputs).contains(&&Effect::ListArtist {
            output: key("speaker"),
            profile: key("family"),
            mode: None,
            item: id(ZEBRA),
            of: Some(id(FOLDER)),
        }),
        "{outputs:?}"
    );
    report(&mut core, play, Transport::Playing);
    // The queue goes on with what the press had before the albums are listed.
    let (play, item, _) = asked(&ends(&mut core, play)).expect("the first tracks go on");
    assert_eq!(item, id(APPLE));
    report(&mut core, play, Transport::Playing);
    core.step(Input::ArtistListed {
        output: key("speaker"),
        item: id(ZEBRA),
        entries: vec![
            item_of(ZEBRA, "Zebra"),
            item_of(APPLE, "apple"),
            item_of(MANGO, "Mango"),
        ],
    });
    // What has played is not played again: the track that is new follows, and the queue ends with it.
    let (play, item, _) = asked(&ends(&mut core, play)).expect("the other albums follow");
    assert_eq!(item, id(MANGO));
    report(&mut core, play, Transport::Playing);
    assert_eq!(asked(&ends(&mut core, play)), None);
}

/// The albums of an artist that come after its session ended are still its queue's: played again, the item goes on
/// through them in an order drawn when they came, as `core.next: shuffle` says for the artist.
#[test]
fn the_albums_of_an_artist_that_come_after_its_session_ended_are_shuffled_too() {
    let config = with_keys(json!({
        "templates": { "player": { "slots": {
            "toggle": { "anchor": "row -1, column 2", "action": "playback.play-pause" }
        } } },
        "behaviours": { "artist": { "core.on-enter": "play", "core.next": "shuffle" } }
    }));
    // The key of play and pause is the second of the last of the three rows, as its slot says.
    let toggle = 11;
    let mut setup = setup(&config);
    setup.items[1].item_type = Some(ItemType::Artist);
    let mut core = attached(Core::new(setup));
    core.step(press(1));
    let outputs = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item_of(ZEBRA, "Zebra")],
        released: Default::default(),
    });
    let (play, _, _) = asked(&outputs).expect("the artist plays");
    report(&mut core, play, Transport::Playing);
    core.step(Input::StopRequested {
        output: key("speaker"),
        user: jukelet_core::User::default(),
    });
    report(&mut core, play, Transport::Stopped);

    let others: Vec<String> = (11..18)
        .map(|n| format!("itm_000000000000000000000000{n}"))
        .collect();
    let mut listed = vec![item_of(ZEBRA, "Zebra")];
    listed.extend(others.iter().map(|other| item_of(other, other)));
    let in_order: Vec<ItemId> = listed.iter().map(|item| item.id).collect();
    core.step(Input::ArtistListed {
        output: key("speaker"),
        item: id(ZEBRA),
        entries: listed,
    });

    let (mut play, item, _) = asked(&core.step(press(toggle))).expect("Zebra plays again");
    let mut played = vec![item];
    report(&mut core, play, Transport::Playing);
    while let Some((next, item, _)) = asked(&ends(&mut core, play)) {
        played.push(item);
        report(&mut core, next, Transport::Playing);
        play = next;
    }
    assert_eq!(played[0], id(ZEBRA));
    assert_ne!(played, in_order, "the order the source listed them in");
    let (mut sorted, mut all) = (played.clone(), in_order);
    sorted.sort();
    all.sort();
    assert_eq!(sorted, all);
}

/// An artist whose `core.next` says `none` plays one track, and one whose `core.next` says `group` keeps to the
/// tracks the press listed: nothing more is asked of its source for either.
#[test]
fn an_artist_that_does_not_go_on_with_all_its_tracks_asks_for_no_albums() {
    for (next, follows) in [("none", None), ("group", Some(id(APPLE)))] {
        let config = with_keys(json!({
            "behaviours": { "artist": { "core.on-enter": "play", "core.next": next } }
        }));
        let mut setup = setup(&config);
        setup.items[1].item_type = Some(ItemType::Artist);
        let mut core = attached(Core::new(setup));
        core.step(press(1));
        let outputs = core.step(Input::EntriesListed {
            surface: DECK,
            item: id(FOLDER),
            entries: vec![item_of(ZEBRA, "Zebra"), item_of(APPLE, "apple")],
            released: Default::default(),
        });
        let (play, _, _) = asked(&outputs).expect("the artist plays");
        assert!(
            !(effects(&outputs).iter()).any(|effect| matches!(effect, Effect::ListArtist { .. })),
            "{next}: {outputs:?}"
        );
        report(&mut core, play, Transport::Playing);
        // An answer nobody asked for changes nothing.
        core.step(Input::ArtistListed {
            output: key("speaker"),
            item: id(ZEBRA),
            entries: vec![item_of(ZEBRA, "Zebra"), item_of(MANGO, "Mango")],
        });
        let after = asked(&ends(&mut core, play)).map(|(_, item, _)| item);
        assert_eq!(after, follows, "{next}");
    }
}

#[test]
fn artist_asks_for_nothing_for_an_entry_inside_nothing() {
    let mut core = start(&with_keys(
        json!({ "behaviours": { "folder": { "core.next": "artist" } } }),
    ));
    // The entries of [`entries`] name no ancestors, as a station or a file of the configuration names none.
    let list = enter_folder(&mut core);
    let outputs = core.step(press(key_of(&list, "Mango")));
    assert!(asked(&outputs).is_some());
    assert!(
        !(effects(&outputs).iter()).any(|effect| matches!(effect, Effect::ListArtist { .. })),
        "{outputs:?}"
    );
}

/// Next by a call of the API that waits for the node to describe its entry is answered before the entry is known; what
/// refuses it then is told as a call's refusal, which nobody waits for any longer.
#[test]
fn a_call_s_next_that_waits_for_its_entry_tells_its_refusal_as_a_call_s() {
    let config = with_keys(json!({
        "screens": { "home": {
            "behaviours": { "core.next": "group" },
            "placements": { "mango": { "order": 4, "item": MANGO } }
        } }
    }));
    let mut core = Core::new(setup(&config));
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let (play, _, _) = asked(&core.step(press(key_of(&home, "Track")))).unwrap();
    report(&mut core, play, Transport::Playing);
    let waits = core.step(Input::Skip {
        output: key("speaker"),
        forward: true,
    });
    assert_eq!(
        waits.first(),
        Some(&Output::Event(Event::CallWaits {
            output: key("speaker")
        })),
        "this call waits: {waits:?}"
    );
    assert!(
        effects(&waits).contains(&&Effect::DescribeNext {
            output: key("speaker"),
            item: id(MANGO),
        }),
        "{waits:?}"
    );
    assert!(
        !waits.contains(&Output::Event(Event::CallRefused {
            output: key("speaker")
        })),
        "the call waits: {waits:?}"
    );
    // The source does not have Mango: the queue has nothing after it, and the call's next is refused.
    let refused = core.step(Input::NextDescribed {
        output: key("speaker"),
        item: id(MANGO),
        refused: None,
    });
    assert_eq!(asked(&refused), None);
    assert!(
        refused.contains(&Output::Event(Event::CallRefused {
            output: key("speaker")
        })),
        "{refused:?}"
    );
}

/// The queue that goes on by itself to an entry the node does not know yet waits for it too; that is no call's wait, so
/// a call that played at once meanwhile is not answered as waiting.
#[test]
fn the_queue_s_own_wait_is_no_call_s() {
    let config = with_keys(json!({
        "screens": { "home": {
            "behaviours": { "core.next": "group" },
            "placements": { "mango": { "order": 4, "item": MANGO } }
        } }
    }));
    let mut core = Core::new(setup(&config));
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let (play, _, _) = asked(&core.step(press(key_of(&home, "Track")))).unwrap();
    report(&mut core, play, Transport::Playing);
    // The track ends, and the queue waits for Mango by itself.
    let waits = ends(&mut core, play);
    assert!(
        effects(&waits).contains(&&Effect::DescribeNext {
            output: key("speaker"),
            item: id(MANGO),
        }),
        "{waits:?}"
    );
    assert!(
        !waits.contains(&Output::Event(Event::CallWaits {
            output: key("speaker")
        })),
        "{waits:?}"
    );
}
