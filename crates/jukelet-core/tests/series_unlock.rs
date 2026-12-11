//! Series in *unlock* mode (F-PRG-3, C-07, D155, D156; S-28): `restrict: { unlock: [<series>] }` keeps the entries of a
//! series after the first one the profile has not finished from that profile, whatever the path that would play them.
//! The screen of the series' entries shows those up to it, a key of a later entry elsewhere has a lock and is refused
//! with the rule's name, and "continue series" plays the first entry not finished.

use jukelet_core::config::{Config, validate};
use jukelet_core::progress::{COLLECTION as PROGRESS, Progress};
use jukelet_core::rules::{Feedback, FeedbackBadge};
use jukelet_core::series::{ListedEntry, ListedSeason};
use jukelet_core::storage::Record;
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::screen::ScreenId;
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Tile};
use jukelet_domain::tree::NodeAt;
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const MINUTE: u64 = 60_000;
/// The keys of the home screen: "continue series", the series' entries, and the ninth episode by itself.
const CONTINUE: usize = 0;
const ENTRIES: usize = 1;
const NINTH: usize = 2;
const BROWSE: usize = 3;
const QUIET_NINTH: usize = 4;
const NEXT: usize = 5;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The episode `number` of the series, at the local files source.
fn episode(number: u32) -> ItemId {
    ItemId::derive(
        &"local-files".parse::<Slug>().unwrap(),
        &format!("Sam/{number}.mp3"),
    )
}

fn entry(number: u32) -> Item {
    Item {
        id: episode(number),
        title: format!("Episode {number}"),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://files.example/sam-{number}.mp3"),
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

/// The household, where the rule `rules` restricts what Mia plays.
fn document(rules: Json) -> Json {
    document_with(rules, json!({}))
}

/// The household of [`document`] with `extra` merged into it.
fn document_with(rules: Json, extra: Json) -> Json {
    let mut document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": { "output": "speaker/one", "default-profile": "mia", "selectable-profiles": ["mia", "dad"] }
        },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": {
            "home": { "name": "Home", "placements": {
                "sam": { "order": 1, "series": "sam" },
                "episodes": { "order": 2, "series-entries": "sam" },
                "ninth": { "order": 3, "item": episode(9).to_string() },
                "browse": { "order": 4, "explore": "files", "label": "Files" },
                "quiet-ninth": { "order": 5, "item": episode(9).to_string(), "gestures": { "press": [
                    { "do": "volume.set", "with": { "percent": 20 } },
                    { "do": "tile.default" }
                ] } },
                "next": { "order": 6, "action": "playback.next" }
            } }
        },
        "series": {
            "sam": { "name": "Fireman Sam", "recipe": { "from": { "source": "files", "path": "Sam" } } }
        },
        "rules": rules
    });
    merge(&mut document, extra);
    document
}

fn merge(into: &mut Json, from: Json) {
    match (into, from) {
        (Json::Object(into), Json::Object(from)) => {
            for (key, value) in from {
                merge(into.entry(key).or_insert(Json::Null), value);
            }
        }
        (into, from) => *into = from,
    }
}

/// Mia plays the episodes of "Fireman Sam" in their order.
fn in_order() -> Json {
    json!({ "sam-in-order": { "scope": { "profile": "mia" }, "then": [{ "restrict": { "unlock": ["sam"] } }] } })
}

fn problems(rules: Json) -> Vec<String> {
    match validate(&serde_json::from_value(document(rules)).unwrap()) {
        Ok(_) => Vec::new(),
        Err(problems) => (problems.into_iter())
            .map(|problem| format!("{}: {}", problem.path, problem.message))
            .collect(),
    }
}

fn setup(config: &Config) -> Setup {
    Setup {
        rules: config.rules.clone(),
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: config.stations[0].output.clone(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: config.series.clone(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    }
}

fn progress(position_ms: u64, finished: bool, played: u64) -> Progress {
    Progress {
        position_ms,
        duration_ms: Some(10 * MINUTE),
        finished,
        played,
        generation: 0,
    }
}

/// A node with the rules `rules` and a series of ten episodes, of which Mia finished those of `finished` and left
/// those of `begun` part-way; and the deck, which shows the home screen.
fn start(rules: Json, finished: impl IntoIterator<Item = u32>, begun: &[u32]) -> Core {
    start_shown(rules, finished, begun).0
}

/// The node of [`start`], and the tiles of the home screen.
fn start_shown(
    rules: Json,
    finished: impl IntoIterator<Item = u32>,
    begun: &[u32],
) -> (Core, Vec<Tile>) {
    start_with(rules, json!({}), finished, begun)
}

/// The node of [`start_shown`] in the household with `extra` merged into it.
fn start_with(
    rules: Json,
    extra: Json,
    finished: impl IntoIterator<Item = u32>,
    begun: &[u32],
) -> (Core, Vec<Tile>) {
    let document = document_with(rules, extra);
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut core = Core::new(setup(&config));
    let mut records: Vec<Record> = (finished.into_iter())
        .map(|number| Record {
            key: format!("mia/{}", episode(number)),
            value: serde_json::to_vec(&progress(10 * MINUTE, true, u64::from(number))).unwrap(),
        })
        .collect();
    records.extend(begun.iter().map(|number| Record {
        key: format!("mia/{}", episode(*number)),
        value: serde_json::to_vec(&progress(MINUTE, false, 100 + u64::from(*number))).unwrap(),
    }));
    core.step(Input::Restored {
        collection: PROGRESS.into(),
        records,
    });
    core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: ItemId::derive(&"local-files".parse::<Slug>().unwrap(), "Sam"),
            title: "Fireman Sam".into(),
            entries: (1..=10)
                .map(|number| ListedEntry {
                    item: entry(number),
                    number: Some((None, number)),
                    released: None,
                })
                .collect(),
        }],
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let attached = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    let home = tiles(&attached).expect("the home screen is shown");
    (core, home)
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

/// What a step asked the speaker to play.
fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

/// The tiles the step last showed.
fn tiles(outputs: &[Output]) -> Option<Vec<Tile>> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
        _ => None,
    })
}

fn labels(tiles: &[Tile]) -> Vec<&str> {
    (tiles.iter())
        .map(|tile| tile.label.as_str())
        .filter(|label| !label.is_empty())
        .collect()
}

fn episodes(numbers: impl IntoIterator<Item = u32>) -> Vec<String> {
    (numbers.into_iter())
        .map(|number| format!("Episode {number}"))
        .collect()
}

fn lock() -> Vec<Badge> {
    vec![Badge {
        kind: BadgeKind::Lock,
        corner: Corner::TopRight,
    }]
}

/// The entry plays to its end, which the output stops by itself.
fn ends(core: &mut Core, play: PlayId) -> Vec<Output> {
    let report = |core: &mut Core, state| {
        core.step(Input::TransportChanged {
            output: key("speaker"),
            play,
            state,
        })
    };
    report(core, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 10 * MINUTE - 1_000,
        duration_ms: Some(10 * MINUTE),
    });
    report(core, Transport::Stopped)
}

fn refused_by(outputs: &[Output]) -> Option<(ItemId, ConfigKey, Feedback)> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused {
            item,
            reason: Refusal::Restricted { rule, feedback },
            ..
        }) => Some((*item, rule.clone(), feedback.clone())),
        _ => None,
    })
}

#[test]
fn the_screen_of_the_series_shows_the_entries_up_to_the_first_unfinished_and_opens_the_next_when_it_ends()
 {
    // S-28: episode 5 is the first unfinished one.
    let mut core = start(in_order(), 1..=4, &[]);
    let opened = press(&mut core, ENTRIES);
    assert!(opened.iter().any(|output| matches!(
        output,
        Output::Event(Event::ScreenShown { screen, .. }) if *screen == ScreenId::Series(key("sam"))
    )));
    let shown = tiles(&opened).expect("the screen of the series is shown");
    assert_eq!(labels(&shown), episodes(1..=5));
    assert_eq!(shown[1].label, "Episode 1", "after the key back");

    // The fifth plays to its end: the sixth opens on the screen, and plays after it.
    let (play, item) = asked(&press(&mut core, 5)).expect("the fifth episode plays");
    assert_eq!(item, episode(5));
    let ended = ends(&mut core, play);
    assert_eq!(asked(&ended).map(|(_, item)| item), Some(episode(6)));
    let shown = tiles(&ended).expect("the screen is shown again");
    assert_eq!(labels(&shown), episodes(1..=6));
}

#[test]
fn without_the_rule_the_screen_of_the_series_shows_every_entry() {
    let (mut core, home) = start_shown(json!({}), 1..=4, &[]);
    assert_eq!(home[NINTH].badges, Vec::new());
    let shown = tiles(&press(&mut core, ENTRIES)).expect("the screen of the series is shown");
    assert_eq!(labels(&shown), episodes(1..=10));
}

#[test]
fn a_later_entry_elsewhere_has_a_lock_and_is_refused_with_the_rule_for_mia_only() {
    let (mut core, shown) = start_shown(in_order(), 1..=4, &[]);
    assert_eq!(shown[NINTH].label, "Episode 9");
    assert_eq!(shown[NINTH].badges, lock());
    let pressed = press(&mut core, NINTH);
    assert_eq!(asked(&pressed), None, "nothing plays");
    let (item, rule, feedback) = refused_by(&pressed).expect("the rule refuses it");
    assert_eq!((item, rule), (episode(9), key("sam-in-order")));
    assert_eq!(feedback.badge, FeedbackBadge::Lock);

    // The rule is Mia's: for Dad it denies nothing, and for Mia it names itself.
    let explained = |core: &Core, profile| {
        (core.explain_rules(&key("hall"), &key(profile), Some(episode(9))))
            .expect("the station and the profile are known")
            .denial
            .map(|denial| denial.rule)
    };
    assert_eq!(explained(&core, "mia"), Some(key("sam-in-order")));
    assert_eq!(explained(&core, "dad"), None);
    // The first unfinished one is not locked.
    let open = core.explain_rules(&key("hall"), &key("mia"), Some(episode(5)));
    assert_eq!(open.expect("known").denial, None);
}

#[test]
fn an_entry_reached_by_exploring_its_source_is_shown_locked_and_refused() {
    // S-28: episode 9 reached otherwise than through the series, here on the screen of the source's tree, which a
    // search of it shows as well.
    let mut core = start(in_order(), 1..=4, &[]);
    let asked_for = press(&mut core, BROWSE);
    assert!(
        asked_for
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::ListNode { .. })))
    );
    let listed = core.step(Input::NodeListed {
        surface: DECK,
        node: "files".parse::<NodeAt>().unwrap(),
        nodes: Vec::new(),
        entries: vec![entry(5), entry(9)],
        released: Default::default(),
    });
    let shown = tiles(&listed).expect("the screen of the tree is shown");
    let badges = |label: &str| {
        (shown.iter())
            .find(|tile| tile.label == label)
            .unwrap_or_else(|| panic!("{label} is shown"))
            .badges
            .clone()
    };
    assert_eq!(badges("Episode 5"), Vec::new());
    assert_eq!(badges("Episode 9"), lock());
    let at = (shown.iter())
        .position(|tile| tile.label == "Episode 9")
        .unwrap();
    let pressed = press(&mut core, at);
    assert_eq!(asked(&pressed), None, "nothing plays");
    assert_eq!(
        refused_by(&pressed).map(|(item, rule, _)| (item, rule)),
        Some((episode(9), key("sam-in-order")))
    );
}

#[test]
fn continue_series_plays_the_first_unfinished_even_in_mode_resume() {
    // The eighth was begun before the rule: under `unlock`, "continue series" plays the fifth, as `next` does.
    let mut core = start_with(
        in_order(),
        json!({ "behaviours": { "core.series.mode": "resume" } }),
        1..=4,
        &[8],
    )
    .0;
    let (_, item) = asked(&press(&mut core, CONTINUE)).expect("an episode plays");
    assert_eq!(item, episode(5));
}

#[test]
fn an_unlock_written_wrong_is_refused_with_where() {
    let rule = |restrict: Json, feedback: Option<Json>| {
        let mut rule = json!({ "scope": { "profile": "mia" }, "then": [{ "restrict": restrict }] });
        if let Some(feedback) = feedback {
            rule["then"][0]["feedback"] = feedback;
        }
        json!({ "r": rule })
    };
    assert_eq!(
        problems(rule(json!({ "unlock": ["bob"] }), None)),
        ["rules.r.then.0.restrict.unlock.0: there is no series 'bob'"]
    );
    assert_eq!(
        problems(rule(json!({ "unlock": [] }), None)),
        ["rules.r.then.0.restrict.unlock: unlock names at least one series"]
    );
    assert_eq!(
        problems(rule(
            json!({ "unlock": ["sam"], "items": [episode(1).to_string()] }),
            None
        )),
        [
            "rules.r.then.0.restrict: unlock takes the keys of series, and neither items, types, nodes nor except"
        ]
    );
    assert_eq!(
        problems(rule(
            json!({ "unlock": ["sam"], "except": ["files"] }),
            None
        )),
        [
            "rules.r.then.0.restrict: unlock takes the keys of series, and neither items, types, nodes nor except"
        ]
    );
    assert_eq!(
        problems(rule(json!({ "unlock": ["sam"], "play": "deny" }), None)),
        [
            "rules.r.then.0.restrict: a restriction sets exactly one key: play, volume.max, explore or unlock"
        ]
    );
    assert_eq!(
        problems(rule(
            json!({ "unlock": ["sam"] }),
            Some(json!({ "badge": "max" }))
        )),
        ["rules.r.then.0.feedback.badge: the badge of unlock is limit or lock"]
    );
}

#[test]
fn an_entry_the_profile_does_not_see_is_passed_over_on_the_screen_by_the_lock_and_by_the_queue() {
    // Episode 6 is hidden from Mia: it is not shown, holds nothing back, and the queue from episode 5 goes on to 7.
    let hidden = json!({ "items": { episode(6).to_string(): { "profiles": { "mia": { "core.hidden": true } } } } });
    let mut core = start_with(in_order(), hidden, 1..=4, &[]).0;
    let shown = tiles(&press(&mut core, ENTRIES)).expect("the screen of the series is shown");
    assert_eq!(labels(&shown), episodes(1..=5));
    let (play, item) = asked(&press(&mut core, 5)).expect("the fifth episode plays");
    assert_eq!(item, episode(5));
    let ended = ends(&mut core, play);
    assert_eq!(asked(&ended).map(|(_, item)| item), Some(episode(7)));
    let shown = tiles(&ended).expect("the screen is shown again");
    assert_eq!(labels(&shown), episodes([1, 2, 3, 4, 5, 7]));
}

#[test]
fn an_entry_another_rule_denies_does_not_hold_the_series_back() {
    // Mia may not play episode 5: under `unlock` it is passed over, and "continue series" plays the sixth.
    let mut rules = in_order();
    rules["no-five"] = json!({
        "scope": { "profile": "mia" },
        "then": [{ "restrict": { "play": "deny", "items": [episode(5).to_string()] } }]
    });
    let mut core = start(rules, 1..=4, &[]);
    let (_, item) = asked(&press(&mut core, CONTINUE)).expect("an episode plays");
    assert_eq!(item, episode(6));
    let explained = |item| {
        (core.explain_rules(&key("hall"), &key("mia"), Some(item)))
            .expect("known")
            .denial
            .map(|denial| denial.rule)
    };
    assert_eq!(explained(episode(5)), Some(key("no-five")));
    assert_eq!(explained(episode(6)), None);
    assert_eq!(explained(episode(7)), Some(key("sam-in-order")));
}

#[test]
fn an_entry_a_play_deny_keeps_is_refused_with_that_rule_whatever_the_keys() {
    let deny_nine = json!({
        "scope": { "profile": "mia" },
        "then": [{ "restrict": { "play": "deny", "items": [episode(9).to_string()] } }]
    });
    // `unlock` passes over what a `play: deny` refuses, so that rule is named, before or after it by key.
    for (deny, named) in [("a-no-nine", "a-no-nine"), ("z-no-nine", "z-no-nine")] {
        let mut rules = in_order();
        rules[deny] = deny_nine.clone();
        let core = start(rules, 1..=4, &[]);
        let denial = (core.explain_rules(&key("hall"), &key("mia"), Some(episode(9))))
            .expect("known")
            .denial
            .map(|denial| denial.rule);
        assert_eq!(denial, Some(key(named)));
    }
}

#[test]
fn the_key_of_the_entries_is_refused_while_the_series_is_not_listed() {
    let document = document(in_order());
    let config =
        validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
    let mut core = Core::new(setup(&config));
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(3, 4).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    let pressed = press(&mut core, ENTRIES);
    assert!(pressed.iter().any(|output| matches!(
        output,
        Output::Event(Event::SeriesRefused { series, .. }) if *series == key("sam")
    )));
}

#[test]
fn a_list_of_steps_and_the_next_key_are_refused_at_a_locked_entry() {
    let mut core = start(in_order(), 1..=4, &[]);
    // The steps would set the volume and play episode 9: they are refused as a whole.
    let pressed = press(&mut core, QUIET_NINTH);
    assert_eq!(asked(&pressed), None);
    assert!(
        !pressed
            .iter()
            .any(|output| matches!(output, Output::Effect(Effect::SetVolume { .. })))
    );
    assert!(
        pressed
            .iter()
            .any(|output| matches!(output, Output::Event(Event::StepsRefused { .. })))
    );
    assert_eq!(
        refused_by(&pressed).map(|(_, rule, _)| rule),
        Some(key("sam-in-order"))
    );
    // While episode 5 plays, the next one is locked: `playback.next` is refused with the rule.
    let (play, item) = asked(&press(&mut core, CONTINUE)).expect("the fifth plays");
    assert_eq!(item, episode(5));
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state: Transport::Playing,
    });
    let skipped = press(&mut core, NEXT);
    assert_eq!(asked(&skipped), None);
    assert_eq!(
        refused_by(&skipped).map(|(item, rule, _)| (item, rule)),
        Some((episode(6), key("sam-in-order")))
    );
}

#[test]
fn the_queue_from_the_screen_passes_over_a_denied_entry_and_goes_in_order_under_shuffle() {
    // Episode 6 is denied to Mia, and her `core.next` is `shuffle`: from episode 5 the queue goes on to 7.
    let mut rules = in_order();
    rules["no-six"] = json!({
        "scope": { "profile": "mia" },
        "then": [{ "restrict": { "play": "deny", "items": [episode(6).to_string()] } }]
    });
    let shuffled = json!({ "profiles": { "mia": { "behaviours": { "core.next": "shuffle" } } } });
    let (mut core, home) = start_with(rules, shuffled, 1..=4, &[]);
    // The key of the series counts what Mia can play: episode 6 is passed over, as one she does not see.
    assert_eq!(
        home[CONTINUE].badges,
        [Badge {
            kind: BadgeKind::Count { done: 4, total: 9 },
            corner: Corner::TopRight,
        }]
    );
    let shown = tiles(&press(&mut core, ENTRIES)).expect("the screen of the series is shown");
    assert_eq!(labels(&shown), episodes(1..=5));
    let (play, item) = asked(&press(&mut core, 5)).expect("the fifth episode plays");
    assert_eq!(item, episode(5));
    let ended = ends(&mut core, play);
    assert_eq!(asked(&ended).map(|(_, item)| item), Some(episode(7)));
}

#[test]
fn under_next_series_the_screen_goes_on_through_its_own_series_past_a_denied_entry_which_it_does_not_show()
 {
    // Episodes 2 and 6 are denied to Mia, whose `core.next` is `series`: the screen leaves 2 out, and from 5 the queue
    // goes on to 7.
    let mut rules = in_order();
    rules["no-two-six"] = json!({
        "scope": { "profile": "mia" },
        "then": [{ "restrict": { "play": "deny", "items": [episode(2).to_string(), episode(6).to_string()] } }]
    });
    let in_series = json!({ "profiles": { "mia": { "behaviours": { "core.next": "series" } } } });
    let mut core = start_with(rules, in_series, 1..=4, &[]).0;
    let shown = tiles(&press(&mut core, ENTRIES)).expect("the screen of the series is shown");
    assert_eq!(labels(&shown), episodes([1, 3, 4, 5]));
    let (play, item) = asked(&press(&mut core, 4)).expect("the fifth episode plays");
    assert_eq!(item, episode(5));
    let ended = ends(&mut core, play);
    assert_eq!(asked(&ended).map(|(_, item)| item), Some(episode(7)));
}

#[test]
fn the_key_of_the_entries_is_refused_when_the_screen_would_show_none() {
    let hidden: serde_json::Map<String, Json> = (1..=10)
        .map(|number| {
            (
                episode(number).to_string(),
                json!({ "profiles": { "mia": { "core.hidden": true } } }),
            )
        })
        .collect();
    let mut core = start_with(json!({}), json!({ "items": hidden }), [], &[]).0;
    let pressed = press(&mut core, ENTRIES);
    assert!(pressed.iter().any(|output| matches!(
        output,
        Output::Event(Event::SeriesRefused { series, .. }) if *series == key("sam")
    )));
}

/// An entry of the series' screen goes on where the profile left it where `core.resume` says so for the type `series`,
/// and the entry the queue goes on to after it does too; by default both start from their start (D234; found by the
/// review of the change).
#[test]
fn the_entries_of_the_series_screen_and_those_after_them_start_where_core_resume_says() {
    let start_of = |outputs: &[Output]| {
        outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::Play {
                play,
                item,
                start_ms,
                ..
            }) => Some((*play, *item, *start_ms)),
            _ => None,
        })
    };
    let played = |extra: Json| {
        let (mut core, _) = start_with(json!({}), extra, 1..=4, &[5, 6]);
        let shown = tiles(&press(&mut core, ENTRIES)).expect("the screen of the series is shown");
        let fifth = (shown.iter())
            .position(|tile| tile.label == "Episode 5")
            .expect("the fifth episode is shown");
        let (play, item, fifth) = start_of(&press(&mut core, fifth)).expect("the fifth plays");
        assert_eq!(item, episode(5));
        let (_, item, sixth) = start_of(&ends(&mut core, play)).expect("the sixth follows");
        assert_eq!(item, episode(6));
        (fifth, sixth)
    };
    assert_eq!(played(json!({})), (0, 0));
    assert_eq!(
        played(json!({ "behaviours": { "series": { "core.resume": true } } })),
        (MINUTE, MINUTE)
    );
}

/// "Continue series" goes on with the entry the speaker let go of while it was paused, from where it was paused, as
/// the entry's own key does, whatever `core.series.mode` says (found by the review of D234).
#[test]
fn continue_series_goes_on_with_what_the_speaker_let_go_of_while_paused() {
    let (mut core, _) = start_with(
        json!({}),
        json!({ "behaviours": { "core.series.mode": "next" } }),
        1..=4,
        &[],
    );
    let (play, item) = asked(&press(&mut core, CONTINUE)).expect("the fifth episode plays");
    assert_eq!(item, episode(5));
    let report = |core: &mut Core, state| {
        core.step(Input::TransportChanged {
            output: key("speaker"),
            play,
            state,
        })
    };
    report(&mut core, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 5 * MINUTE,
        duration_ms: Some(10 * MINUTE),
    });
    report(&mut core, Transport::Paused);
    report(&mut core, Transport::Stopped);
    let again = press(&mut core, CONTINUE);
    let start = again.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { item, start_ms, .. }) => Some((*item, *start_ms)),
        _ => None,
    });
    assert_eq!(start, Some((episode(5), 5 * MINUTE)));
}
