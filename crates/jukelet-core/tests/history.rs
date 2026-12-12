//! The recorder of history (ADR 0017, F-STAT-1, F-STAT-2, F-STAT-6): an entry in the owner's journal when an item
//! first becomes audible and one when its session ends or the node shuts down, each naming the session; nothing for a
//! profile without history, for an announcement or for what someone else plays.

use jukelet_core::announce::{Clip, Request, Strategies};
use jukelet_core::history::{self, Entry, Origin, What};
use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::time::{Confidence, Date, Reading};
use jukelet_core::{
    Core, Effect, Event, Foreign, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, RecordKind};
use jukelet_domain::item::{Item, Policy};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Placement, Screen, Target};
use serde_json::json;
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const STORY: usize = 0;
const RADIO: usize = 1;
/// 2026-12-03 12:00 UTC.
const NOON: u64 = 1_796_299_200_000;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn item(id: &str, title: &str, live: bool) -> Item {
    Item {
        id: ItemId::derive(&"files".parse().unwrap(), id),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("//media.example/{id}.mp3"),
            encoding: Encoding::default(),
            live,
        }],
        item_type: None,
        has_children: false,
        artwork: false,
        policy: Policy::default(),
        ancestors: Vec::new(),
    }
}

fn story() -> Item {
    item("story", "The Story", false)
}

fn radio() -> Item {
    item("radio", "The Radio", true)
}

/// The setup of a node whose station plays for Mia, whose history is kept where `history` says so.
fn setup(history: bool) -> Setup {
    let mut mia = Profile::new(key("mia"), "Mia", key("home"));
    if history {
        mia = mia.keeping_history(false);
    }
    let placements = [Target::Item(story().id), Target::Item(radio().id)]
        .into_iter()
        .enumerate()
        .map(|(index, target)| Placement {
            key: format!("key-{index}").parse().unwrap(),
            order: index as i32,
            label: String::new(),
            icon: None,
            target: Some(target),
            gestures: Default::default(),
        });
    Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            Profiles::one(mia),
            key("speaker"),
        )],
        screens: BTreeMap::from([(
            key("home"),
            Screen::new(key("home"), "Home", placements).unwrap(),
        )]),
        items: vec![story(), radio()],
        ..Default::default()
    }
}

/// A node of [`setup`], whose clock is read and whose deck and speaker are attached.
fn node(history: bool) -> Core {
    attached(Core::new(setup(history)))
}

/// `core`, with its clock read and its deck and speaker attached.
fn attached(mut core: Core) -> Core {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: 0,
            unix_ms: NOON,
            synchronised: true,
            offset_s: 3600,
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 2).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::OutputAnnounces {
        output: key("speaker"),
        strategies: Strategies {
            pause_resume: true,
            ..Strategies::default()
        },
    });
    core
}

/// The entries the outputs add to history, by journal.
fn recorded(outputs: &[Output]) -> Vec<(String, Entry)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal.starts_with("history/") => Some((
                journal.clone(),
                serde_json::from_slice(entry).expect("an entry of history is JSON"),
            )),
            _ => None,
        })
        .collect()
}

/// The writes of the outputs' batch.
fn batch(outputs: &[Output]) -> Vec<Write> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Steps `core` through `inputs`, and the entries they add to history.
fn record(core: &mut Core, inputs: impl IntoIterator<Item = Input>) -> Vec<(String, Entry)> {
    let mut entries = Vec::new();
    for input in inputs {
        entries.extend(recorded(&core.step(input)));
    }
    entries
}

fn played(outputs: &[Output]) -> Option<PlayId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, .. }) => Some(*play),
        _ => None,
    })
}

fn clip(outputs: &[Output]) -> Option<PlayId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::PlayClip { play, .. }) => Some(*play),
        _ => None,
    })
}

fn reported(play: PlayId, state: Transport) -> Input {
    Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    }
}

fn pass(millis: u32) -> Input {
    Input::TimePassed { millis }
}

/// Presses `key` and starts its request, without a report of the output yet.
fn press(core: &mut Core, key: usize) -> PlayId {
    played(&core.step(Input::KeyPressed { surface: DECK, key })).expect("the item is played")
}

fn announcement() -> Input {
    Input::Announce {
        request: Request {
            output: key("speaker"),
            clip: Clip {
                forms: vec![Form::HttpStream {
                    scheme: Scheme::Http,
                    url: "//node.example/time.wav".into(),
                    encoding: Encoding::default(),
                    live: false,
                }],
                title: "time".into(),
            },
            kind: "time".into(),
            priority: 1,
            within_ms: 10_000,
            surface: Some(DECK),
        },
    }
}

/// The radio is heard for a minute, an announcement plays over it, the radio is heard for another half minute, and
/// someone else's playlist takes the speaker over: Mia's history has the radio's start and its end with the time it
/// was heard, and nothing of the announcement or the playlist.
#[test]
fn a_radio_with_an_announcement_and_a_foreign_playlist() {
    let mut core = node(true);
    let radio_play = press(&mut core, RADIO);
    let mut entries = record(
        &mut core,
        [reported(radio_play, Transport::Playing), pass(60_000)],
    );
    let started = entries.clone();
    assert_eq!(started.len(), 1, "{started:?}");
    let (journal, start) = &started[0];
    assert_eq!(journal, "history/mia");
    assert_eq!(journal, &history::journal(&key("mia")));
    assert_eq!(start.version, history::VERSION);
    assert_eq!(start.session.kind(), RecordKind::Session);
    assert_eq!(
        (start.at, start.confidence),
        (Some(NOON), Some(Confidence::Trusted))
    );
    assert_eq!(
        start.what,
        What::Started {
            item: radio().id,
            title: "The Radio".into(),
            owner: key("mia"),
            output: key("speaker"),
            station: Some(key("hall")),
            origin: Origin::Device,
            date: Some("2026-12-03".into()),
            artist: None,
            series: None,
        }
    );

    // The announcement stops the radio, plays its clip, and plays the radio again: one session.
    let outputs = core.step(announcement());
    entries.extend(recorded(&outputs));
    let clip_play = clip(&outputs).expect("the clip plays");
    entries.extend(record(
        &mut core,
        [reported(radio_play, Transport::Stopped)],
    ));
    entries.extend(record(
        &mut core,
        [reported(clip_play, Transport::Playing), pass(5_000)],
    ));
    let outputs = core.step(reported(clip_play, Transport::Stopped));
    entries.extend(recorded(&outputs));
    let again = played(&outputs).expect("the radio plays again");
    entries.extend(record(
        &mut core,
        [reported(again, Transport::Playing), pass(30_000)],
    ));
    assert_eq!(
        entries.len(),
        1,
        "nothing more while the radio plays: {entries:?}"
    );

    // Someone else's playlist takes the speaker over.
    let foreign = Input::ForeignChanged {
        output: key("speaker"),
        playing: Some(Foreign {
            state: Transport::Playing,
            title: Some("A Song".into()),
            artist: None,
        }),
    };
    entries.extend(record(
        &mut core,
        [reported(again, Transport::Stopped), foreign, pass(60_000)],
    ));
    assert_eq!(entries.len(), 2, "{entries:?}");
    let (journal, end) = &entries[1];
    assert_eq!(journal, "history/mia");
    assert_eq!(end.session, start.session);
    assert_eq!(
        end.what,
        What::Ended {
            heard_ms: 90_000,
            finished: false,
        }
    );
}

/// A story that the output plays to its end is finished in the history (F-PRG-4); the next press is another session.
#[test]
fn a_story_played_to_its_end_is_finished() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let mut entries = record(
        &mut core,
        [
            reported(play, Transport::Playing),
            pass(10_000),
            Input::PositionChanged {
                output: key("speaker"),
                play,
                elapsed_ms: 599_000,
                duration_ms: Some(600_000),
            },
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries[1].1.what,
        What::Ended {
            heard_ms: 10_000,
            finished: true,
        }
    );
    let first = entries[0].1.session;

    let play = press(&mut core, STORY);
    entries = record(&mut core, [reported(play, Transport::Playing)]);
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0].1.session > first,
        "another session, after the first"
    );
}

/// What a press replaces ends in the history, unfinished, and what replaces it starts.
#[test]
fn a_session_that_another_replaces_ends() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let mut entries = record(&mut core, [reported(play, Transport::Playing), pass(1_000)]);
    // The press replaces the story at once, and its end is in the step of the press.
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: RADIO,
    });
    entries.extend(recorded(&outputs));
    let radio_play = played(&outputs).expect("the radio is played");
    entries.extend(record(
        &mut core,
        [
            reported(play, Transport::Stopped),
            reported(radio_play, Transport::Playing),
        ],
    ));
    let whats: Vec<&What> = entries.iter().map(|(_, entry)| &entry.what).collect();
    assert!(
        matches!(
            whats[..],
            [
                What::Started { .. },
                What::Ended { .. },
                What::Started { .. }
            ]
        ),
        "{whats:?}"
    );
    assert_eq!(
        whats[1],
        &What::Ended {
            heard_ms: 1_000,
            finished: false
        }
    );
    assert_ne!(entries[0].1.session, entries[2].1.session);
}

/// Shutting down ends what plays in the history, and nothing is recorded after it.
#[test]
fn shutting_down_ends_what_plays() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let mut entries = record(&mut core, [reported(play, Transport::Playing), pass(2_000)]);
    entries.extend(record(&mut core, [Input::ShuttingDown]));
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries[1].1.what,
        What::Ended {
            heard_ms: 2_000,
            finished: false
        }
    );
    assert_eq!(record(&mut core, [pass(1_000), Input::ShuttingDown]), []);
}

/// Nothing is recorded for a profile without history (F-STAT-6), nor for a start that was never heard: one that never
/// became audible, or one the output only ever reported paused.
#[test]
fn nothing_is_recorded_without_history_or_without_sound() {
    let mut core = node(false);
    let play = press(&mut core, STORY);
    let entries = record(
        &mut core,
        [
            reported(play, Transport::Playing),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries, []);

    let mut core = node(true);
    let play = press(&mut core, STORY);
    let entries = record(
        &mut core,
        [
            reported(play, Transport::Transitioning),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries, []);

    let mut core = node(true);
    let play = press(&mut core, STORY);
    let entries = record(
        &mut core,
        [
            reported(play, Transport::Paused),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries, []);
}

/// Switching Mia's history off while her story plays ends the story in her history at once, with the time heard until
/// then, and records nothing after it; switched on again, the next story is recorded.
#[test]
fn switching_history_off_ends_what_plays_and_records_nothing_more() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let mut entries = record(&mut core, [reported(play, Transport::Playing), pass(3_000)]);
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(false)),
    });
    // The story plays on: only the history stops.
    assert!(
        !(outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Stop { .. }))),
        "{outputs:?}"
    );
    entries.extend(recorded(&outputs));
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(
        entries[1].1.what,
        What::Ended {
            heard_ms: 3_000,
            finished: false
        }
    );
    assert_eq!(entries[1].1.session, entries[0].1.session);
    let after = record(&mut core, [pass(5_000), reported(play, Transport::Stopped)]);
    assert_eq!(after, []);
    let play = press(&mut core, STORY);
    assert_eq!(record(&mut core, [reported(play, Transport::Playing)]), []);

    // Switched on again while the second story plays: that story is not recorded, the next item is.
    let entries = record(
        &mut core,
        [
            Input::SetupChanged {
                setup: Box::new(setup(true)),
            },
            pass(1_000),
        ],
    );
    assert_eq!(entries, []);
    let play = press(&mut core, RADIO);
    let entries = record(&mut core, [reported(play, Transport::Playing)]);
    assert!(
        matches!(
            &entries[..],
            [(
                _,
                Entry {
                    what: What::Started { .. },
                    ..
                }
            )]
        ),
        "{entries:?}"
    );
}

/// A story already playing when Mia's history is switched on is not recorded, also once it is heard again after a
/// pause: recording starts with the next item.
#[test]
fn what_plays_when_history_is_switched_on_is_not_recorded() {
    let mut core = node(false);
    let play = press(&mut core, STORY);
    let mut entries = record(&mut core, [reported(play, Transport::Playing), pass(1_000)]);
    entries.extend(record(
        &mut core,
        [
            Input::SetupChanged {
                setup: Box::new(setup(true)),
            },
            pass(1_000),
            reported(play, Transport::Paused),
            reported(play, Transport::Playing),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    ));
    assert_eq!(entries, []);
    let play = press(&mut core, STORY);
    let entries = record(&mut core, [reported(play, Transport::Playing)]);
    assert_eq!(entries.len(), 1, "{entries:?}");
}

/// A start whose batch the store did not keep is written again at the next step, with an identifier of its own, so
/// that the history never has an end without its start.
#[test]
fn a_start_the_store_did_not_keep_is_written_again() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let outputs = core.step(reported(play, Transport::Playing));
    let lost = recorded(&outputs);
    assert_eq!(lost.len(), 1, "{lost:?}");
    let entries = record(
        &mut core,
        [
            Input::StoreFailed {
                reason: "disk full".into(),
                writes: batch(&outputs),
            },
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert!(
        matches!(entries[0].1.what, What::Started { .. }),
        "{entries:?}"
    );
    assert_ne!(entries[0].1.session, lost[0].1.session);
    assert_eq!(entries[1].1.session, entries[0].1.session);
    assert_eq!(
        entries[1].1.what,
        What::Ended {
            heard_ms: 1_000,
            finished: false
        }
    );
}

/// A start the store kept is not written again when the store does not take other writes: a write of the host's own
/// right after the step that wrote the start, which is told with none, a later batch that held no start, or one that
/// appended to another journal what reads as the start. The session keeps its one start, and its end comes with it.
#[test]
fn a_start_the_store_kept_is_not_written_again_when_other_writes_are_lost() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let kept = record(&mut core, [reported(play, Transport::Playing)]);
    assert_eq!(kept.len(), 1, "{kept:?}");
    let progress = Write::Put {
        collection: "progress".into(),
        key: "mia".into(),
        value: vec![1],
    };
    let entries = record(
        &mut core,
        [
            Input::StoreFailed {
                reason: "the journal of the host's own was not written".into(),
                writes: Vec::new(),
            },
            pass(1_000),
            Input::StoreFailed {
                reason: "disk full".into(),
                writes: vec![progress],
            },
            Input::StoreFailed {
                reason: "disk full".into(),
                writes: vec![Write::Append {
                    journal: "rule-log".into(),
                    entry: serde_json::to_vec(&kept[0].1).unwrap(),
                }],
            },
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(entries.len(), 1, "only the end: {entries:?}");
    assert_eq!(entries[0].1.session, kept[0].1.session);
    assert_eq!(
        entries[0].1.what,
        What::Ended {
            heard_ms: 2_000,
            finished: false
        }
    );
}

/// Mia's history switched off while her story plays and on again while the same story still plays: the story has one
/// start and the end the switch-off wrote, and nothing more is recorded of it, also once it stops (the session is not
/// recorded again when the history is switched on mid-play).
#[test]
fn switching_history_off_and_on_while_a_story_plays_records_it_once() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let mut entries = record(&mut core, [reported(play, Transport::Playing), pass(2_000)]);
    entries.extend(record(
        &mut core,
        [
            Input::SetupChanged {
                setup: Box::new(setup(false)),
            },
            pass(1_000),
            Input::SetupChanged {
                setup: Box::new(setup(true)),
            },
            pass(1_000),
            reported(play, Transport::Paused),
            reported(play, Transport::Playing),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    ));
    let starts = (entries.iter())
        .filter(|(_, entry)| matches!(entry.what, What::Started { .. }))
        .count();
    assert_eq!((entries.len(), starts), (2, 1), "{entries:?}");
    assert_eq!(entries[1].1.session, entries[0].1.session);
    assert_eq!(
        entries[1].1.what,
        What::Ended {
            heard_ms: 2_000,
            finished: false
        }
    );
}

/// The keys of the records that the outputs' batch writes in the collection naming the profiles with a history.
fn named(outputs: &[Output]) -> Vec<String> {
    (batch(outputs).into_iter())
        .filter_map(|write| match write {
            Write::Put {
                collection, key, ..
            } if collection == history::PROFILES => Some(key),
            _ => None,
        })
        .collect()
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

/// Mia's first start names her among the profiles with a history, in its batch, and her later starts do not. A record
/// the store did not take is written again with the start the recorder writes again.
#[test]
fn the_first_start_of_a_profile_names_it_among_those_with_a_history() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let first = core.step(reported(play, Transport::Playing));
    assert_eq!(named(&first), ["mia"]);
    assert_eq!(recorded(&first).len(), 1);

    let again = core.step(Input::StoreFailed {
        reason: "disk full".into(),
        writes: batch(&first),
    });
    let again = [again, core.step(pass(1_000))].concat();
    assert_eq!(named(&again), ["mia"], "written again with the start");
    assert_eq!(recorded(&again).len(), 1);

    core.step(reported(play, Transport::Stopped));
    let play = press(&mut core, STORY);
    let later = core.step(reported(play, Transport::Playing));
    assert_eq!(recorded(&later).len(), 1);
    assert!(named(&later).is_empty(), "{later:?}");
}

/// A node that kept Mia's record writes no other with her first start after a restart; a record whose key names no
/// profile is said and passed over.
#[test]
fn a_profile_named_before_a_restart_is_not_named_again() {
    let mut core = node(true);
    let restored = core.step(Input::Restored {
        collection: history::PROFILES.into(),
        records: vec![
            Record {
                key: "mia".into(),
                value: Vec::new(),
            },
            Record {
                key: "Not a key".into(),
                value: Vec::new(),
            },
        ],
    });
    assert!(restored.contains(&Output::Event(Event::StateNotRead {
        collection: history::PROFILES.into(),
        key: "Not a key".into(),
    })));
    let play = press(&mut core, STORY);
    let first = core.step(reported(play, Transport::Playing));
    assert_eq!(recorded(&first).len(), 1);
    assert!(named(&first).is_empty());
    assert!(jukelet_core::RESTORED.contains(&history::PROFILES));
}

/// Mia's whole history erased while her story plays: nothing more of the story is recorded, not even its end, also once
/// it pauses, plays again and stops. Her record went with it, so her next start names her again.
#[test]
fn a_history_erased_while_a_story_plays_records_nothing_more_of_it() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    let entries = record(&mut core, [reported(play, Transport::Playing), pass(2_000)]);
    assert_eq!(entries.len(), 1);
    let after = record(
        &mut core,
        [
            Input::HistoryErased {
                profile: key("mia"),
                from: None,
                to: None,
                gone: true,
            },
            pass(1_000),
            reported(play, Transport::Paused),
            reported(play, Transport::Playing),
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert!(after.is_empty(), "{after:?}");

    let play = press(&mut core, STORY);
    let next = core.step(reported(play, Transport::Playing));
    assert_eq!(named(&next), ["mia"]);
    assert_eq!(recorded(&next).len(), 1);
}

/// An erasure holds only the sessions of its profile that started in its period: Mia's story of 2026-12-03 plays on in
/// her history after an erasure of Leo's and one of Mia's from 2026-12-04, and stops being recorded after one of
/// 2026-12-01 to 2026-12-03.
#[test]
fn an_erasure_of_a_period_holds_only_the_sessions_that_started_in_it() {
    let mut core = node(true);
    let play = press(&mut core, STORY);
    record(&mut core, [reported(play, Transport::Playing)]);
    let ended = record(
        &mut core,
        [
            Input::HistoryErased {
                profile: key("leo"),
                from: None,
                to: None,
                gone: true,
            },
            Input::HistoryErased {
                profile: key("mia"),
                from: Some(date("2026-12-04")),
                to: None,
                gone: false,
            },
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert_eq!(ended.len(), 1, "the end: {ended:?}");

    let play = press(&mut core, STORY);
    assert_eq!(
        record(&mut core, [reported(play, Transport::Playing)]).len(),
        1
    );
    let after = record(
        &mut core,
        [
            Input::HistoryErased {
                profile: key("mia"),
                from: Some(date("2026-12-01")),
                to: Some(date("2026-12-03")),
                gone: false,
            },
            pass(1_000),
            reported(play, Transport::Stopped),
        ],
    );
    assert!(after.is_empty(), "{after:?}");
}

/// A start names what its totals count to besides its item: the nearest container that its source describes as an
/// artist, past an album, and the series whose list has the item. An item inside no artist and of no series names
/// neither.
#[test]
fn a_start_names_the_artist_and_the_series_of_its_item() {
    use jukelet_core::config::validate;
    use jukelet_core::series::{ListedEntry, ListedSeason};
    use jukelet_domain::item::ItemType;

    let container = |id: &str, item_type: ItemType| Item {
        item_type: Some(item_type),
        has_children: true,
        ..item(id, id, false)
    };
    let (album, artist) = (
        container("album", ItemType::Album),
        container("artist", ItemType::Artist),
    );
    let story = Item {
        ancestors: vec![album.id, artist.id],
        ..story()
    };
    let document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": {} } },
        "series": {
            "tales": { "name": "Tales", "recipe": { "from": { "source": "files", "path": "tales" } } }
        }
    });
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut setup = setup(true);
    setup.items = vec![story.clone(), radio(), album, artist.clone()];
    setup.series = config.series.clone();
    let mut core = attached(Core::new(setup));
    core.step(Input::SeriesListed {
        series: key("tales"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: ItemId::derive(&"files".parse().unwrap(), "tales"),
            title: "Tales".into(),
            entries: vec![ListedEntry {
                item: story.clone(),
                number: Some((None, 1)),
                released: None,
            }],
        }],
    });

    let play = press(&mut core, STORY);
    let entries = record(&mut core, [reported(play, Transport::Playing)]);
    assert!(
        matches!(
            &entries[0].1.what,
            What::Started { artist: Some(found), series: Some(series), .. }
                if *found == artist.id && *series == key("tales")
        ),
        "{entries:?}"
    );
    let play = press(&mut core, RADIO);
    let entries = record(&mut core, [reported(play, Transport::Playing)]);
    let started: Vec<&What> = (entries.iter())
        .map(|(_, entry)| &entry.what)
        .filter(|what| matches!(what, What::Started { .. }))
        .collect();
    assert!(
        matches!(
            started[..],
            [What::Started {
                artist: None,
                series: None,
                ..
            }]
        ),
        "{entries:?}"
    );
}
