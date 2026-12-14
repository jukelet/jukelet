//! The JSON form of the API. These documents are the contract: a change here is a change for every client.

use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::node::{
    Cell, Compatibility, Compatible, Described, NotPlayableBecause, OutputAccepts, Overview, Plays,
    SourceOffers, Unplayable,
};
use jukelet_api::playback::{
    Next, Now, NowPlaying, Pause, Play, Playing, Previous, Resume, SetVolume, State, Stop,
    VolumeSet,
};
use jukelet_api::rules::RefusedBecause;
use jukelet_api::station::{Modes, Named};
use jukelet_api::stream::{Event, Message, Subscribe, Topic};
use jukelet_api::surface::{Gesture, Key, KeyRefusal, Live, Press, Screen, Shown};
use jukelet_api::{Kind, Operation};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The value is written as `document` and reads back from it unchanged.
fn is_written_as<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    value: &T,
    document: Value,
) {
    assert_eq!(serde_json::to_value(value).unwrap(), document);
    assert_eq!(&serde_json::from_value::<T>(document).unwrap(), value);
}

fn shown() -> Shown {
    Shown {
        screen: "stories".parse().unwrap(),
        name: "Bajki".into(),
        rows: 1,
        columns: 2,
        page: 0,
        pages: 1,
        keys: vec![
            Key {
                tile: "9a240d53e21a598c".into(),
                label: "Strażak Sam".into(),
                live: Live::Playing,
                text: "Strażak Sam, playing".into(),
                double_press: true,
                artwork_as_given: false,
                refused: None,
            },
            Key {
                tile: "06285bd1355d6429".into(),
                label: String::new(),
                live: Live::Idle,
                text: String::new(),
                double_press: false,
                artwork_as_given: false,
                refused: None,
            },
        ],
        long_press_ms: 600,
        double_press_ms: 300,
    }
}

fn playing() -> Playing {
    Playing {
        output: "living-room".parse().unwrap(),
        volume: Some(35),
        now: Some(Now {
            item: "itm_72x8ws9vs0ytzn5rbpe61m8ngr".parse().unwrap(),
            title: "Trójka".into(),
            state: State::Starting,
            stream: None,
            owner: Some("mia".parse().unwrap()),
        }),
        left_owner: None,
    }
}

#[test]
fn operations_have_stable_names() {
    assert_eq!((Press::NAME, Press::KIND), ("surface.press", Kind::Command));
    assert_eq!(
        (Screen::NAME, Screen::KIND),
        ("surface.screen", Kind::Query)
    );
    assert_eq!(
        (NowPlaying::NAME, NowPlaying::KIND),
        ("playback.now-playing", Kind::Query)
    );
}

#[test]
fn a_press() {
    let press = Press {
        surface: "virtual-deck".parse().unwrap(),
        key: 5,
        gesture: Gesture::Press,
    };
    is_written_as(
        &press,
        json!({ "surface": "virtual-deck", "key": 5, "gesture": "press" }),
    );
    // The gesture may be left out; a plain press is meant.
    let short: Press =
        serde_json::from_value(json!({ "surface": "virtual-deck", "key": 5 })).unwrap();
    assert_eq!(short, press);
}

#[test]
fn a_screen() {
    is_written_as(
        &Screen {
            surface: "virtual-deck".parse().unwrap(),
        },
        json!({ "surface": "virtual-deck" }),
    );
    is_written_as(
        &shown(),
        json!({
            "screen": "stories", "name": "Bajki",
            "rows": 1, "columns": 2, "page": 0, "pages": 1,
            "keys": [
                { "tile": "9a240d53e21a598c", "label": "Strażak Sam", "live": "playing",
                  "text": "Strażak Sam, playing", "double-press": true },
                { "tile": "06285bd1355d6429", "label": "", "live": "idle", "text": "",
                  "double-press": false },
            ],
            "long-press-ms": 600, "double-press-ms": 300,
        }),
    );
}

/// A key whose press was refused says why, with what the reason names.
#[test]
fn a_refused_key() {
    let key = Key {
        tile: "0d3f5b8c2e7a9146".into(),
        label: "Album".into(),
        live: Live::Refused,
        text: "Album, cannot be played".into(),
        double_press: false,
        artwork_as_given: false,
        refused: Some(KeyRefusal {
            because: RefusedBecause::AccountBusy,
            source: Some("spotify".parse().unwrap()),
            account: Some("family".parse().unwrap()),
            rule: None,
            output: Some("connect/kids-room".parse().unwrap()),
        }),
    };
    is_written_as(
        &key,
        json!({
            "tile": "0d3f5b8c2e7a9146", "label": "Album", "live": "refused",
            "text": "Album, cannot be played", "double-press": false,
            "refused": {
                "because": "account-busy", "source": "spotify", "account": "family",
                "output": "connect/kids-room"
            }
        }),
    );
}

#[test]
fn now_playing() {
    is_written_as(
        &NowPlaying {
            output: "living-room".parse().unwrap(),
        },
        json!({ "output": "living-room" }),
    );
    is_written_as(
        &playing(),
        json!({
            "output": "living-room",
            "volume": 35,
            "now": {
                "item": "itm_72x8ws9vs0ytzn5rbpe61m8ngr", "title": "Trójka", "state": "starting", "owner": "mia",
            },
        }),
    );
    // An output that has reported no volume is written without one.
    let silent = Playing {
        output: "living-room".parse().unwrap(),
        volume: None,
        now: None,
        left_owner: None,
    };
    is_written_as(&silent, json!({ "output": "living-room", "now": null }));
    // What the output let go of while it held it paused is named by its owner.
    let left = Playing {
        left_owner: Some("mia".parse().unwrap()),
        ..silent
    };
    is_written_as(
        &left,
        json!({ "output": "living-room", "now": null, "left-owner": "mia" }),
    );
}

#[test]
fn a_volume_and_what_was_set() {
    is_written_as(
        &SetVolume {
            output: "living-room".parse().unwrap(),
            percent: 80,
        },
        json!({ "output": "living-room", "percent": 80 }),
    );
    // A ceiling of 45 held it back: the answer says so.
    is_written_as(&VolumeSet { percent: 45 }, json!({ "percent": 45 }));
}

#[test]
fn a_play_and_the_keys_of_playback() {
    is_written_as(
        &Play {
            output: "living-room".parse().unwrap(),
            item: "itm_00000000000000000000000001".parse().unwrap(),
        },
        json!({ "output": "living-room", "item": "itm_00000000000000000000000001" }),
    );
    let output = json!({ "output": "living-room" });
    let living_room = || "living-room".parse().unwrap();
    is_written_as(
        &Pause {
            output: living_room(),
        },
        output.clone(),
    );
    is_written_as(
        &Resume {
            output: living_room(),
        },
        output.clone(),
    );
    is_written_as(
        &Next {
            output: living_room(),
        },
        output.clone(),
    );
    is_written_as(
        &Previous {
            output: living_room(),
        },
        output,
    );
    // A field the operation does not have is refused, as a name written wrongly would be.
    assert!(
        serde_json::from_value::<Pause>(json!({ "output": "living-room", "station": "hall" }))
            .is_err()
    );
}

#[test]
fn the_stream() {
    let subscribe = Subscribe {
        topics: vec![
            Topic::Surface {
                surface: "virtual-deck".parse().unwrap(),
            },
            Topic::Playback {
                output: "living-room".parse().unwrap(),
            },
        ],
        after: Some(41),
    };
    is_written_as(
        &subscribe,
        json!({
            "topics": [
                { "topic": "surface", "surface": "virtual-deck" },
                { "topic": "playback", "output": "living-room" },
            ],
            "after": 41,
        }),
    );
    let first: Subscribe = serde_json::from_value(json!({ "topics": [] })).unwrap();
    assert_eq!(first.after, None, "a first subscription names no position");

    let message = Message {
        position: 42,
        event: Event::PlaybackChanged { playing: playing() },
    };
    let document = serde_json::to_value(&message).unwrap();
    assert_eq!(document["position"], 42);
    assert_eq!(document["event"]["event"], "playback-changed");
    assert_eq!(document["event"]["playing"]["now"]["title"], "Trójka");
    assert_eq!(
        serde_json::from_value::<Message>(document).unwrap(),
        message
    );

    let surface = Event::SurfaceChanged {
        surface: "virtual-deck".parse().unwrap(),
        screen: shown(),
    };
    let document = serde_json::to_value(&surface).unwrap();
    assert_eq!(document["event"], "surface-changed");
    assert_eq!(document["screen"]["keys"][0]["live"], "playing");

    let mode = Topic::Mode {
        station: "hall".parse().unwrap(),
    };
    is_written_as(&mode, json!({ "topic": "mode", "station": "hall" }));
    let modes = Event::ModeChanged {
        modes: Modes {
            station: "hall".parse().unwrap(),
            active: None,
            modes: vec![Named {
                key: "calm".parse().unwrap(),
                name: "Calm".into(),
            }],
        },
    };
    is_written_as(
        &modes,
        json!({
            "event": "mode-changed",
            "modes": { "station": "hall", "modes": [{ "key": "calm", "name": "Calm" }] },
        }),
    );
}

#[test]
fn an_error() {
    let error = Error {
        kind: ErrorKind::NotPlayable,
        message: "the output cannot play content of the service 'spotify'".into(),
        reason: Some("service-not-supported".into()),
    };
    is_written_as(
        &error,
        json!({
            "kind": "not-playable",
            "message": "the output cannot play content of the service 'spotify'",
            "reason": "service-not-supported",
        }),
    );
    let kinds = [
        (ErrorKind::Validation, "validation"),
        (ErrorKind::Permission, "permission"),
        (ErrorKind::Restriction, "restriction"),
        (ErrorKind::NotPlayable, "not-playable"),
        (ErrorKind::Conflict, "conflict"),
        (ErrorKind::ConfirmationPending, "confirmation-pending"),
        (ErrorKind::Unavailable, "unavailable"),
    ];
    for (kind, name) in kinds {
        is_written_as(&kind, json!(name));
    }
}

#[test]
fn what_the_api_does_not_know_is_refused() {
    let unknown_field = json!({ "surface": "virtual-deck", "key": 5, "force": true });
    assert!(serde_json::from_value::<Press>(unknown_field).is_err());
    let bad_key = json!({ "surface": "Virtual Deck", "key": 5 });
    let error = serde_json::from_value::<Press>(bad_key)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Virtual Deck"), "{error}");
    assert!(
        serde_json::from_value::<Press>(json!({ "surface": "virtual-deck", "key": -1 })).is_err()
    );
    assert!(serde_json::from_value::<Topic>(json!({ "topic": "weather" })).is_err());
}

#[test]
fn every_type_has_a_json_schema() {
    fn schema<T: schemars::JsonSchema>() -> Value {
        serde_json::to_value(schemars::schema_for!(T)).unwrap()
    }
    let press = schema::<Press>();
    assert_eq!(press["properties"]["surface"]["type"], "string");
    assert_eq!(press["required"], json!(["surface", "key"]));
    assert_eq!(press["additionalProperties"], false);

    let shown = schema::<<Screen as Operation>::Output>();
    assert_eq!(shown["properties"]["keys"]["type"], "array");

    let message = schema::<Message>();
    assert!(message.to_string().contains("playback-changed"));
    let error = schema::<Error>();
    assert!(error.to_string().contains("confirmation-pending"));
    assert!(schema::<Subscribe>().to_string().contains("surface"));
    assert!(
        schema::<<NowPlaying as Operation>::Output>()
            .to_string()
            .contains("starting")
    );
}

#[test]
fn stopping_and_the_stream_of_a_browser_output() {
    assert_eq!((Stop::NAME, Stop::KIND), ("playback.stop", Kind::Command));
    is_written_as(
        &Stop {
            output: "demo/browser".parse().unwrap(),
        },
        json!({ "output": "demo/browser" }),
    );

    // The address is there for an output that was handed a stream, and left out otherwise.
    let with_stream = Now {
        item: "itm_72x8ws9vs0ytzn5rbpe61m8ngr".parse().unwrap(),
        title: "Scale".into(),
        state: State::Playing,
        stream: Some("http://127.0.0.1:7878/media/0123456789abcdef0123456789abcdef.wav".into()),
        owner: Some("mia".parse().unwrap()),
    };
    is_written_as(
        &with_stream,
        json!({
            "item": "itm_72x8ws9vs0ytzn5rbpe61m8ngr", "title": "Scale", "state": "playing",
            "stream": "http://127.0.0.1:7878/media/0123456789abcdef0123456789abcdef.wav", "owner": "mia",
        }),
    );
    let without = serde_json::to_value(Now {
        stream: None,
        ..with_stream
    })
    .unwrap();
    assert!(without.get("stream").is_none(), "{without}");
}

#[test]
fn the_compatibility_matrix() {
    assert_eq!(
        (Compatibility::NAME, Compatibility::KIND),
        ("node.compatibility", Kind::Query)
    );
    is_written_as(&Compatibility {}, json!({}));
    assert!(serde_json::from_value::<Compatibility>(json!({ "output": "local/jack" })).is_err());
    let words = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    let matrix = Compatible {
        sources: vec![SourceOffers {
            source: "files".parse().unwrap(),
            items: 4,
            undescribed: 1,
            forms: words(&["local-file", "service-uri/songs"]),
        }],
        outputs: vec![OutputAccepts {
            output: "speaker/kitchen".parse().unwrap(),
            services: Vec::new(),
            schemes: words(&["http"]),
            local_files: false,
            containers: words(&["mp3"]),
            codecs: words(&["mp3"]),
        }],
        transformers: words(&["file-server"]),
        cells: vec![Cell {
            source: "files".parse().unwrap(),
            output: "speaker/kitchen".parse().unwrap(),
            plays: Plays::Some,
            playable: 1,
            opened: 1,
            through: words(&["file-server"]),
            unplayable: vec![
                Unplayable {
                    because: NotPlayableBecause::EncodingNotSupported,
                    reason: "the output does not play the container ogg".into(),
                    items: 1,
                },
                Unplayable {
                    because: NotPlayableBecause::ServiceNotSupported,
                    reason: "the output cannot play content of the service 'songs'".into(),
                    items: 1,
                },
            ],
        }],
    };
    is_written_as(
        &matrix,
        json!({
            "sources": [{
                "source": "files", "items": 4, "undescribed": 1,
                "forms": ["local-file", "service-uri/songs"],
            }],
            "outputs": [{
                "output": "speaker/kitchen", "services": [], "schemes": ["http"], "local-files": false,
                "containers": ["mp3"], "codecs": ["mp3"],
            }],
            "transformers": ["file-server"],
            "cells": [{
                "source": "files", "output": "speaker/kitchen", "plays": "some", "playable": 1, "opened": 1,
                "through": ["file-server"],
                "unplayable": [
                    {
                        "because": "encoding-not-supported",
                        "reason": "the output does not play the container ogg", "items": 1,
                    },
                    {
                        "because": "service-not-supported",
                        "reason": "the output cannot play content of the service 'songs'", "items": 1,
                    },
                ],
            }],
        }),
    );
    for (plays, word) in [
        (Plays::All, "all"),
        (Plays::Some, "some"),
        (Plays::None, "none"),
        (Plays::Unknown, "unknown"),
    ] {
        is_written_as(&plays, json!(word));
    }
    is_written_as(
        &NotPlayableBecause::NoAcceptedForm,
        json!("no-accepted-form"),
    );
    // A reason that no cell can have, and a field the answer does not have, are not read.
    assert!(serde_json::from_value::<NotPlayableBecause>(json!("no-forms")).is_err());
    assert!(
        serde_json::from_value::<Unplayable>(json!({ "because": "no-accepted-form", "items": 1 }))
            .is_err()
    );
}

#[test]
fn the_overview_of_a_node() {
    assert_eq!(
        (Overview::NAME, Overview::KIND),
        ("node.overview", Kind::Query)
    );
    is_written_as(&Overview {}, json!({}));
    assert!(serde_json::from_value::<Overview>(json!({ "verbose": true })).is_err());
    let described = Described {
        surfaces: vec!["deck".parse().unwrap()],
        stations: vec!["living-room".parse().unwrap()],
        outputs: vec!["demo/browser".parse().unwrap()],
        default_output: "demo/browser".parse().unwrap(),
        station_details: vec![jukelet_api::node::StationDetails {
            station: "living-room".parse().unwrap(),
            output: "demo/browser".parse().unwrap(),
            surfaces: vec!["deck".parse().unwrap()],
        }],
        keeps_changes: true,
        sources: vec![jukelet_api::node::SourceDetails {
            source: "stream".parse().unwrap(),
            plugin: "spotify".into(),
            redirect: Some("https://auth.jukelet.org/callback".into()),
            accounts: vec![jukelet_api::node::AccountDetails {
                account: "kids".into(),
                label: "The children's".into(),
                default: true,
                signed_in: false,
                known: true,
            }],
            refuses: false,
        }],
        requests: vec![
            jukelet_api::node::SourceRequests {
                source: "files".parse().unwrap(),
                requests: 0,
                wait_s: None,
            },
            jukelet_api::node::SourceRequests {
                source: "stream".parse().unwrap(),
                requests: 1204,
                wait_s: Some(30),
            },
        ],
        failed: vec![
            jukelet_api::node::FailedInstance {
                kind: jukelet_api::node::InstanceKind::Output,
                name: "speakers".into(),
                station: None,
                plugin: "simulated-output".into(),
                failure: "panicked in output.play: no group".into(),
                failures: 2,
                again_in_s: Some(2),
            },
            jukelet_api::node::FailedInstance {
                kind: jukelet_api::node::InstanceKind::Surface,
                name: "virtual-surface/1".into(),
                station: Some("living-room".parse().unwrap()),
                plugin: "virtual-surface".into(),
                failure: "panicked while it was made: no device".into(),
                failures: 5,
                again_in_s: None,
            },
        ],
        state_replaced: Some(jukelet_api::node::StateReplaced {
            damage: "database disk image is malformed".into(),
            kept_as: "state-damaged-2026-12-01T03-00-00Z.db".into(),
            snapshot: Some("state-2026-11-30T03-00-00Z.db".into()),
            undone: Some("What the state database kept since this snapshot was taken (the node's clock then read 2026-11-30T03:00:00Z) is undone".into()),
        }),
        snapshots_failed: vec![jukelet_api::node::SnapshotFailed {
            kind: jukelet_api::node::SnapshotKind::AfterDeletion,
            reason: "a snapshot of the state is not taken into '/made-up/backups': the disk has 0.5 MB free, and the \
                     copy takes about 2.1 MB"
                .into(),
            since: "2026-12-01T03:00:00Z".into(),
        }],
        purge_owed: Some(jukelet_api::node::PurgeOwed {
            waiting: "nothing playing and no key pressed for 30 s".into(),
        }),
    };
    is_written_as(
        &described,
        json!({
            "surfaces": ["deck"], "stations": ["living-room"], "outputs": ["demo/browser"],
            "default-output": "demo/browser", "keeps-changes": true,
            "station-details": [
                { "station": "living-room", "output": "demo/browser", "surfaces": ["deck"] },
            ],
            "sources": [{
                "source": "stream",
                "plugin": "spotify",
                "redirect": "https://auth.jukelet.org/callback",
                "accounts": [
                    {
                        "account": "kids", "label": "The children's", "default": true, "signed-in": false,
                        "known": true,
                    },
                ],
                "refuses": false,
            }],
            "requests": [
                { "source": "files", "requests": 0 },
                { "source": "stream", "requests": 1204, "wait-s": 30 },
            ],
            "failed": [
                {
                    "kind": "output", "name": "speakers", "plugin": "simulated-output",
                    "failure": "panicked in output.play: no group", "failures": 2, "again-in-s": 2,
                },
                {
                    "kind": "surface", "name": "virtual-surface/1", "station": "living-room",
                    "plugin": "virtual-surface",
                    "failure": "panicked while it was made: no device", "failures": 5,
                },
            ],
            "state-replaced": {
                "damage": "database disk image is malformed",
                "kept-as": "state-damaged-2026-12-01T03-00-00Z.db",
                "snapshot": "state-2026-11-30T03-00-00Z.db",
                "undone": "What the state database kept since this snapshot was taken (the node's clock then read 2026-11-30T03:00:00Z) is undone",
            },
            "snapshots-failed": [{
                "kind": "after-deletion",
                "reason": "a snapshot of the state is not taken into '/made-up/backups': the disk has 0.5 MB free, \
                           and the copy takes about 2.1 MB",
                "since": "2026-12-01T03:00:00Z",
            }],
            "purge-owed": { "waiting": "nothing playing and no key pressed for 30 s" },
        }),
    );
    // A state replaced with no snapshot names none.
    let new_state = json!({ "damage": "file is not a database", "kept-as": "state-damaged-2026-12-01T03-00-00Z.db" });
    let new_state = serde_json::from_value::<jukelet_api::node::StateReplaced>(new_state).unwrap();
    assert_eq!(new_state.snapshot, None);
    assert_eq!(new_state.undone, None);
    // A node of before the fields were there keeps none and names no station.
    let older = json!({ "surfaces": [], "outputs": [], "default-output": "demo/browser" });
    let older = serde_json::from_value::<Described>(older).unwrap();
    assert!(!older.keeps_changes);
    assert!(older.stations.is_empty());
    assert!(older.station_details.is_empty());
    assert!(older.sources.is_empty());
    assert!(older.requests.is_empty());
    assert!(older.failed.is_empty());
    assert!(older.state_replaced.is_none());
    assert!(older.snapshots_failed.is_empty());
    assert!(older.purge_owed.is_none());
}

#[test]
fn the_configuration_is_changed_by_edits_and_its_overrides_are_listed() {
    use jukelet_api::config::{Change, Edit, Effect, Overridden, Override, Overrides, Place};

    assert_eq!(
        (Change::NAME, Change::KIND),
        ("config.change", Kind::Command)
    );
    assert_eq!(
        (Overrides::NAME, Overrides::KIND),
        ("config.overrides", Kind::Query)
    );
    let label = vec!["screens".to_string(), "stories".into(), "name".into()];
    let change = Change {
        edits: vec![
            Edit::Set {
                path: label.clone(),
                value: json!("Tales"),
            },
            Edit::Set {
                path: vec!["screens".into(), "music".into()],
                value: json!({ "$remove": true }),
            },
            Edit::Drop {
                path: label.clone(),
            },
        ],
        session: None,
        description: None,
    };
    is_written_as(
        &change,
        json!({ "edits": [
            { "set": { "path": ["screens", "stories", "name"], "value": "Tales" } },
            { "set": { "path": ["screens", "music"], "value": { "$remove": true } } },
            { "drop": { "path": ["screens", "stories", "name"] } },
        ] }),
    );
    // A change of the panel names its editing session, and may say what it does.
    let labelled = json!({ "edits": [], "session": "panel-1", "description": "renamed a screen" });
    let labelled = serde_json::from_value::<Change>(labelled).unwrap();
    assert_eq!(labelled.session.as_deref(), Some("panel-1"));
    assert_eq!(labelled.description.as_deref(), Some("renamed a screen"));
    assert!(serde_json::from_value::<Change>(json!({})).is_err());
    assert!(serde_json::from_value::<Change>(json!({ "edits": [{ "rename": {} }] })).is_err());
    assert!(
        serde_json::from_value::<Change>(json!({ "edits": [{ "set": { "path": [] } }] })).is_err()
    );

    let overridden = Overridden {
        overrides: vec![
            Override {
                path: label,
                effect: Effect::Changes,
                before: Some(json!("Stories")),
                after: Some(json!("Tales")),
                defined: Some(Place {
                    layer: "files".into(),
                    document: "home.yaml".into(),
                    line: Some(12),
                    column: Some(11),
                }),
            },
            Override {
                path: vec!["screens".into(), "gone".into()],
                effect: Effect::RemovesNothing,
                before: None,
                after: None,
                defined: None,
            },
        ],
    };
    is_written_as(
        &overridden,
        json!({ "overrides": [
            {
                "path": ["screens", "stories", "name"], "effect": "changes", "before": "Stories", "after": "Tales",
                "defined": { "layer": "files", "document": "home.yaml", "line": 12, "column": 11 },
            },
            { "path": ["screens", "gone"], "effect": "removes-nothing" },
        ] }),
    );
}

#[test]
fn the_profiles_of_a_station_and_a_switch() {
    use jukelet_api::station::{Named, Profile, Profiles, SwitchProfile};
    assert_eq!(
        (Profile::NAME, Profile::KIND),
        ("station.profile", Kind::Query)
    );
    assert_eq!(
        (SwitchProfile::NAME, SwitchProfile::KIND),
        ("station.switch-profile", Kind::Command)
    );
    is_written_as(
        &Profile {
            station: "living-room".parse().unwrap(),
        },
        json!({ "station": "living-room" }),
    );
    is_written_as(
        &SwitchProfile {
            station: "living-room".parse().unwrap(),
            profile: "mia".parse().unwrap(),
        },
        json!({ "station": "living-room", "profile": "mia" }),
    );
    let named = |key: &str, name: &str| Named {
        key: key.parse().unwrap(),
        name: name.into(),
    };
    is_written_as(
        &Profiles {
            station: "living-room".parse().unwrap(),
            active: named("mia", "Mia"),
            default: "family".parse().unwrap(),
            selectable: vec![named("family", "Family"), named("mia", "Mia")],
        },
        json!({
            "station": "living-room",
            "active": { "key": "mia", "name": "Mia" },
            "default": "family",
            "selectable": [{ "key": "family", "name": "Family" }, { "key": "mia", "name": "Mia" }],
        }),
    );
    is_written_as(
        &Topic::Station {
            station: "living-room".parse().unwrap(),
        },
        json!({ "topic": "station", "station": "living-room" }),
    );
}

#[test]
fn the_users_of_a_screen() {
    use jukelet_api::screen::{Used, Users};
    assert_eq!((Users::NAME, Users::KIND), ("screen.users", Kind::Query));
    is_written_as(
        &Users {
            screen: "stories".parse().unwrap(),
        },
        json!({ "screen": "stories" }),
    );
    is_written_as(
        &Used {
            screen: "stories".parse().unwrap(),
            profiles: vec!["leo".parse().unwrap(), "mia".parse().unwrap()],
        },
        json!({ "screen": "stories", "profiles": ["leo", "mia"] }),
    );
}

#[test]
fn the_blocked_interactions_of_a_station() {
    use jukelet_api::station::{Blocked, Blocking, Interaction, Interactions};
    assert_eq!(
        (Blocked::NAME, Blocked::KIND),
        ("station.blocked", Kind::Query)
    );
    is_written_as(
        &Blocked {
            station: "living-room".parse().unwrap(),
            after: None,
        },
        json!({ "station": "living-room" }),
    );
    is_written_as(
        &Blocked {
            station: "living-room".parse().unwrap(),
            after: Some(7),
        },
        json!({ "station": "living-room", "after": 7 }),
    );
    let at = |position: u64, what: Blocking| Interaction {
        position,
        at: "2026-12-01T19:04:05Z".into(),
        // The time service's confidence; none in an entry of a node before 0.3.
        confidence: (position == 1).then_some(jukelet_api::rules::Confidence::Trusted),
        what,
    };
    is_written_as(
        &Interactions {
            station: "living-room".parse().unwrap(),
            blocked: vec![
                at(
                    1,
                    Blocking::WrongPin {
                        profile: "leo".parse().unwrap(),
                        surface: Some("desk".into()),
                        failures: 3,
                    },
                ),
                at(2, Blocking::Locked { seconds: 300 }),
                at(
                    3,
                    Blocking::Refused {
                        profile: "leo".parse().unwrap(),
                        surface: None,
                    },
                ),
            ],
        },
        json!({
            "station": "living-room",
            "blocked": [
                { "position": 1, "at": "2026-12-01T19:04:05Z", "confidence": "trusted",
                  "what": { "kind": "wrong-pin", "profile": "leo", "surface": "desk", "failures": 3 } },
                { "position": 2, "at": "2026-12-01T19:04:05Z", "what": { "kind": "locked", "seconds": 300 } },
                { "position": 3, "at": "2026-12-01T19:04:05Z", "what": { "kind": "refused", "profile": "leo" } },
            ],
        }),
    );
}

#[test]
fn the_rule_log() {
    use jukelet_api::rules::{
        Confidence, Log, LogEntry, Logged, Outcome, RefusedBecause, RequestOutcome, Restricted,
        RuleDid, SceneStep, Skipped,
    };
    assert_eq!(Log::NAME, "rules.log");
    assert_eq!(Log::KIND, Kind::Query);
    is_written_as(
        &Log {
            after: Some(7),
            station: Some("hall".parse().unwrap()),
            rule: None,
        },
        json!({ "after": 7, "station": "hall" }),
    );
    let key = |key: &str| key.parse().unwrap();
    is_written_as(
        &Logged {
            entries: vec![
                LogEntry {
                    position: 8,
                    at: Some("2026-12-04T19:00:00Z".into()),
                    confidence: Some(Confidence::Trusted),
                    what: RuleDid::Fired {
                        rule: key("evening"),
                        station: key("hall"),
                    },
                },
                LogEntry {
                    position: 9,
                    at: Some("2026-12-04T19:00:00Z".into()),
                    confidence: Some(Confidence::Uncertain),
                    what: RuleDid::Acted {
                        rule: key("evening"),
                        station: key("hall"),
                        action: "volume.set".into(),
                        outcome: Outcome::Held {
                            to: 30,
                            rule: Some(key("quiet")),
                        },
                        scene: None,
                        steps: Vec::new(),
                    },
                },
                LogEntry {
                    position: 10,
                    at: None,
                    confidence: None,
                    what: RuleDid::Acted {
                        rule: key("sleep"),
                        station: key("hall"),
                        action: "timer.start".into(),
                        outcome: Outcome::Refused {
                            reason: RefusedBecause::NoClock,
                            rule: None,
                        },
                        scene: None,
                        steps: Vec::new(),
                    },
                },
                LogEntry {
                    position: 11,
                    at: Some("2026-12-04T20:10:00Z".into()),
                    confidence: Some(Confidence::Trusted),
                    what: RuleDid::ScheduleSkipped {
                        rule: key("evening"),
                        moment: "2026-12-04T19:00:00Z".into(),
                        why: Skipped::Late,
                    },
                },
                LogEntry {
                    position: 12,
                    at: Some("2026-12-04T20:11:00Z".into()),
                    confidence: Some(Confidence::Trusted),
                    what: RuleDid::Restricted {
                        rule: key("quiet"),
                        station: key("hall"),
                        command: Restricted::Volume { to: None },
                    },
                },
                LogEntry {
                    position: 13,
                    at: None,
                    confidence: None,
                    what: RuleDid::RequestDone {
                        rule: key("bell"),
                        station: key("hall"),
                        request: key("lights-off"),
                        outcome: RequestOutcome::Answered { status: 204 },
                    },
                },
                LogEntry {
                    position: 14,
                    at: None,
                    confidence: None,
                    what: RuleDid::RequestDone {
                        rule: key("bell"),
                        station: key("hall"),
                        request: key("lights-off"),
                        outcome: RequestOutcome::Failed {
                            reason: "io: connection refused".into(),
                        },
                    },
                },
            ],
            more_after: Some(14),
        },
        json!({ "entries": [
            { "position": 8, "at": "2026-12-04T19:00:00Z", "confidence": "trusted",
              "what": { "kind": "fired", "rule": "evening", "station": "hall" } },
            { "position": 9, "at": "2026-12-04T19:00:00Z", "confidence": "uncertain",
              "what": { "kind": "acted", "rule": "evening", "station": "hall", "action": "volume.set",
                        "outcome": { "result": "held", "to": 30, "rule": "quiet" } } },
            { "position": 10,
              "what": { "kind": "acted", "rule": "sleep", "station": "hall", "action": "timer.start",
                        "outcome": { "result": "refused", "reason": "no-clock" } } },
            { "position": 11, "at": "2026-12-04T20:10:00Z", "confidence": "trusted",
              "what": { "kind": "schedule-skipped", "rule": "evening", "moment": "2026-12-04T19:00:00Z", "why": "late" } },
            { "position": 12, "at": "2026-12-04T20:11:00Z", "confidence": "trusted",
              "what": { "kind": "restricted", "rule": "quiet", "station": "hall",
                        "command": { "command": "volume" } } },
            { "position": 13,
              "what": { "kind": "request-done", "rule": "bell", "station": "hall", "request": "lights-off",
                        "outcome": { "result": "answered", "status": 204 } } },
            { "position": 14,
              "what": { "kind": "request-done", "rule": "bell", "station": "hall", "request": "lights-off",
                        "outcome": { "result": "failed", "reason": "io: connection refused" } } }
        ], "more-after": 14 }),
    );
    // A scene a rule ran is one entry with its steps (D130).
    is_written_as(
        &LogEntry {
            position: 15,
            at: None,
            confidence: None,
            what: RuleDid::Acted {
                rule: key("evening"),
                station: key("hall"),
                action: "scene.run".into(),
                outcome: Outcome::Done,
                scene: Some(key("good-night")),
                steps: vec![
                    SceneStep {
                        action: "volume.set".into(),
                        outcome: Outcome::Done,
                    },
                    SceneStep {
                        action: "play".into(),
                        outcome: Outcome::Refused {
                            reason: RefusedBecause::Restricted,
                            rule: Some(key("quiet")),
                        },
                    },
                ],
            },
        },
        json!({ "position": 15,
                "what": { "kind": "acted", "rule": "evening", "station": "hall", "action": "scene.run",
                          "outcome": { "result": "done" }, "scene": "good-night",
                          "steps": [
                              { "action": "volume.set", "outcome": { "result": "done" } },
                              { "action": "play",
                                "outcome": { "result": "refused", "reason": "restricted", "rule": "quiet" } }
                          ] } }),
    );
}

#[test]
fn a_search_of_a_source() {
    use jukelet_api::search::{FoundItem, Search, SearchPage, SearchState};
    assert_eq!((Search::NAME, Search::KIND), ("source.search", Kind::Query));
    is_written_as(
        &Search {
            source: "spotify".parse().unwrap(),
            query: "miles da".into(),
            types: Some("album,track".into()),
            station: None,
            profile: Some("mia".parse().unwrap()),
            cursor: Some("album:10".into()),
            limit: Some(10),
        },
        json!({ "source": "spotify", "query": "miles da", "types": "album,track", "profile": "mia",
                "cursor": "album:10", "limit": 10 }),
    );
    let item = "itm_72x8ws9vs0ytzn5rbpe61m8ngr".parse().unwrap();
    is_written_as(
        &SearchPage {
            state: SearchState::Found,
            source: "spotify".parse().unwrap(),
            station: "demo".parse().unwrap(),
            profile: "mia".parse().unwrap(),
            account: Some("kids".into()),
            items: vec![FoundItem {
                item,
                source: "spotify".parse().unwrap(),
                path: "spotify:album:1".into(),
                title: "Kind of Blue".into(),
                subtitle: Some("Miles Davis".into()),
                item_type: Some("album".into()),
                opens: true,
                playable: true,
                picture: Some("https://images.example/1.jpg".into()),
                denied_by: Some("no-jazz".parse().unwrap()),
                badge: Some("lock".into()),
            }],
            next: Some("album:20".into()),
        },
        json!({ "state": "found", "source": "spotify", "station": "demo", "profile": "mia", "account": "kids",
                "items": [ { "item": "itm_72x8ws9vs0ytzn5rbpe61m8ngr", "source": "spotify",
                             "path": "spotify:album:1", "title": "Kind of Blue", "subtitle": "Miles Davis",
                             "type": "album", "opens": true, "playable": true,
                             "picture": "https://images.example/1.jpg", "denied-by": "no-jazz", "badge": "lock" } ],
                "next": "album:20" }),
    );
    is_written_as(
        &SearchPage {
            state: SearchState::Pending,
            source: "spotify".parse().unwrap(),
            station: "demo".parse().unwrap(),
            profile: "mia".parse().unwrap(),
            account: None,
            items: Vec::new(),
            next: None,
        },
        json!({ "state": "pending", "source": "spotify", "station": "demo", "profile": "mia", "items": [] }),
    );
}

#[test]
fn a_node_of_a_tree() {
    use jukelet_api::search::FoundItem;
    use jukelet_api::tree::{ListTree, TreeNode, TreePage, TreeState};
    assert_eq!((ListTree::NAME, ListTree::KIND), ("tree.list", Kind::Query));
    is_written_as(
        &ListTree {
            tree: "music".parse().unwrap(),
            node: Some("Stories/Sam".into()),
            station: None,
            profile: Some("mia".parse().unwrap()),
            cursor: Some("50".into()),
            limit: Some(10),
            via: Some(r#"["Stories"]"#.into()),
        },
        json!({
            "tree": "music", "node": "Stories/Sam", "profile": "mia", "cursor": "50", "limit": 10,
            "via": r#"["Stories"]"#
        }),
    );
    let item = "itm_72x8ws9vs0ytzn5rbpe61m8ngr".parse().unwrap();
    is_written_as(
        &TreePage {
            state: TreeState::Listed,
            tree: "music".parse().unwrap(),
            node: Some("Stories".into()),
            station: "demo".parse().unwrap(),
            profile: "mia".parse().unwrap(),
            accounts: [("spotify".to_owned(), "kids".to_owned())].into(),
            nodes: vec![TreeNode {
                key: "Stories/Sam".into(),
                name: "Sam".into(),
            }],
            items: vec![FoundItem {
                item,
                source: "music".parse().unwrap(),
                path: "Stories/1.mp3".into(),
                title: "One".into(),
                subtitle: None,
                item_type: Some("track".into()),
                opens: false,
                playable: true,
                picture: None,
                denied_by: None,
                badge: None,
            }],
            kept: true,
            next: Some("60".into()),
            children_via: Some(r#"["Stories"]"#.into()),
        },
        json!({ "state": "listed", "tree": "music", "node": "Stories", "station": "demo", "profile": "mia",
                "accounts": { "spotify": "kids" }, "nodes": [ { "key": "Stories/Sam", "name": "Sam" } ],
                "items": [ { "item": "itm_72x8ws9vs0ytzn5rbpe61m8ngr", "source": "music", "path": "Stories/1.mp3",
                             "title": "One", "type": "track", "opens": false, "playable": true } ],
                "kept": true, "next": "60", "children-via": r#"["Stories"]"# }),
    );
}

#[test]
fn the_audit_trail() {
    use jukelet_api::audit::{Audited, Edited, Entry, Log, Trail, Who};
    use jukelet_api::rules::Confidence;
    assert_eq!(Log::NAME, "audit.log");
    assert_eq!(Log::KIND, Kind::Query);
    is_written_as(&Log { after: Some(7) }, json!({ "after": 7 }));
    is_written_as(&Log::default(), json!({}));
    is_written_as(
        &Trail {
            entries: vec![
                Entry {
                    position: 8,
                    at: "2026-12-11T19:00:00Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::Local,
                    what: Audited::ConfigChanged {
                        edits: vec![
                            Edited::Set {
                                path: vec!["screens".into(), "stories".into(), "name".into()],
                            },
                            Edited::Drop {
                                path: vec!["profiles".into(), "leo".into()],
                            },
                        ],
                    },
                },
                Entry {
                    position: 9,
                    at: "2026-12-11T19:00:01Z".into(),
                    confidence: None,
                    who: Who::User {
                        name: "mum".into(),
                        token: None,
                    },
                    what: Audited::SignedIn {
                        source: "spotify".parse().unwrap(),
                        account: "family".into(),
                    },
                },
                Entry {
                    position: 10,
                    at: "2026-12-11T19:00:02Z".into(),
                    confidence: Some(Confidence::Uncertain),
                    who: Who::Integration {
                        key: "home-assistant".parse().unwrap(),
                    },
                    what: Audited::SignedOut {
                        source: "spotify".parse().unwrap(),
                        account: "family".into(),
                    },
                },
                Entry {
                    position: 11,
                    at: "2026-12-11T19:00:03Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::Local,
                    what: Audited::ConfigNotChanged { entry: 8 },
                },
                Entry {
                    position: 12,
                    at: "2026-12-11T19:00:04Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::Local,
                    what: Audited::SetupFinished { user: "ada".into() },
                },
                Entry {
                    position: 13,
                    at: "2026-12-11T19:00:05Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::UserCreated {
                        user: "bob".into(),
                        role: jukelet_api::user::Role::Member,
                    },
                },
                Entry {
                    position: 14,
                    at: "2026-12-11T19:00:06Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::UserRoleSet {
                        user: "bob".into(),
                        role: jukelet_api::user::Role::Guest,
                    },
                },
                Entry {
                    position: 15,
                    at: "2026-12-11T19:00:07Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "bob".into(),
                        token: None,
                    },
                    what: Audited::UserPasswordSet { user: "bob".into() },
                },
                Entry {
                    position: 16,
                    at: "2026-12-11T19:00:08Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::UserRemoved { user: "bob".into() },
                },
                Entry {
                    position: 17,
                    at: "2026-12-11T19:00:09Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::UsersNotChanged { entry: 16 },
                },
                Entry {
                    position: 18,
                    at: "2026-12-11T19:00:10Z".into(),
                    confidence: None,
                    who: Who::Local,
                    what: Audited::SetupCodeMade,
                },
                Entry {
                    position: 19,
                    at: "2026-12-11T19:00:11Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::Local,
                    what: Audited::SetupCodeReplaced { wrong: 5 },
                },
                Entry {
                    position: 20,
                    at: "2026-12-11T19:00:12Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::StateReplacedCleared,
                },
                Entry {
                    position: 21,
                    at: "2026-12-11T19:00:13Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::StateReplacedNotCleared { entry: 20 },
                },
                Entry {
                    position: 22,
                    at: "2026-12-11T19:00:14Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::PluginRestarted {
                        instance: jukelet_api::node::InstanceKind::Surface,
                        name: "virtual-surface/0".into(),
                        station: Some("hall".parse().unwrap()),
                    },
                },
                Entry {
                    position: 23,
                    at: "2026-12-11T19:00:15Z".into(),
                    confidence: Some(Confidence::Trusted),
                    who: Who::User {
                        name: "ada".into(),
                        token: None,
                    },
                    what: Audited::PluginRestarted {
                        instance: jukelet_api::node::InstanceKind::Source,
                        name: "radio".into(),
                        station: None,
                    },
                },
            ],
            more_after: Some(23),
        },
        json!({
            "entries": [
                { "position": 8, "at": "2026-12-11T19:00:00Z", "confidence": "trusted", "who": { "kind": "local" },
                  "what": { "kind": "config-changed", "edits": [
                      { "set": { "path": ["screens", "stories", "name"] } },
                      { "drop": { "path": ["profiles", "leo"] } },
                  ] } },
                { "position": 9, "at": "2026-12-11T19:00:01Z", "who": { "kind": "user", "name": "mum" },
                  "what": { "kind": "signed-in", "source": "spotify", "account": "family" } },
                { "position": 10, "at": "2026-12-11T19:00:02Z", "confidence": "uncertain",
                  "who": { "kind": "integration", "key": "home-assistant" },
                  "what": { "kind": "signed-out", "source": "spotify", "account": "family" } },
                { "position": 11, "at": "2026-12-11T19:00:03Z", "confidence": "trusted", "who": { "kind": "local" },
                  "what": { "kind": "config-not-changed", "entry": 8 } },
                { "position": 12, "at": "2026-12-11T19:00:04Z", "confidence": "trusted", "who": { "kind": "local" },
                  "what": { "kind": "setup-finished", "user": "ada" } },
                { "position": 13, "at": "2026-12-11T19:00:05Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "user-created", "user": "bob", "role": "member" } },
                { "position": 14, "at": "2026-12-11T19:00:06Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "user-role-set", "user": "bob", "role": "guest" } },
                { "position": 15, "at": "2026-12-11T19:00:07Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "bob" },
                  "what": { "kind": "user-password-set", "user": "bob" } },
                { "position": 16, "at": "2026-12-11T19:00:08Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "user-removed", "user": "bob" } },
                { "position": 17, "at": "2026-12-11T19:00:09Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "users-not-changed", "entry": 16 } },
                { "position": 18, "at": "2026-12-11T19:00:10Z",
                  "who": { "kind": "local" },
                  "what": { "kind": "setup-code-made" } },
                { "position": 19, "at": "2026-12-11T19:00:11Z", "confidence": "trusted",
                  "who": { "kind": "local" },
                  "what": { "kind": "setup-code-replaced", "wrong": 5 } },
                { "position": 20, "at": "2026-12-11T19:00:12Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "state-replaced-cleared" } },
                { "position": 21, "at": "2026-12-11T19:00:13Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "state-replaced-not-cleared", "entry": 20 } },
                { "position": 22, "at": "2026-12-11T19:00:14Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "plugin-restarted", "instance": "surface", "name": "virtual-surface/0",
                            "station": "hall" } },
                { "position": 23, "at": "2026-12-11T19:00:15Z", "confidence": "trusted",
                  "who": { "kind": "user", "name": "ada" },
                  "what": { "kind": "plugin-restarted", "instance": "source", "name": "radio" } },
            ],
            "more-after": 23,
        }),
    );
}

#[test]
fn tokens_and_what_the_audit_trail_says_of_them() {
    use jukelet_api::audit::{Audited, Who};
    use jukelet_api::token::{
        ListTokens, MadeToken, MakeToken, RevokeToken, Scope, Token, TokenList,
    };
    assert_eq!(
        (MakeToken::NAME, MakeToken::KIND),
        ("token.make", Kind::Command)
    );
    assert_eq!(
        (ListTokens::NAME, ListTokens::KIND),
        ("token.list", Kind::Query)
    );
    assert_eq!(
        (RevokeToken::NAME, RevokeToken::KIND),
        ("token.revoke", Kind::Command)
    );
    is_written_as(
        &MakeToken {
            name: "assistant".into(),
            scopes: vec![Scope::Read, Scope::Control],
            profiles: Some(vec!["family".parse().unwrap()]),
            days: Some(30),
        },
        json!({ "name": "assistant", "scopes": ["read", "control"], "profiles": ["family"], "days": 30 }),
    );
    is_written_as(
        &MakeToken {
            name: "assistant".into(),
            scopes: vec![Scope::Administration],
            profiles: None,
            days: None,
        },
        json!({ "name": "assistant", "scopes": ["administration"] }),
    );
    let token = Token {
        user: "ada".into(),
        name: "assistant".into(),
        scopes: vec![Scope::Read],
        profiles: None,
        made: "2026-12-12T08:00:00Z".into(),
        expires: "2027-03-12T08:00:00Z".into(),
        used: Some("2026-12-12T09:30:00Z".into()),
    };
    let written = json!({
        "user": "ada",
        "name": "assistant",
        "scopes": ["read"],
        "made": "2026-12-12T08:00:00Z",
        "expires": "2027-03-12T08:00:00Z",
        "used": "2026-12-12T09:30:00Z",
    });
    is_written_as(
        &TokenList {
            tokens: vec![token.clone()],
        },
        json!({ "tokens": [written.clone()] }),
    );
    let made = MadeToken {
        token,
        secret: "jukelet-made-up".into(),
    };
    is_written_as(
        &made,
        json!({ "token": written, "secret": "jukelet-made-up" }),
    );
    assert!(!format!("{made:?}").contains("jukelet-made-up"));
    is_written_as(
        &RevokeToken {
            user: None,
            name: "assistant".into(),
        },
        json!({ "name": "assistant" }),
    );

    is_written_as(
        &Who::User {
            name: "ada".into(),
            token: Some("assistant".into()),
        },
        json!({ "kind": "user", "name": "ada", "token": "assistant" }),
    );
    is_written_as(
        &Audited::TokenMade {
            user: "ada".into(),
            name: "assistant".into(),
            scopes: vec![Scope::Read],
            profiles: Some(vec!["family".parse().unwrap()]),
            expires: "2027-03-12T08:00:00Z".into(),
        },
        json!({ "kind": "token-made", "user": "ada", "name": "assistant", "scopes": ["read"],
                "profiles": ["family"], "expires": "2027-03-12T08:00:00Z" }),
    );
    is_written_as(
        &Audited::TokenRevoked {
            user: "ada".into(),
            name: "assistant".into(),
        },
        json!({ "kind": "token-revoked", "user": "ada", "name": "assistant" }),
    );
    is_written_as(
        &Audited::TokenUsed {
            operation: "playback.stop".into(),
            calls: 3,
            since: "2026-12-12T06:00:00Z".into(),
        },
        json!({
            "kind": "token-used",
            "operation": "playback.stop",
            "calls": 3,
            "since": "2026-12-12T06:00:00Z"
        }),
    );
}

#[test]
fn the_devices_a_node_sees() {
    use jukelet_api::node::{
        DeviceInstance, DeviceKind, DevicePlugin, DeviceState, Devices, FoundBy, NewInstance,
        SeenDevice, SeenDevices,
    };
    assert_eq!(
        (Devices::NAME, Devices::KIND),
        ("node.devices", Kind::Query)
    );
    is_written_as(&Devices {}, json!({}));
    is_written_as(
        &SeenDevices {
            plugins: vec![
                DevicePlugin {
                    kind: DeviceKind::Output,
                    plugin: "network-speakers".into(),
                    found_by: FoundBy::Search,
                    reason: None,
                    searching: false,
                    add: Some(NewInstance {
                        key: Some("network-speakers".parse().unwrap()),
                        instance: json!({ "plugin": "network-speakers" }),
                    }),
                    devices: vec![SeenDevice {
                        id: "kitchen".into(),
                        name: "Kitchen".into(),
                        model: Some("Made-up One".into()),
                        state: DeviceState::Available,
                        instance: None,
                        stations: Vec::new(),
                        output: Some("network-speakers/kitchen".parse().unwrap()),
                    }],
                },
                DevicePlugin {
                    kind: DeviceKind::Surface,
                    plugin: "streamdeck".into(),
                    found_by: FoundBy::Instances,
                    reason: None,
                    searching: false,
                    add: None,
                    devices: vec![SeenDevice {
                        id: "ab12c3d4e5".into(),
                        name: "Stream Deck XL".into(),
                        model: None,
                        state: DeviceState::Available,
                        instance: Some(DeviceInstance {
                            name: "streamdeck/0".into(),
                            station: Some("living-room".parse().unwrap()),
                        }),
                        stations: vec!["living-room".parse().unwrap()],
                        output: None,
                    }],
                },
            ],
        },
        json!({ "plugins": [
            { "kind": "output", "plugin": "network-speakers", "found-by": "search", "searching": false,
              "add": { "key": "network-speakers", "instance": { "plugin": "network-speakers" } },
              "devices": [ { "id": "kitchen", "name": "Kitchen", "model": "Made-up One", "state": "available",
                             "stations": [], "output": "network-speakers/kitchen" } ] },
            { "kind": "surface", "plugin": "streamdeck", "found-by": "instances", "searching": false,
              "devices": [ { "id": "ab12c3d4e5", "name": "Stream Deck XL", "state": "available",
                             "instance": { "name": "streamdeck/0", "station": "living-room" },
                             "stations": ["living-room"] } ] }
        ] }),
    );
}
