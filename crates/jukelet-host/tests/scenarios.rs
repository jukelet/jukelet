//! The scenarios of milestone 0.2 (row H1 of `plan-0.2.md`) as tests of a node with the simulators of demo mode: a
//! virtual Stream Deck XL of 32 keys, a simulated speaker whose volume can be set and a simulated source. Each test
//! is named after its scenario and covers the criteria of 0.2; the criteria of 0.3 that this room shows are here too
//! (the limits of S-01 and S-31, and S-28), and the other scenarios of 0.3 are `scenarios_0_3.rs`. The card readers'
//! criteria (S-02, S-28's card) wait for their milestone. S-18 is `one_screen_two_devices.rs`.

mod common;

use common::*;
use jukelet_api::search::Search;
use jukelet_api::series::{Entries, Finish};
use jukelet_api::station::{Blocked, Blocking};
use jukelet_api::surface::{Gesture, Press, Screen};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::Caller;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_plugin_api::output::Output;
use jukelet_plugin_simulators::{Node as Entry, SimulatedOutput, SimulatedSource};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Mia's room: her XL, a speaker, Mia and Leo, who switches with a PIN; a series of 70 episodes, a song, lullabies
/// that set the volume to 20 before they play, an oops key and a louder key.
const HOUSEHOLD: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  room: { plugin: simulated-output, settings: { volume: true } }
stations:
  mia-room:
    surfaces: [{ plugin: virtual-surface, settings: { rows: 4, columns: 8, size: 72, id: xl } }]
    output: room/tab
    default-profile: mia
    selectable-profiles: [mia, leo]
profiles:
  mia: { name: Mia, home: home, volume: { max: 60 } }
  leo: { name: Leo, home: home, switch: { pin: required } }
screens:
  home:
    name: Home
    placements:
      sam: { order: 1, series: sam, label: Strażak Sam }
      party: { order: 2, item: { source: catalogue, path: party }, label: Party }
      quiet:
        order: 3
        label: Quiet lullabies
        item: { source: catalogue, path: lullabies }
        gestures:
          press:
            - { do: volume.set, with: { percent: 20 } }
            - { do: tile.default }
      plain: { order: 4, item: { source: catalogue, path: lullabies }, label: Quiet lullabies }
      oops: { order: 5, action: playback.oops, label: Oops }
      louder: { order: 6, action: volume.step, with: { by: 5 }, label: Louder }
      leo: { order: 7, action: profile.switch, with: { profile: leo } }
series:
  sam:
    name: Strażak Sam
    recipe: { from: { source: catalogue, path: sam } }
"#;

/// Ten minutes, the length of every item of the catalogue.
const LENGTH: u64 = 600_000;

/// The catalogue of the scenarios: "Strażak Sam" with 70 episodes, a party song and lullabies.
fn catalogue() -> SimulatedSource {
    let track = |id: &str, title: &str| {
        Entry::track(id, title, stream(&format!("http://files.example/{id}.mp3")))
    };
    let episodes = (1..=70)
        .map(|n| track(&format!("sam/{n}"), &format!("Odcinek {n}")))
        .collect();
    SimulatedSource::new(vec![
        Entry::folder("sam", "Strażak Sam", episodes),
        track("party", "Party"),
        track("lullabies", "Kołysanki"),
    ])
}

/// A folder of the test, removed when the test ends, also when it fails.
struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Room {
    node: Node,
    speaker: Rc<RefCell<SimulatedOutput>>,
    plugins: Simulators,
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The room of `document`, with its series listed and the speaker at `volume`.
fn room(document: &str, volume: u8) -> Room {
    let config = parse(document, "home.yaml").expect("the document is valid");
    let plugins = Simulators::default();
    plugins.changed.set(Some(catalogue));
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    for _ in 0..4 {
        node.advance(Duration::from_millis(100));
    }
    let speaker = plugins
        .output
        .borrow()
        .clone()
        .expect("the speaker was made");
    speaker
        .borrow_mut()
        .set_volume("tab".into(), volume)
        .unwrap();
    node.pump();
    node.take_log();
    Room {
        node,
        speaker,
        plugins,
    }
}

impl Room {
    fn keys(&self) -> Vec<jukelet_api::surface::Key> {
        (self
            .node
            .screen(&Caller::local(), &Screen { surface: key("xl") }))
        .expect("the XL is there")
        .keys
    }

    /// Presses the key whose label is `label`.
    fn press(&mut self, label: &str) {
        let at = (self.keys().iter())
            .position(|shown| shown.label == label || shown.text == label)
            .unwrap_or_else(|| panic!("no key {label:?} among {:?}", self.labels()));
        self.press_at(at);
    }

    fn press_at(&mut self, at: usize) {
        (self.node)
            .press(
                &Caller::local(),
                &Press {
                    surface: key("xl"),
                    key: at as u32,
                    gesture: Gesture::Press,
                },
            )
            .unwrap();
        self.node.pump();
    }

    fn labels(&self) -> Vec<String> {
        self.keys().into_iter().map(|shown| shown.text).collect()
    }

    /// The text of the key at `at`.
    fn text_at(&self, at: usize) -> String {
        self.keys()[at].text.clone()
    }

    /// The text of the key labelled `label`.
    fn text(&self, label: &str) -> String {
        (self.keys().into_iter())
            .find(|shown| shown.label == label)
            .unwrap_or_else(|| panic!("no key {label:?}"))
            .text
    }

    fn volume(&self) -> u8 {
        self.speaker.borrow_mut().volume("tab".into()).unwrap()
    }

    /// Whether the speaker makes a sound.
    fn sounds(&self) -> bool {
        (self.speaker.borrow().current("tab")).is_some_and(|(_, playing)| playing)
    }

    /// The title of what the speaker was last asked to play, and where from.
    fn asked(&self) -> Option<(String, u64)> {
        (self.speaker.borrow().taken("tab"))
            .map(|request| (request.title.clone(), request.start_ms))
    }

    /// The speaker takes its steps until it plays.
    fn plays(&mut self) {
        for _ in 0..4 {
            self.speaker.borrow_mut().tick();
            self.node.pump();
        }
        assert!(self.sounds(), "the speaker plays");
    }

    /// The speaker is at `at` of what it plays.
    fn at(&mut self, at: u64) {
        self.speaker
            .borrow_mut()
            .report_position("tab", at, Some(LENGTH));
        self.node.pump();
    }

    /// What plays comes to its end.
    fn ends(&mut self) {
        self.at(LENGTH - 500);
        self.speaker.borrow_mut().finish("tab").unwrap();
        self.node.pump();
    }
}

/// S-01, "Continue a series"; its limit criterion is `s_01_an_automatic_start_counts_as_the_limit_says`.
#[test]
fn s_01_continue_a_series() {
    let mut room = room(HOUSEHOLD, 30);
    let sam = key("sam");
    let entries = (room.node)
        .series_entries(
            &Caller::local(),
            &Entries {
                series: sam.clone(),
                profile: None,
            },
        )
        .expect("the series is listed");
    assert_eq!(entries.entries.len(), 70);
    // A series of 70 episodes in mode next with 11 finished for Mia, as a user sets them through the API.
    for n in 1..=11 {
        (room.node)
            .finish_progress(
                &Caller::local(),
                &Finish {
                    profile: key("mia"),
                    item: item(&format!("sam/{n}")),
                },
            )
            .unwrap();
    }
    room.node.pump();

    // Pressing the tile on Mia's surface starts episode 12 from its beginning.
    room.press("Strażak Sam");
    room.plays();
    assert_eq!(room.asked(), Some(("Odcinek 12".into(), 0)));
    // Once it finishes the tile says 12 of 70, and the next episode starts, as `core.next` of a series says. The key's
    // text is made from the tile's badges, so it has the badge "12/70"; how the renderer draws a badge is in its
    // reference images.
    room.ends();
    let text = room.text("Strażak Sam");
    assert!(text.contains("12 of 70 finished"), "{text}");
    room.plays();
    assert_eq!(room.asked(), Some(("Odcinek 13".into(), 0)));

    // In mode resume, with episode 12 interrupted at 4:10, pressing the tile starts it at 4:10.
    let resume = HOUSEHOLD.replace(
        "sam: { order: 1, series: sam, label: Strażak Sam }",
        "sam: { order: 1, series: sam, label: Strażak Sam, behaviours: { core.series.mode: resume } }",
    );
    let mut room = self::room(&resume, 30);
    for n in 1..=11 {
        (room.node)
            .finish_progress(
                &Caller::local(),
                &Finish {
                    profile: key("mia"),
                    item: item(&format!("sam/{n}")),
                },
            )
            .unwrap();
    }
    room.press("Strażak Sam");
    room.plays();
    room.at(250_000);
    // Something else interrupts it, and the press on the tile comes back to it.
    room.press("Party");
    room.plays();
    room.press("Strażak Sam");
    room.plays();
    assert_eq!(room.asked(), Some(("Odcinek 12".into(), 250_000)));

    // Leo's progress in the same series is unaffected.
    let leo = (room.node)
        .series_entries(
            &Caller::local(),
            &Entries {
                series: sam,
                profile: Some(key("leo")),
            },
        )
        .unwrap();
    assert!(leo.entries.iter().all(|entry| entry.progress.is_none()));
}

/// S-09, "PIN-protected profile", without its card criterion (S-02): the digits laid out for the XL, a wrong PIN, the
/// lock after three, and the blocked interactions as the API gives them (D31).
#[test]
fn s_09_pin_protected_profile() {
    let mut room = room(HOUSEHOLD, 30);
    let folder = Folder(std::env::temp_dir().join(format!("jukelet-s-09-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    let mut identity = jukelet_host::identity::Identity::open(&folder.0).unwrap();
    identity.set_pin("leo", "2468").unwrap();
    room.node.use_identity(identity);

    // Selecting "Leo" opens a screen of digits laid out for the device's keys: all ten on one page of the XL.
    room.press("Leo");
    let screen = room
        .node
        .screen(&Caller::local(), &Screen { surface: key("xl") })
        .unwrap();
    assert_eq!(screen.screen.to_string(), "@pin/leo");
    assert_eq!(screen.pages, 1);
    let labels = room.labels();
    for digit in 0..=9 {
        assert!(labels.contains(&digit.to_string()), "{labels:?}");
    }

    // Three wrong PINs, each with its feedback; after them, the switching to Leo is locked.
    // A wrong PIN leaves the digits on the screen for another try.
    for _ in 1..=3 {
        for _ in 0..4 {
            room.press("1");
        }
        room.node.wait_for_pins(Duration::from_secs(10));
        let log = room.node.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("a wrong PIN for the profile 'leo'")),
            "{log:?}"
        );
    }
    room.press("Leo");
    room.press("Leo, cannot be played");
    let screen = room
        .node
        .screen(&Caller::local(), &Screen { surface: key("xl") })
        .unwrap();
    assert_eq!(screen.screen.to_string(), "home", "the switcher is locked");

    // The attempts are recorded as blocked interactions.
    let blocked = (room.node)
        .station_blocked(
            &Caller::local(),
            &Blocked {
                station: key("mia-room"),
                after: None,
            },
        )
        .unwrap()
        .blocked;
    let what: Vec<Blocking> = blocked
        .into_iter()
        .map(|interaction| interaction.what)
        .collect();
    let xl = Some("xl".to_owned());
    let wrong = |failures| Blocking::WrongPin {
        profile: key("leo"),
        surface: xl.clone(),
        failures,
    };
    assert_eq!(
        what,
        [
            wrong(1),
            wrong(2),
            wrong(3),
            Blocking::Locked { seconds: 300 },
            Blocking::Refused {
                profile: key("leo"),
                surface: xl.clone()
            },
        ]
    );
}

/// S-31, "One press, several actions", without its card criterion (S-02); its limit criterion is
/// `s_31_a_limit_refuses_the_press_as_a_whole`. The
/// lullabies are one item, since collections come with row G2; the ceiling criterion is met with the profile's
/// `volume.max`, as row E3 of the plan says, until rules hold the ceiling (0.3).
#[test]
fn s_31_one_press_several_actions() {
    // The speaker stands at volume 45. Mia presses the tile: the volume is 20 before the first sound, and the
    // lullabies play.
    let mut room = room(HOUSEHOLD, 45);
    room.press("Quiet lullabies");
    assert_eq!(room.volume(), 20);
    assert!(!room.sounds(), "no sound yet");
    room.plays();
    assert_eq!(room.asked(), Some(("Kołysanki".into(), 0)));
    // The tile looks as any tile of the lullabies does: not as one of its steps, such as the volume's. (The simulated
    // item has no artwork or badge; that a list's key shows its item's is a test of the core, `sequences.rs`.)
    let keys = room.keys();
    let (quiet, plain) = (&keys[2], &keys[3]);
    assert_eq!(
        (quiet.label.as_str(), plain.label.as_str()),
        ("Quiet lullabies", "Quiet lullabies")
    );
    assert_eq!(quiet.tile, plain.tile);
    // After the lullabies end the volume is still 20; a volume key changes it as usual.
    room.ends();
    assert_eq!(room.volume(), 20);
    room.press("Louder");
    assert_eq!(room.volume(), 25);

    // With a ceiling of 15 the press sets 15, says so, and plays.
    let mut room = self::room(
        &HOUSEHOLD.replace("volume: { max: 60 }", "volume: { max: 15 }"),
        10,
    );
    room.press("Quiet lullabies");
    assert_eq!(room.volume(), 15);
    let log = room.node.take_log();
    let capped =
        "a key asked for the volume 20 on 'room/tab', above the station's ceiling; it is set to 15";
    assert!(log.iter().any(|line| line == capped), "{log:?}");
    // The key says so as a refused one does, until the lullabies play.
    assert_eq!(room.keys()[2].live, jukelet_api::surface::Live::Refused);
    room.plays();
    assert_eq!(room.asked(), Some(("Kołysanki".into(), 0)));

    // "Oops" after an accidental press returns the previous track, its position and volume 45.
    let mut room = self::room(HOUSEHOLD, 45);
    room.press("Party");
    room.plays();
    room.at(120_000);
    room.press("Quiet lullabies");
    room.plays();
    assert_eq!(room.volume(), 20);
    room.press("Oops");
    assert_eq!(room.volume(), 45);
    room.plays();
    assert_eq!(room.asked(), Some(("Party".into(), 120_000)));
    drop(room.plugins);
}

/// A clock that stands at 2026-12-03 12:00 UTC, synchronised, so that the counts of the day have a date.
struct Noon;

impl jukelet_host::clock::Clock for Noon {
    fn read(&self) -> jukelet_host::clock::WallClock {
        jukelet_host::clock::WallClock {
            unix_ms: 1_796_299_200_000,
            synchronised: true,
        }
    }
}

/// The household with Mia's daily limit of the built-in template, with these values.
fn limited(with: &str) -> String {
    format!(
        "{HOUSEHOLD}household: {{ timezone: Europe/Warsaw }}\nrules:\n  mia-limit:\n    scope: {{ profile: mia }}\n    \
         template: daily-count-limit\n    with: {with}\n"
    )
}

/// S-01's limit criterion (rows B3 and B4 of 0.3): when episode 12 ends and episode 13 starts by itself, as `core.next`
/// of a series says, it counts towards the daily limit only if the limit counts automatic starts.
#[test]
fn s_01_an_automatic_start_counts_as_the_limit_says() {
    for (automatic, counted) in [(true, 2), (false, 1)] {
        let with = format!(
            "{{ limit: 50, grace: 0s, items: [ {{ source: catalogue, path: sam }} ], automatic-starts: {automatic} }}"
        );
        let mut room = room(&limited(&with), 30);
        room.node.use_clock(Box::new(Noon));
        room.node.advance(jukelet_host::node::READ_CLOCK_EVERY);
        for n in 1..=11 {
            (room.node)
                .finish_progress(
                    &Caller::local(),
                    &Finish {
                        profile: key("mia"),
                        item: item(&format!("sam/{n}")),
                    },
                )
                .unwrap();
        }
        room.press("Strażak Sam");
        room.plays();
        assert_eq!(room.asked(), Some(("Odcinek 12".into(), 0)));
        room.ends();
        room.plays();
        assert_eq!(room.asked(), Some(("Odcinek 13".into(), 0)));
        let explain = jukelet_api::rules::Explain {
            station: None,
            profile: None,
            item: None,
        };
        let counters = room
            .node
            .explain_rules(&Caller::local(), &explain)
            .unwrap()
            .counters;
        assert_eq!(
            counters
                .iter()
                .map(|counter| counter.count)
                .collect::<Vec<_>>(),
            [counted],
            "automatic starts {automatic}: {counters:?}"
        );
    }
}

/// S-31's limit criterion (row B4 of 0.3): with the daily limit of the lullabies reached, the press is refused with the
/// limit's feedback, as a whole, and the volume stays at 45. A limit of 0 is reached at once.
#[test]
fn s_31_a_limit_refuses_the_press_as_a_whole() {
    let mut room = room(
        &limited("{ limit: 0, items: [ { source: catalogue, path: lullabies } ] }"),
        45,
    );
    // The key says so before it is pressed (D145).
    let text = room.text("Quiet lullabies");
    assert!(text.contains("limit"), "{text}");
    room.press("Quiet lullabies");
    assert_eq!(room.volume(), 45);
    assert!(!room.sounds());
    assert_eq!(room.asked(), None);
    let log = room.node.take_log();
    assert!(
        log.iter().any(|line| line.contains("mia-limit")),
        "the log names the limit: {log:?}"
    );
    drop(room.plugins);
}

/// S-28, "Unlock mode holds on every path", without its card criterion (D38): the series is in unlock mode for Mia,
/// and episode 5 is the first she has not finished. The series' screen shows episodes 1 to 5; episode 9 reached
/// through the album it belongs to, through the source's tree or through a search of it is shown locked, and a press
/// on it plays nothing. Found by a search of the source through the API, it is marked locked for her and not for Leo.
#[test]
fn s_28_unlock_mode_holds_on_every_path() {
    let document = HOUSEHOLD.replace(
        "      leo: { order: 7, action: profile.switch, with: { profile: leo } }\n",
        "      leo: { order: 7, action: profile.switch, with: { profile: leo } }
      episodes: { order: 8, series-entries: sam, label: Episodes }
      album: { order: 9, item: { source: catalogue, path: sam }, label: Album }
      browse: { order: 10, explore: catalogue/sam, label: Browse }
",
    ) + "rules:
  sam-in-order:
    scope: { profile: mia }
    then:
      - restrict: { unlock: [sam] }
";
    assert!(
        document.contains("label: Browse"),
        "the fixture no longer has Leo's key"
    );
    let mut room = room(&document, 30);
    for n in 1..=4 {
        (room.node)
            .finish_progress(
                &Caller::local(),
                &Finish {
                    profile: key("mia"),
                    item: item(&format!("sam/{n}")),
                },
            )
            .unwrap();
    }
    room.node.pump();
    let wait = |room: &mut Room| {
        for _ in 0..4 {
            room.node.advance(Duration::from_millis(100));
        }
    };

    // The series' screen shows episodes 1 to 5, after the key back.
    room.press("Episodes");
    let shown: Vec<String> = room
        .labels()
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect();
    assert_eq!(
        shown,
        [
            "↩",
            "Odcinek 1, finished",
            "Odcinek 2, finished",
            "Odcinek 3, finished",
            "Odcinek 4, finished",
            "Odcinek 5"
        ]
    );
    room.press("↩");

    // Episode 9 by the album it belongs to, by the source's tree and by a search there: locked, and refused.
    for path in [&["Album"][..], &["Browse"], &["Browse", "🔍", "O"]] {
        for label in path {
            room.press(label);
            wait(&mut room);
        }
        assert_eq!(room.text("Odcinek 9"), "Odcinek 9, locked", "{path:?}");
        assert_eq!(room.text("Odcinek 5"), "Odcinek 5", "{path:?}");
        room.press("Odcinek 9");
        wait(&mut room);
        room.speaker.borrow_mut().tick();
        room.node.pump();
        assert_eq!(
            room.text("Odcinek 9"),
            "Odcinek 9, cannot be played, locked",
            "{path:?}"
        );
        assert_eq!(room.asked(), None, "{path:?}: nothing plays");
        while room.text_at(0) == "↩" {
            room.press("↩");
        }
    }

    // Through the API's search of the source, for Mia and for Leo on her station.
    let mut found = |profile: &str, query: &str| {
        let page = (room.node)
            .search(
                &Caller::local(),
                &Search {
                    source: key("catalogue"),
                    query: query.into(),
                    types: None,
                    station: Some(key("mia-room")),
                    profile: Some(key(profile)),
                    cursor: None,
                    limit: None,
                },
            )
            .expect("the search is answered");
        (page.items.iter())
            .map(|item| {
                (
                    item.title.clone(),
                    item.denied_by.as_ref().map(ToString::to_string),
                )
            })
            .collect::<Vec<_>>()
    };
    let locked = |title: &str| vec![(title.to_owned(), Some("sam-in-order".to_owned()))];
    let open = |title: &str| vec![(title.to_owned(), None)];
    assert_eq!(found("mia", "Odcinek 9"), locked("Odcinek 9"));
    // "5" starts 50 to 59 too, which are locked as well.
    assert_eq!(
        found("mia", "Odcinek 5")[..2],
        [open("Odcinek 5"), locked("Odcinek 50")].concat()
    );
    assert_eq!(found("leo", "Odcinek 9"), open("Odcinek 9"));
}
