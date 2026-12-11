//! Spoken answers (F-ACT-10, row D4 of the plan for 0.3): a key of `say.time` says the household's time, "about" while
//! the clock is not trusted and that the node does not know it before it read a clock; a key of `say.profile` says who
//! is listening; a key of `say.left` says how many are left today of a limit's count for the active profile, in the
//! household's words with a form for each plural category of the profile's language (D110, D159). Each is said on the
//! station's output, in the language of its active profile.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::message::{
    HOUSEHOLD_WORDS, LISTENING, Language, Message, TIME_ABOUT, TIME_NOW, TIME_UNKNOWN,
    Value as MessageValue,
};
use jukelet_core::rules::ModeEnd;
use jukelet_core::time::Reading;
use jukelet_core::{
    ANSWER_PRIORITY, Core, Effect, Event, Input, LEFT_KIND, LISTENING_KIND, Output, Setup,
    StationSetup, SurfaceId, TIME_KIND, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const WOLF: &str = "itm_0000000000000000000000001a";
const BEAR: &str = "itm_0000000000000000000000001b";

const WOLF_KEY: usize = 0;
const BEAR_KEY: usize = 1;
const TIME_KEY: usize = 2;
const WHO_KEY: usize = 3;
const LEFT_KEY: usize = 4;
const DAD_KEY: usize = 5;
const MIA_KEY: usize = 6;
/// `say.left` of a rule that binds Mia only.
const BEDTIME_KEY: usize = 7;
/// `say.left` with words in Polish only.
const POLISH_KEY: usize = 8;
/// A list of steps: the time, then what is left in Polish.
const STEPS_KEY: usize = 9;
/// `say.left` of a mode's rule, which compares the household's counter.
const SCHOOL_KEY: usize = 10;
/// `say.left` of a rule of another station.
const KITCHEN_KEY: usize = 11;

/// 2026-12-03 in Warsaw (UTC+1), 12:00.
const NOON: u64 = 1_796_295_600_000;
const MINUTE: u64 = 60_000;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn output() -> ConfigKey {
    key("speaker/one")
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

/// The words of the key of "how many are left?": Polish with a form for each category and for nothing left, English
/// with `one` and `other`.
fn words() -> Json {
    json!({
        "pl": {
            "zero": "Na dziś to już wszystko.",
            "one": "Została jeszcze jedna bajka.",
            "few": "Zostały jeszcze {left} bajki.",
            "many": "Zostało jeszcze {left} bajek."
        },
        "en": { "one": "One story is left.", "other": "{left} stories are left." }
    })
}

/// Mia speaks Polish and Dad English; five stories a day for everyone, counted as they are heard, and a bedtime limit
/// for Mia alone.
fn document() -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": {
                "output": "speaker/one",
                "default-profile": "mia",
                "selectable-profiles": ["mia", "dad"]
            },
            "kitchen": { "output": "speaker/two", "default-profile": "dad" }
        },
        "profiles": {
            "mia": { "name": "Mia", "home": "home", "language": "pl" },
            "dad": { "name": "Tata", "home": "home", "language": "en" }
        },
        "screens": {
            "home": {
                "name": "Home",
                "placements": {
                    "wolf": { "order": 1, "item": WOLF },
                    "bear": { "order": 2, "item": BEAR },
                    "time": { "order": 3, "action": "say.time" },
                    "who": { "order": 4, "action": "say.profile" },
                    "left": {
                        "order": 5,
                        "action": "say.left",
                        "with": { "rule": "stories", "say": words() }
                    },
                    "dad": { "order": 6, "action": "profile.switch", "with": { "profile": "dad" } },
                    "mia": { "order": 7, "action": "profile.switch", "with": { "profile": "mia" } },
                    "bedtime": {
                        "order": 8,
                        "label": "Bedtime",
                        "gestures": { "press": {
                            "action": "say.left",
                            "with": { "rule": "bedtime", "say": words() }
                        } }
                    },
                    "steps": {
                        "order": 10,
                        "label": "Steps",
                        "gestures": { "press": [
                            { "do": "say.time" },
                            { "do": "say.left", "with": { "rule": "stories", "say": { "pl": words()["pl"] } } }
                        ] }
                    },
                    "school": {
                        "order": 11,
                        "action": "say.left",
                        "with": { "rule": "school-stories", "say": words() }
                    },
                    "kitchen": {
                        "order": 12,
                        "action": "say.left",
                        "with": { "rule": "kitchen-stories", "say": words() }
                    },
                    "polish": {
                        "order": 9,
                        "action": "say.left",
                        "with": { "rule": "stories", "say": { "pl": words()["pl"] } }
                    }
                }
            }
        },
        "modes": { "school": { "name": "School", "rules": { "school-stories": {
            "scope": "household",
            "if": { "counter": "stories", "at-least": 2 },
            "then": [ { "restrict": { "play": "deny", "items": [WOLF, BEAR] } } ]
        } } } },
        "rules": {
            "stories": {
                "scope": "household",
                "counter": { "name": "stories", "window": "day", "counts": { "items": [WOLF, BEAR] } },
                "if": { "counter": "stories", "at-least": 5 },
                "then": [ { "restrict": { "play": "deny", "items": [WOLF, BEAR] } } ]
            },
            "kitchen-stories": {
                "scope": { "station": "kitchen" },
                "if": { "counter": "stories", "at-least": 4 },
                "then": [ { "restrict": { "play": "deny", "items": [WOLF] } } ]
            },
            "bedtime": {
                "scope": { "profile": "mia" },
                "counter": { "name": "bedtime", "window": "day", "counts": { "items": [BEAR] } },
                "if": { "all": [
                    { "time-between": ["19:00", "07:00"] },
                    { "counter": "bedtime", "at-least": 1 }
                ] },
                "then": [ { "restrict": { "play": "deny", "items": [BEAR] } } ]
            }
        }
    })
}

fn config(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn problems(document: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document) {
        Err(error) => vec![(String::new(), error.to_string())],
        Ok(document) => match validate(&document) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|Problem { path, message }| (path, message))
                .collect(),
        },
    }
}

/// A node that has not read a clock yet.
fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![item(WOLF, "Wolf"), item(BEAR, "Bear")],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: config.modes.clone(),
        rules: config.rules.clone(),
        output_accounts: Default::default(),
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
        grid: Grid::new(2, 8).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

/// A reading of the clock in Warsaw, with as much running time gone by since noon as the clock says.
fn clock(core: &mut Core, unix_ms: u64, synchronised: bool) {
    core.step(Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms.saturating_sub(NOON) + 1_000,
            unix_ms,
            synchronised,
            offset_s: 3600,
        },
    });
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// Presses the key of a story and lets the output make it audible, which counts it.
fn hear(core: &mut Core, key: usize) {
    let play = press(core, key)
        .iter()
        .find_map(|output| match output {
            Output::Effect(Effect::Play { play, .. }) => Some(*play),
            _ => None,
        })
        .expect("the story plays");
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state: Transport::Playing,
    });
}

/// What a step said, of which kind and in which language.
fn said(outputs: &[Output]) -> Vec<(Message, String, Language)> {
    (outputs.iter())
        .filter_map(|step| match step {
            Output::Effect(Effect::Speak {
                message,
                kind,
                language,
                priority,
                surface,
                output: speaker,
                ..
            }) => {
                assert_eq!((*priority, *surface), (ANSWER_PRIORITY, Some(DECK)));
                assert_eq!(speaker, &self::output());
                Some((message.clone(), kind.clone(), *language))
            }
            _ => None,
        })
        .collect()
}

fn text(text: &str) -> MessageValue {
    MessageValue::Text(text.into())
}

fn time(key: &str, hour: i64, minute: &str) -> Vec<(Message, String, Language)> {
    vec![(
        Message::new(key)
            .with("hour", MessageValue::Number(hour))
            .with("minute", text(minute)),
        "time".into(),
        Language::Pl,
    )]
}

fn left(words: &str, language: Language) -> Vec<(Message, String, Language)> {
    vec![(
        Message::new(HOUSEHOLD_WORDS).with("words", text(words)),
        LEFT_KIND.into(),
        language,
    )]
}

fn refused(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| {
        matches!(
            output,
            Output::Event(Event::SayRefused { surface: DECK, .. })
        )
    })
}

#[test]
fn what_time_is_it_says_the_household_time_to_the_minute() {
    let mut core = start(&config(document()));
    assert_eq!(TIME_KIND, "time");
    clock(&mut core, NOON + 7 * MINUTE, true);
    assert_eq!(said(&press(&mut core, TIME_KEY)), time(TIME_NOW, 12, "07"));
    // The household's day, in its time zone: a minute before midnight in Warsaw is 22:59 in UTC.
    clock(&mut core, NOON + 12 * 60 * MINUTE - MINUTE, true);
    assert_eq!(said(&press(&mut core, TIME_KEY)), time(TIME_NOW, 23, "59"));
}

#[test]
fn a_clock_not_trusted_says_about_and_none_says_the_time_is_not_known() {
    let mut core = start(&config(document()));
    let outputs = press(&mut core, TIME_KEY);
    assert_eq!(
        said(&outputs),
        [(Message::new(TIME_UNKNOWN), "time".into(), Language::Pl)]
    );
    assert!(!refused(&outputs), "not knowing is an answer");
    clock(&mut core, NOON + 30 * MINUTE, false);
    assert_eq!(
        said(&press(&mut core, TIME_KEY)),
        time(TIME_ABOUT, 12, "30")
    );
}

#[test]
fn who_is_listening_says_the_active_profile_in_its_language() {
    let mut core = start(&config(document()));
    assert_eq!(
        said(&press(&mut core, WHO_KEY)),
        [(
            Message::new(LISTENING).with("name", text("Mia")),
            LISTENING_KIND.into(),
            Language::Pl
        )]
    );
    press(&mut core, DAD_KEY);
    assert_eq!(
        said(&press(&mut core, WHO_KEY)),
        [(
            Message::new(LISTENING).with("name", text("Tata")),
            LISTENING_KIND.into(),
            Language::En
        )]
    );
}

/// Polish takes the form of the number's category: 5 "many", 2 to 4 "few", 1 "one", and the household's own words for
/// nothing left.
#[test]
fn how_many_are_left_counts_down_in_the_households_words() {
    let mut core = start(&config(document()));
    clock(&mut core, NOON, true);
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("Zostało jeszcze 5 bajek.", Language::Pl)
    );
    hear(&mut core, WOLF_KEY);
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("Zostały jeszcze 4 bajki.", Language::Pl)
    );
    for _ in 0..3 {
        hear(&mut core, BEAR_KEY);
    }
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("Została jeszcze jedna bajka.", Language::Pl)
    );
    hear(&mut core, WOLF_KEY);
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("Na dziś to już wszystko.", Language::Pl)
    );
}

/// The count is the active profile's, and English, which gives no `zero`, says `other` for nothing left.
#[test]
fn how_many_are_left_is_the_active_profiles_count_in_its_language() {
    let mut core = start(&config(document()));
    clock(&mut core, NOON, true);
    hear(&mut core, WOLF_KEY);
    press(&mut core, DAD_KEY);
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("5 stories are left.", Language::En)
    );
    for _ in 0..4 {
        hear(&mut core, WOLF_KEY);
    }
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("One story is left.", Language::En)
    );
    hear(&mut core, BEAR_KEY);
    assert_eq!(
        said(&press(&mut core, LEFT_KEY)),
        left("0 stories are left.", Language::En)
    );
}

/// A rule that does not bind the active profile, and words not given in its language, say nothing: the key is refused.
#[test]
fn how_many_are_left_is_refused_where_there_is_no_answer() {
    let mut core = start(&config(document()));
    clock(&mut core, NOON, true);
    // The bedtime rule counts down for Mia, also by day, when its time does not hold.
    assert_eq!(
        said(&press(&mut core, BEDTIME_KEY)),
        left("Została jeszcze jedna bajka.", Language::Pl)
    );
    press(&mut core, DAD_KEY);
    let outputs = press(&mut core, BEDTIME_KEY);
    assert!(said(&outputs).is_empty());
    assert!(refused(&outputs));
    let outputs = press(&mut core, POLISH_KEY);
    assert!(said(&outputs).is_empty());
    assert!(refused(&outputs));
    press(&mut core, MIA_KEY);
    assert_eq!(
        said(&press(&mut core, POLISH_KEY)),
        left("Zostało jeszcze 5 bajek.", Language::Pl)
    );
}

/// The document with the key of "how many are left?" written as `left`.
fn with_left(left: Json) -> Json {
    let mut document = document();
    document["screens"]["home"]["placements"]["left"] = left;
    document
}

const AT: &str = "screens.home.placements.left";

#[test]
fn the_words_of_how_many_are_left_give_every_form_of_their_language() {
    let say = |say: Json| {
        with_left(
            json!({ "order": 5, "action": "say.left", "with": { "rule": "stories", "say": say } }),
        )
    };
    assert_eq!(
        problems(say(json!({ "pl": { "one": "Jedna.", "few": "{left} bajki." } }))),
        [(
            format!("{AT}.with.say.pl"),
            "the words in 'pl' give the forms one, few, many of a number, or `other` for those they do not give; missing: many"
                .into()
        )]
    );
    // `other` stands in for the forms not given.
    assert_eq!(
        problems(say(
            json!({ "pl": { "one": "Jedna.", "other": "{left}." } })
        )),
        []
    );
    assert_eq!(
        problems(say(
            json!({ "en": { "one": "One.", "few": "A few.", "other": "{left}." } })
        )),
        [(
            format!("{AT}.with.say.en.few"),
            "a number in 'en' has no form `few`".into()
        )]
    );
    assert_eq!(
        problems(say(json!({ "en": { "other": "{count} left." } }))),
        [(
            format!("{AT}.with.say.en.other"),
            "the number is written `{left}`; no other braces are said".into()
        )]
    );
    assert_eq!(
        problems(say(json!({ "en": { "one": " ", "other": "{left}." } }))),
        [(
            format!("{AT}.with.say.en.one"),
            "the words said are not empty".into()
        )]
    );
}

#[test]
fn how_many_are_left_names_a_rule_that_counts_to_a_limit() {
    let shape = "`say.left` names a limit's rule and the words that say what is left of it, as `with: { rule: stories-a-day, say: { pl: { one: …, few: …, many: … } } }`";
    assert_eq!(
        problems(with_left(json!({ "order": 5, "action": "say.left" }))),
        [(format!("{AT}.with"), shape.into())]
    );
    assert_eq!(
        problems(with_left(
            json!({ "order": 5, "action": "say.left", "with": { "rule": "stories" } })
        )),
        [(format!("{AT}.with.say"), shape.into())]
    );
    assert_eq!(
        problems(with_left(json!({
            "order": 5, "action": "say.left", "with": { "rule": "stories", "say": words(), "percent": 20 }
        }))),
        [(
            format!("{AT}.with.percent"),
            "`say.left` takes `rule` and `say` in `with`, not `percent`".into()
        )]
    );
    assert_eq!(
        problems(with_left(json!({
            "order": 5, "action": "say.left", "with": { "rule": "nowhere", "say": words() }
        }))),
        [(
            format!("{AT}.with.rule"),
            "`say.left` names the rule 'nowhere', which there is not".into()
        )]
    );
    // A rule of the time of day alone compares no count, and one under `not` is a count still to reach.
    let mut document = with_left(json!({
        "order": 5, "action": "say.left", "with": { "rule": "evening", "say": words() }
    }));
    document["rules"]["evening"] = json!({
        "scope": "household",
        "if": { "time-between": ["19:00", "07:00"] },
        "then": [ { "restrict": { "play": "deny", "items": [WOLF] } } ]
    });
    document["rules"]["cartoons"] = json!({
        "scope": "household",
        "if": { "not": { "counter": "stories", "at-least": 3 } },
        "then": [ { "restrict": { "play": "deny", "items": [WOLF] } } ]
    });
    document["screens"]["home"]["placements"]["bedtime"]["gestures"]["press"]["with"]["rule"] =
        json!("cartoons");
    let none = |rule: &str| {
        format!(
            "`say.left` counts down a counter to the count a rule's condition compares it with (`at-least`, not under `not`); the rule '{rule}' compares none"
        )
    };
    assert_eq!(
        problems(document),
        [
            (
                "screens.home.placements.bedtime.gestures.press.with.rule".into(),
                none("cartoons")
            ),
            (format!("{AT}.with.rule"), none("evening"))
        ]
    );
    // A rule left out for a problem of its own has that problem only.
    let mut broken = self::document();
    broken["rules"]["stories"]["if"]["at-least"] = json!(-1);
    let found = problems(broken);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.starts_with("rules.stories"), "{found:?}");
}

#[test]
fn only_a_placement_says_how_many_are_left_and_other_actions_take_no_words() {
    let mut document = document();
    document["templates"] = json!({ "keys": { "slots": { "back": {
        "anchor": "row 1, last",
        "action": "nav.back",
        "gestures": { "long-press": { "action": "say.left", "with": { "rule": "stories", "say": words() } } }
    } } } });
    document["household"] = json!({ "layout-template": "keys" });
    assert_eq!(
        problems(document),
        [(
            "templates.keys.slots.back.gestures.long-press.action".into(),
            "a slot of a template does not say what is left of a limit; a placement does".into()
        )]
    );
    assert_eq!(
        problems(with_left(json!({
            "order": 5, "action": "say.time", "with": { "rule": "stories" }
        }))),
        [
            (
                format!("{AT}.with.rule"),
                "this action takes no `rule`".into()
            ),
            (
                format!("{AT}.with"),
                "only the actions `volume.step`, `volume.set`, `playback.play-pause`, `profile.switch` and `say.left` take `with`"
                    .into()
            )
        ]
    );
}

/// In a list of steps, an answer that cannot be given refuses the list as a whole: nothing of it is said.
#[test]
fn a_list_of_steps_says_the_answers_in_order_or_none_of_them() {
    let mut core = start(&config(document()));
    clock(&mut core, NOON, true);
    let mut both = time(TIME_NOW, 12, "00");
    both.extend(left("Zostało jeszcze 5 bajek.", Language::Pl));
    assert_eq!(said(&press(&mut core, STEPS_KEY)), both);
    press(&mut core, DAD_KEY);
    let outputs = press(&mut core, STEPS_KEY);
    assert!(said(&outputs).is_empty());
    assert!((outputs.iter()).any(|output| matches!(
        output,
        Output::Event(Event::StepsRefused {
            surface: DECK,
            step: 1
        })
    )));
}

/// A mode's rule compares the household's counter (D157): it counts down where the mode is active, and refuses where it
/// is not; a rule of another station refuses too.
#[test]
fn how_many_are_left_of_a_rule_counts_down_only_where_it_binds() {
    let mut core = start(&config(document()));
    clock(&mut core, NOON, true);
    hear(&mut core, WOLF_KEY);
    assert!(refused(&press(&mut core, SCHOOL_KEY)));
    core.step(Input::StartMode {
        station: key("hall"),
        mode: key("school"),
        end: ModeEnd::Never,
    });
    assert_eq!(
        said(&press(&mut core, SCHOOL_KEY)),
        left("Została jeszcze jedna bajka.", Language::Pl)
    );
    let outputs = press(&mut core, KITCHEN_KEY);
    assert!(said(&outputs).is_empty());
    assert!(refused(&outputs));
}

/// Before the node read a clock it does not know today's count, which items heard meanwhile join once it does.
#[test]
fn how_many_are_left_is_refused_before_a_clock_is_read() {
    let mut core = start(&config(document()));
    let outputs = press(&mut core, LEFT_KEY);
    assert!(said(&outputs).is_empty());
    assert!(refused(&outputs));
}
