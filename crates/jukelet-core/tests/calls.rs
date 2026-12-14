//! What the API asks of playback on a station's output as a key of the station would (F-MCP-2, F-SES-2): an item played
//! for the station's active profile, a pause, a going on, and next and previous. Each is refused where the key's press
//! would be, and marks no key.

use jukelet_core::config::{Config, validate};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, SessionOrigin, Setup, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const LOFT: SurfaceId = SurfaceId(2);
const SONG: &str = "itm_00000000000000000000000001";
const STORY: &str = "itm_00000000000000000000000002";
const ELSEWHERE: &str = "itm_00000000000000000000000003";
const FOLDER: &str = "itm_00000000000000000000000004";
const FIRST: &str = "itm_00000000000000000000000005";
const SECOND: &str = "itm_00000000000000000000000006";

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn item(item: &str, title: &str, item_type: ItemType, children: bool) -> Item {
    let forms = match children {
        true => Vec::new(),
        false => vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("//files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
    };
    Item {
        id: id(item),
        title: title.into(),
        forms,
        item_type: Some(item_type),
        has_children: children,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A home screen with a song, a story and a folder; `rules` are the household's. The node also knows an item that no
/// screen places.
fn config(rules: Json) -> Config {
    let document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "family",
            "selectable-profiles": ["family", "mia"]
        } },
        "profiles": {
            "family": { "name": "Family", "home": "home" },
            "mia": { "name": "Mia", "home": "home" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "song": { "order": 1, "item": SONG },
                    "story": { "order": 2, "item": STORY },
                    "folder": { "order": 3, "item": FOLDER }
                }
            }
        },
        "rules": rules
    });
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn setup(rules: Json) -> Setup {
    let config = config(rules);
    Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            config.stations[0].profiles.clone(),
            config.stations[0].output.clone(),
        )],
        screens: config.screens.clone(),
        items: vec![
            item(SONG, "song", ItemType::Track, false),
            item(STORY, "story", ItemType::Track, false),
            item(ELSEWHERE, "elsewhere", ItemType::Track, false),
            item(FOLDER, "folder", ItemType::Folder, true),
        ],
        behaviours: config.behaviours.clone(),
        rules: config.rules.clone(),
        ..Default::default()
    }
}

fn start(rules: Json) -> Core {
    let mut core = Core::new(setup(rules));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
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
    core
}

fn play(item: &str) -> Input {
    Input::Play {
        output: key("speaker"),
        item: id(item),
        user: Some("dad".into()),
    }
}

fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

/// What a refused call answers: its own refusal, and that the call was refused.
fn call_refused(event: Event, output: &str) -> Vec<Output> {
    vec![
        Output::Event(event),
        Output::Event(Event::CallRefused {
            output: key(output),
        }),
    ]
}

fn has(outputs: &[Output], effect: &Effect) -> bool {
    outputs.contains(&Output::Effect(effect.clone()))
}

fn report(core: &mut Core, play: PlayId, state: Transport) {
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    });
}

/// What a press shows on the deck: a call marks no key.
fn marks_a_key(outputs: &[Output]) -> bool {
    outputs.iter().any(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => tiles
            .iter()
            .any(|tile| tile.live == jukelet_domain::tile::Live::Refused),
        _ => false,
    })
}

#[test]
fn an_item_a_key_stands_for_plays_for_the_active_profile_in_a_call_s_session() {
    let mut core = start(json!({}));
    let outputs = core.step(play(SONG));
    assert_eq!(asked(&outputs).map(|(_, item)| item), Some(id(SONG)));
    let session = core.session(&key("speaker")).expect("the song plays");
    assert_eq!(session.owner, key("family"));
    assert_eq!(
        session.origin,
        SessionOrigin::Call {
            station: key("hall"),
            user: Some("dad".into()),
        }
    );
}

#[test]
fn an_item_no_key_stands_for_is_refused_as_one_the_household_does_not_have() {
    let mut core = start(json!({}));
    let outputs = core.step(play(ELSEWHERE));
    assert_eq!(asked(&outputs), None);
    assert_eq!(
        outputs,
        call_refused(
            Event::PlayRefused {
                surface: None,
                item: id(ELSEWHERE),
                reason: Refusal::UnknownItem,
            },
            "speaker",
        )
    );
    assert!(core.session(&key("speaker")).is_none());
}

#[test]
fn a_rule_that_denies_an_item_refuses_its_call_as_it_refuses_its_key() {
    let mut core = start(json!({
        "no-stories": {
            "scope": "household",
            "then": [ { "restrict": { "play": "deny", "items": [STORY] } } ]
        }
    }));
    let outputs = core.step(play(STORY));
    assert_eq!(asked(&outputs), None);
    assert!(outputs.iter().any(|output| matches!(
        output,
        Output::Event(Event::PlayRefused {
            surface: None,
            reason: Refusal::Restricted { rule, .. },
            ..
        }) if *rule == key("no-stories")
    )));
    assert!(!marks_a_key(&outputs));
    // The song is not denied.
    assert!(asked(&core.step(play(SONG))).is_some());
}

#[test]
fn a_container_is_not_played_by_a_call() {
    let mut core = start(json!({}));
    let outputs = core.step(play(FOLDER));
    assert_eq!(asked(&outputs), None);
    assert!(outputs.iter().any(|output| matches!(
        output,
        Output::Event(Event::PlayRefused { surface: None, .. })
    )));
}

#[test]
fn an_output_without_a_station_refuses_every_call() {
    let mut core = start(json!({}));
    let other = key("kitchen");
    let refused = core.step(Input::Play {
        output: other.clone(),
        item: id(SONG),
        user: None,
    });
    assert_eq!(
        refused,
        call_refused(
            Event::PlayRefused {
                surface: None,
                item: id(SONG),
                reason: Refusal::OutputUnavailable {
                    output: other.clone()
                },
            },
            "kitchen",
        )
    );
    for input in [
        Input::Pause {
            output: other.clone(),
        },
        Input::Resume {
            output: other.clone(),
            user: None,
        },
    ] {
        assert_eq!(
            core.step(input),
            call_refused(
                Event::PlayPauseRefused {
                    surface: None,
                    output: other.clone(),
                },
                "kitchen",
            )
        );
    }
    assert_eq!(
        core.step(Input::Skip {
            output: other.clone(),
            forward: true,
        }),
        call_refused(
            Event::SkipRefused {
                surface: None,
                output: other,
            },
            "kitchen",
        )
    );
}

#[test]
fn a_pause_and_a_going_on_each_ask_only_their_own_and_change_nothing_where_it_is_so() {
    let mut core = start(json!({}));
    let speaker = key("speaker");
    let pause = || Input::Pause {
        output: key("speaker"),
    };
    let resume = || Input::Resume {
        output: key("speaker"),
        user: None,
    };
    // Nothing plays: nothing to pause, nothing to go on with.
    assert_eq!(
        core.step(pause()),
        call_refused(
            Event::PlayPauseRefused {
                surface: None,
                output: speaker.clone(),
            },
            "speaker",
        )
    );
    assert_eq!(
        core.step(resume()),
        call_refused(
            Event::PlayPauseRefused {
                surface: None,
                output: speaker.clone(),
            },
            "speaker",
        )
    );

    let (played, _) = asked(&core.step(play(SONG))).unwrap();
    report(&mut core, played, Transport::Playing);
    // Playing: going on changes nothing, a pause asks the output.
    assert!(!(core.step(resume()).iter()).any(|output| matches!(output, Output::Effect(_))));
    let paused = core.step(pause());
    assert!(has(
        &paused,
        &Effect::Pause {
            output: speaker.clone()
        }
    ));
    report(&mut core, played, Transport::Paused);
    // Paused: a pause changes nothing, going on asks the output.
    assert!(!(core.step(pause()).iter()).any(|output| matches!(output, Output::Effect(_))));
    let going_on = core.step(resume());
    assert!(has(
        &going_on,
        &Effect::Resume {
            output: speaker.clone()
        }
    ));
    report(&mut core, played, Transport::Playing);

    // Once it ended, a call that goes on plays nothing again, whatever a key's `replay` would.
    core.step(Input::StopRequested {
        output: speaker.clone(),
        user: Default::default(),
    });
    report(&mut core, played, Transport::Stopped);
    let again = core.step(resume());
    assert_eq!(asked(&again), None);
    assert!(again.contains(&Output::Event(Event::PlayPauseRefused {
        surface: None,
        output: speaker,
    })));
}

#[test]
fn going_on_with_what_a_rule_denies_since_the_pause_is_refused() {
    let mut core = start(json!({}));
    let (played, _) = asked(&core.step(play(SONG))).unwrap();
    report(&mut core, played, Transport::Playing);
    core.step(Input::Pause {
        output: key("speaker"),
    });
    report(&mut core, played, Transport::Paused);
    // Meanwhile the household denies the song.
    core.step(Input::SetupChanged {
        setup: Box::new(setup(json!({
            "no-songs": {
                "scope": "household",
                "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
            }
        }))),
    });
    let refused = core.step(Input::Resume {
        output: key("speaker"),
        user: None,
    });
    assert!(!has(
        &refused,
        &Effect::Resume {
            output: key("speaker")
        }
    ));
    assert!(refused.iter().any(|output| matches!(
        output,
        Output::Event(Event::PlayRefused {
            surface: None,
            reason: Refusal::Restricted { rule, .. },
            ..
        }) if *rule == key("no-songs")
    )));
}

#[test]
fn next_and_previous_without_a_list_are_refused_as_their_keys_are() {
    let mut core = start(json!({}));
    let (played, _) = asked(&core.step(play(SONG))).unwrap();
    report(&mut core, played, Transport::Playing);
    for forward in [true, false] {
        let outputs = core.step(Input::Skip {
            output: key("speaker"),
            forward,
        });
        assert_eq!(asked(&outputs), None, "a play by a call is alone");
        assert!(outputs.contains(&Output::Event(Event::SkipRefused {
            surface: None,
            output: key("speaker"),
        })));
        assert!(!marks_a_key(&outputs));
    }
}

/// A folder's entries listed on the deck, the first pressed: next and previous by a call move through them as the keys
/// would.
#[test]
fn next_and_previous_move_through_the_list_a_press_started() {
    let mut core = start(json!({}));
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 2,
    });
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![
            item(FIRST, "first", ItemType::File, false),
            item(SECOND, "second", ItemType::File, false),
        ],
        released: Default::default(),
    });
    let first = (listed.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => {
                tiles.iter().position(|tile| tile.label == "first")
            }
            _ => None,
        })
        .expect("the deck shows the entries");
    let (played, item) = asked(&core.step(Input::KeyPressed {
        surface: DECK,
        key: first,
    }))
    .unwrap();
    assert_eq!(item, id(FIRST));
    report(&mut core, played, Transport::Playing);
    let skip = |forward| Input::Skip {
        output: key("speaker"),
        forward,
    };
    let (played, item) = asked(&core.step(skip(true))).expect("next plays the second");
    assert_eq!(item, id(SECOND));
    report(&mut core, played, Transport::Playing);
    let (_, item) = asked(&core.step(skip(false))).expect("previous plays the first");
    assert_eq!(item, id(FIRST));
    // The session goes on as the press started it.
    assert!(matches!(
        core.session(&key("speaker")).unwrap().origin,
        SessionOrigin::Station { .. }
    ));
}

/// The entries of a play's list are the station's: an entry of a list the deck shows is offered to a call too.
#[test]
fn an_entry_of_a_list_the_deck_shows_is_one_a_key_stands_for() {
    let mut core = start(json!({}));
    assert!(!core.offers(&key("hall"), id(FIRST)));
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 2,
    });
    core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![item(FIRST, "first", ItemType::File, false)],
        released: Default::default(),
    });
    assert!(core.offers(&key("hall"), id(FIRST)));
    assert!(asked(&core.step(play(FIRST))).is_some());
}

/// A call's pause waits for the output's answer as a press's does: going on before the output said it paused is
/// refused, a pause asked again changes nothing, and once the output answered going on asks it.
#[test]
fn a_pause_the_output_has_not_answered_is_waited_for() {
    let mut core = start(json!({}));
    let speaker = key("speaker");
    let (played, _) = asked(&core.step(play(SONG))).unwrap();
    report(&mut core, played, Transport::Playing);
    let paused = core.step(Input::Pause {
        output: speaker.clone(),
    });
    assert!(has(
        &paused,
        &Effect::Pause {
            output: speaker.clone()
        }
    ));
    assert!(core.answer_owed(&speaker));
    let resume = || Input::Resume {
        output: key("speaker"),
        user: None,
    };
    assert_eq!(
        core.step(resume()),
        call_refused(
            Event::PlayPauseRefused {
                surface: None,
                output: speaker.clone(),
            },
            "speaker",
        )
    );
    let again = core.step(Input::Pause {
        output: speaker.clone(),
    });
    assert!(
        !(again.iter()).any(|output| matches!(
            output,
            Output::Effect(_) | Output::Event(Event::CallRefused { .. })
        )),
        "{again:?}"
    );
    report(&mut core, played, Transport::Paused);
    assert!(!core.answer_owed(&speaker));
    assert!(has(
        &core.step(resume()),
        &Effect::Resume { output: speaker }
    ));
}

/// Where two stations play on one output, a call acts on the one whose key started what plays there, and is refused
/// where neither did.
#[test]
fn a_call_on_an_output_two_stations_share_acts_on_the_one_that_started_what_plays() {
    let mut both = setup(json!({}));
    let hall = both.stations[0].clone();
    both.stations.push(StationSetup::new(
        key("attic"),
        hall.profiles.clone(),
        hall.output.clone(),
    ));
    let mut core = Core::new(both);
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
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
    let speaker = key("speaker");
    assert!(core.station_called_on(&speaker).is_err());
    assert_eq!(
        core.step(play(SONG)),
        vec![Output::Event(Event::CallRefused {
            output: speaker.clone()
        })]
    );
    // The hall's key plays the song: the calls are the hall's.
    let (played, item) = asked(&core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    }))
    .unwrap();
    assert_eq!(item, id(SONG));
    report(&mut core, played, Transport::Playing);
    assert_eq!(core.station_called_on(&speaker), Ok(Some(&key("hall"))));
    let (_, item) = asked(&core.step(play(STORY))).expect("the call plays for the hall");
    assert_eq!(item, id(STORY));
    assert_eq!(
        core.session(&speaker).unwrap().origin,
        SessionOrigin::Call {
            station: key("hall"),
            user: Some("dad".into()),
        }
    );
}

/// An item hidden from the profile is not played by a call, also while the node has not described it yet: it is hidden
/// by what it is, before its type is known.
#[test]
fn an_item_hidden_from_the_profile_is_not_played_also_before_it_is_described() {
    let document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": {
            "song": { "order": 1, "item": SONG },
            "story": { "order": 2, "item": STORY }
        } } },
        "items": { STORY: { "core.hidden": true } }
    });
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            key("hall"),
            config.stations[0].profiles.clone(),
            config.stations[0].output.clone(),
        )],
        screens: config.screens.clone(),
        // The story is placed and not described yet.
        items: vec![item(SONG, "song", ItemType::Track, false)],
        behaviours: config.behaviours.clone(),
        ..Default::default()
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 5).unwrap(),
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
    assert!(core.offers(&key("hall"), id(SONG)));
    assert!(!core.offers(&key("hall"), id(STORY)));
    assert_eq!(
        core.step(play(STORY)),
        call_refused(
            Event::PlayRefused {
                surface: None,
                item: id(STORY),
                reason: Refusal::UnknownItem,
            },
            "speaker",
        )
    );
}

/// A call's pause waits for the output's answer also after the station switched its profile, which takes the keys'
/// wait away: going on before the output said it paused is still refused.
#[test]
fn a_call_s_pause_waits_for_its_answer_across_a_switch_of_the_profile() {
    let mut core = start(json!({}));
    let speaker = key("speaker");
    let (played, _) = asked(&core.step(play(SONG))).unwrap();
    report(&mut core, played, Transport::Playing);
    core.step(Input::Pause {
        output: speaker.clone(),
    });
    // Mia becomes active: the keys go home, and a press would no longer wait.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    assert_eq!(core.active_profile(&key("hall")).unwrap().key, key("mia"));
    assert!(core.answer_owed(&speaker));
    let refused = core.step(Input::Resume {
        output: speaker.clone(),
        user: None,
    });
    assert!(!has(&refused, &Effect::Resume { output: speaker }));
}

/// The setup of [`shared`], with the attic's station playing on `attic`.
fn shared_setup(attic: Option<ConfigKey>) -> Setup {
    let document = json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": { "home": {
            "name": "Home",
            "behaviours": { "core.next": "group" },
            "placements": {
                "song": { "order": 1, "item": SONG },
                "toggle": { "order": 2, "action": "playback.play-pause" },
                "story": { "order": 3, "item": STORY }
            }
        } }
    });
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let station = |name: &str, output: Option<ConfigKey>| {
        StationSetup::new(
            key(name),
            config.stations[0].profiles.clone(),
            output.unwrap_or_else(|| config.stations[0].output.clone()),
        )
    };
    Setup {
        stations: vec![station("hall", None), station("attic", attic)],
        screens: config.screens.clone(),
        // The story is placed and not described yet.
        items: vec![item(SONG, "song", ItemType::Track, false)],
        behaviours: config.behaviours.clone(),
        ..Default::default()
    }
}

/// The hall and the attic share the speaker, each with a deck whose keys are the song, play and pause, and the story,
/// which the node has not described yet; the attic's key plays the song, so the calls are the attic's.
fn shared() -> Core {
    let mut core = Core::new(shared_setup(None));
    for (surface, station) in [(DECK, "hall"), (LOFT, "attic")] {
        core.step(Input::SurfaceAttached {
            surface,
            grid: Grid::new(3, 5).unwrap(),
            name: station.into(),
            station: key(station),
        });
    }
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let (played, _) = asked(&core.step(Input::KeyPressed {
        surface: LOFT,
        key: 0,
    }))
    .unwrap();
    report(&mut core, played, Transport::Playing);
    assert_eq!(
        core.station_called_on(&key("speaker")),
        Ok(Some(&key("attic")))
    );
    core
}

/// A pause the hall's key asked for and the speaker has not answered is the attic's call's to wait for too: the speaker
/// is not asked to pause again.
#[test]
fn a_call_waits_for_the_answer_another_station_s_key_is_owed_on_the_output() {
    let mut core = shared();
    let speaker = key("speaker");
    let pause = Effect::Pause {
        output: speaker.clone(),
    };
    assert!(has(
        &core.step(Input::KeyPressed {
            surface: DECK,
            key: 1
        }),
        &pause
    ));
    let again = core.step(Input::Pause {
        output: speaker.clone(),
    });
    assert!(!has(&again, &pause), "{again:?}");
    let resume = core.step(Input::Resume {
        output: speaker.clone(),
        user: None,
    });
    assert_eq!(
        resume,
        call_refused(
            Event::PlayPauseRefused {
                surface: None,
                output: speaker.clone(),
            },
            "speaker",
        )
    );
}

/// Next by a call that waits for its entry goes on on the station the call acted on, once the entry is known: not on
/// another station of the output where that one has left it meanwhile, and the call's refusal is told for the log.
#[test]
fn a_call_s_next_that_waited_goes_on_only_on_the_station_it_acted_on() {
    let mut core = shared();
    let speaker = key("speaker");
    let waits = core.step(Input::Skip {
        output: speaker.clone(),
        forward: true,
    });
    assert!(
        has(
            &waits,
            &Effect::DescribeNext {
                output: speaker.clone(),
                item: id(STORY),
            }
        ),
        "{waits:?}"
    );
    // The attic plays on another output now; the hall alone is the speaker's.
    core.step(Input::SetupChanged {
        setup: Box::new(shared_setup(Some(key("other")))),
    });
    assert_eq!(core.station_called_on(&speaker), Ok(Some(&key("hall"))));
    let described = core.step(Input::ItemsDescribed {
        items: vec![item(STORY, "story", ItemType::Track, false)],
        gone: Vec::new(),
    });
    let settled = core.step(Input::NextDescribed {
        output: speaker.clone(),
        item: id(STORY),
        refused: None,
    });
    let settled: Vec<Output> = described.into_iter().chain(settled).collect();
    assert_eq!(asked(&settled), None, "{settled:?}");
    assert!(
        settled.contains(&Output::Event(Event::CallRefused { output: speaker })),
        "{settled:?}"
    );
}
