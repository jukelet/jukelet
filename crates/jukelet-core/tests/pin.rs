//! The screens the core makes of profiles (row A3 of the plan of 0.2): the switcher of the station's selectable
//! profiles, and the digits that ask for the PIN of a profile before a device switches to it, with the lockout after
//! wrong PINs (F-PRF-2, F-PRF-4, F-PRF-10, S-09).

use jukelet_core::profile::{Lockout, Profile, Profiles};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PinOutcome, Setup, StationSetup, SurfaceId, Switch,
    SwitchRefusal,
};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::Grid;
use jukelet_domain::screen::{Action, Placement, Screen, ScreenId, Slot, SlotContent, Target};
use jukelet_domain::tile::{Icon, Live, Tile};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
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

/// The family's home opens the switcher with its first key and asks for Mia with its second.
fn setup(lockout: Lockout) -> Setup {
    let home = [
        placement("switcher", 0, Target::Action(Action::Switcher)),
        placement("to-mia", 1, Target::Profile(key("mia"))),
    ];
    let mia = [placement("back", 0, Target::Action(Action::Back))];
    let family = Profile::new(key("family"), "Family", key("home"));
    let mia_profile = Profile::new(key("mia"), "Mia", key("mia"))
        .with_icon(Icon::Emoji("🦄".into()))
        .with_pin();
    Setup {
        rules: Default::default(),
        stations: vec![StationSetup {
            key: "home".parse().unwrap(),
            profiles: Profiles::new(vec![family, mia_profile], &key("family"))
                .unwrap()
                .with_lockout(lockout),
            output: key("living-room"),
            light: None,
        }],
        screens: BTreeMap::from([
            (key("home"), Screen::new(key("home"), "Home", home).unwrap()),
            (key("mia"), Screen::new(key("mia"), "Mia", mia).unwrap()),
        ]),
        items: Vec::new(),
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

/// A core whose deck of sixteen keys shows the family's home.
fn station(lockout: Lockout) -> Core {
    let mut core = Core::new(setup(lockout));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 4).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    core
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// The key of a digit on the screen of a PIN on sixteen keys: "back", what is entered, then 1 to 9 and 0.
fn digit(digit: usize) -> usize {
    if digit == 0 { 11 } else { digit + 1 }
}

fn enter(core: &mut Core, pin: &str) -> Vec<Output> {
    let mut last = Vec::new();
    for digit_text in pin.chars() {
        last = press(core, digit(digit_text.to_digit(10).unwrap() as usize));
    }
    last
}

fn events(outputs: &[Output]) -> Vec<&Event> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn sent(outputs: &[Output]) -> Option<(ScreenId, Vec<Tile>)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { screen, tiles, .. }) => {
            Some((screen.clone(), tiles.clone()))
        }
        _ => None,
    })
}

fn checks(outputs: &[Output]) -> Option<(&ConfigKey, &str)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::CheckPin { profile, pin, .. }) => Some((profile, pin.as_str())),
        _ => None,
    })
}

/// The answer to the check these outputs asked for.
fn checked(asked: &[Output], right: bool) -> Input {
    let check = (asked.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::CheckPin { check, .. }) => Some(*check),
            _ => None,
        })
        .expect("a check was asked for");
    Input::PinChecked {
        profile: key("mia"),
        check,
        outcome: if right {
            PinOutcome::Right
        } else {
            PinOutcome::Wrong
        },
    }
}

/// What the core asked the store to keep in these outputs.
fn kept(outputs: &[Output]) -> Vec<&Write> {
    (outputs.iter())
        .flat_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => batch.iter().collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn lockout_kept(value: &str) -> Write {
    Write::Put {
        collection: "pin".into(),
        key: "lockout/home".into(),
        value: value.as_bytes().to_vec(),
    }
}

fn pin_of_mia() -> ScreenId {
    ScreenId::Pin(key("mia"))
}

#[test]
fn a_key_of_a_profile_with_a_pin_asks_for_it_and_the_right_one_switches() {
    let mut core = station(Lockout::default());

    let outputs = press(&mut core, 1);
    assert_eq!(
        events(&outputs)[0],
        &Event::PinAsked {
            surface: DECK,
            profile: key("mia"),
        }
    );
    let (screen, tiles) = sent(&outputs).unwrap();
    assert_eq!(screen, pin_of_mia());
    assert_eq!(core.screen_name(DECK, &screen), Some("Mia"));
    assert_eq!(tiles[1].label, "○○○○");
    assert_eq!(tiles[1].icon, Some(Icon::Emoji("🦄".into())));
    let labels: Vec<&str> = tiles[2..12]
        .iter()
        .map(|tile| tile.label.as_str())
        .collect();
    assert_eq!(labels, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]);

    let outputs = enter(&mut core, "247");
    assert_eq!(checks(&outputs), None);
    assert_eq!(sent(&outputs).unwrap().1[1].label, "●●●○");

    let asked = enter(&mut core, "0");
    assert_eq!(checks(&asked), Some((&key("mia"), "2470")));
    // While the host checks, a digit changes nothing.
    assert!(enter(&mut core, "5").is_empty());

    let outputs = core.step(checked(&asked, true));
    assert_eq!(
        events(&outputs)[0],
        &Event::ProfileSwitched {
            station: "home".parse().unwrap(),
            profile: key("mia"),
            from: key("family"),
            why: Switch::Asked,
        }
    );
    assert_eq!(sent(&outputs).unwrap().0, ScreenId::from(key("mia")));
    // The switch through the API asks for no PIN; it is not one a device made.
    let mut core = station(Lockout::default());
    let outputs = core.step(Input::SwitchProfile {
        station: "home".parse().unwrap(),
        profile: key("mia"),
    });
    assert!(matches!(events(&outputs)[0], Event::ProfileSwitched { .. }));
}

#[test]
fn wrong_pins_are_said_and_enough_of_them_lock_the_switching_for_a_while() {
    let mut core = station(Lockout {
        failures: 2,
        seconds: 60,
    });
    press(&mut core, 1);
    let asked = enter(&mut core, "1111");
    let outputs = core.step(checked(&asked, false));
    assert_eq!(
        events(&outputs),
        [&Event::PinRefused {
            station: "home".parse().unwrap(),
            surface: DECK,
            profile: key("mia"),
            failures: 1,
        }]
    );
    // The digits start again, and the screen says the last PIN was wrong.
    let (screen, tiles) = sent(&outputs).unwrap();
    assert_eq!((screen, tiles[1].label.as_str()), (pin_of_mia(), "✕"));

    let asked = enter(&mut core, "2222");
    let outputs = core.step(checked(&asked, false));
    assert_eq!(
        events(&outputs)[..2],
        [
            &Event::PinRefused {
                station: "home".parse().unwrap(),
                surface: DECK,
                profile: key("mia"),
                failures: 2,
            },
            &Event::SwitchingLocked {
                station: "home".parse().unwrap(),
                seconds: 60
            },
        ]
    );
    // The surface leaves the digits for where it was.
    assert_eq!(sent(&outputs).unwrap().0, ScreenId::from(key("home")));
    assert!(core.waits());

    let outputs = press(&mut core, 1);
    assert_eq!(
        events(&outputs),
        [&Event::ProfileSwitchRefused {
            station: "home".parse().unwrap(),
            profile: key("mia"),
            why: SwitchRefusal::Locked,
            surface: Some(DECK),
        }]
    );
    assert_eq!(sent(&outputs).unwrap().1[1].live, Live::Refused);

    assert!(events(&core.step(Input::TimePassed { millis: 59_999 })).is_empty());
    assert_eq!(
        events(&core.step(Input::TimePassed { millis: 1 })),
        [&Event::SwitchingUnlocked {
            station: "home".parse().unwrap()
        }]
    );
    let outputs = press(&mut core, 1);
    assert!(matches!(events(&outputs)[0], Event::PinAsked { .. }));
    // A right PIN after the lock starts the count again.
    let asked = enter(&mut core, "1234");
    core.step(checked(&asked, true));
    assert!(!core.waits());
}

#[test]
fn the_digits_are_a_dialogue_left_for_where_the_surface_was() {
    let mut core = station(Lockout::default());
    press(&mut core, 1);
    // "Back" leaves the digits for where the surface was; the switcher's test shows that they are not in the
    // history.
    let outputs = press(&mut core, 0);
    assert_eq!(sent(&outputs).unwrap().0, ScreenId::from(key("home")));
    // An answer for digits that were left changes nothing, nor does a late one for digits left while they were
    // checked, when the same profile's digits are entered again (found by the review of A3).
    press(&mut core, 1);
    let left = enter(&mut core, "1111");
    press(&mut core, 0);
    press(&mut core, 1);
    let again = enter(&mut core, "2468");
    assert!(events(&core.step(checked(&left, false))).is_empty());
    let outputs = core.step(checked(&again, true));
    assert!(matches!(events(&outputs)[0], Event::ProfileSwitched { .. }));
    let mut core = station(Lockout::default());

    // Digits left while they are checked are taken back: a right answer switches nothing.
    press(&mut core, 1);
    let left = enter(&mut core, "2468");
    press(&mut core, 0);
    assert!(events(&core.step(checked(&left, true))).is_empty());

    // A surface that leaves while it shows the digits comes back where it was before them.
    press(&mut core, 1);
    enter(&mut core, "12");
    core.step(Input::SurfaceDetached { surface: DECK });
    let outputs = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 4).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    assert_eq!(sent(&outputs).unwrap().0, ScreenId::from(key("home")));
}

#[test]
fn the_switcher_offers_every_selectable_profile_and_back_returns_to_it_from_the_digits() {
    let mut core = station(Lockout::default());
    let outputs = press(&mut core, 0);
    let (screen, tiles) = sent(&outputs).unwrap();
    assert_eq!(screen, ScreenId::Profiles);
    assert_eq!(core.screen_name(DECK, &screen), Some("Profiles"));
    let shown: Vec<(&str, Option<&Icon>)> = (tiles[1..3].iter())
        .map(|tile| (tile.label.as_str(), tile.icon.as_ref()))
        .collect();
    assert_eq!(
        shown,
        [("Family", None), ("Mia", Some(&Icon::Emoji("🦄".into())))]
    );

    // Mia asks for her PIN; leaving the digits goes back to the switcher, and from there home.
    let outputs = press(&mut core, 2);
    assert_eq!(sent(&outputs).unwrap().0, pin_of_mia());
    assert_eq!(sent(&press(&mut core, 0)).unwrap().0, ScreenId::Profiles);
    assert_eq!(
        sent(&press(&mut core, 0)).unwrap().0,
        ScreenId::from(key("home"))
    );
    // The family, which is active, changes nothing.
    press(&mut core, 0);
    assert!(events(&press(&mut core, 1)).is_empty());
}

/// Found by the review of A3: a PIN that was never set leaves the digits and does not count towards the lockout; the
/// count and the lock are kept and come back after a restart; a change that leaves no profile with a PIN lifts the
/// lock; and the switcher's own key on the switcher stays where it is.
#[test]
fn a_pin_not_set_is_not_counted_and_the_lockout_outlives_a_restart() {
    let lockout = Lockout {
        failures: 2,
        seconds: 60,
    };
    let mut core = station(lockout);
    press(&mut core, 1);
    enter(&mut core, "1234");
    let outputs = core.step(Input::PinChecked {
        profile: key("mia"),
        outcome: PinOutcome::NotSet,
        check: 1,
    });
    assert_eq!(
        events(&outputs)[0],
        &Event::PinNotSet {
            profile: key("mia")
        }
    );
    assert_eq!(sent(&outputs).unwrap().0, ScreenId::from(key("home")));
    assert!(kept(&outputs).is_empty(), "not counted");

    press(&mut core, 1);
    let asked = enter(&mut core, "1111");
    let outputs = core.step(checked(&asked, false));
    assert_eq!(kept(&outputs), [&lockout_kept("1:")]);
    let asked = enter(&mut core, "2222");
    let outputs = core.step(checked(&asked, false));
    assert_eq!(kept(&outputs), [&lockout_kept("0:60000")]);

    // The node restarts with what was kept: still locked.
    let mut again = Core::new(setup(lockout));
    let outputs = again.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/home".into(),
            value: b"0:60000".to_vec(),
        }],
    });
    assert_eq!(
        events(&outputs),
        [&Event::SwitchingLocked {
            station: "home".parse().unwrap(),
            seconds: 60
        }]
    );
    again.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 4).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    let refused = press(&mut again, 1);
    assert!(matches!(
        events(&refused)[0],
        Event::ProfileSwitchRefused {
            why: SwitchRefusal::Locked,
            ..
        }
    ));

    // A lock that is over is kept as over, so that a restart does not bring it back (found by the review of A3).
    let mut over = Core::new(setup(lockout));
    over.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/home".into(),
            value: b"0:1000".to_vec(),
        }],
    });
    let outputs = over.step(Input::TimePassed { millis: 1000 });
    assert_eq!(
        events(&outputs),
        [&Event::SwitchingUnlocked {
            station: "home".parse().unwrap()
        }]
    );
    assert_eq!(kept(&outputs), [&lockout_kept("0:")]);

    // Kept from before, with no profile that has a PIN now: nothing is locked, and that is kept.
    let mut unpinned = setup(lockout);
    let profiles: Vec<Profile> = (unpinned.stations[0].profiles.selectable().iter())
        .map(|profile| Profile {
            pin: false,
            ..profile.clone()
        })
        .collect();
    unpinned.stations[0].profiles = Profiles::new(profiles, &key("family")).unwrap();
    let mut fresh = Core::new(unpinned);
    let outputs = fresh.step(Input::Restored {
        collection: "pin".into(),
        records: vec![Record {
            key: "lockout/home".into(),
            value: b"0:60000".to_vec(),
        }],
    });
    assert!(events(&outputs).is_empty(), "{outputs:?}");
    assert_eq!(kept(&outputs), [&lockout_kept("0:")]);
    assert!(!fresh.waits());

    // No profile with a PIN any more: the lock goes, and so does what was kept of it.
    let mut setup = setup(lockout);
    let profiles: Vec<Profile> = (setup.stations[0].profiles.selectable().iter())
        .map(|profile| Profile {
            pin: false,
            ..profile.clone()
        })
        .collect();
    setup.stations[0].profiles = Profiles::new(profiles, &key("family")).unwrap();
    let outputs = again.step(Input::SetupChanged {
        setup: Box::new(setup),
    });
    assert!(events(&outputs).contains(&&Event::SwitchingUnlocked {
        station: "home".parse().unwrap()
    }));
    assert_eq!(kept(&outputs), [&lockout_kept("0:")]);
    assert!(!again.waits());
}

/// A template's slot of the switcher, on the switcher itself, keeps the surface where it is, rather than adding the
/// switcher to its own history (found by the review of A3).
#[test]
fn the_switcher_key_on_the_switcher_stays_where_it_is() {
    let mut setup = setup(Lockout::default());
    setup.household_slots = vec![Slot {
        key: "who".parse().unwrap(),
        anchor: "bottom-right".parse().unwrap(),
        content: SlotContent::Action(Action::Switcher),
        label: String::new(),
        icon: None,
        gestures: Default::default(),
    }];
    let mut core = Core::new(setup);
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(4, 4).unwrap(),
        name: "deck".into(),
        station: "home".parse().unwrap(),
    });
    press(&mut core, 0);
    // The slot is the last key; on the switcher it changes nothing, and "back" goes home at once.
    assert!(press(&mut core, 15).is_empty());
    assert_eq!(
        sent(&press(&mut core, 0)).unwrap().0,
        ScreenId::from(key("home"))
    );
}
