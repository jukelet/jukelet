//! Several stations in one core (ADR 0013, F-CS-9): each has its own surfaces, active profile, output, volume ceiling
//! and lock of wrong PINs, and what happens on one leaves the other as it was.

use jukelet_core::profile::{Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{
    Core, Effect, Event, Input, Output, SessionInfo, SessionState, Setup, StationSetup, SurfaceId,
    Switch, SwitchRefusal,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::{Action, Placement, Screen, ScreenId, Target};
use std::collections::BTreeMap;

const KITCHEN_DECK: SurfaceId = SurfaceId(1);
const STUDY_DECK: SurfaceId = SurfaceId(2);
const STORY: &str = "itm_0000000000000000000000000a";
const ALBUM: &str = "itm_0000000000000000000000000b";
const TRACK: &str = "itm_0000000000000000000000000c";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn story() -> ItemId {
    STORY.parse().unwrap()
}

fn album() -> ItemId {
    ALBUM.parse().unwrap()
}

fn stream(name: &str) -> Vec<Form> {
    vec![Form::HttpStream {
        scheme: Scheme::Http,
        url: format!("http://files.example/{name}.mp3"),
        encoding: Encoding::default(),
        live: false,
    }]
}

fn item(id: &str, title: &str, has_children: bool) -> Item {
    Item {
        id: id.parse().unwrap(),
        title: title.into(),
        forms: stream(title),
        item_type: None,
        has_children,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

fn placement(key: &str, order: i32, target: Target) -> Placement {
    Placement {
        key: key.parse().unwrap(),
        order,
        label: String::new(),
        icon: None,
        target: Some(target),
        gestures: Default::default(),
    }
}

/// The family's home has the story, a louder key, Mia and an album; Mia's home only a way back to the family.
fn screens() -> BTreeMap<ConfigKey, Screen> {
    let home = [
        placement("story", 0, Target::Item(story())),
        placement("louder", 1, Target::Action(Action::Volume { by: 10 })),
        placement("to-mia", 2, Target::Profile(key("mia"))),
        placement("album", 3, Target::Item(album())),
    ];
    let mia = [placement("to-family", 0, Target::Profile(key("family")))];
    BTreeMap::from([
        (key("home"), Screen::new(key("home"), "Home", home).unwrap()),
        (key("mia"), Screen::new(key("mia"), "Mia", mia).unwrap()),
    ])
}

fn profiles() -> Profiles {
    let family = Profile::new(key("family"), "Family", key("home")).with_volume_ceiling(50);
    let mia = Profile::new(key("mia"), "Mia", key("mia"));
    Profiles::new(vec![family, mia], &key("family")).unwrap()
}

fn station(name: &str, output: &str) -> StationSetup {
    StationSetup {
        key: key(name),
        profiles: profiles(),
        output: key(output),
        light: None,
    }
}

fn setup(stations: Vec<StationSetup>) -> Setup {
    Setup {
        rules: Default::default(),
        stations,
        screens: screens(),
        items: vec![item(STORY, "Story", false), item(ALBUM, "Album", true)],
        transformers: Vec::new(),
        behaviours: Default::default(),
        household_slots: Vec::new(),
        finished_rule: Default::default(),
        gestures: Default::default(),
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

fn attach(surface: SurfaceId, station: &str) -> Input {
    Input::SurfaceAttached {
        surface,
        grid: Grid::new(2, 2).unwrap(),
        name: format!("{surface:?}"),
        station: key(station),
    }
}

/// The kitchen plays on its speaker and the study on its own, each with a deck, both speakers at 20 %.
fn start() -> Core {
    let mut core = Core::new(setup(vec![
        station("kitchen", "kitchen-speaker"),
        station("study", "study-speaker"),
    ]));
    core.step(attach(KITCHEN_DECK, "kitchen"));
    core.step(attach(STUDY_DECK, "study"));
    for output in ["kitchen-speaker", "study-speaker"] {
        core.step(Input::OutputAttached {
            output: key(output),
            accepts: Accepts {
                schemes: vec![Scheme::Http],
                ..Accepts::default()
            },
        });
        core.step(Input::VolumeChanged {
            output: key(output),
            percent: 20,
        });
    }
    core
}

fn press(surface: SurfaceId, key: usize) -> Input {
    Input::KeyPressed { surface, key }
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn shown(outputs: &[Output], surface: SurfaceId) -> Option<ScreenId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles {
            surface: to,
            screen,
            ..
        }) if *to == surface => Some(screen.clone()),
        _ => None,
    })
}

#[test]
fn a_switch_on_one_station_leaves_the_other_as_it_was() {
    let mut core = start();

    let outputs = core.step(press(KITCHEN_DECK, 2));

    assert_eq!(
        events(&outputs)[0],
        &Event::ProfileSwitched {
            station: key("kitchen"),
            profile: key("mia"),
            from: key("family"),
            why: Switch::Asked,
        }
    );
    assert_eq!(
        shown(&outputs, KITCHEN_DECK),
        Some(ScreenId::from(key("mia")))
    );
    assert_eq!(shown(&outputs, STUDY_DECK), None, "the study is not told");
    assert_eq!(
        core.active_profile(&key("kitchen")).unwrap().key,
        key("mia")
    );
    assert_eq!(
        core.active_profile(&key("study")).unwrap().key,
        key("family")
    );

    // A client of the API names the station it switches.
    let outputs = core.step(Input::SwitchProfile {
        station: key("study"),
        profile: key("mia"),
    });
    assert_eq!(
        shown(&outputs, STUDY_DECK),
        Some(ScreenId::from(key("mia")))
    );
    assert_eq!(shown(&outputs, KITCHEN_DECK), None);
}

#[test]
fn a_press_plays_on_its_station_s_output_for_its_station_s_profile() {
    let mut core = start();
    core.step(press(KITCHEN_DECK, 2));
    core.step(press(KITCHEN_DECK, 0));

    let outputs = core.step(press(STUDY_DECK, 0));

    let played: Vec<&ConfigKey> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Play { output, .. }) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(played, [&key("study-speaker")]);
    assert_eq!(
        core.session(&key("study-speaker")),
        Some(SessionInfo {
            owner: key("family"),
            item: story(),
            state: SessionState::Starting,
            surface: Some(STUDY_DECK),
        })
    );
    // The kitchen's switch to Mia owns nothing on the study's speaker; the kitchen's own speaker plays nothing.
    assert_eq!(core.session(&key("kitchen-speaker")), None);
}

#[test]
fn a_volume_key_sets_its_station_s_output_within_its_station_s_ceiling() {
    let mut core = start();

    let outputs = core.step(press(STUDY_DECK, 1));

    assert!(outputs.contains(&Output::Effect(Effect::SetVolume {
        output: key("study-speaker"),
        percent: 30,
    })));
    assert!(!(outputs.iter()).any(|output| matches!(
        output,
        Output::Effect(Effect::SetVolume { output, .. }) if *output == key("kitchen-speaker")
    )));
}

#[test]
fn wrong_pins_lock_only_their_station_and_are_kept_by_station() {
    let mut core = Core::new(setup(vec![
        station("kitchen", "kitchen-speaker"),
        station("study", "study-speaker"),
    ]));
    let outputs = core.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/kitchen".into(),
            value: b"0:60000".to_vec(),
        }],
    });

    // Without a profile with a PIN the lock counts for nothing; with one, it holds on the kitchen alone.
    assert!(events(&outputs).is_empty());
    let pinned = |name: &str, output: &str| StationSetup {
        profiles: Profiles::new(
            vec![
                Profile::new(key("family"), "Family", key("home")),
                Profile::new(key("mia"), "Mia", key("mia")).with_pin(),
            ],
            &key("family"),
        )
        .unwrap(),
        ..station(name, output)
    };
    let mut core = Core::new(setup(vec![
        pinned("kitchen", "kitchen-speaker"),
        pinned("study", "study-speaker"),
    ]));
    let outputs = core.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/kitchen".into(),
            value: b"0:60000".to_vec(),
        }],
    });
    assert_eq!(
        events(&outputs),
        [&Event::SwitchingLocked {
            station: key("kitchen"),
            seconds: 60,
        }]
    );
    core.step(attach(KITCHEN_DECK, "kitchen"));
    core.step(attach(STUDY_DECK, "study"));
    let refused = core.step(press(KITCHEN_DECK, 2));
    assert!(matches!(
        events(&refused)[0],
        Event::ProfileSwitchRefused {
            why: SwitchRefusal::Locked,
            ..
        }
    ));
    let asked = core.step(press(STUDY_DECK, 2));
    assert!(matches!(
        events(&asked)[0],
        Event::PinAsked {
            surface: STUDY_DECK,
            ..
        }
    ));
}

#[test]
fn a_station_the_setup_does_not_have_is_refused() {
    let mut core = start();

    // A deck that is attached again to a station the setup does not have leaves the one it was on.
    let outputs = core.step(attach(KITCHEN_DECK, "garage"));
    assert!(events(&outputs).contains(&&Event::SurfaceRefused {
        surface: KITCHEN_DECK,
        station: key("garage"),
    }));
    assert!(core.step(press(KITCHEN_DECK, 0)).is_empty());

    let outputs = core.step(attach(SurfaceId(3), "garage"));
    assert_eq!(
        events(&outputs),
        [&Event::SurfaceRefused {
            surface: SurfaceId(3),
            station: key("garage"),
        }]
    );
    assert!(core.step(press(SurfaceId(3), 0)).is_empty());

    let outputs = core.step(Input::SwitchProfile {
        station: key("garage"),
        profile: key("mia"),
    });
    assert_eq!(
        events(&outputs),
        [&Event::ProfileSwitchRefused {
            station: key("garage"),
            profile: key("mia"),
            why: SwitchRefusal::Unselectable,
            surface: None,
        }]
    );
}

/// The default setup is a household with nothing set up: a core starts with it, refuses every surface, as it has no
/// station, and plays nothing.
#[test]
fn a_household_with_nothing_set_up_refuses_every_surface() {
    let mut core = Core::new(Setup::default());
    core.step(Input::TimePassed { millis: 1_000 });

    let outputs = core.step(attach(KITCHEN_DECK, "kitchen"));
    assert_eq!(
        events(&outputs),
        [&Event::SurfaceRefused {
            surface: KITCHEN_DECK,
            station: key("kitchen"),
        }]
    );
    assert!(core.step(press(KITCHEN_DECK, 0)).is_empty());
    assert_eq!(core.session(&key("kitchen-speaker")), None);
}

#[test]
fn a_station_that_leaves_the_setup_takes_its_surfaces_along_and_one_that_comes_starts_at_home() {
    let mut core = start();
    core.step(press(KITCHEN_DECK, 2));

    // The study goes; the garage comes, with the study's speaker.
    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![
            station("kitchen", "kitchen-speaker"),
            station("garage", "study-speaker"),
        ])),
    });

    assert_eq!(
        events(&outputs),
        [&Event::SurfaceDetached {
            surface: STUDY_DECK
        }],
        "the study's deck leaves with it; the kitchen stays as it was"
    );
    assert_eq!(
        core.active_profile(&key("kitchen")).unwrap().key,
        key("mia")
    );
    assert!(core.active_profile(&key("study")).is_none());
    assert!(
        core.step(press(STUDY_DECK, 0)).is_empty(),
        "the study's deck left with it"
    );
    let outputs = core.step(attach(STUDY_DECK, "garage"));
    assert_eq!(
        shown(&outputs, STUDY_DECK),
        Some(ScreenId::from(key("home")))
    );
    assert_eq!(
        core.stations().collect::<Vec<_>>(),
        [&key("kitchen"), &key("garage")]
    );
}

#[test]
fn a_change_of_the_setup_keeps_the_lists_of_every_station() {
    let mut core = start();
    for deck in [KITCHEN_DECK, STUDY_DECK] {
        core.step(press(deck, 3));
        core.step(Input::EntriesListed {
            surface: deck,
            item: album(),
            entries: vec![item(TRACK, "Track", false)],
            released: Default::default(),
        });
    }

    // The sources described the items again, as they do every minute (D20).
    core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![
            station("kitchen", "kitchen-speaker"),
            station("study", "study-speaker"),
        ])),
    });

    // The list has "back" first and the track after it, on the second station as on the first.
    for (deck, output) in [
        (KITCHEN_DECK, "kitchen-speaker"),
        (STUDY_DECK, "study-speaker"),
    ] {
        let outputs = core.step(press(deck, 1));
        assert!(
            (outputs.iter()).any(|played| matches!(
                played,
                Output::Effect(Effect::Play { output: to, item, .. })
                    if *to == key(output) && *item == TRACK.parse().unwrap()
            )),
            "{outputs:?}"
        );
    }
}

#[test]
fn a_station_that_comes_with_a_change_knows_the_volume_of_its_output_and_its_kept_lock() {
    let pinned = |name: &str, output: &str| StationSetup {
        profiles: Profiles::new(
            vec![
                Profile::new(key("family"), "Family", key("home")).with_volume_ceiling(50),
                Profile::new(key("mia"), "Mia", key("mia")).with_pin(),
            ],
            &key("family"),
        )
        .unwrap(),
        ..station(name, output)
    };
    let mut core = Core::new(setup(vec![pinned("kitchen", "kitchen-speaker")]));
    core.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/study".into(),
            value: b"0:60000".to_vec(),
        }],
    });
    core.step(Input::OutputAttached {
        output: key("study-speaker"),
        accepts: Accepts::default(),
    });
    core.step(Input::VolumeChanged {
        output: key("study-speaker"),
        percent: 20,
    });

    let outputs = core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![
            pinned("kitchen", "kitchen-speaker"),
            pinned("study", "study-speaker"),
        ])),
    });

    assert_eq!(
        events(&outputs),
        [&Event::SwitchingLocked {
            station: key("study"),
            seconds: 60,
        }]
    );
    core.step(attach(STUDY_DECK, "study"));
    let outputs = core.step(press(STUDY_DECK, 1));
    assert!(outputs.contains(&Output::Effect(Effect::SetVolume {
        output: key("study-speaker"),
        percent: 30,
    })));
}

#[test]
fn presses_summed_for_an_output_that_another_station_takes_are_dropped() {
    let mut core = start();
    core.step(press(STUDY_DECK, 1));
    core.step(press(STUDY_DECK, 1));

    // The study's speaker goes to the kitchen, and the study gets another.
    core.step(Input::SetupChanged {
        setup: Box::new(setup(vec![
            station("kitchen", "study-speaker"),
            station("study", "kitchen-speaker"),
        ])),
    });
    let outputs = core.step(Input::TimePassed { millis: 5_000 });

    assert!(
        !(outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::SetVolume { .. }))),
        "{outputs:?}"
    );
}

#[test]
fn a_lock_kept_while_the_node_ran_one_station_is_the_first_station_s() {
    let pinned = |name: &str, output: &str| StationSetup {
        profiles: Profiles::new(
            vec![
                Profile::new(key("family"), "Family", key("home")),
                Profile::new(key("mia"), "Mia", key("mia")).with_pin(),
            ],
            &key("family"),
        )
        .unwrap(),
        ..station(name, output)
    };
    let mut core = Core::new(setup(vec![
        pinned("kitchen", "kitchen-speaker"),
        pinned("study", "study-speaker"),
    ]));

    let outputs = core.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout".into(),
            value: b"0:60000".to_vec(),
        }],
    });

    assert_eq!(
        events(&outputs),
        [&Event::SwitchingLocked {
            station: key("kitchen"),
            seconds: 60,
        }]
    );
    let kept = outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
        _ => None,
    });
    assert_eq!(
        kept,
        Some(vec![
            Write::Delete {
                collection: "pin".into(),
                key: "lockout".into(),
            },
            Write::Put {
                collection: "pin".into(),
                key: "lockout/kitchen".into(),
                value: b"0:60000".to_vec(),
            },
        ])
    );
}
