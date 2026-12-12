//! Who acts and whose is what plays (F-SES-1, F-SES-2, F-SES-9; ADR 0013, ADR 0014). A press acts for the station's
//! active profile and plays for it. A user of the remote is bound only by the rules of the output and of the household,
//! and plays for its acting profile, or for the household's profile. A rule's action is checked as the station's
//! active profile's command and plays for the profile it names, the profile the rule is written for, the station's
//! active profile where a press set it off (ADR 0043), or the household's profile: the active profile's limits and
//! counts decide whether it starts, and the owner's counts, history and badge follow what it plays.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::history::{self, Entry, What};
use jukelet_core::storage::Write;
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Gesture, Input, Output, PinOutcome, PlayId, Refusal, SessionInfo,
    SessionOrigin, Setup, StationSetup, SurfaceId, Transport, User,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, OwnerMark, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000b";
const STORY: &str = "itm_0000000000000000000000000c";

const SONG_KEY: usize = 0;
const UP_KEY: usize = 2;
const DOWN_KEY: usize = 3;
const NOW_KEY: usize = 4;

/// Thursday at noon in the household, whose zone is an hour ahead of UTC.
const NOON: u64 = 1_796_295_600_000;
const MINUTE: u64 = 60_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn item(item: &str, title: &str) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(ItemType::Track),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// Mia, the default profile, and Dad, who can be chosen on the hall; Gran, whom no station offers; and Secret, a
/// private profile. One screen: the song, the story, two volume keys that rules are set off by, and the now-playing
/// widget.
fn document(rules: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "mia",
            "selectable-profiles": ["mia", "dad"]
        } },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "dad": { "name": "Dad", "home": "home" },
            "gran": { "name": "Gran", "home": "home" },
            "secret": { "name": "Secret", "home": "home", "visibility": "private" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "song": { "order": 1, "item": SONG },
                    "story": { "order": 2, "item": STORY },
                    "up": { "order": 3, "action": "volume.step", "with": { "by": 10 } },
                    "down": { "order": 4, "action": "volume.step", "with": { "by": -10 } },
                    "now": { "order": 5, "widget": "now-playing" }
                }
            }
        },
        "rules": rules
    })
}

fn config(rules: Json) -> Config {
    validated(document(rules))
}

fn validated(document: Json) -> Config {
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

fn output() -> ConfigKey {
    key("speaker/one")
}

/// The node at noon with a trusted time, the speaker and the deck attached.
fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup::new(
            config.stations[0].key.clone(),
            config.stations[0].profiles.clone(),
            output(),
        )],
        profiles: config.profiles.clone(),
        household_profile: config.household_profile.clone(),
        screens: config.screens.clone(),
        items: vec![item(SONG, "Song"), item(STORY, "Story")],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        rules: config.rules.clone(),
        scenes: config.scenes.clone(),
        ..Default::default()
    });
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 5).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    clock(&mut core, NOON);
    core
}

/// A trusted reading of the clock at `unix_ms`, with running time that moved as much since noon.
fn clock(core: &mut Core, unix_ms: u64) -> Vec<Output> {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms.saturating_sub(NOON) + 1_000,
            unix_ms,
            synchronised: true,
            offset_s: 3600,
        },
    })
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

fn user(profile: Option<&str>) -> User {
    User {
        name: Some("anna".into()),
        profile: profile.map(key),
    }
}

/// A user of the remote acting as `profile` asks for `item` on the hall's speaker.
fn remote(core: &mut Core, profile: Option<&str>, item: &str) -> Vec<Output> {
    core.step(Input::PlayRequested {
        output: output(),
        item: id(item),
        user: user(profile),
    })
}

fn played(outputs: &[Output]) -> Option<PlayId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, .. }) => Some(*play),
        _ => None,
    })
}

fn transport(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// What `outputs` asked to play is heard: the speaker reports it playing. The request, and the outputs with what that
/// report led to.
fn heard(core: &mut Core, outputs: Vec<Output>) -> (PlayId, Vec<Output>) {
    let play =
        played(&outputs).unwrap_or_else(|| panic!("something was asked to play: {outputs:?}"));
    let reported = transport(core, play, Transport::Playing);
    (play, [outputs, reported].concat())
}

/// A user stops what `play` plays, and the speaker says it has stopped.
fn stop(core: &mut Core, play: PlayId) {
    let outputs = core.step(Input::StopRequested {
        output: output(),
        user: user(None),
    });
    assert!(
        outputs.contains(&Output::Effect(Effect::Stop { output: output() })),
        "{outputs:?}"
    );
    transport(core, play, Transport::Stopped);
    assert_eq!(core.session(&output()), None);
}

/// The rule that a step's refusal names, if it refused a play for a rule's sake.
fn refused_by(outputs: &[Output]) -> Option<String> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused {
            reason: Refusal::Restricted { rule, .. },
            ..
        }) => Some(rule.to_string()),
        _ => None,
    })
}

/// The owner and the origin of what the hall's speaker plays.
fn whose(core: &Core) -> Option<(ConfigKey, SessionOrigin)> {
    (core.session(&output())).map(|SessionInfo { owner, origin, .. }| (owner, origin))
}

/// A count of `profile` of the counter `songs`.
fn songs(core: &Core, profile: &str) -> u32 {
    let counts = core.counts(&key(profile));
    (counts.iter())
        .find(|count| count.counter.as_str() == "songs")
        .map_or(0, |count| count.count)
}

/// One song a day, for whoever's count it is: a rule of the household, which binds every profile and every user.
fn one_song() -> Json {
    json!({
        "scope": "household",
        "counter": { "name": "songs", "window": "day", "counts": { "items": [SONG] } },
        "if": { "counter": "songs", "at-least": 1 },
        "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
    })
}

/// A rule that plays `item` when the key "up" is pressed, with `with` added to its `play`.
fn on_up(scope: Json, item: &str, with: Json) -> Json {
    let mut play = json!({ "item": item });
    if let (Json::Object(play), Json::Object(with)) = (&mut play, with) {
        play.extend(with);
    }
    json!({
        "scope": scope,
        "when": { "press": "home/up" },
        "then": [ { "do": "play", "with": play } ]
    })
}

#[test]
fn a_user_s_play_belongs_to_the_acting_profile_or_else_the_household_s() {
    let mut core = start(&config(json!({})));
    let asked = remote(&mut core, Some("dad"), SONG);
    heard(&mut core, asked);
    assert_eq!(
        whose(&core),
        Some((
            key("dad"),
            SessionOrigin::User {
                user: Some("anna".into())
            }
        ))
    );
    assert_eq!(core.session(&output()).unwrap().surface, None);
    // Without an acting profile, or with one the household does not have, the household's profile owns it.
    for profile in [None, Some("nobody")] {
        let asked = remote(&mut core, profile, STORY);
        let (play, _) = heard(&mut core, asked);
        assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("household")));
        stop(&mut core, play);
    }
    // Someone who uses the API on the node's machine is no user by name.
    let outputs = core.step(Input::PlayRequested {
        output: output(),
        item: id(SONG),
        user: User::default(),
    });
    heard(&mut core, outputs);
    assert_eq!(
        whose(&core),
        Some((key("household"), SessionOrigin::User { user: None }))
    );
    // An output that no station plays on is refused as one that is not attached.
    let outputs = core.step(Input::PlayRequested {
        output: key("speaker/two"),
        item: id(SONG),
        user: user(Some("dad")),
    });
    assert_eq!(
        outputs,
        [Output::Event(Event::PlayRefused {
            surface: None,
            item: id(SONG),
            reason: Refusal::OutputUnavailable {
                output: key("speaker/two")
            },
        })]
    );
}

/// The rules of a profile and of a station bind what is done at the station's keys, and a user of the remote is not
/// there: only the output's and the household's bind the user, also those of the profile it acts as (ADR 0013).
#[test]
fn a_user_is_bound_only_by_the_rules_of_the_output_and_of_the_household() {
    let scopes = [
        (json!({ "profile": "mia" }), true, false),
        (json!({ "profile": "dad" }), false, false),
        (json!({ "station": "hall" }), true, false),
        (json!({ "output": "speaker/one" }), true, true),
        (json!("household"), true, true),
    ];
    for (scope, binds_mia, binds_the_user) in scopes {
        let config = config(json!({ "no-song": {
            "scope": scope.clone(),
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        } }));
        let mut core = start(&config);
        let expected = |binds: bool| binds.then(|| "no-song".to_string());
        // Mia, active on the hall, presses the song, which is heard if it plays; then a user acting as Dad asks for it.
        let pressed = press(&mut core, SONG_KEY);
        assert_eq!(refused_by(&pressed), expected(binds_mia), "{scope}");
        if !binds_mia {
            heard(&mut core, pressed);
        }
        let outputs = remote(&mut core, Some("dad"), SONG);
        assert_eq!(refused_by(&outputs), expected(binds_the_user), "{scope}");
        assert_eq!(played(&outputs).is_some(), !binds_the_user, "{scope}");
    }
}

/// A limit's condition compares the count of the profile that what the user plays belongs to, which is the count that
/// what it plays adds to (F-SES-1).
#[test]
fn a_user_s_limit_is_the_count_of_the_profile_it_plays_for() {
    let mut core = start(&config(json!({ "one-song": one_song() })));
    let asked = press(&mut core, SONG_KEY);
    let (play, _) = heard(&mut core, asked);
    assert_eq!((songs(&core, "mia"), songs(&core, "dad")), (1, 0));
    stop(&mut core, play);
    // Acting as Dad, whose count is 0, the user plays it, and the song counts for Dad.
    let asked = remote(&mut core, Some("dad"), SONG);
    let (play, _) = heard(&mut core, asked);
    assert_eq!((songs(&core, "mia"), songs(&core, "dad")), (1, 1));
    stop(&mut core, play);
    for profile in ["mia", "dad"] {
        assert_eq!(
            refused_by(&remote(&mut core, Some(profile), SONG)).as_deref(),
            Some("one-song"),
            "{profile}"
        );
    }
}

/// What a rule plays belongs to the profile its `play` names, the station's active profile for `active` and the
/// household's for `household`; without one to the profile the rule is written for; and else, as a press set it off,
/// to the station's active profile (ADR 0043).
#[test]
fn a_rule_s_play_belongs_to_the_profile_it_names_its_own_or_the_active_one_after_a_press() {
    let cases = [
        (json!("household"), json!({}), "mia"),
        (json!({ "station": "hall" }), json!({}), "mia"),
        (json!({ "output": "speaker/one" }), json!({}), "mia"),
        (json!({ "profile": "mia" }), json!({}), "mia"),
        (json!("household"), json!({ "profile": "gran" }), "gran"),
        (
            json!("household"),
            json!({ "profile": "household" }),
            "household",
        ),
        (json!("household"), json!({ "profile": "active" }), "mia"),
        (
            json!({ "profile": "mia" }),
            json!({ "profile": "dad" }),
            "dad",
        ),
    ];
    for (scope, with, owner) in cases {
        let mut core = start(&config(
            json!({ "song": on_up(scope.clone(), SONG, with.clone()) }),
        ));
        let asked = press(&mut core, UP_KEY);
        heard(&mut core, asked);
        assert_eq!(
            whose(&core),
            Some((key(owner), SessionOrigin::Rule { rule: key("song") })),
            "{scope} {with}"
        );
    }
}

/// A rule at a time of day, which no person sets off, plays for the household's profile where it names none, and for
/// the station's active profile where its `play` says `active` (ADR 0043).
#[test]
fn a_rule_of_the_clock_plays_for_the_household_s_profile_unless_it_says_active() {
    for (with, owner) in [
        (json!({}), "household"),
        (json!({ "profile": "active" }), "mia"),
    ] {
        let mut play = json!({ "item": SONG });
        if let (Json::Object(play), Json::Object(with)) = (&mut play, with.clone()) {
            play.extend(with);
        }
        let mut core = start(&config(json!({ "at-one": {
            "scope": "household",
            "when": { "time": "12:01" },
            "then": [ { "do": "play", "with": play } ]
        } })));
        let asked = clock(&mut core, NOON + MINUTE + 30_000);
        heard(&mut core, asked);
        assert_eq!(
            whose(&core),
            Some((
                key(owner),
                SessionOrigin::Rule {
                    rule: key("at-one")
                }
            )),
            "{with}"
        );
    }
}

/// A rule set off by what plays (`playback`) that names no profile plays for the station's active profile where a
/// person's press started what plays: directly, also on a key that a client of the API chose (`surface.press`), once
/// the node has described the item the press waited for, or through a rule the press set off; and for the household's
/// profile where nobody's press did: a rule at a time of day, a user of the remote, a scene the API runs (ADR 0043).
#[test]
fn a_rule_set_off_by_what_plays_plays_for_the_active_profile_where_a_press_started_it() {
    let config = |more: Json| {
        let mut rules = json!({ "after-song": {
            "scope": "household",
            "when": { "playback": "started", "items": [SONG] },
            "then": [ { "do": "play", "with": { "item": STORY } } ]
        } });
        if let (Json::Object(rules), Json::Object(more)) = (&mut rules, more) {
            rules.extend(more);
        }
        let mut document = document(rules);
        document["scenes"] =
            json!({ "song": { "steps": [ { "do": "play", "with": { "item": SONG } } ] } });
        validated(document)
    };
    let at_one = json!({ "at-one": {
        "scope": "household",
        "when": { "time": "12:01" },
        "then": [ { "do": "play", "with": { "item": SONG } } ]
    } });
    let up = json!({ "song": on_up(json!("household"), SONG, json!({})) });
    type Plays = fn(&mut Core) -> Vec<Output>;
    let routes: [(&str, Json, Plays, &str); 7] = [
        ("a key", json!({}), |core| press(core, SONG_KEY), "mia"),
        (
            "a key that a client of the API chose",
            json!({}),
            |core| {
                core.step(Input::KeyChosen {
                    surface: DECK,
                    key: SONG_KEY,
                    gesture: Gesture::Press,
                })
            },
            "mia",
        ),
        (
            "a key whose item the node describes first",
            json!({}),
            |core| {
                core.step(Input::ItemsDescribed {
                    items: Vec::new(),
                    gone: vec![id(SONG)],
                });
                let pressed = press(core, SONG_KEY);
                assert_eq!(played(&pressed), None, "{pressed:?}");
                core.step(Input::ItemsDescribed {
                    items: vec![item(SONG, "Song")],
                    gone: Vec::new(),
                });
                core.step(Input::ItemDescribed {
                    surface: DECK,
                    item: id(SONG),
                    refused: None,
                })
            },
            "mia",
        ),
        (
            "a rule a press set off",
            up,
            |core| press(core, UP_KEY),
            "mia",
        ),
        (
            "a rule at a time of day",
            at_one,
            |core| clock(core, NOON + MINUTE + 30_000),
            "household",
        ),
        (
            "a user of the remote",
            json!({}),
            |core| remote(core, Some("mia"), SONG),
            "household",
        ),
        (
            "a scene the API runs",
            json!({}),
            |core| {
                core.step(Input::RunScene {
                    station: key("hall"),
                    scene: key("song"),
                    user: None,
                })
            },
            "household",
        ),
    ];
    for (route, more, plays, owner) in routes {
        let mut core = start(&config(more));
        let asked = plays(&mut core);
        let song = played(&asked).unwrap_or_else(|| panic!("{route}: the song plays: {asked:?}"));
        let reported = transport(&mut core, song, Transport::Playing);
        let story = (played(&reported))
            .unwrap_or_else(|| panic!("{route}: the rule plays the story: {reported:?}"));
        transport(&mut core, story, Transport::Playing);
        assert_eq!(
            whose(&core),
            Some((
                key(owner),
                SessionOrigin::Rule {
                    rule: key("after-song")
                }
            )),
            "{route}"
        );
    }
}

/// A press on play and pause goes on with what is paused and changes neither whose it is nor what set it off (ADR 0014,
/// ADR 0043): a rule set off by its end plays for the station's active profile where a press started it, and for the
/// household's profile where a user of the remote did. So it is where the output holds it paused and is told to go on,
/// and where the output let go of it while it was paused and the press plays it again from where it was.
#[test]
fn a_press_that_resumes_what_is_paused_keeps_what_set_it_off() {
    const PAD: SurfaceId = SurfaceId(2);
    let mut document = document(json!({ "after-song": {
        "scope": "household",
        "when": { "playback": "ended", "items": [SONG] },
        "then": [ { "do": "play", "with": { "item": STORY } } ]
    } }));
    document["screens"]["home"]["placements"]["pause"] =
        json!({ "order": 6, "action": "playback.play-pause" });
    let config = validated(document);
    let at = |core: &mut Core, play: PlayId, elapsed_ms: u64| {
        core.step(Input::PositionChanged {
            output: output(),
            play,
            elapsed_ms,
            duration_ms: Some(600_000),
        })
    };
    // A pad of sixteen keys shows the whole screen: its sixth key is play and pause.
    let play_pause = |core: &mut Core| {
        core.step(Input::KeyPressed {
            surface: PAD,
            key: 5,
        })
    };
    type Plays = fn(&mut Core) -> Vec<Output>;
    let starts: [(&str, Plays, &str); 2] = [
        ("a key", |core| press(core, SONG_KEY), "mia"),
        (
            "a user of the remote",
            |core| remote(core, Some("mia"), SONG),
            "household",
        ),
    ];
    for (started, plays, owner) in starts {
        for let_go in [false, true] {
            let mut core = start(&config);
            core.step(Input::SurfaceAttached {
                surface: PAD,
                grid: Grid::new(4, 4).unwrap(),
                name: "pad".into(),
                station: key("hall"),
            });
            let asked = plays(&mut core);
            let (song, _) = heard(&mut core, asked);
            at(&mut core, song, 100_000);
            let paused = play_pause(&mut core);
            assert!(
                paused.contains(&Output::Effect(Effect::Pause { output: output() })),
                "{started}: {paused:?}"
            );
            transport(&mut core, song, Transport::Paused);
            let song = match let_go {
                true => {
                    transport(&mut core, song, Transport::Stopped);
                    let again = play_pause(&mut core);
                    heard(&mut core, again).0
                }
                false => {
                    let resumed = play_pause(&mut core);
                    assert!(
                        resumed.contains(&Output::Effect(Effect::Resume { output: output() })),
                        "{started}: {resumed:?}"
                    );
                    transport(&mut core, song, Transport::Playing);
                    song
                }
            };
            at(&mut core, song, 600_000);
            let ended = transport(&mut core, song, Transport::Stopped);
            heard(&mut core, ended);
            assert_eq!(
                whose(&core),
                Some((
                    key(owner),
                    SessionOrigin::Rule {
                        rule: key("after-song")
                    }
                )),
                "{started}, let go: {let_go}"
            );
        }
    }
}

/// A switch of profile that a person makes at the station, also one that waits for the PIN entered there to be checked,
/// sets off rules that play for the profile switched to; one made through the API sets them off for the household's
/// profile (ADR 0043).
#[test]
fn a_rule_set_off_by_a_switch_with_a_pin_plays_for_the_profile_switched_to() {
    const PAD: SurfaceId = SurfaceId(2);
    let mut document = document(json!({ "dad-song": {
        "scope": "household",
        "when": { "profile": "switched", "to": "dad" },
        "then": [ { "do": "play", "with": { "item": SONG } } ]
    } }));
    document["profiles"]["dad"]["switch"] = json!({ "pin": "required" });
    document["screens"]["home"]["placements"]["to-dad"] =
        json!({ "order": 6, "action": "profile.switch", "with": { "profile": "dad" } });
    let config = validated(document);
    let song_for = |core: &mut Core, asked: Vec<Output>| {
        heard(core, asked);
        whose(core).map(|(owner, _)| owner)
    };

    let mut core = start(&config);
    // A pad of sixteen keys shows the digits: "back", what is entered, then 1 to 9 and 0.
    core.step(Input::SurfaceAttached {
        surface: PAD,
        grid: Grid::new(4, 4).unwrap(),
        name: "pad".into(),
        station: key("hall"),
    });
    core.step(Input::KeyPressed {
        surface: PAD,
        key: 5,
    });
    let mut asked = Vec::new();
    for digit in [2, 4, 6, 8] {
        asked = core.step(Input::KeyPressed {
            surface: PAD,
            key: digit + 1,
        });
    }
    let check = (asked.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::CheckPin { check, .. }) => Some(*check),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the PIN is checked: {asked:?}"));
    let switched = core.step(Input::PinChecked {
        profile: key("dad"),
        outcome: PinOutcome::Right,
        check,
    });
    assert_eq!(song_for(&mut core, switched), Some(key("dad")));

    let mut core = start(&config);
    let switched = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    assert_eq!(song_for(&mut core, switched), Some(key("household")));
}

/// What a rule plays is checked against the rules of the profile active on the station, not of the profile it plays
/// for: Dad's rule does not keep a rule from playing the song for him on Mia's station, and Mia's keeps it from
/// playing her the story.
#[test]
fn a_rule_s_play_is_checked_for_the_active_profile_whoever_it_belongs_to() {
    let mut rules = json!({
        "dad-no-song": {
            "scope": { "profile": "dad" },
            "then": [ { "restrict": { "play": "deny", "items": [SONG] } } ]
        },
        "mia-no-story": {
            "scope": { "profile": "mia" },
            "then": [ { "restrict": { "play": "deny", "items": [STORY] } } ]
        },
        "song-for-dad": on_up(json!("household"), SONG, json!({ "profile": "dad" }))
    });
    rules["story-for-dad"] = on_up(json!("household"), STORY, json!({ "profile": "dad" }));
    rules["story-for-dad"]["when"] = json!({ "press": "home/down" });
    let mut core = start(&config(rules));
    let outputs = press(&mut core, UP_KEY);
    assert_eq!(refused_by(&outputs), None);
    heard(&mut core, outputs);
    assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("dad")));
    let outputs = press(&mut core, DOWN_KEY);
    assert_eq!(refused_by(&outputs).as_deref(), Some("mia-no-story"));
    assert_eq!(played(&outputs), None);
}

/// Whose count a rule's play adds to is its owner's (ADR 0014), and whose count decides whether it starts is the active
/// profile's: what a rule plays for Dad does not use up Mia's song of the day, and Dad's count does not stop it.
#[test]
fn a_rule_s_play_counts_for_its_owner_and_the_active_profile_s_count_decides() {
    let mut core = start(&config(json!({
        "one-song": one_song(),
        "song-for-dad": on_up(json!("household"), SONG, json!({ "profile": "dad" }))
    })));
    for dad in [1, 2] {
        let asked = press(&mut core, UP_KEY);
        let (play, _) = heard(&mut core, asked);
        assert_eq!((songs(&core, "mia"), songs(&core, "dad")), (0, dad));
        stop(&mut core, play);
    }
    // Mia's own song of the day, and then the rule is refused for her.
    let asked = press(&mut core, SONG_KEY);
    let (play, _) = heard(&mut core, asked);
    assert_eq!(songs(&core, "mia"), 1);
    stop(&mut core, play);
    assert_eq!(
        refused_by(&press(&mut core, UP_KEY)).as_deref(),
        Some("one-song")
    );
}

/// A rule that names no profile and that a press sets off plays for the station's active profile (ADR 0043): what it
/// plays counts for her, and her limit holds it as it holds her own press. One that says `household` counts for the
/// household's profile, which her limit does not count, though her count still decides whether it starts.
#[test]
fn a_rule_a_press_sets_off_counts_for_the_active_profile() {
    let mut core = start(&config(json!({
        "one-song": one_song(),
        "song": on_up(json!("household"), SONG, json!({})),
        "household-song": {
            "scope": "household",
            "when": { "press": "home/down" },
            "then": [ { "do": "play", "with": { "item": SONG, "profile": "household" } } ]
        }
    })));
    for household in [1, 2] {
        let asked = press(&mut core, DOWN_KEY);
        let (play, _) = heard(&mut core, asked);
        assert_eq!(
            (songs(&core, "mia"), songs(&core, "household")),
            (0, household)
        );
        stop(&mut core, play);
    }
    let asked = press(&mut core, UP_KEY);
    let (play, _) = heard(&mut core, asked);
    assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("mia")));
    assert_eq!(songs(&core, "mia"), 1);
    stop(&mut core, play);
    assert_eq!(
        refused_by(&press(&mut core, UP_KEY)).as_deref(),
        Some("one-song")
    );
}

/// A rule written for a private profile plays for it only while it is active on the station: one that switches the
/// station to another profile and then plays is refused, without naming the profile. A rule written for a public
/// profile plays for it after such a switch, as one whose `play` names it does.
#[test]
fn a_rule_plays_for_a_private_profile_only_while_it_is_active() {
    let then = json!([
        { "do": "profile.switch", "with": { "profile": "mia" } },
        { "do": "play", "with": { "item": STORY } }
    ]);
    let mut core = start(&config(json!({
        "secret-to-mia": { "scope": { "profile": "secret" }, "when": { "press": "home/down" }, "then": then },
        "dad-to-mia": { "scope": { "profile": "dad" }, "when": { "press": "home/up" }, "then": then }
    })));
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("secret"),
    });
    let outputs = press(&mut core, DOWN_KEY);
    let refusals: Vec<&Refusal> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Event(Event::PlayRefused { reason, .. }) => Some(reason),
            _ => None,
        })
        .collect();
    assert_eq!(refusals, [&Refusal::OwnerNotActive], "{outputs:?}");
    assert_eq!(played(&outputs), None);
    assert_eq!(
        core.active_profile(&key("hall"))
            .map(|active| active.key.clone()),
        Some(key("mia"))
    );

    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("dad"),
    });
    let asked = press(&mut core, UP_KEY);
    heard(&mut core, asked);
    assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("dad")));
}

/// The household's own profile may be private: a rule of the clock that names no profile still plays for it on a
/// station where another profile is active, as it never is active anywhere.
#[test]
fn a_rule_plays_for_a_private_household_profile_where_another_is_active() {
    let mut written = document(json!({ "song": {
        "scope": "household",
        "when": { "time": "12:01" },
        "then": [ { "do": "play", "with": { "item": SONG } } ]
    } }));
    written["household"] = json!({ "profile": "secret" });
    let mut core = start(&validated(written));
    let asked = clock(&mut core, NOON + MINUTE + 30_000);
    heard(&mut core, asked);
    assert_eq!(
        whose(&core),
        Some((key("secret"), SessionOrigin::Rule { rule: key("song") }))
    );
}

/// A limit with an overrun holds what plays as whoever started it is held: a user's play only by the output's and the
/// household's limits, a rule's play by the active profile's.
#[test]
fn a_limit_s_overrun_holds_what_plays_as_whoever_started_it() {
    let bedtime = |scope: Json| {
        config(json!({
            "bedtime": {
                "scope": scope,
                "if": { "time-between": ["12:30", "07:00"] },
                "then": [ { "restrict": { "play": "deny", "overrun": "5m" } } ]
            },
            "song": on_up(json!("household"), SONG, json!({ "profile": "household" }))
        }))
    };
    let overruns = |outputs: &[Output]| {
        outputs
            .iter()
            .any(|output| matches!(output, Output::Event(Event::OverrunStarted { .. })))
    };
    let half_past = NOON + 31 * MINUTE;
    for (scope, user_held) in [
        (json!({ "profile": "mia" }), false),
        (json!({ "output": "speaker/one" }), true),
    ] {
        let config = bedtime(scope.clone());
        let mut core = start(&config);
        let asked = remote(&mut core, Some("dad"), SONG);
        heard(&mut core, asked);
        assert_eq!(overruns(&clock(&mut core, half_past)), user_held, "{scope}");
        // The rule that says `household` plays the song for the household's profile, and Mia's bedtime holds it as
        // hers.
        let mut core = start(&config);
        let asked = press(&mut core, UP_KEY);
        heard(&mut core, asked);
        assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("household")));
        assert!(overruns(&clock(&mut core, half_past)), "{scope}");
    }
}

/// The entries of history that a step's writes add, by journal.
fn entries(outputs: &[Output]) -> Vec<(String, Entry)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch.clone()),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal.starts_with("history/") => {
                Some((journal, serde_json::from_slice(&entry).unwrap()))
            }
            _ => None,
        })
        .collect()
}

/// What a rule or a user plays goes into the history of the profile it belongs to (ADR 0017), with what started it; the
/// household's profile that the node makes keeps none (ADR 0014), also where the household keeps history.
#[test]
fn what_a_rule_or_a_user_plays_is_in_the_history_of_its_owner() {
    let mut written = document(json!({
        "song": on_up(json!("household"), SONG, json!({ "profile": "household" })),
        "song-for-gran": {
            "scope": "household",
            "when": { "press": "home/down" },
            "then": [ { "do": "play", "with": { "item": SONG, "profile": "gran" } } ]
        }
    }));
    written["household"] = json!({ "history": true });
    let mut core = start(&validated(written));
    let started = |entries: &[(String, Entry)]| -> Vec<(String, history::Origin)> {
        (entries.iter())
            .filter_map(|(journal, entry)| match &entry.what {
                What::Started { origin, .. } => Some((journal.clone(), origin.clone())),
                _ => None,
            })
            .collect()
    };
    let outputs = press(&mut core, UP_KEY);
    let (_, outputs) = heard(&mut core, outputs);
    assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("household")));
    assert_eq!(started(&entries(&outputs)), []);
    let outputs = press(&mut core, DOWN_KEY);
    let (_, outputs) = heard(&mut core, outputs);
    assert_eq!(
        started(&entries(&outputs)),
        [(
            "history/gran".to_string(),
            history::Origin::Rule(key("song-for-gran"))
        )]
    );
    let outputs = remote(&mut core, Some("dad"), STORY);
    let (_, outputs) = heard(&mut core, outputs);
    assert_eq!(
        started(&entries(&outputs)),
        [("history/dad".to_string(), history::Origin::Remote)]
    );
}

/// A private profile keeps no history unless it says `history: true` (F-STAT-6, threat model 4.8): what plays for it
/// adds no entry to its history, while where it was in the item is kept, so that it goes on from there.
#[test]
fn a_private_profile_keeps_its_progress_and_no_history_unless_it_asks() {
    for (history, recorded) in [(None, false), (Some(true), true)] {
        let mut written = document(json!({ "song": on_up(json!("household"), SONG, json!({})) }));
        written["household"] = json!({ "history": true });
        if let Some(history) = history {
            written["profiles"]["secret"]["history"] = json!(history);
        }
        let mut core = start(&validated(written));
        core.step(Input::SwitchProfile {
            station: key("hall"),
            profile: key("secret"),
        });
        let outputs = press(&mut core, UP_KEY);
        let (play, outputs) = heard(&mut core, outputs);
        assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("secret")));
        let mut written = entries(&outputs);
        written.extend(entries(&core.step(Input::PositionChanged {
            output: output(),
            play,
            elapsed_ms: 100_000,
            duration_ms: Some(600_000),
        })));
        stop(&mut core, play);
        let journals: Vec<&str> = (written.iter())
            .map(|(journal, _)| journal.as_str())
            .collect();
        assert_eq!(
            journals.contains(&"history/secret"),
            recorded,
            "{history:?} {journals:?}"
        );
        let progress = core.progress(&key("secret"), id(SONG));
        assert!(
            progress.is_some_and(|progress| progress.position_ms > 0),
            "{history:?} {progress:?}"
        );
    }
}

/// The now-playing widget as last sent to the deck in these outputs.
fn widget(outputs: &[Output]) -> Option<Tile> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[NOW_KEY].clone()),
        _ => None,
    })
}

fn badge(name: &str, mark: OwnerMark) -> Vec<Badge> {
    vec![Badge {
        kind: BadgeKind::Owner {
            name: name.into(),
            mark,
        },
        corner: Corner::TopRight,
    }]
}

/// The owner badge says whose what plays is wherever that is not the active profile (F-SES-6): none for the household's
/// profile, the name of a public owner, and "another profile" for a private one, as for a station's session.
#[test]
fn the_owner_badge_shows_whose_a_rule_s_or_a_user_s_play_is() {
    let mut core = start(&config(json!({
        "song": on_up(json!("household"), SONG, json!({})),
        "secret-story": {
            "scope": { "profile": "secret" },
            "when": { "press": "home/down" },
            "then": [ { "do": "play", "with": { "item": STORY } } ]
        }
    })));
    let outputs = press(&mut core, UP_KEY);
    let (_, outputs) = heard(&mut core, outputs);
    assert!(
        widget(&outputs).is_some_and(|shown| shown.badges.is_empty()),
        "{outputs:?}"
    );
    let outputs = remote(&mut core, Some("gran"), STORY);
    let (_, outputs) = heard(&mut core, outputs);
    assert_eq!(
        widget(&outputs).map(|shown| shown.badges),
        Some(badge("Gran", OwnerMark::Letter('G')))
    );
    // Secret's own rule plays where Secret is active; once Mia is back, the station shows it as another profile's.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("secret"),
    });
    let asked = press(&mut core, DOWN_KEY);
    heard(&mut core, asked);
    assert_eq!(whose(&core).map(|(owner, _)| owner), Some(key("secret")));
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    assert_eq!(
        widget(&outputs).map(|shown| shown.badges),
        Some(badge("another profile", OwnerMark::Emoji("👤".into())))
    );
}

/// A rule plays for a private profile while it is active on the station, also where the rule is not written for it: a
/// rule of the household that a press sets off, or that says `profile: active`, plays for it there (ADR 0043). One that
/// nobody's press set off and that names no profile plays for the household's profile.
#[test]
fn a_rule_not_written_for_a_private_profile_plays_for_it_where_it_is_active() {
    let at_one = |with: Json| {
        let mut play = json!({ "item": SONG });
        if let (Json::Object(play), Json::Object(with)) = (&mut play, with) {
            play.extend(with);
        }
        json!({ "at-one": {
            "scope": "household",
            "when": { "time": "12:01" },
            "then": [ { "do": "play", "with": play } ]
        } })
    };
    type Plays = fn(&mut Core) -> Vec<Output>;
    let routes: [(&str, Json, Plays, &str); 3] = [
        (
            "a rule a press set off",
            json!({ "song": on_up(json!("household"), SONG, json!({})) }),
            |core| press(core, UP_KEY),
            "secret",
        ),
        (
            "a rule at a time of day with `active`",
            at_one(json!({ "profile": "active" })),
            |core| clock(core, NOON + MINUTE + 30_000),
            "secret",
        ),
        (
            "a rule at a time of day",
            at_one(json!({})),
            |core| clock(core, NOON + MINUTE + 30_000),
            "household",
        ),
    ];
    for (route, rules, plays, owner) in routes {
        let mut core = start(&config(rules));
        core.step(Input::SwitchProfile {
            station: key("hall"),
            profile: key("secret"),
        });
        let asked = plays(&mut core);
        heard(&mut core, asked);
        assert_eq!(
            whose(&core).map(|(owner, _)| owner),
            Some(key(owner)),
            "{route}"
        );
    }
}

/// `profile` in a rule's `play` names a public profile of the household, or says `active` or `household`; a press
/// plays for the station's active profile and names none, also through a scene it runs.
#[test]
fn what_a_rule_plays_for_is_a_public_profile_and_a_press_names_none() {
    let at = |document: Json, path: &str| {
        let problems = problems(document);
        assert!(
            problems.iter().any(|(at, _)| at == path),
            "a problem at {path}: {problems:?}"
        );
    };
    for profile in ["nobody", "secret"] {
        at(
            document(
                json!({ "r": on_up(json!("household"), SONG, json!({ "profile": profile })) }),
            ),
            "rules.r.then.0.with.profile",
        );
    }
    // `active` and `household` are words, not keys: no profile of either name is needed.
    for profile in ["gran", "active", "household"] {
        assert_eq!(
            problems(document(
                json!({ "r": on_up(json!("household"), SONG, json!({ "profile": profile })) })
            )),
            [],
            "{profile}"
        );
    }
    // The household's own profile may be private, and is named by its key as `household` names it.
    for profile in ["secret", "household"] {
        let mut theirs = document(json!({
            "r": on_up(json!("household"), SONG, json!({ "profile": profile }))
        }));
        theirs["household"] = json!({ "profile": "secret" });
        assert_eq!(problems(theirs), [], "{profile}");
    }
    for profile in ["dad", "active", "household"] {
        let mut pressed = document(json!({}));
        pressed["screens"]["home"]["placements"]["song"] = json!({ "order": 1, "label": "Song", "gestures": {
            "press": { "action": "play", "with": { "item": SONG, "profile": profile } }
        } });
        assert_eq!(
            problems(pressed),
            [(
                "screens.home.placements.song.gestures.press.with.profile".to_owned(),
                format!(
                    "a press does not say `profile: {profile}`: it plays for the station's active profile, and \
                     `profile` in `play` is for rules"
                )
            )]
        );
    }
    let mut scene = document(json!({}));
    scene["scenes"] = json!({ "for-dad": { "steps": [
        { "do": "play", "with": { "item": SONG, "profile": "dad" } }
    ] } });
    scene["screens"]["home"]["placements"]["song"] = json!({ "order": 1, "label": "Song", "gestures": {
        "press": { "action": "scene.run", "with": { "scene": "for-dad" } }
    } });
    assert_eq!(
        problems(scene),
        [(
            "screens.home.placements.song.gestures.press.with.scene".to_owned(),
            "the scene says `profile: dad` in a `play`, which a press does not: a press plays for the station's \
             active profile, and `profile` in `play` is for rules"
                .to_owned()
        )]
    );
}
