//! Gestures (F-ACT-7, row E1 of the plan for 0.2): a press, a long press and a double press, formed from the moments a
//! key goes down and comes up and from the time that passes, with the timings of D27 and the choices of D57 to D60.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::{
    Core, Effect, Event, Gesture, Input, KeyAct, Output, Setup, StationSetup, SurfaceId, Taken,
    Timings,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const STORY: &str = "itm_0000000000000000000000000a";
const SONG: &str = "itm_0000000000000000000000000b";
/// The keys of the deck of 1 × 4: the story binds both gestures, the song none, "music" opens a screen and binds a
/// double press, and "louder" is a slot of the template that binds a long press.
const STORY_KEY: usize = 0;
const SONG_KEY: usize = 1;
const MUSIC_KEY: usize = 2;
const SLOT_KEY: usize = 3;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn item(id: &str, title: &str) -> Item {
    Item {
        id: id.parse::<ItemId>().unwrap(),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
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

/// The household: a screen "home" with a story whose long press opens the switcher and whose double press switches to
/// Mia, a song with no gestures, a key to the screen "music" whose double press opens the switcher, and the household's
/// template with a slot of "home" whose long press opens the switcher. `household` and `behaviours` are added.
fn document(household: Json, behaviours: Json) -> Json {
    json!({
        "schema": 1,
        "household": household,
        "behaviours": behaviours,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": {
                "output": "speaker/one",
                "default-profile": "family",
                "selectable-profiles": ["family", "mia"]
            }
        },
        "profiles": {
            "family": { "name": "Family", "home": "home" },
            "mia": { "name": "Mia", "home": "home" }
        },
        "templates": {
            "deck": {
                "slots": {
                    "home": {
                        "anchor": "row 1, last",
                        "action": "nav.home",
                        "gestures": { "long-press": { "action": "profile.switcher" } }
                    }
                }
            }
        },
        "screens": {
            "home": {
                "name": "Home",
                "template": "deck",
                "placements": {
                    "story": {
                        "order": 1,
                        "item": STORY,
                        "gestures": {
                            "long-press": { "action": "profile.switcher" },
                            "double-press": { "action": "profile.switch", "with": { "profile": "mia" } }
                        }
                    },
                    "song": { "order": 2, "item": SONG },
                    "music": {
                        "order": 3,
                        "screen": "music",
                        "gestures": { "double-press": { "action": "profile.switcher" } }
                    }
                }
            },
            "music": { "name": "Music", "placements": { "song": { "order": 1, "item": SONG } } }
        }
    })
}

fn config(household: Json, behaviours: Json) -> Config {
    validate(&serde_json::from_value(document(household, behaviours)).unwrap())
        .expect("the document is valid")
}

fn problems(household: Json, placements: Json, slot: Json) -> Vec<(String, String)> {
    let mut document = document(household, json!({}));
    document["screens"]["home"]["placements"]["story"]["gestures"] = placements;
    document["templates"]["deck"]["slots"]["home"]["gestures"] = slot;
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
        items: vec![item(STORY, "Bookworm"), item(SONG, "Lullaby")],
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

fn start(config: &Config) -> Core {
    let mut core = Core::new(setup(config));
    core.step(Input::OutputAttached {
        output: config.stations[0].output.clone(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    core
}

fn down(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyDown { surface: DECK, key })
}

fn up(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyUp { surface: DECK, key })
}

fn wait(core: &mut Core, millis: u32) -> Vec<Output> {
    core.step(Input::TimePassed { millis })
}

fn plays(outputs: &[Output]) -> Option<ItemId> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { item, .. }) => Some(*item),
        _ => None,
    })
}

fn opens_switcher(outputs: &[Output]) -> bool {
    outputs.iter().any(|output| {
        matches!(
            output,
            Output::Event(Event::ScreenShown {
                screen: ScreenId::Profiles,
                ..
            })
        )
    })
}

fn switches_to(outputs: &[Output]) -> Option<ConfigKey> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::ProfileSwitched { profile, .. }) => Some(profile.clone()),
        _ => None,
    })
}

fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn story() -> ItemId {
    STORY.parse().unwrap()
}

fn song() -> ItemId {
    SONG.parse().unwrap()
}

#[test]
fn a_key_without_gestures_acts_on_its_release() {
    let mut core = start(&config(json!({}), json!({})));
    assert_eq!(plays(&down(&mut core, SONG_KEY)), None);
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
}

#[test]
fn what_a_key_did_is_kept_for_the_log_until_the_next_step() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SONG_KEY);
    assert_eq!(core.acts(), []);
    let outputs = up(&mut core, SONG_KEY);
    // The request is the one the output's reports are about.
    let (output, play) = (outputs.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::Play { output, play, .. }) => Some((output.clone(), *play)),
            _ => None,
        })
        .expect("the song plays");
    assert_eq!(core.play_on(&output), Some(play));
    let act = |gesture, taken| KeyAct {
        surface: DECK,
        key: SONG_KEY,
        gesture,
        taken,
        label: Some("Lullaby".into()),
        item: Some(song()),
        pin: false,
    };
    assert_eq!(
        core.acts(),
        [act(Gesture::Press, Taken::As(Gesture::Press))]
    );
    wait(&mut core, 10);
    assert_eq!(core.acts(), [], "the next step starts with none");
    // A long press on a key that binds none is taken as a press.
    down(&mut core, SONG_KEY);
    wait(&mut core, 600);
    up(&mut core, SONG_KEY);
    assert_eq!(
        core.acts(),
        [act(Gesture::LongPress, Taken::As(Gesture::Press))]
    );
    // One that the household makes do nothing says so.
    let behaviours = json!({ "core.gesture.long-press": "none" });
    let mut core = start(&config(json!({}), behaviours));
    down(&mut core, SONG_KEY);
    wait(&mut core, 600);
    up(&mut core, SONG_KEY);
    assert_eq!(core.acts(), [act(Gesture::LongPress, Taken::Nothing)]);
}

/// A press made on something the surface no longer shows does nothing, and is kept for the log as such: a second
/// press that is lost must be seen in the log (NF-OBS-2).
#[test]
fn a_press_on_what_the_surface_no_longer_shows_is_kept_for_the_log_as_dropped() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SONG_KEY);
    down(&mut core, MUSIC_KEY);
    up(&mut core, MUSIC_KEY);
    // The window of a double press passes: "music" opens while the song's key is still down.
    wait(&mut core, 600);
    let outputs = up(&mut core, SONG_KEY);
    assert_eq!(plays(&outputs), None);
    assert_eq!(
        core.acts(),
        [KeyAct {
            surface: DECK,
            key: SONG_KEY,
            gesture: Gesture::Press,
            taken: Taken::Dropped,
            label: None,
            item: None,
            pin: false,
        }]
    );
}

#[test]
fn a_long_press_of_its_own_acts_while_the_key_is_held() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, STORY_KEY);
    assert!(
        core.waits(),
        "a key that is down waits for the time of a long press"
    );
    assert!(!opens_switcher(&wait(&mut core, 580)));
    let outputs = wait(&mut core, 20);
    assert!(opens_switcher(&outputs), "{outputs:?}");
    // Its release does nothing more: the story does not play.
    assert_eq!(plays(&up(&mut core, STORY_KEY)), None);
}

#[test]
fn a_long_press_on_a_slot_of_the_template_does_what_the_slot_binds() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SLOT_KEY);
    assert!(opens_switcher(&wait(&mut core, 600)));
    up(&mut core, SLOT_KEY);
}

#[test]
fn a_long_press_on_a_key_without_one_does_what_a_press_does_on_its_release() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SONG_KEY);
    assert_eq!(plays(&wait(&mut core, 2000)), None);
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
}

#[test]
fn core_gesture_long_press_none_makes_a_long_press_do_nothing_and_leaves_a_press_alone() {
    let behaviours = json!({ "core.gesture.long-press": "none" });
    let mut core = start(&config(json!({}), behaviours));
    down(&mut core, SONG_KEY);
    wait(&mut core, 600);
    assert_eq!(plays(&up(&mut core, SONG_KEY)), None);
    // A short press plays as before.
    down(&mut core, SONG_KEY);
    wait(&mut core, 100);
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
}

#[test]
fn core_gesture_long_press_is_looked_up_for_the_active_profile_where_the_key_is() {
    let mut document = document(json!({}), json!({}));
    document["profiles"]["mia"]["behaviours"] = json!({ "core.gesture.long-press": "none" });
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut core = start(&config);
    down(&mut core, SONG_KEY);
    wait(&mut core, 700);
    assert_eq!(
        plays(&up(&mut core, SONG_KEY)),
        Some(song()),
        "the family's long press plays"
    );
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    down(&mut core, SONG_KEY);
    wait(&mut core, 700);
    assert_eq!(plays(&up(&mut core, SONG_KEY)), None, "Mia's does nothing");
}

#[test]
fn a_key_with_a_double_press_is_drawn_pressed_and_a_second_press_does_its_double_press_at_once() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, STORY_KEY);
    let outputs = up(&mut core, STORY_KEY);
    assert_eq!(plays(&outputs), None, "the press waits for the window");
    let shown = tiles(&outputs).expect("the key is drawn again");
    assert_eq!(shown[STORY_KEY].live, Live::Pressed);
    assert_eq!(shown[SONG_KEY].live, Live::Idle);
    wait(&mut core, 250);
    let outputs = down(&mut core, STORY_KEY);
    assert_eq!(switches_to(&outputs), Some(key("mia")));
    assert_eq!(plays(&outputs), None);
    assert_eq!(plays(&up(&mut core, STORY_KEY)), None);
    assert!(!core.waits());
}

#[test]
fn a_window_that_passes_without_a_second_press_does_what_a_press_does() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, STORY_KEY);
    up(&mut core, STORY_KEY);
    assert!(core.waits());
    assert_eq!(plays(&wait(&mut core, 299)), None);
    let outputs = wait(&mut core, 1);
    assert_eq!(plays(&outputs), Some(story()));
    let shown = tiles(&outputs).expect("the key is drawn again");
    assert_eq!(shown[STORY_KEY].live, Live::Starting);
}

#[test]
fn a_press_on_another_key_ends_the_wait_as_a_press_first() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, STORY_KEY);
    up(&mut core, STORY_KEY);
    let outputs = down(&mut core, SONG_KEY);
    assert_eq!(plays(&outputs), Some(story()));
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
}

#[test]
fn a_key_that_opens_a_screen_does_its_double_press_or_opens_the_screen_when_the_window_passes() {
    let music = ScreenId::Library(key("music"));
    let opens_music = |outputs: &[Output]| {
        (outputs.iter()).any(|output| {
            matches!(output, Output::Event(Event::ScreenShown { screen, .. }) if *screen == music)
        })
    };
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, MUSIC_KEY);
    up(&mut core, MUSIC_KEY);
    let outputs = down(&mut core, MUSIC_KEY);
    assert!(opens_switcher(&outputs), "{outputs:?}");
    assert!(!opens_music(&outputs));
    up(&mut core, MUSIC_KEY);
    assert!(!core.waits());

    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, MUSIC_KEY);
    up(&mut core, MUSIC_KEY);
    let outputs = wait(&mut core, 300);
    assert!(opens_music(&outputs), "{outputs:?}");
    assert!(!opens_switcher(&outputs));
}

#[test]
fn the_household_sets_the_times_of_the_gestures() {
    let household =
        json!({ "gestures": { "long-press-after": "1s", "double-press-within": "150ms" } });
    let config = config(household, json!({}));
    assert_eq!(
        config.gestures,
        Timings {
            long_press_ms: 1000,
            double_press_ms: 150,
            ..Timings::default()
        }
    );
    let mut core = start(&config);
    down(&mut core, STORY_KEY);
    assert!(!opens_switcher(&wait(&mut core, 999)));
    assert!(opens_switcher(&wait(&mut core, 1)));
    up(&mut core, STORY_KEY);

    // A press whose window of 150 ms passes.
    let mut core = start(&config);
    down(&mut core, STORY_KEY);
    up(&mut core, STORY_KEY);
    assert_eq!(plays(&wait(&mut core, 149)), None);
    assert_eq!(plays(&wait(&mut core, 1)), Some(story()));
}

#[test]
fn a_key_pressed_while_another_waits_does_nothing_if_the_first_press_changed_the_screen() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, MUSIC_KEY);
    up(&mut core, MUSIC_KEY);
    // The story's key ends the wait: the music screen opens, where the same key is the song.
    down(&mut core, STORY_KEY);
    let outputs = up(&mut core, STORY_KEY);
    assert_eq!(plays(&outputs), None, "{outputs:?}");
    assert!(!core.waits());
    // A press after that is a press on the music screen.
    down(&mut core, STORY_KEY);
    assert_eq!(plays(&up(&mut core, STORY_KEY)), Some(song()));
}

#[test]
fn a_client_that_chooses_a_key_while_another_waits_gets_nothing_if_the_first_press_changed_the_screen()
 {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, MUSIC_KEY);
    up(&mut core, MUSIC_KEY);
    let outputs = core.step(Input::KeyChosen {
        surface: DECK,
        key: STORY_KEY,
        gesture: Gesture::Press,
    });
    assert_eq!(plays(&outputs), None, "{outputs:?}");
}

#[test]
fn a_key_held_while_the_screen_changes_does_nothing_on_its_release_or_its_long_press() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SONG_KEY);
    down(&mut core, STORY_KEY);
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    let outputs = wait(&mut core, 1000);
    assert!(
        !opens_switcher(&outputs),
        "the story's long press is gone with what it stood for"
    );
    assert!(!core.waits());
    assert_eq!(plays(&up(&mut core, SONG_KEY)), None);
    assert_eq!(plays(&up(&mut core, STORY_KEY)), None);
}

#[test]
fn a_key_that_waits_acts_first_when_a_key_that_was_down_before_it_comes_up() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, SONG_KEY);
    down(&mut core, STORY_KEY);
    up(&mut core, STORY_KEY);
    let outputs = up(&mut core, SONG_KEY);
    let played: Vec<ItemId> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Play { item, .. }) => Some(*item),
            _ => None,
        })
        .collect();
    assert_eq!(played, [story(), song()]);
}

#[test]
fn times_out_of_range_or_written_otherwise_are_refused() {
    let found = problems(
        json!({ "gestures": { "long-press-after": "250ms", "double-press-within": "0.3s" } }),
        json!(null),
        json!(null),
    );
    assert_eq!(
        found,
        [
            (
                "household.gestures.long-press-after".into(),
                "a time from 300 to 2000 ms, written as '600ms' or '1s'; found '250ms'".into()
            ),
            (
                "household.gestures.double-press-within".into(),
                "a time from 150 to 600 ms, written as '600ms' or '1s'; found '0.3s'".into()
            ),
        ]
    );
}

#[test]
fn a_gesture_takes_one_action_with_what_that_action_takes() {
    let found = problems(
        json!({}),
        json!({
            "long-press": { "action": "nav.back", "with": { "by": 5 } },
            "double-press": { "action": "profile.switch" }
        }),
        json!({ "double-press": { "action": "profile.switch", "with": { "profile": "mia" } } }),
    );
    assert_eq!(
        found,
        [
            (
                "templates.deck.slots.home.gestures.double-press.action".into(),
                "a slot of a template does not switch to a profile; a placement does".into()
            ),
            (
                "screens.home.placements.story.gestures.long-press.with".into(),
                "only the actions `volume.step`, `volume.set`, `playback.play-pause`, `profile.switch` and `say.left` take `with`"
                    .into()
            ),
            (
                "screens.home.placements.story.gestures.double-press.with".into(),
                "`profile.switch` names the profile it makes active, as `with: { profile: mia }`".into()
            ),
        ]
    );
}

#[test]
fn a_paging_slot_binds_no_gestures() {
    let mut document = document(json!({}), json!({}));
    document["templates"]["deck"]["slots"]["more"] = json!({
        "anchor": "bottom-right",
        "action": "nav.next-page",
        "gestures": { "long-press": { "action": "nav.home" } }
    });
    let found = match validate(&serde_json::from_value(document).unwrap()) {
        Ok(_) => Vec::new(),
        Err(problems) => (problems.into_iter())
            .map(|Problem { path, message }| (path, message))
            .collect(),
    };
    assert_eq!(
        found,
        [(
            "templates.deck.slots.more.gestures".into(),
            "a key to the next or the previous page turns the page and binds no gestures".into()
        )]
    );
}

#[test]
fn a_profile_a_double_press_switches_to_must_be_there() {
    let found = problems(
        json!({}),
        json!({ "double-press": { "action": "profile.switch", "with": { "profile": "leo" } } }),
        json!(null),
    );
    assert_eq!(
        found,
        [(
            "screens.home.placements.story.gestures.double-press.with.profile".into(),
            "there is no profile 'leo'".into()
        )]
    );
}

#[test]
fn a_client_says_which_gesture_it_means_and_no_key_waits() {
    let mut core = start(&config(json!({}), json!({})));
    let chosen = |core: &mut Core, key, gesture| {
        core.step(Input::KeyChosen {
            surface: DECK,
            key,
            gesture,
        })
    };
    // A press on a key with a double press acts at once, and the key is not drawn as waiting.
    let outputs = chosen(&mut core, STORY_KEY, Gesture::Press);
    assert_eq!(plays(&outputs), Some(story()));
    let shown = tiles(&outputs).expect("the key is drawn again");
    assert_eq!(shown[STORY_KEY].live, Live::Starting);
    // A double press on a key without one does what a press does, once.
    assert_eq!(
        plays(&chosen(&mut core, SONG_KEY, Gesture::DoublePress)),
        Some(song())
    );
    assert!(opens_switcher(&chosen(
        &mut core,
        STORY_KEY,
        Gesture::LongPress
    )));
}

#[test]
fn a_release_whose_press_was_not_seen_is_a_press() {
    let mut core = start(&config(json!({}), json!({})));
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
}

#[test]
fn a_wait_whose_key_moved_away_is_forgotten() {
    let mut core = start(&config(json!({}), json!({})));
    down(&mut core, STORY_KEY);
    up(&mut core, STORY_KEY);
    // The station switches to Mia meanwhile, and its surfaces go to her home: what the key that waited stood for is
    // not what was pressed any more.
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("mia"),
    });
    let outputs = wait(&mut core, 300);
    assert_eq!(plays(&outputs), None, "{outputs:?}");
}

#[test]
fn a_tile_says_whether_its_key_has_a_double_press_of_its_own() {
    let config = config(json!({}), json!({}));
    let mut core = Core::new(setup(&config));
    let outputs = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    let shown = tiles(&outputs).expect("the deck is shown its tiles");
    let double: Vec<bool> = shown.iter().map(|tile| tile.double_press).collect();
    assert_eq!(double, [true, false, true, false]);
}

#[test]
fn a_surface_does_not_dim_under_a_key_that_is_down_or_waits() {
    use jukelet_core::light::{Dim, Light};
    let config = config(json!({}), json!({}));
    let mut setup = setup(&config);
    setup.stations[0].light = Some(Light {
        awake: 60,
        dim: Some(Dim { after: 10, to: 5 }),
    });
    let mut core = Core::new(setup);
    core.step(Input::OutputAttached {
        output: config.stations[0].output.clone(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 4).unwrap(),
        name: "deck".into(),
        station: config.stations[0].key.clone(),
    });
    let dims = |outputs: &[Output]| {
        (outputs.iter()).any(|output| matches!(output, Output::Event(Event::SurfaceDimmed { .. })))
    };
    down(&mut core, SONG_KEY);
    for _ in 0..120 {
        assert!(!dims(&wait(&mut core, 100)));
    }
    assert_eq!(plays(&up(&mut core, SONG_KEY)), Some(song()));
    // The release counts as someone at the surface too: it dims 10 s after it, not before.
    assert!(!dims(&wait(&mut core, 9_900)));
    assert!(dims(&wait(&mut core, 100)));
}
