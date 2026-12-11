//! "Continue series" (ADR 0012; F-PRG-3, F-PRG-7; D65; S-01): a key of a series plays the entry that comes next for
//! the active profile, as the behaviour `core.series.mode` says, shows how many entries the profile finished, plays the
//! series' next entry when one comes to its end, and refuses a press once every entry is finished.

use jukelet_core::config::{Config, validate};
use jukelet_core::progress::{COLLECTION as PROGRESS, Progress};
use jukelet_core::series::{COLLECTION as SERIES, ListedEntry, ListedSeason};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Setup, StationSetup, SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Live, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const MINUTE: u64 = 60_000;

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

fn config(behaviours: Json) -> Config {
    config_with(json!({ "behaviours": behaviours }))
}

/// The household with `changes` merged into it.
fn config_with(changes: Json) -> Config {
    let mut document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": {
            "hall": { "output": "speaker/one", "default-profile": "mia", "selectable-profiles": ["mia", "leo"] }
        },
        "profiles": {
            "mia": { "name": "Mia", "home": "home" },
            "leo": { "name": "Leo", "home": "home" }
        },
        "screens": {
            "home": { "name": "Home", "placements": { "sam": { "order": 1, "series": "sam" } } }
        },
        "series": {
            "sam": { "name": "Fireman Sam", "recipe": { "from": { "source": "files", "path": "Sam" } } }
        }
    });
    merge(&mut document, changes);
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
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

/// A node whose series "Fireman Sam" has `episodes` entries, with the progress records of `kept`, on a deck whose
/// first key continues the series.
fn start(behaviours: Json, episodes: u32, kept: &[(&str, u32, Progress)]) -> Core {
    start_with(behaviours, (1..=episodes).map(entry).collect(), kept).0
}

/// A node whose series has `items` as its entries, in their order, with the progress records of `kept`; and what the
/// listing of the series asked to keep.
fn start_with(
    behaviours: Json,
    items: Vec<Item>,
    kept: &[(&str, u32, Progress)],
) -> (Core, Vec<Record>) {
    let mut core = Core::new(setup(&config(behaviours)));
    restore_progress(&mut core, kept);
    let entries = (items.into_iter().enumerate())
        .map(|(index, item)| ListedEntry {
            item,
            number: Some((None, index as u32 + 1)),
            released: None,
        })
        .collect();
    let listed = core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: ItemId::derive(&"local-files".parse::<Slug>().unwrap(), "Sam"),
            title: "Fireman Sam".into(),
            entries,
        }],
    });
    let series = (listed.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == SERIES => Some(Record {
                key: key.clone(),
                value: value.clone(),
            }),
            _ => None,
        })
        .collect();
    attach(&mut core);
    (core, series)
}

fn restore_progress(core: &mut Core, kept: &[(&str, u32, Progress)]) {
    let records = (kept.iter())
        .map(|(profile, number, progress)| Record {
            key: format!("{profile}/{}", episode(*number)),
            value: serde_json::to_vec(progress).unwrap(),
        })
        .collect();
    core.step(Input::Restored {
        collection: PROGRESS.into(),
        records,
    });
}

/// Attaches the speaker, which plays HTTP and not HTTPS, and the deck.
fn attach(core: &mut Core) {
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 2).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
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

fn finished(numbers: impl IntoIterator<Item = u32>) -> Vec<(&'static str, u32, Progress)> {
    (numbers.into_iter())
        .map(|number| {
            (
                "mia",
                number,
                progress(10 * MINUTE, true, u64::from(number)),
            )
        })
        .collect()
}

fn press(core: &mut Core) -> Vec<Output> {
    core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    })
}

/// What a step asked the speaker to play, and from where.
fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId, u64)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play {
            play,
            item,
            start_ms,
            ..
        }) => Some((*play, *item, *start_ms)),
        _ => None,
    })
}

/// The key of the series as the step last showed it.
fn tile(outputs: &[Output]) -> Option<Tile> {
    outputs.iter().rev().find_map(|output| match output {
        Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles[0].clone()),
        _ => None,
    })
}

fn count(done: u32, total: u32) -> Vec<Badge> {
    vec![Badge {
        kind: BadgeKind::Count { done, total },
        corner: Corner::TopRight,
    }]
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: key("speaker"),
        play,
        state,
    })
}

/// The entry plays to its end, which the output stops by itself.
fn ends(core: &mut Core, play: PlayId) -> Vec<Output> {
    report(core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 10 * MINUTE - 1_000,
        duration_ms: Some(10 * MINUTE),
    });
    report(core, play, Transport::Stopped)
}

#[test]
fn next_plays_the_first_unfinished_entry_from_its_start_and_the_badge_counts_the_finished() {
    // Eleven of seventy finished, and the twelfth begun: `next`, the default, starts it from its beginning.
    let mut kept = finished(1..=11);
    kept.push(("mia", 12, progress(250_000, false, 20)));
    let mut core = start(json!({}), 70, &kept);
    let outputs = press(&mut core);
    let (play, item, from) = asked(&outputs).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 0));
    let tile_now = tile(&report(&mut core, play, Transport::Playing)).expect("the key is shown");
    assert_eq!(tile_now.label, "Fireman Sam");
    assert_eq!(
        tile_now.live,
        Live::Playing,
        "the key shows that its series plays"
    );
    assert_eq!(tile_now.badges, count(11, 70));

    // Once it ends the badge says 12/70, and the series' next episode plays (`core.next` is `container`).
    let outputs = ends(&mut core, play);
    let (_, item, from) = asked(&outputs).expect("the next episode plays");
    assert_eq!((item, from), (episode(13), 0));
    assert_eq!(
        tile(&outputs).expect("the key changed").badges,
        count(12, 70)
    );
}

#[test]
fn resume_plays_the_entry_played_last_where_it_was_left() {
    let mut kept = finished(1..=11);
    // The fourteenth was begun before the twelfth, which was left at 4:10.
    kept.push(("mia", 14, progress(MINUTE, false, 18)));
    kept.push(("mia", 12, progress(250_000, false, 20)));
    let mut core = start(json!({ "core.series.mode": "resume" }), 70, &kept);
    let (play, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 250_000));
    // Left again, its record is the latest: its count is above every one the store kept.
    report(&mut core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 260_000,
        duration_ms: Some(10 * MINUTE),
    });
    core.step(Input::StopRequested {
        output: key("speaker"),
    });
    let stopped = report(&mut core, play, Transport::Stopped);
    let written: Vec<Progress> = (stopped.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Put { key, value, .. } if *key == format!("mia/{}", episode(12)) => {
                Some(serde_json::from_slice(value).unwrap())
            }
            _ => None,
        })
        .collect();
    assert_eq!(written, [progress(260_000, false, 21)]);

    // The one played last wins, wherever it is in the series.
    let mut kept = finished(1..=11);
    kept.push(("mia", 14, progress(MINUTE, false, 20)));
    kept.push(("mia", 12, progress(250_000, false, 18)));
    let mut core = start(json!({ "core.series.mode": "resume" }), 70, &kept);
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(14), MINUTE));

    // Without one begun, resume plays the first unfinished from its start.
    let mut core = start(
        json!({ "core.series.mode": "resume" }),
        70,
        &finished(1..=11),
    );
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 0));
}

#[test]
fn another_profile_has_its_own_place_in_the_series() {
    let mut core = start(json!({}), 70, &finished(1..=11));
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("leo"),
    });
    assert_eq!(
        tile(&outputs).expect("the deck goes home").badges,
        count(0, 70)
    );
    let (_, item, _) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!(item, episode(1));
}

#[test]
fn a_series_finished_to_its_end_refuses_the_press_and_shows_the_full_count() {
    let mut core = start(json!({}), 3, &finished(1..=3));
    let outputs = press(&mut core);
    assert_eq!(asked(&outputs), None);
    assert!(outputs.contains(&Output::Event(Event::SeriesRefused {
        surface: DECK,
        series: key("sam"),
    })));
    let shown = tile(&outputs).expect("the key is marked");
    assert_eq!(shown.live, Live::Refused);
    assert_eq!(shown.badges, count(3, 3));
}

#[test]
fn core_next_none_plays_one_entry_and_a_series_not_listed_yet_refuses() {
    let mut core = start(json!({ "series": { "core.next": "none" } }), 3, &[]);
    let (play, item, _) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!(item, episode(1));
    assert_eq!(asked(&ends(&mut core, play)), None);

    let mut core = start(json!({}), 0, &[]);
    assert!(
        press(&mut core).contains(&Output::Event(Event::SeriesRefused {
            surface: DECK,
            series: key("sam"),
        }))
    );
}

#[test]
fn core_next_series_follows_the_series_from_an_entry_pressed_in_a_list() {
    // The folder "Sam" placed on the screen as an item. The source lists episodes 3, 1 and 2, which its list shows
    // in that order; the series orders them by their numbers.
    let folder = ItemId::derive(&"local-files".parse::<Slug>().unwrap(), "Sam");
    let mut document = json!({});
    document["series"]["sam"]["recipe"]["order"] = json!("number");
    document["screens"]["home"]["placements"] =
        json!({ "folder": { "order": 1, "item": folder.to_string() } });
    document["behaviours"] = json!({ "folder": { "core.next": "series" } });
    let config = config_with(document);
    let mut setup = setup(&config);
    setup.items = vec![Item {
        id: folder,
        title: "Sam".into(),
        forms: Vec::new(),
        item_type: Some(ItemType::Folder),
        has_children: true,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }];
    let mut core = Core::new(setup);
    let entries = [3, 1, 2]
        .map(|number| ListedEntry {
            item: entry(number),
            number: Some((None, number)),
            released: None,
        })
        .to_vec();
    core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: folder,
            title: "Fireman Sam".into(),
            entries,
        }],
    });
    core.step(Input::OutputAttached {
        output: key("speaker"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(2, 3).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    press(&mut core);
    let listed = core.step(Input::EntriesListed {
        surface: DECK,
        item: folder,
        entries: [3, 1, 2].map(entry).to_vec(),
        released: Default::default(),
    });
    let labels = labels(&listed);
    let one = (labels.iter())
        .position(|label| label == "Episode 1")
        .unwrap_or_else(|| panic!("episode 1 is not listed: {labels:?}"));
    let pressed = core.step(Input::KeyPressed {
        surface: DECK,
        key: one,
    });
    let (play, item, _) = asked(&pressed).expect("the entry plays");
    assert_eq!(item, episode(1));
    // After it comes episode 2, the series' next; the list's next would be episode 2 as well, so it goes on to 3,
    // which the list has first.
    let (play, item, _) = asked(&ends(&mut core, play)).expect("the series goes on");
    assert_eq!(item, episode(2));
    let (_, item, _) = asked(&ends(&mut core, play)).expect("the series goes on");
    assert_eq!(
        item,
        episode(3),
        "the list would have ended after episode 2"
    );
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

/// The labels of the tiles the step last showed.
fn labels(outputs: &[Output]) -> Vec<String> {
    (outputs.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => {
                Some(tiles.iter().map(|tile| tile.label.clone()).collect())
            }
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn a_placement_of_a_series_names_one_the_configuration_has_and_nothing_else() {
    let problems = |placement: Json| {
        let mut document = json!({});
        document["screens"]["home"]["placements"]["sam"] = placement;
        let mut written = json!({
            "schema": 1,
            "sources": { "files": { "plugin": "local-files" } },
            "outputs": { "speaker": { "plugin": "simulated-output" } },
            "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
            "profiles": { "mia": { "name": "Mia", "home": "home" } },
            "screens": { "home": { "name": "Home", "placements": {} } },
            "series": { "sam": { "name": "Fireman Sam", "recipe": { "from": { "source": "files", "path": "Sam" } } } }
        });
        merge(&mut written, document);
        match validate(&serde_json::from_value(written).unwrap()) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|problem| (problem.path, problem.message))
                .collect(),
        }
    };
    assert_eq!(problems(json!({ "series": "sam" })), []);
    assert_eq!(
        problems(json!({ "series": "bing" })),
        [(
            "screens.home.placements.sam.series".to_owned(),
            "there is no series 'bing'".to_owned()
        )]
    );
    assert_eq!(
        problems(json!({ "series": "sam", "screen": "home" })),
        [(
            "screens.home.placements.sam".to_owned(),
            "a placement has an item, a collection, a screen, a series, the entries of a series, a node to explore, an \
             action or a widget, not several"
                .to_owned()
        )]
    );
    // A mode the program does not have is refused: `unlock` is the rule `restrict: { unlock }`, not a mode (D155).
    let mut written = json!({});
    written["behaviours"] = json!({ "core.series.mode": "unlock" });
    let document = serde_json::from_value::<jukelet_core::config::Document>({
        let mut base = json!({
            "schema": 1,
            "outputs": { "speaker": { "plugin": "simulated-output" } },
            "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
            "profiles": { "mia": { "name": "Mia", "home": "home" } },
            "screens": { "home": { "name": "Home", "placements": {} } }
        });
        merge(&mut base, written);
        base
    })
    .unwrap();
    assert!(validate(&document).is_err());
}

#[test]
fn a_press_on_the_key_while_its_entry_plays_goes_on_from_where_it_is() {
    let mut core = start(json!({}), 3, &[]);
    let (play, item, _) = asked(&press(&mut core)).expect("an episode plays");
    report(&mut core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 5 * MINUTE,
        duration_ms: Some(10 * MINUTE),
    });
    let again = press(&mut core);
    let (_, again, from) = asked(&again).expect("the episode is asked for again");
    assert_eq!((again, from), (item, 5 * MINUTE), "not from its start");
}

#[test]
fn after_a_restart_the_series_plays_from_the_list_kept_before_its_source_answers() {
    let (_, series) = start_with(json!({}), (1..=3).map(entry).collect(), &[]);
    let mut core = Core::new(setup(&config(json!({}))));
    restore_progress(&mut core, &finished([1]));
    core.step(Input::Restored {
        collection: SERIES.into(),
        records: series,
    });
    attach(&mut core);
    let (_, item, from) = asked(&press(&mut core)).expect("the kept episode plays");
    assert_eq!((item, from), (episode(2), 0));
}

/// The entries of a list that is kept are of the source the series' recipe names: after a restart, before the host
/// has listed anything, an entry waits for the sign-in of its source as any item of it does (F-SRC-9).
#[test]
fn after_a_restart_a_kept_entry_waits_for_the_sign_in_of_the_series_source() {
    let (_, series) = start_with(json!({}), (1..=3).map(entry).collect(), &[]);
    let with_accounts = json!({ "sources": { "files": { "accounts": { "home": {} } } } });
    let mut core = Core::new(setup(&config_with(with_accounts)));
    core.step(Input::Restored {
        collection: SERIES.into(),
        records: series,
    });
    attach(&mut core);
    // The host names no item of the source: it has listed none in this run.
    let signed_out = |unsigned: Vec<Slug>| Input::Authorisation {
        sources: vec![jukelet_core::SourceSignIns {
            source: key("files"),
            unsigned,
            refuses: false,
            refused: Vec::new(),
            items: Vec::new(),
        }],
    };
    core.step(signed_out(vec!["home".parse().unwrap()]));
    let pressed = press(&mut core);
    assert_eq!(asked(&pressed), None, "{pressed:?}");
    assert!(
        pressed.iter().any(|output| matches!(
            output,
            Output::Event(Event::PlayRefused {
                item,
                reason: jukelet_core::Refusal::AuthorisationNeeded { source, account },
                ..
            }) if *item == episode(1) && *source == key("files")
                && account.as_ref().is_some_and(|account| account.as_str() == "home")
        )),
        "{pressed:?}"
    );
    // Signed in again, the kept episode plays.
    core.step(signed_out(Vec::new()));
    let (_, item, _) = asked(&press(&mut core)).expect("the kept episode plays");
    assert_eq!(item, episode(1));
}

#[test]
fn an_entry_the_output_cannot_play_or_the_profile_does_not_see_is_passed_over() {
    // Episode 2 is over HTTPS only, which the speaker does not play; episode 3 is hidden from Mia.
    let mut items: Vec<Item> = (1..=4).map(entry).collect();
    items[1].forms = vec![Form::HttpStream {
        scheme: Scheme::Https,
        url: "https://files.example/sam-2.mp3".into(),
        encoding: Encoding::default(),
        live: false,
    }];
    let mut changes = json!({});
    changes["items"] =
        json!({ episode(3).to_string(): { "profiles": { "mia": { "core.hidden": true } } } });
    let document = config_with(changes);
    let mut core = Core::new(setup(&document));
    restore_progress(&mut core, &finished([1]));
    core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: ItemId::derive(&"local-files".parse::<Slug>().unwrap(), "Sam"),
            title: "Fireman Sam".into(),
            entries: (items.into_iter())
                .map(|item| ListedEntry {
                    item,
                    number: None,
                    released: None,
                })
                .collect(),
        }],
    });
    attach(&mut core);
    let (_, item, _) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!(item, episode(4), "episodes 2 and 3 are passed over");
}

#[test]
fn of_records_kept_before_the_count_the_first_begun_counts_as_played_last() {
    let kept = [
        ("mia", 30, progress(MINUTE, false, 0)),
        ("mia", 12, progress(2 * MINUTE, false, 0)),
    ];
    let mut core = start(json!({ "core.series.mode": "resume" }), 40, &kept);
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 2 * MINUTE));
}

#[test]
fn the_count_is_of_the_entries_that_play_here_so_a_refusal_shows_it_full() {
    // Episode 3 is over HTTPS only, which the speaker does not play: with 1 and 2 finished, nothing is left.
    let mut items: Vec<Item> = (1..=3).map(entry).collect();
    items[2].forms = vec![Form::HttpStream {
        scheme: Scheme::Https,
        url: "https://files.example/sam-3.mp3".into(),
        encoding: Encoding::default(),
        live: false,
    }];
    let (mut core, _) = start_with(json!({}), items, &finished(1..=2));
    let outputs = press(&mut core);
    assert!(outputs.contains(&Output::Event(Event::SeriesRefused {
        surface: DECK,
        series: key("sam"),
    })));
    assert_eq!(
        tile(&outputs).expect("the key is marked").badges,
        count(2, 2)
    );
}

#[test]
fn the_mode_is_read_on_the_placement_and_for_one_profile() {
    let mut kept = finished(1..=11);
    kept.push(("mia", 12, progress(250_000, false, 20)));
    // On the placement of the series.
    let mut changes = json!({});
    changes["screens"]["home"]["placements"]["sam"]["behaviours"] =
        json!({ "core.series.mode": "resume" });
    let mut core = Core::new(setup(&config_with(changes)));
    restore_progress(&mut core, &kept);
    list(&mut core, 70);
    attach(&mut core);
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 250_000));

    // For Mia only, in her own behaviours, and not for Leo, who has the same progress.
    let mut changes = json!({});
    changes["profiles"]["mia"]["behaviours"] =
        json!({ "series": { "core.series.mode": "resume" } });
    let mut core = Core::new(setup(&config_with(changes)));
    let mut both = kept.clone();
    both.extend(
        kept.iter()
            .map(|(_, number, progress)| ("leo", *number, *progress)),
    );
    restore_progress(&mut core, &both);
    list(&mut core, 70);
    attach(&mut core);
    let (play, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 250_000));
    report(&mut core, play, Transport::Playing);
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("leo"),
    });
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 0), "Leo's mode is next");
}

#[test]
fn the_mode_is_not_set_on_an_item() {
    let mut changes = json!({});
    changes["items"] = json!({ episode(1).to_string(): { "core.series.mode": "resume" } });
    let mut document = json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": {} } }
    });
    merge(&mut document, changes);
    let problems = validate(&serde_json::from_value(document).unwrap()).expect_err("it is refused");
    assert!(
        problems
            .iter()
            .any(|problem| problem.message.contains("not set on items")),
        "{problems:?}"
    );
}

/// Lists the series with episodes 1 to `episodes`.
fn list(core: &mut Core, episodes: u32) {
    core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons: vec![ListedSeason {
            item: ItemId::derive(&"local-files".parse::<Slug>().unwrap(), "Sam"),
            title: "Fireman Sam".into(),
            entries: (1..=episodes)
                .map(|number| ListedEntry {
                    item: entry(number),
                    number: Some((None, number)),
                    released: None,
                })
                .collect(),
        }],
    });
}

/// The progress records a step asked to keep, by episode number.
fn corrected(outputs: &[Output]) -> Vec<(u32, Progress)> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Put {
                collection,
                key,
                value,
            } if collection == PROGRESS => {
                let number = (1..=70).find(|number| *key == format!("mia/{}", episode(*number)))?;
                Some((number, serde_json::from_slice(value).unwrap()))
            }
            _ => None,
        })
        .collect()
}

fn finish(core: &mut Core, profile: &str, number: u32) -> Vec<Output> {
    core.step(Input::FinishProgress {
        profile: key(profile),
        item: episode(number),
    })
}

#[test]
fn a_parent_marks_an_entry_finished_steps_back_and_restarts_a_series() {
    let mut kept = finished(1..=10);
    kept.push(("mia", 12, progress(250_000, false, 30)));
    kept.push(("leo", 1, progress(10 * MINUTE, true, 31)));
    let mut core = start(json!({}), 70, &kept);

    // `progress.finish`: the eleventh is finished, where it was left stays, and the key counts it.
    let outputs = finish(&mut core, "mia", 11);
    let never_played = Progress {
        finished: true,
        ..Progress::default()
    };
    assert_eq!(corrected(&outputs), [(11, never_played)]);
    assert!(outputs.contains(&Output::Event(Event::ProgressCorrected {
        profile: key("mia"),
        item: episode(11),
    })));
    assert_eq!(
        tile(&outputs).expect("the key changed").badges,
        count(11, 70)
    );
    assert_eq!(
        finish(&mut core, "mia", 11),
        [],
        "finished twice changes nothing"
    );
    let outputs = finish(&mut core, "mia", 12);
    assert_eq!(corrected(&outputs), [(12, progress(250_000, true, 30))]);

    // `series.step-back`: the last finished, the twelfth, is unfinished and from its start; it plays next.
    let outputs = core.step(Input::StepBackSeries {
        series: key("sam"),
        profile: key("mia"),
    });
    assert_eq!(corrected(&outputs), [(12, progress(0, false, 30))]);
    assert_eq!(
        tile(&outputs).expect("the key changed").badges,
        count(11, 70)
    );
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 0));

    // `series.restart`: every record Mia has of an entry starts again, with its generation raised; Leo's stays.
    let outputs = core.step(Input::RestartSeries {
        series: key("sam"),
        profile: key("mia"),
    });
    let restarted = corrected(&outputs);
    assert_eq!(restarted.len(), 12, "the records of episodes 1 to 12");
    assert_eq!(
        restarted[0].1.duration_ms,
        Some(10 * MINUTE),
        "what is known of an episode's length stays"
    );
    assert!(
        restarted.iter().all(|(_, progress)| !progress.finished
            && progress.position_ms == 0
            && progress.generation == 1),
        "{restarted:?}"
    );
    assert_eq!(
        core.progress(&key("leo"), episode(1))
            .map(|progress| progress.finished),
        Some(true)
    );
    assert_eq!(
        core.progress(&key("mia"), episode(13)),
        None,
        "no record is made for an entry never begun"
    );
    core.step(Input::StopRequested {
        output: key("speaker"),
    });
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(1), 0));

    // Nothing finished: a step back changes nothing.
    let mut core = start(json!({}), 3, &[]);
    let outputs = core.step(Input::StepBackSeries {
        series: key("sam"),
        profile: key("mia"),
    });
    assert_eq!(corrected(&outputs), []);
}

/// S-01, "Continue a series", but its limit criterion (row D4): its progress set as a user would, with the API's
/// commands.
#[test]
fn s_01_continue_a_series() {
    // A series of 70 episodes in mode next with 11 finished for Mia.
    let mut core = start(json!({}), 70, &[]);
    for number in 1..=11 {
        finish(&mut core, "mia", number);
    }
    // Pressing the tile on Mia's surface starts episode 12 from its beginning.
    let (play, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 0));
    // The tile shows the badge "12/70" once the episode finishes, and, as `core.next` says the next series
    // episode, episode 13 starts.
    let outputs = ends(&mut core, play);
    assert_eq!(
        tile(&outputs).expect("the key changed").badges,
        count(12, 70)
    );
    let (play, item, _) = asked(&outputs).expect("the next episode starts");
    assert_eq!(item, episode(13));
    report(&mut core, play, Transport::Playing);

    // In mode resume, with episode 12 interrupted at 4:10, pressing the tile starts it at 4:10.
    let mut core = start(json!({ "core.series.mode": "resume" }), 70, &[]);
    for number in 1..=11 {
        finish(&mut core, "mia", number);
    }
    let (play, item, _) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!(item, episode(12));
    report(&mut core, play, Transport::Playing);
    core.step(Input::PositionChanged {
        output: key("speaker"),
        play,
        elapsed_ms: 250_000,
        duration_ms: Some(10 * MINUTE),
    });
    core.step(Input::StopRequested {
        output: key("speaker"),
    });
    report(&mut core, play, Transport::Stopped);
    let (play, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(12), 250_000));
    report(&mut core, play, Transport::Playing);

    // Leo's progress in the same series is unaffected.
    for number in 1..=12 {
        assert_eq!(core.progress(&key("leo"), episode(number)), None);
    }
    let outputs = core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key("leo"),
    });
    assert_eq!(
        tile(&outputs).expect("the deck goes home").badges,
        count(0, 70)
    );
}

/// In mode `resume`, an entry left part-way is resumed before the one a step back unfinished; in mode `next`, an
/// unfinished entry before it plays first. The step back still unfinishes the last finished (D65).
#[test]
fn a_step_back_comes_after_an_entry_left_part_way_or_an_earlier_unfinished_one() {
    let mut kept = finished(1..=12);
    kept.push(("mia", 13, progress(2 * MINUTE, false, 20)));
    let mut core = start(json!({ "core.series.mode": "resume" }), 70, &kept);
    let outputs = core.step(Input::StepBackSeries {
        series: key("sam"),
        profile: key("mia"),
    });
    assert_eq!(corrected(&outputs), [(12, progress(0, false, 12))]);
    let (_, item, from) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!((item, from), (episode(13), 2 * MINUTE));

    let mut kept = finished(1..=10);
    kept.extend(finished([12]));
    let mut core = start(json!({}), 70, &kept);
    let outputs = core.step(Input::StepBackSeries {
        series: key("sam"),
        profile: key("mia"),
    });
    assert_eq!(corrected(&outputs), [(12, progress(0, false, 12))]);
    let (_, item, _) = asked(&press(&mut core)).expect("an episode plays");
    assert_eq!(item, episode(11));
}
