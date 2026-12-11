//! Series (ADR 0012; F-PRG-2, F-PRG-8; D61 to D64): the section `series` of the configuration, the list a recipe makes
//! of what the host lists, its order, its corrections, the refresh that keeps it, and the node's state that keeps it
//! across a restart.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::series::{COLLECTION, Entry, ListedEntry, ListedSeason, REFRESH_EVERY};
use jukelet_core::storage::{Record, Write};
use jukelet_core::{Core, Effect, Event, Input, Output, Setup, StationSetup};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use serde_json::{Value as Json, json};

const HOUR: u32 = REFRESH_EVERY as u32;

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// The item the local files source has at `path`.
fn at(path: &str) -> ItemId {
    ItemId::derive(&"local-files".parse::<Slug>().unwrap(), path)
}

fn document(recipe: Json, corrections: Json) -> Json {
    json!({
        "schema": 1,
        "sources": { "files": { "plugin": "local-files" } },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
        "profiles": { "family": { "name": "Family", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": {} } },
        "series": {
            "sam": { "name": "Fireman Sam", "recipe": recipe, "corrections": corrections }
        }
    })
}

fn config(recipe: Json, corrections: Json) -> Config {
    validate(&serde_json::from_value(document(recipe, corrections)).unwrap())
        .expect("the document is valid")
}

fn problems(recipe: Json, corrections: Json) -> Vec<(String, String)> {
    match validate(&serde_json::from_value(document(recipe, corrections)).unwrap()) {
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

fn by_folder() -> Json {
    json!({ "from": { "source": "files", "path": "Sam" } })
}

/// An entry at `path` with this title, track number and moment of release.
fn entry(
    path: &str,
    title: &str,
    number: Option<(Option<u32>, u32)>,
    released: Option<i64>,
) -> ListedEntry {
    ListedEntry {
        item: Item {
            id: at(path),
            title: title.into(),
            forms: Vec::new(),
            item_type: None,
            has_children: false,
            artwork: false,
            policy: Default::default(),
            ancestors: Vec::new(),
        },
        number,
        released,
    }
}

fn season(path: &str, title: &str, entries: Vec<ListedEntry>) -> ListedSeason {
    ListedSeason {
        item: at(path),
        title: title.into(),
        entries,
    }
}

fn listed(core: &mut Core, seasons: Vec<ListedSeason>) -> Vec<Output> {
    core.step(Input::SeriesListed {
        series: key("sam"),
        at: 1_796_000_000,
        seasons,
    })
}

fn asked(outputs: &[Output]) -> Vec<ConfigKey> {
    (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::ListSeries { series }) => Some(series.clone()),
            _ => None,
        })
        .collect()
}

fn titles(core: &Core) -> Vec<String> {
    let series = core.series(&key("sam")).expect("the series is configured");
    series
        .entries
        .into_iter()
        .map(|entry| entry.title)
        .collect()
}

fn kept(outputs: &[Output]) -> Vec<Record> {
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
            } if collection == COLLECTION => Some(Record {
                key: key.clone(),
                value: value.clone(),
            }),
            _ => None,
        })
        .collect()
}

fn three() -> Vec<ListedSeason> {
    vec![season(
        "Sam",
        "Fireman Sam",
        vec![
            entry("Sam/b.mp3", "Two", Some((None, 2)), Some(200)),
            entry("Sam/c.mp3", "Three", Some((Some(1), 3)), None),
            entry("Sam/a.mp3", "One", Some((Some(1), 1)), Some(100)),
        ],
    )]
}

#[test]
fn a_series_is_listed_when_the_node_starts_every_hour_after_and_when_asked() {
    let mut core = Core::new(setup(&config(by_folder(), json!([]))));
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: 0 })),
        [key("sam")]
    );
    // Asked once until the host answers.
    assert_eq!(asked(&core.step(Input::TimePassed { millis: HOUR })), []);
    assert_eq!(
        asked(&core.step(Input::RefreshSeries { series: key("sam") })),
        []
    );
    listed(&mut core, three());
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: HOUR - 1 })),
        []
    );
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: 1 })),
        [key("sam")]
    );
    core.step(Input::SeriesNotListed { series: key("sam") });
    // One the source did not list is asked again an hour later, or when someone asks.
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: HOUR - 1 })),
        []
    );
    assert_eq!(
        asked(&core.step(Input::RefreshSeries { series: key("sam") })),
        [key("sam")]
    );
    assert_eq!(
        asked(&core.step(Input::RefreshSeries {
            series: key("other")
        })),
        []
    );
}

#[test]
fn a_series_is_ordered_as_its_recipe_says() {
    let order = |order: Json| {
        let mut recipe = by_folder();
        recipe["order"] = order;
        let mut core = Core::new(setup(&config(recipe, json!([]))));
        listed(&mut core, three());
        titles(&core)
    };
    assert_eq!(order(json!("source")), ["Two", "Three", "One"]);
    // A track without a disc is on the first.
    assert_eq!(order(json!("number")), ["One", "Two", "Three"]);
    // The earliest first, an entry without a moment last.
    assert_eq!(order(json!("released")), ["One", "Two", "Three"]);

    let mut recipe = by_folder();
    recipe["order"] = json!("title-pattern");
    recipe["title-pattern"] = json!("S{season}E{episode}");
    let mut core = Core::new(setup(&config(recipe, json!([]))));
    listed(
        &mut core,
        vec![season(
            "Sam",
            "Fireman Sam",
            vec![
                entry("Sam/x.mp3", "Special", None, None),
                entry("Sam/2-1.mp3", "s02e01 Snow", None, None),
                entry("Sam/1-10.mp3", "S01E10 Fire", None, None),
                entry("Sam/1-2.mp3", "S01E02 Cat", None, None),
            ],
        )],
    );
    assert_eq!(
        titles(&core),
        ["S01E02 Cat", "S01E10 Fire", "s02e01 Snow", "Special"]
    );
}

#[test]
fn seasons_keep_their_source_order_and_each_is_ordered_within() {
    let mut recipe = by_folder();
    recipe["order"] = json!("number");
    let mut core = Core::new(setup(&config(recipe, json!([]))));
    listed(
        &mut core,
        vec![
            season(
                "Sam/2",
                "Season 2",
                vec![
                    entry("Sam/2/b.mp3", "2.2", Some((None, 2)), None),
                    entry("Sam/2/a.mp3", "2.1", Some((None, 1)), None),
                ],
            ),
            season(
                "Sam/1",
                "Season 1",
                vec![entry("Sam/1/a.mp3", "1.1", Some((None, 1)), None)],
            ),
        ],
    );
    let series = core.series(&key("sam")).unwrap();
    let seasons: Vec<(String, usize)> = (series.entries.iter())
        .map(|entry| (entry.title.clone(), entry.season))
        .collect();
    assert_eq!(
        seasons,
        [("2.1".into(), 0), ("2.2".into(), 0), ("1.1".into(), 1)]
    );
    let names: Vec<&str> = series
        .seasons
        .iter()
        .map(|season| season.title.as_str())
        .collect();
    assert_eq!(names, ["Season 2", "Season 1"]);
}

#[test]
fn a_refresh_keeps_the_order_appends_what_is_new_and_marks_what_is_gone() {
    let mut core = Core::new(setup(&config(by_folder(), json!([]))));
    let outputs = listed(&mut core, three());
    assert!(outputs.contains(&Output::Event(Event::SeriesRefreshed {
        series: key("sam"),
        entries: 3,
        added: 3,
        lost: 0,
    })));
    assert_eq!(kept(&outputs).len(), 1, "the list is kept");
    // The source now lists a new one first, renames one and has lost another.
    let outputs = listed(
        &mut core,
        vec![season(
            "Sam",
            "Fireman Sam",
            vec![
                entry("Sam/new.mp3", "Four", None, None),
                entry("Sam/a.mp3", "One (remastered)", None, None),
                entry("Sam/b.mp3", "Two", None, None),
            ],
        )],
    );
    assert!(outputs.contains(&Output::Event(Event::SeriesRefreshed {
        series: key("sam"),
        entries: 4,
        added: 1,
        lost: 1,
    })));
    let series = core.series(&key("sam")).unwrap();
    let entries: Vec<(&str, bool)> = (series.entries.iter())
        .map(|entry| (entry.title.as_str(), entry.lost))
        .collect();
    assert_eq!(
        entries,
        [
            ("Two", false),
            ("Three", true),
            ("One (remastered)", false),
            ("Four", false)
        ]
    );
    assert_eq!(series.refreshed, Some(1_796_000_000));

    // After a restart the kept list is what the series has, before its source is asked.
    let mut restarted = Core::new(setup(&config(by_folder(), json!([]))));
    restarted.step(Input::Restored {
        collection: COLLECTION.into(),
        records: kept(&outputs),
    });
    assert_eq!(restarted.series(&key("sam")), Some(series));
    assert!(
        core.knows(at("Sam/new.mp3")),
        "an entry the source listed can be played"
    );
}

#[test]
fn a_changed_recipe_makes_the_list_anew() {
    let mut core = Core::new(setup(&config(by_folder(), json!([]))));
    core.step(Input::TimePassed { millis: 0 });
    let outputs = listed(&mut core, three());
    let mut recipe = by_folder();
    recipe["order"] = json!("number");
    let changed = setup(&config(recipe.clone(), json!([])));
    core.step(Input::SetupChanged {
        setup: Box::new(changed),
    });
    assert_eq!(
        core.series(&key("sam")).unwrap().entries,
        Vec::<Entry>::new(),
        "the old list is another recipe's"
    );
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: 0 })),
        [key("sam")]
    );
    listed(&mut core, three());
    assert_eq!(titles(&core), ["One", "Two", "Three"]);

    // A restart with the record of the old recipe passes it over as well.
    let mut restarted = Core::new(setup(&config(recipe, json!([]))));
    restarted.step(Input::Restored {
        collection: COLLECTION.into(),
        records: kept(&outputs),
    });
    assert_eq!(titles(&restarted), Vec::<String>::new());
}

#[test]
fn corrections_hide_rename_and_move_entries_after_every_refresh() {
    let corrections = json!([
        { "hide": { "source": "files", "path": "Sam/c.mp3" } },
        { "rename": at("Sam/a.mp3").to_string(), "name": "Pilot" },
        { "move": { "source": "files", "path": "Sam/a.mp3" } },
        { "move": { "source": "files", "path": "Sam/new.mp3" }, "after": { "source": "files", "path": "Sam/a.mp3" } },
        { "hide": { "source": "files", "path": "Sam/nowhere.mp3" } },
    ]);
    let mut core = Core::new(setup(&config(by_folder(), corrections)));
    listed(&mut core, three());
    assert_eq!(titles(&core), ["Pilot", "Two"]);
    let mut more = three();
    more[0]
        .entries
        .push(entry("Sam/new.mp3", "New", None, None));
    listed(&mut core, more);
    assert_eq!(titles(&core), ["Pilot", "New", "Two"]);
}

#[test]
fn a_series_that_is_written_wrong_is_refused_with_where() {
    let mut recipe = by_folder();
    recipe["order"] = json!("title-pattern");
    assert_eq!(
        problems(recipe.clone(), json!([])),
        [(
            "series.sam.recipe".into(),
            "an order by title pattern needs a title-pattern".into()
        )]
    );
    recipe["title-pattern"] = json!("{season}{episode}");
    assert_eq!(
        problems(recipe, json!([])),
        [(
            "series.sam.recipe.title-pattern".into(),
            "two numbers need text between them".into()
        )]
    );
    let mut recipe = by_folder();
    recipe["title-pattern"] = json!("E{episode}");
    assert_eq!(
        problems(recipe, json!([])),
        [(
            "series.sam.recipe.title-pattern".into(),
            "a title-pattern is read only with order: title-pattern".into()
        )]
    );
    let recipe = json!({ "from": { "source": "radio", "path": "Sam" } });
    let corrections = json!([{ "hide": { "source": "files", "path": "a", "uri": "b" } }]);
    assert_eq!(
        problems(recipe, corrections),
        [
            (
                "series.sam.recipe.from.source".into(),
                "there is no source 'radio'".into()
            ),
            (
                "series.sam.corrections.0.hide".into(),
                "an item at a source has either a path or a uri".into()
            ),
        ]
    );
    // An order the schema does not have, and a correction of another kind, are not read at all.
    let mut written = document(by_folder(), json!([]));
    written["series"]["sam"]["recipe"]["order"] = json!("random");
    assert!(serde_json::from_value::<jukelet_core::config::Document>(written).is_err());
    let written = document(
        by_folder(),
        json!([{ "remove": at("Sam/a.mp3").to_string() }]),
    );
    assert!(serde_json::from_value::<jukelet_core::config::Document>(written).is_err());
}

#[test]
fn a_series_removed_while_its_listing_is_awaited_is_listed_again_when_it_comes_back_and_its_list_goes()
 {
    let config = config(by_folder(), json!([]));
    let mut core = Core::new(setup(&config));
    let outputs = listed(&mut core, three());
    let record = kept(&outputs);
    // Asked, and removed before the host answers.
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: HOUR })),
        [key("sam")]
    );
    let mut without = setup(&config);
    without.series = Vec::new();
    let removed = core.step(Input::SetupChanged {
        setup: Box::new(without.clone()),
    });
    assert!(removed.iter().any(|output| matches!(
        output,
        Output::Effect(Effect::Store { batch })
            if batch.contains(&Write::Delete { collection: COLLECTION.into(), key: "sam".into() })
    )));
    assert_eq!(core.series(&key("sam")), None);
    core.step(Input::SetupChanged {
        setup: Box::new(setup(&config)),
    });
    assert_eq!(
        asked(&core.step(Input::TimePassed { millis: 0 })),
        [key("sam")]
    );
    assert_eq!(titles(&core), Vec::<String>::new(), "its list went with it");

    // The list of a series the configuration no longer has is not restored, and goes from the store.
    let mut restarted = Core::new(without);
    let outputs = restarted.step(Input::Restored {
        collection: COLLECTION.into(),
        records: record,
    });
    assert!(outputs.iter().any(|output| matches!(
        output,
        Output::Effect(Effect::Store { batch })
            if batch.contains(&Write::Delete { collection: COLLECTION.into(), key: "sam".into() })
    )));
}

/// D95: the episodes of a series are listed through their season and the series' container, and keep their type, also
/// when they come back from the node's state after a restart, so that a rule naming either or the type selects them.
#[test]
fn a_rule_on_a_season_the_series_folder_or_a_type_selects_its_episodes_also_after_a_restart() {
    let folder =
        |path: &str| json!({ "play": "deny", "items": [ { "source": "files", "path": path } ] });
    for (restrict, first_denied) in [
        (folder("Sam/S2"), false),
        (folder("Sam"), true),
        (json!({ "play": "deny", "types": ["episode"] }), false),
    ] {
        let mut document = document(by_folder(), json!([]));
        document["rules"] = json!({
            "no-these": { "scope": "household", "then": [ { "restrict": restrict } ] }
        });
        let config =
            validate(&serde_json::from_value(document).unwrap()).expect("the document is valid");
        let mut setup = setup(&config);
        setup.rules = config.rules.clone();
        let denied = |core: &Core, path: &str| {
            let explained = core.explain_rules(&key("hall"), &key("family"), Some(at(path)));
            explained.unwrap().denial.is_some()
        };
        let mut episode = entry("Sam/S2/b.mp3", "B", Some((None, 1)), None);
        episode.item.item_type = Some(ItemType::Episode);
        let mut core = Core::new(setup.clone());
        let outputs = listed(
            &mut core,
            vec![
                season(
                    "Sam/S1",
                    "One",
                    vec![entry("Sam/S1/a.mp3", "A", Some((None, 1)), None)],
                ),
                season("Sam/S2", "Two", vec![episode]),
            ],
        );
        let mut restarted = Core::new(setup);
        restarted.step(Input::Restored {
            collection: COLLECTION.into(),
            records: kept(&outputs),
        });
        for core in [&core, &restarted] {
            assert_eq!(denied(core, "Sam/S1/a.mp3"), first_denied, "{restrict}");
            assert!(denied(core, "Sam/S2/b.mp3"), "{restrict}");
        }
    }
}
