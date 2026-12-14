//! The application API on a node (ADR 0007): what a client can ask and do, without a transport.

mod common;

use common::*;
use jukelet_api::error::ErrorKind;
use jukelet_api::node::Described;
use jukelet_api::playback::{
    Next, Now, NowPlaying, Pause, Play, Playing, Previous, Resume, SetVolume, State, Stop,
    VolumeSet,
};
use jukelet_api::rules::RunScene;
use jukelet_api::stream::Event;
use jukelet_api::surface::{Gesture, Live, Press, Screen, Shown};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Access, Caller, Grants, NotPermittedToAct, ProfileScope, Role};
use std::collections::BTreeSet;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn press(number: u32) -> Press {
    Press {
        surface: key("deck"),
        key: number,
        gesture: Gesture::Press,
    }
}

fn screen(home: &Household) -> Shown {
    home.node
        .screen(
            &Caller::local(),
            &Screen {
                surface: key("deck"),
            },
        )
        .expect("the deck shows a screen")
}

fn playing(home: &Household) -> Playing {
    home.node
        .now_playing(
            &Caller::local(),
            &NowPlaying {
                output: key("browser/tab"),
            },
        )
        .expect("the output is attached")
}

fn now(external: &str, title: &str, state: State) -> Option<Now> {
    // The radio station's own address: a browser tab fetches it as it is.
    let stream = Some("https://stream.example/trojka.aac".to_owned());
    Some(Now {
        item: item(external),
        title: title.into(),
        state,
        stream,
        // The station's only profile started it.
        owner: Some(key("family")),
    })
}

/// The PNG file as size and pixels.
fn decode(file: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    pixels.truncate(info.buffer_size());
    (info.width, info.height, pixels)
}

#[test]
fn a_client_reads_the_screen_of_a_surface() {
    let home = household(HOUSEHOLD);
    let shown = screen(&home);
    assert_eq!(
        (shown.rows, shown.columns, shown.page, shown.pages),
        (2, 3, 0, 1)
    );
    assert_eq!(shown.keys.len(), 6);

    let labels: Vec<&str> = shown.keys.iter().map(|key| key.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Wielki pożar", "Radio", "Kind of Blue", "Missing", "", ""]
    );
    assert!(shown.keys.iter().all(|key| key.live == Live::Idle));
    assert_eq!(shown.keys[0].text, "Wielki pożar");
    // The badge of an item that its source does not have is in the tile's words (F-TILE-3).
    assert_eq!(shown.keys[3].text, "Missing, unavailable");
    assert_eq!(shown.keys[4].text, "", "an empty key has nothing to say");

    // Two keys that look the same share an image; keys that differ do not.
    assert_eq!(shown.keys[4].tile, shown.keys[5].tile);
    assert_ne!(shown.keys[0].tile, shown.keys[1].tile);
    assert!(
        shown
            .keys
            .iter()
            .all(|key| key.tile.len() == 32 && key.tile.chars().all(|c| c.is_ascii_hexdigit()))
    );
}

#[test]
fn a_tile_image_is_the_png_of_what_the_device_got() {
    let home = household(HOUSEHOLD);
    let shown = screen(&home);
    let file = home
        .node
        .tile(&Caller::local(), &shown.keys[0].tile)
        .expect("the image of a shown tile exists");
    assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
    let on_device = home.key(0, 0).unwrap();
    assert_eq!(
        decode(&file),
        (72, 72, on_device.rgb),
        "the browser shows the pixels the device shows"
    );

    assert_eq!(
        home.node
            .tile(&Caller::local(), "00000000000000000000000000000000"),
        None
    );
    assert_eq!(
        home.node.tile(&Caller::local(), "../../etc/passwd"),
        None,
        "a hash is looked up, never used as a path"
    );
}

#[test]
fn a_press_through_the_api_is_a_press_on_the_device() {
    let mut home = household(HOUSEHOLD);
    home.node.take_changes();
    assert_eq!(playing(&home).now, None);

    assert_eq!(home.node.press(&Caller::local(), &press(1)), Ok(()));
    assert_eq!(
        home.key(0, 1),
        drawn(None, "Radio", Live::Starting.into_domain()),
        "the device shows it too"
    );
    let shown = screen(&home);
    assert_eq!(
        (shown.keys[1].live, shown.keys[1].text.as_str()),
        (Live::Starting, "Radio, starting")
    );
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Starting));

    // The stream is told both, once each and with the new state in full: the screen, and the playback with
    // the address the output was handed.
    let changes = home.node.take_changes();
    assert_eq!(
        changes,
        [
            Event::SurfaceChanged {
                surface: key("deck"),
                screen: shown,
            },
            Event::PlaybackChanged {
                playing: playing(&home),
            },
        ]
    );

    home.tick();
    assert_eq!(
        home.node.take_changes(),
        [],
        "transitioning is still starting: nothing changed for a client"
    );
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));
    assert_eq!(screen(&home).keys[1].text, "Radio, playing");
    assert_eq!(home.node.take_changes().len(), 2);

    home.output.borrow_mut().finish("tab").unwrap();
    home.node.pump();
    assert_eq!(playing(&home).now, None);
    let changes = home.node.take_changes();
    assert!(
        changes.iter().any(
            |change| matches!(change, Event::PlaybackChanged { playing } if playing.now.is_none())
        ),
        "the end of playback is a change: {changes:?}"
    );
}

#[test]
fn a_refusal_shows_on_the_screen_and_changes_no_playback() {
    let mut home = household(HOUSEHOLD);
    home.node.take_changes();
    assert_eq!(
        home.node.press(&Caller::local(), &press(2)),
        Ok(()),
        "the press was taken; the refusal is what it led to"
    );
    let shown = screen(&home);
    assert_eq!(
        (shown.keys[2].live, shown.keys[2].text.as_str()),
        (Live::Refused, "Kind of Blue, cannot be played, unavailable")
    );
    assert_eq!(playing(&home).now, None);
    let changes = home.node.take_changes();
    assert!(
        matches!(&changes[..], [Event::SurfaceChanged { .. }]),
        "{changes:?}"
    );
}

#[test]
fn what_does_not_exist_is_an_error_with_a_kind() {
    let mut home = household(HOUSEHOLD);

    let error = home
        .node
        .press(
            &Caller::local(),
            &Press {
                surface: key("kitchen"),
                ..press(0)
            },
        )
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("no-such-surface"))
    );
    assert_eq!(error.message, "there is no surface 'kitchen'");
    assert!(
        home.node
            .screen(
                &Caller::local(),
                &Screen {
                    surface: key("kitchen")
                }
            )
            .is_err()
    );

    let error = home.node.press(&Caller::local(), &press(6)).unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Validation, Some("no-such-key"))
    );
    assert_eq!(
        error.message,
        "the surface 'deck' has 6 keys; there is no key 6"
    );

    let error = home
        .node
        .now_playing(
            &Caller::local(),
            &NowPlaying {
                output: key("browser/kitchen"),
            },
        )
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("no-such-output"))
    );
}

#[test]
fn paging_shows_in_the_screen() {
    // Seven placements on a deck of six keys: two pages.
    let more = (5..=7)
        .map(|n| format!("      extra-{n}: {{ order: {n}0, label: \"Extra {n}\" }}\n"))
        .collect::<String>();
    let mut home = household(&format!("{HOUSEHOLD}{more}"));
    let first = screen(&home);
    assert_eq!((first.page, first.pages), (0, 2));
    assert_eq!(first.keys[5].text, "➡", "a paging key has no words yet");

    home.node.press(&Caller::local(), &press(5)).unwrap();
    let second = screen(&home);
    assert_eq!((second.page, second.pages), (1, 2));
    assert_eq!(second.keys[0].label, "Extra 5");
}

#[test]
fn a_client_can_stop_what_plays() {
    let mut home = household(HOUSEHOLD);
    let stop = Stop {
        output: key("browser/tab"),
    };

    // Stopping a silent output succeeds and changes nothing.
    home.node.take_changes();
    assert_eq!(home.node.stop(&Caller::local(), &stop), Ok(()));
    assert_eq!(home.node.take_changes(), []);

    home.node.press(&Caller::local(), &press(1)).unwrap();
    home.tick();
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));
    home.node.take_changes();

    // The output is told to stop and says that it did; that report is what clears the tile.
    assert_eq!(home.node.stop(&Caller::local(), &stop), Ok(()));
    assert_eq!(playing(&home).now, None);
    assert_eq!(screen(&home).keys[1].live, Live::Idle);
    assert_eq!(
        home.node.take_changes().len(),
        2,
        "the screen and the playback, once each"
    );

    let error = home
        .node
        .stop(
            &Caller::local(),
            &Stop {
                output: key("browser/kitchen"),
            },
        )
        .unwrap_err();
    assert_eq!(
        (error.kind, error.reason.as_deref()),
        (ErrorKind::Unavailable, Some("no-such-output"))
    );
}

/// A client sets an output's volume as a volume key of the output's station does, within the ceiling of the station's
/// active profile; what the output reports it took is told in `playback.now-playing` and in the stream.
#[test]
fn a_client_sets_the_volume_within_the_ceiling() {
    let document = HOUSEHOLD
        .replacen(
            "  browser: { plugin: simulated-output }\n",
            "  browser: { plugin: simulated-output, settings: { volume: true } }\n  kitchen: { plugin: \
             simulated-output, settings: { volume: true } }\n",
            1,
        )
        .replacen(
            "  family: { name: Rodzina, home: stories }\n",
            "  family: { name: Rodzina, home: stories, volume: { max: 45 } }\n",
            1,
        );
    let mut home = household(&document);
    home.node.pump();
    assert_eq!(
        playing(&home).volume,
        Some(jukelet_plugin_simulators::START_VOLUME)
    );
    home.node.take_changes();
    let set = |output: &str, percent| SetVolume {
        output: key(output),
        percent,
    };
    // The answer says the ceiling held the volume back, without the stream.
    assert_eq!(
        home.node
            .set_output_volume(&Caller::local(), &set("browser/tab", 80)),
        Ok(VolumeSet { percent: 45 })
    );
    home.node.pump();
    assert_eq!(playing(&home).volume, Some(45), "held at the ceiling");
    assert_eq!(
        home.node.take_changes(),
        [Event::PlaybackChanged {
            playing: playing(&home)
        }]
    );
    assert_eq!(
        home.node
            .set_output_volume(&Caller::local(), &set("browser/tab", 25)),
        Ok(VolumeSet { percent: 25 })
    );
    home.node.pump();
    assert_eq!(playing(&home).volume, Some(25));

    let refused = |home: &mut Household, output: &str, percent| {
        let error = (home.node)
            .set_output_volume(&Caller::local(), &set(output, percent))
            .unwrap_err();
        (error.kind, error.reason.unwrap_or_default())
    };
    assert_eq!(
        refused(&mut home, "browser/tab", 101),
        (ErrorKind::Validation, "malformed".into())
    );
    assert_eq!(
        refused(&mut home, "browser/attic", 20),
        (ErrorKind::Unavailable, "no-such-output".into())
    );
    // No station plays on the kitchen's output, whose volume no ceiling bounds.
    assert_eq!(
        refused(&mut home, "kitchen/tab", 20),
        (ErrorKind::Validation, "no-station".into())
    );
}

/// A client plays an item a key of the station stands for, pauses it and goes on with it, as the station's keys would;
/// what is refused says why, and a refused call changes nothing.
#[test]
fn a_client_plays_pauses_and_goes_on_as_the_station_s_keys_would() {
    let mut home = household(HOUSEHOLD);
    home.node.take_changes();
    let tab = || key("browser/tab");
    let refused = |answer: Result<(), jukelet_api::error::Error>| {
        let error = answer.unwrap_err();
        (error.kind, error.reason.unwrap_or_default())
    };
    // Nothing plays: nothing to pause or go on with, and no list to skip through.
    let pause = Pause { output: tab() };
    let resume = Resume { output: tab() };
    assert_eq!(
        refused(home.node.pause_playback(&Caller::local(), &pause)),
        (ErrorKind::Conflict, "nothing-to-pause".into())
    );
    assert_eq!(
        refused(home.node.resume_playback(&Caller::local(), &resume)),
        (ErrorKind::Conflict, "nothing-to-resume".into())
    );

    let play = |external: &str| Play {
        output: tab(),
        item: item(external),
    };
    assert_eq!(
        home.node.play_item(&Caller::local(), &play("trojka")),
        Ok(())
    );
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Starting));
    // The device shows it as a press there would.
    assert_eq!(screen(&home).keys[1].live, Live::Starting);
    home.tick();
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));

    // A pause, then another, which changes nothing; going on, then again.
    assert_eq!(home.node.pause_playback(&Caller::local(), &pause), Ok(()));
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Paused));
    assert_eq!(home.node.pause_playback(&Caller::local(), &pause), Ok(()));
    assert_eq!(home.node.resume_playback(&Caller::local(), &resume), Ok(()));
    home.tick();
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));
    assert_eq!(home.node.resume_playback(&Caller::local(), &resume), Ok(()));

    // The radio came from no list: there is no next or previous, and what plays goes on.
    for answer in [
        home.node
            .next_entry(&Caller::local(), &Next { output: tab() })
            .map(|_| ()),
        home.node
            .previous_entry(&Caller::local(), &Previous { output: tab() })
            .map(|_| ()),
    ] {
        assert_eq!(
            refused(answer),
            (ErrorKind::Conflict, "nothing-to-skip".into())
        );
    }
    // An item no key of the station stands for is refused as one the household does not have, and so is one the
    // source no longer has; what plays goes on.
    for external in ["elsewhere", "deleted"] {
        let (kind, reason) = refused(home.node.play_item(&Caller::local(), &play(external)));
        assert_eq!(
            (kind, reason.as_str()),
            (ErrorKind::NotPlayable, "unknown-item"),
            "{external}"
        );
    }
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Playing));
    assert_eq!(
        refused(home.node.play_item(
            &Caller::local(),
            &Play {
                output: key("browser/attic"),
                item: item("trojka"),
            }
        )),
        (ErrorKind::Unavailable, "no-such-output".into())
    );
}

/// A client runs a scene on a station as a key of the station would: for its active profile, a step that would be
/// refused refusing the whole scene, and a scene that no key runs refused before any step. Each refusal says why.
#[test]
fn a_client_runs_a_scene_as_a_key_of_the_station_would() {
    let document = format!(
        "{HOUSEHOLD}scenes:
  radio: {{ steps: [ {{ do: volume.set, with: {{ percent: 20 }} }}, {{ do: play, with: {{ item: {{ source: \
         catalogue, path: trojka }} }} }} ] }}
  gone: {{ steps: [ {{ do: play, with: {{ item: {{ source: catalogue, path: deleted }} }} }} ] }}
  calm: {{ steps: [ {{ do: mode.start, with: {{ mode: calm }} }} ] }}
modes:
  calm: {{ name: Calm }}
"
    );
    let mut home = household(&document);
    home.node.pump();
    let run = |scene: &str| RunScene {
        station: key("demo"),
        scene: key(scene),
    };
    assert_eq!(home.node.run_scene(&Caller::local(), &run("radio")), Ok(()));
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Starting));

    let refused = |home: &mut Household, run: RunScene| {
        let error = home.node.run_scene(&Caller::local(), &run).unwrap_err();
        (error.kind, error.reason.unwrap_or_default(), error.message)
    };
    let (kind, reason, message) = refused(&mut home, run("gone"));
    assert_eq!(
        (kind, reason.as_str()),
        (ErrorKind::NotPlayable, "step-refused")
    );
    assert_eq!(
        message,
        "the scene 'gone' was refused at its step 1, and none of its steps ran: an item was not played: \
         unknown-item"
    );
    assert_eq!(playing(&home).now, now("trojka", "Trójka", State::Starting));
    let (kind, reason, message) = refused(&mut home, run("calm"));
    assert_eq!(
        (kind, reason.as_str()),
        (ErrorKind::Validation, "not-for-a-key")
    );
    assert!(
        message.contains("step 1 starts or stops a mode"),
        "{message}"
    );
    let (_, reason, _) = refused(&mut home, run("nothing"));
    assert_eq!(reason, "no-such-scene");
    let elsewhere = RunScene {
        station: key("attic"),
        ..run("radio")
    };
    let (_, reason, _) = refused(&mut home, elsewhere);
    assert_eq!(reason, "no-such-station");
}

#[test]
fn a_client_learns_what_the_node_has() {
    let home = household(HOUSEHOLD);
    assert_eq!(
        home.node.overview(&Caller::local()).unwrap(),
        Described {
            surfaces: vec![key("deck")],
            stations: vec![key("demo")],
            outputs: vec![key("browser/tab")],
            default_output: key("browser/tab"),
            station_details: vec![jukelet_api::node::StationDetails {
                station: key("demo"),
                output: key("browser/tab"),
                surfaces: vec![key("deck")],
            }],
            keeps_changes: false,
            sources: Vec::new(),
            requests: vec![jukelet_api::node::SourceRequests {
                source: key("catalogue"),
                requests: 0,
                wait_s: None,
            }],
            failed: Vec::new(),
            state_replaced: None,
            snapshots_failed: Vec::new(),
            purge_owed: None,
        }
    );

    // The state that the program replaced before the node started is named until it starts again.
    let mut replaced = household(HOUSEHOLD);
    let state = jukelet_api::node::StateReplaced {
        damage: "database disk image is malformed".into(),
        kept_as: "state-damaged-2026-12-01T03-00-00Z.db".into(),
        snapshot: None,
        undone: None,
    };
    replaced
        .node
        .say_state_replaced(state.clone(), Box::new(|| Ok(())));
    assert_eq!(
        replaced
            .node
            .overview(&Caller::local())
            .unwrap()
            .state_replaced,
        Some(state)
    );

    // The default output is named also when its device is not there.
    let other = household(&HOUSEHOLD.replacen("output: browser/tab", "output: browser/kitchen", 1));
    assert_eq!(
        other
            .node
            .overview(&Caller::local())
            .unwrap()
            .default_output,
        key("browser/kitchen")
    );
    assert_eq!(
        other.node.overview(&Caller::local()).unwrap().outputs,
        [key("browser/tab")]
    );
}

fn profiles(keys: &[&str]) -> BTreeSet<ConfigKey> {
    keys.iter().map(|text| key(text)).collect()
}

#[test]
fn whoever_uses_this_machine_is_the_administrator_without_a_user_and_may_do_everything() {
    let local = Caller::local();
    assert_eq!(local.user_name(), None);
    // The administrator's role, permitted every profile.
    assert_eq!(
        local.grants(),
        &Grants::of(Role::Administrator, &Access::none(), &Access::Every)
    );
    // What it plays belongs to the household's profile.
    assert_eq!(local.acting_profile(), None);
    assert_eq!(local.grants(), &Grants::every());
    // Every profile, also one that is not configured yet.
    for profile in ["family", "dad", "not-configured-yet"] {
        assert!(local.grants().see_profiles.allows(&key(profile)));
        assert!(local.grants().activate_private.allows(&key(profile)));
    }
}

#[test]
fn a_role_grants_what_the_table_of_adr_0013_says() {
    let own = Access::Only(profiles(&["own-private"]));
    let permitted = Access::Only(profiles(&["mia", "leo"]));

    assert_eq!(
        Grants::of(Role::Administrator, &own, &permitted),
        Grants {
            control_playback: true,
            edit_screens: true,
            edit_rules: true,
            // Its own private profiles and those it is permitted.
            activate_private: Access::Only(profiles(&["own-private", "mia", "leo"])),
            override_restrictions: true,
            see_profiles: Access::Every,
            manage_profiles: ProfileScope::Every,
            // Manages users, tokens, plugins, sources, secrets and updates, and reads the audit trail.
            administer: true,
        }
    );
    let member = Grants::of(Role::Member, &own, &permitted);
    assert_eq!(
        member,
        Grants {
            control_playback: true,
            edit_screens: true,
            edit_rules: true,
            // Its own private profiles only.
            activate_private: Access::Only(profiles(&["own-private"])),
            override_restrictions: true,
            // The profiles permitted to it, as ADR 0013 says; its own private profiles only if they are permitted.
            see_profiles: Access::Only(profiles(&["mia", "leo"])),
            // The public profiles: those that are no user's own.
            manage_profiles: ProfileScope::Public,
            administer: false,
        }
    );
    // S-10: the member sees Mia's and Leo's history, and not Dad's profile.
    assert!(member.see_profiles.allows(&key("mia")) && member.see_profiles.allows(&key("leo")));
    assert!(!member.see_profiles.allows(&key("dad")));
    assert!(!member.see_profiles.allows(&key("own-private")));
    // A guest plays within the limits of a party, and there are no parties.
    assert_eq!(Grants::of(Role::Guest, &own, &permitted), Grants::none());
    assert_eq!(
        Grants::of(Role::Guest, &Access::Every, &Access::Every),
        Grants::none()
    );
}

#[test]
fn a_signed_in_user_is_a_caller_with_the_grants_of_its_role() {
    let mum = Caller::user(
        "mum",
        Role::Member,
        Some(key("mum")),
        profiles(&["mum-private"]),
        profiles(&["mum", "mia", "leo"]),
    )
    .expect("a member may act as a profile permitted to it");
    assert_eq!(
        (mum.user_name(), mum.acting_profile()),
        (Some("mum"), Some(&key("mum")))
    );
    assert_eq!(
        mum.grants(),
        &Grants::of(
            Role::Member,
            &Access::Only(profiles(&["mum-private"])),
            &Access::Only(profiles(&["mum", "mia", "leo"]))
        )
    );
    // Without an acting profile, what the user plays belongs to the household's profile.
    let dad = Caller::user(
        "dad",
        Role::Administrator,
        None,
        BTreeSet::new(),
        BTreeSet::new(),
    )
    .expect("a user may act as no profile");
    assert_eq!(dad.acting_profile(), None);
    assert!(dad.grants().see_profiles.allows(&key("mia")));
    assert!(!dad.grants().activate_private.allows(&key("mia")));
}

#[test]
fn a_user_acts_only_as_a_profile_it_may_view_or_activate() {
    let member = |acting: &str| {
        Caller::user(
            "mum",
            Role::Member,
            Some(key(acting)),
            profiles(&["mum-private"]),
            profiles(&["mum", "mia"]),
        )
    };
    assert!(member("mum").is_ok());
    assert!(member("mia").is_ok());
    // Its own private profile, which it may activate.
    assert!(member("mum-private").is_ok());
    // Another user's private profile, or any profile not permitted to it.
    assert_eq!(
        member("dad-private"),
        Err(NotPermittedToAct(key("dad-private")))
    );
    assert_eq!(member("leo"), Err(NotPermittedToAct(key("leo"))));
    // An administrator views every profile's history; a guest views none.
    let administrator = Caller::user(
        "dad",
        Role::Administrator,
        Some(key("leo")),
        BTreeSet::new(),
        BTreeSet::new(),
    );
    assert_eq!(administrator.unwrap().acting_profile(), Some(&key("leo")));
    let guest = Caller::user(
        "guest",
        Role::Guest,
        Some(key("mia")),
        BTreeSet::new(),
        profiles(&["mia"]),
    );
    assert_eq!(guest, Err(NotPermittedToAct(key("mia"))));
}

#[test]
fn a_caller_with_fewer_grants_is_made_within_a_limit_and_never_gains_one() {
    let mum = Caller::user(
        "mum",
        Role::Member,
        Some(key("mum")),
        profiles(&["mum-private"]),
        profiles(&["mum", "mia", "leo"]),
    )
    .expect("a member may act as a profile permitted to it");
    // As a token that may control playback and see Mia and Dad, and nothing else.
    let token = mum.clone().within(&Grants {
        control_playback: true,
        see_profiles: Access::Only(profiles(&["mia", "dad"])),
        ..Grants::none()
    });
    assert_eq!(
        token.grants(),
        &Grants {
            control_playback: true,
            edit_screens: false,
            edit_rules: false,
            activate_private: Access::none(),
            override_restrictions: false,
            // Dad's profile was never the member's to see.
            see_profiles: Access::Only(profiles(&["mia"])),
            manage_profiles: ProfileScope::None,
            administer: false,
        }
    );
    assert!(
        !token.grants().see_profiles.allows(&key("leo"))
            && !token.grants().see_profiles.allows(&key("mum"))
    );
    // Who asks stays the same. The member acts as a profile the token may not see, so the token does not.
    assert_eq!(token.user_name(), Some("mum"));
    assert_eq!(token.acting_profile(), None);
    // A token that may see the member's acting profile acts as it.
    let scoped = mum.clone().within(&Grants {
        see_profiles: Access::Only(profiles(&["mum"])),
        ..Grants::every()
    });
    assert_eq!(scoped.acting_profile(), Some(&key("mum")));

    // A limit that takes nothing away adds nothing either; a caller within one, as for a token, no longer stands for a
    // person who confirmed what it asks.
    let unlimited = mum.clone().within(&Grants::every());
    assert_eq!(
        (
            unlimited.grants(),
            unlimited.user_name(),
            unlimited.acting_profile()
        ),
        (mum.grants(), mum.user_name(), mum.acting_profile())
    );
    assert!(mum.confirms() && !unlimited.confirms());
    assert!(!Caller::integration(key("hall-bridge")).confirms());
    let guest = Caller::user("guest", Role::Guest, None, BTreeSet::new(), BTreeSet::new())
        .expect("a user may act as no profile");
    assert_eq!(guest.within(&Grants::every()).grants(), &Grants::none());

    // Whoever uses this machine can be narrowed as any caller.
    let local = Caller::local().within(&Grants {
        override_restrictions: false,
        ..Grants::every()
    });
    assert_eq!(
        local.grants(),
        &Grants {
            override_restrictions: false,
            ..Grants::every()
        }
    );
}
