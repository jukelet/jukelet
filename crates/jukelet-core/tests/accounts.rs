//! Source accounts and the state "authorisation needed" (F-SRC-9, F-SRC-10; row B1 of 0.4): a source's configuration
//! names its accounts, the behaviour `core.account.<source>` says which of them a listener hears the source with, and
//! while that account is not signed in the tiles of the source's items show the badge and a press on one is refused at
//! once. Everything else plays as before, and the badge goes when the account is signed in again.

use jukelet_core::announce::{Clip, Request, Strategies};
use jukelet_core::behaviour::{BehaviourKey, Context, Place, Value};
use jukelet_core::config::{Config, validate};
use jukelet_core::rule_log::Reason;
use jukelet_core::storage::{Record, Write};
use jukelet_core::{
    Core, Effect, Event, Input, Output, PlayId, Refusal, Setup, SourceSignIns, StationSetup,
    SurfaceId, Transport,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Live, Tile};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

const DECK: SurfaceId = SurfaceId(1);
const LULLABY: &str = "itm_0000000000000000000000001a";
const JAZZ: &str = "itm_0000000000000000000000001b";
const STORY: &str = "itm_0000000000000000000000000c";
const GONE: &str = "itm_0000000000000000000000000d";
const FOLDER: &str = "itm_0000000000000000000000000e";
const ONE: &str = "itm_0000000000000000000000001e";
const TWO: &str = "itm_0000000000000000000000002e";
const LULLABY_KEY: usize = 0;
const JAZZ_KEY: usize = 1;
const STORY_KEY: usize = 2;
const GONE_KEY: usize = 3;
const DAD_KEY: usize = 4;

fn id(text: &str) -> ItemId {
    text.parse().unwrap()
}

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

fn slug(text: &str) -> Slug {
    text.parse().unwrap()
}

fn track(item: &str, title: &str, item_type: ItemType) -> Item {
    Item {
        id: id(item),
        title: title.into(),
        forms: vec![Form::HttpStream {
            scheme: Scheme::Http,
            url: format!("http://nas.lan/{title}.mp3"),
            encoding: Encoding::default(),
            live: false,
        }],
        item_type: Some(item_type),
        has_children: false,
        artwork: false,
        policy: Default::default(),
        ancestors: Vec::new(),
    }
}

/// A household with a music service that has two accounts and a folder of files that has none. Mia hears the service
/// with the account `kids`, everyone else with `family`.
fn document() -> Json {
    json!({
        "schema": 1,
        "sources": {
            "service": {
                "plugin": "simulated-source",
                "accounts": { "family": { "label": "Family" }, "kids": {} },
                "default-account": "family"
            },
            "files": { "plugin": "local-files" }
        },
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": {
            "output": "speaker/one",
            "default-profile": "mia",
            "selectable-profiles": ["mia", "dad"]
        } },
        "profiles": {
            "mia": {
                "name": "Mia",
                "home": "home",
                "behaviours": { "core.account.service": "kids" }
            },
            "dad": { "name": "Dad", "home": "home" }
        },
        "screens": { "home": {
            "name": "Home",
            "placements": {
                "lullaby": { "order": 1, "item": LULLABY },
                "jazz": { "order": 2, "item": JAZZ },
                "story": { "order": 3, "item": STORY },
                "gone": { "order": 4, "item": GONE, "label": "Gone" },
                "dad": { "order": 5, "action": "profile.switch", "with": { "profile": "dad" } }
            }
        } }
    })
}

fn config(document: Json) -> Config {
    validate(&serde_json::from_value(document).unwrap()).expect("the document is valid")
}

fn problems(document: Json) -> Vec<(String, String)> {
    validate(&serde_json::from_value(document).unwrap())
        .expect_err("the document is not valid")
        .into_iter()
        .map(|problem| (problem.path, problem.message))
        .collect()
}

fn output() -> ConfigKey {
    key("speaker/one")
}

fn setup(config: &Config) -> Setup {
    Setup {
        stations: vec![StationSetup::new(
            config.stations[0].key.clone(),
            config.stations[0].profiles.clone(),
            output(),
        )],
        screens: config.screens.clone(),
        items: vec![
            track(LULLABY, "Lullaby", ItemType::Track),
            track(JAZZ, "Jazz", ItemType::Album),
            track(STORY, "Story", ItemType::File),
        ],
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        modes: config.modes.clone(),
        rules: config.rules.clone(),
        ..Default::default()
    }
}

/// A node with its speaker and its deck attached; the lullaby and the album of jazz are the service's, the story a
/// file, and the fourth key names an item of the service that the node was not given.
fn start(config: &Config) -> Core {
    start_on(setup(config), 1).0
}

/// The node of `setup` with its speaker and a deck of `rows` rows of five keys, and what the deck is shown first.
fn start_on(setup: Setup, rows: u8) -> (Core, Vec<Output>) {
    let mut core = Core::new(setup);
    core.step(Input::OutputAttached {
        output: output(),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    let home = core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(rows, 5).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    (core, home)
}

/// The host says that these accounts of the service are not signed in, and names the items it knows of it.
fn signed_out(accounts: &[&str]) -> Input {
    Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("service"),
            unsigned: accounts.iter().map(|account| slug(account)).collect(),
            refuses: false,
            refused: Vec::new(),
            items: vec![
                id(LULLABY),
                id(JAZZ),
                id(GONE),
                id(FOLDER),
                id(ONE),
                id(TWO),
            ],
        }],
    }
}

fn press(core: &mut Core, key: usize) -> Vec<Output> {
    core.step(Input::KeyPressed { surface: DECK, key })
}

fn tiles(outputs: &[Output]) -> Vec<Tile> {
    (outputs.iter().rev())
        .find_map(|output| match output {
            Output::Effect(Effect::ShowTiles { tiles, .. }) => Some(tiles.clone()),
            _ => None,
        })
        .expect("the tiles are made again")
}

/// The badge of each key's top right corner.
fn badges(outputs: &[Output]) -> Vec<Option<BadgeKind>> {
    (tiles(outputs).iter())
        .map(|tile| {
            (tile.badges.iter())
                .find(|badge| badge.corner == Corner::TopRight)
                .map(|badge| badge.kind.clone())
        })
        .collect()
}

fn refused(outputs: &[Output]) -> Option<&Refusal> {
    outputs.iter().find_map(|output| match output {
        Output::Event(Event::PlayRefused { reason, .. }) => Some(reason),
        _ => None,
    })
}

fn played(outputs: &[Output]) -> bool {
    (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
}

/// The account `profile` hears `item` of the service with, and the rung it comes from.
fn account(config: &Config, profile: &str, item: &Item) -> (String, u8) {
    let behaviour: BehaviourKey = "core.account.service".parse().unwrap();
    let profile = key(profile);
    let context = Context {
        profile: Some(&profile),
        item_type: item.item_type,
        item: Some(item.id),
        ..Context::default()
    };
    let resolved = (config.behaviours.resolve(&behaviour, &context)).expect("the behaviour exists");
    match resolved.value {
        Value::Text(account) => (account.clone(), resolved.place.rung()),
        other => panic!("an account is a word, not {other:?}"),
    }
}

#[test]
fn a_source_names_its_accounts_and_the_cascade_chooses_one_for_a_profile() {
    let config = config(document());
    let service = &config.sources[&key("service")];
    assert_eq!(
        service.accounts.keys().collect::<Vec<_>>(),
        [&slug("family"), &slug("kids")]
    );
    assert_eq!(
        service.accounts[&slug("family")].label.as_deref(),
        Some("Family")
    );
    assert_eq!(service.default_account(), Some(&slug("family")));
    assert_eq!(config.sources[&key("files")].default_account(), None);

    let lullaby = track(LULLABY, "Lullaby", ItemType::Track);
    // Mia's own value, on the rung of a profile; Dad has none and hears with the source's default.
    assert_eq!(account(&config, "mia", &lullaby), ("kids".into(), 4));
    assert_eq!(account(&config, "dad", &lullaby), ("family".into(), 1));

    // The ladder of ADR 0010 holds for it: an item type for a profile wins over the profile, an item over both.
    let mut written = document();
    written["profiles"]["dad"]["behaviours"] =
        json!({ "album": { "core.account.service": "kids" } });
    written["items"] = json!({ LULLABY: {
        "core.account.service": "family",
        "profiles": { "dad": { "core.account.service": "kids" } }
    } });
    let laddered = self::config(written);
    let jazz = track(JAZZ, "Jazz", ItemType::Album);
    assert_eq!(account(&laddered, "dad", &jazz), ("kids".into(), 5));
    assert_eq!(account(&laddered, "mia", &lullaby), ("family".into(), 8));
    assert_eq!(account(&laddered, "dad", &lullaby), ("kids".into(), 9));
    let place = Place::Item {
        item: id(LULLABY),
        profile: Some(key("dad")),
    };
    assert_eq!(
        place
            .path(&"core.account.service".parse().unwrap())
            .as_deref(),
        Some(&*format!(
            "items.{LULLABY}.profiles.dad.core.account.service"
        ))
    );
}

#[test]
fn a_source_with_one_account_needs_no_default() {
    let mut written = document();
    written["sources"]["service"] = json!({
        "plugin": "simulated-source",
        "accounts": { "kids": {} }
    });
    let config = config(written);
    assert_eq!(
        config.sources[&key("service")].default_account(),
        Some(&slug("kids"))
    );
    let lullaby = track(LULLABY, "Lullaby", ItemType::Track);
    assert_eq!(account(&config, "dad", &lullaby), ("kids".into(), 1));
}

#[test]
fn accounts_that_are_written_wrongly_are_refused_with_the_place() {
    // Several accounts and none named as the default: the behaviour has no default, so no value of it is read.
    let mut written = document();
    written["sources"]["service"]
        .as_object_mut()
        .unwrap()
        .remove("default-account");
    written["profiles"]["mia"]["behaviours"] = json!({});
    assert_eq!(
        problems(written),
        [(
            "sources.service.default-account".to_owned(),
            "a source with several accounts names the one of those whom nothing names one for, one of family \
             and kids"
                .to_owned()
        )]
    );

    // A default that is no account of the source.
    let mut written = document();
    written["sources"]["service"]["default-account"] = json!("guests");
    written["profiles"]["mia"]["behaviours"] = json!({});
    assert_eq!(
        problems(written),
        [(
            "sources.service.default-account".to_owned(),
            "there is no account 'guests'; the source has family and kids".to_owned()
        )]
    );
    let mut written = document();
    written["sources"]["files"]["default-account"] = json!("kids");
    assert_eq!(
        problems(written),
        [(
            "sources.files.default-account".to_owned(),
            "the source has no accounts; 'kids' is none of `accounts`".to_owned()
        )]
    );

    // A profile that names an account the source does not have, and one of a source without accounts.
    let mut written = document();
    written["profiles"]["mia"]["behaviours"] = json!({ "core.account.service": "guests" });
    written["profiles"]["dad"]["behaviours"] = json!({ "core.account.files": "kids" });
    let found = problems(written);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].0, "profiles.dad.behaviours.core.account.files");
    assert!(
        found[0]
            .1
            .starts_with("there is no behaviour 'core.account.files'"),
        "{found:?}"
    );
    assert_eq!(
        found[1],
        (
            "profiles.mia.behaviours.core.account.service".to_owned(),
            "'core.account.service' is one of family, kids; found \"guests\"".to_owned()
        )
    );

    // A screen names no account: a tile and a press on it name the same one wherever the item is shown.
    let mut written = document();
    written["screens"]["home"]["behaviours"] = json!({ "core.account.service": "kids" });
    assert_eq!(
        problems(written),
        [(
            "screens.home.behaviours.core.account.service".to_owned(),
            "the behaviour 'core.account.service' is not set on screens; it is set on the household, item types \
             and items"
                .to_owned()
        )]
    );
}

/// An output names the account its devices play a source's service with where they hold one of their own (F-OUT-6): one
/// of the source's accounts, by the output; an output that names none is not listed.
#[test]
fn an_output_names_one_of_a_source_s_accounts() {
    let mut written = document();
    written["outputs"]["room"] = json!({
        "plugin": "simulated-output",
        "accounts": { "service": "kids" }
    });
    let config = config(written);
    assert_eq!(
        config.output_accounts,
        [(key("room"), [(key("service"), slug("kids"))].into())].into()
    );
    assert_eq!(
        config.outputs[&key("room")].plugin,
        slug("simulated-output"),
        "the plugin and its settings are as before"
    );

    let mut written = document();
    written["outputs"]["speaker"]["accounts"] = json!({
        "service": "guests",
        "files": "kids",
        "radio": "family"
    });
    assert_eq!(
        problems(written),
        [
            (
                "outputs.speaker.accounts.files".to_owned(),
                "the source 'files' has no accounts; 'kids' is none of them".to_owned()
            ),
            (
                "outputs.speaker.accounts.radio".to_owned(),
                "there is no source 'radio'".to_owned()
            ),
            (
                "outputs.speaker.accounts.service".to_owned(),
                "the source 'service' has no account 'guests'; it has family and kids".to_owned()
            ),
        ]
    );
}

/// S-19 in the core: the account Mia hears the service with is not signed in. Her tiles of the service show the
/// badge and a press on one is refused at once and plays nothing; the file plays, and Dad, who hears the service with
/// another account, plays what Mia cannot. When the account is signed in again the badges go and the tiles play.
#[test]
fn the_tiles_of_an_account_that_is_not_signed_in_show_the_badge_and_refuse_a_press() {
    let needs = Some(BadgeKind::AuthorisationNeeded);
    let config = config(document());
    let mut core = start(&config);

    let out = core.step(signed_out(&["kids"]));
    // The item the node does not know is the service's too: what it needs is the sign-in, not a file put back.
    assert_eq!(
        badges(&out),
        [needs.clone(), needs.clone(), None, needs.clone(), None]
    );
    for pressed in [LULLABY_KEY, JAZZ_KEY, GONE_KEY] {
        let outputs = press(&mut core, pressed);
        assert_eq!(
            refused(&outputs),
            Some(&Refusal::AuthorisationNeeded {
                source: key("service"),
                account: Some(slug("kids")),
            }),
            "{outputs:?}"
        );
        assert!(!played(&outputs), "{outputs:?}");
        let tile = &tiles(&outputs)[pressed];
        assert_eq!(tile.live, jukelet_domain::tile::Live::Refused);
        assert_eq!(
            tile.badges,
            [Badge {
                kind: BadgeKind::AuthorisationNeeded,
                corner: Corner::TopRight,
            }]
        );
    }
    // Everything else works as before.
    let story = press(&mut core, STORY_KEY);
    assert!(played(&story) && refused(&story).is_none(), "{story:?}");
    assert!(core.session(&output()).is_some());

    // Dad hears the service with the account `family`, which is signed in.
    let dad = press(&mut core, DAD_KEY);
    assert_eq!(
        badges(&dad)[..GONE_KEY],
        [None, None, None],
        "the badge is of the profile's account"
    );
    assert_eq!(badges(&dad)[GONE_KEY], Some(BadgeKind::Unavailable));
    let jazz = press(&mut core, JAZZ_KEY);
    assert!(played(&jazz), "{jazz:?}");

    // His account runs out too, and Mia's is signed in again.
    let swapped = core.step(signed_out(&["family"]));
    assert_eq!(
        badges(&swapped)[..GONE_KEY],
        [needs.clone(), needs.clone(), None]
    );
    assert!(
        core.session(&output()).is_some(),
        "what plays goes on playing"
    );
    let lullaby = press(&mut core, LULLABY_KEY);
    assert!(
        matches!(
            refused(&lullaby),
            Some(Refusal::AuthorisationNeeded { account, .. }) if *account == Some(slug("family"))
        ),
        "{lullaby:?}"
    );

    // Every account is signed in again: the badges go without anything else, and the tiles play.
    let back = core.step(signed_out(&[]));
    assert_eq!(badges(&back)[..GONE_KEY], [None, None, None]);
    assert_eq!(badges(&back)[GONE_KEY], Some(BadgeKind::Unavailable));
    let lullaby = press(&mut core, LULLABY_KEY);
    assert!(
        played(&lullaby) && refused(&lullaby).is_none(),
        "{lullaby:?}"
    );
}

/// An item that is offline says so, and not that it needs a sign-in: nobody signs in without the connection.
#[test]
fn an_item_that_is_offline_says_that_first() {
    let config = config(document());
    let mut core = start(&config);
    core.step(signed_out(&["kids"]));
    let away = core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: vec![id(LULLABY)],
    });
    assert_eq!(badges(&away)[LULLABY_KEY], Some(BadgeKind::Offline));
    assert_eq!(
        badges(&away)[JAZZ_KEY],
        Some(BadgeKind::AuthorisationNeeded)
    );
    let pressed = press(&mut core, LULLABY_KEY);
    assert_eq!(refused(&pressed), Some(&Refusal::Offline), "{pressed:?}");
}

/// A source the configuration gives no accounts has no account to wait for, whatever the host says of it.
#[test]
fn a_source_without_accounts_in_the_configuration_waits_for_no_sign_in() {
    let config = config(document());
    let mut core = start(&config);
    let said = core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("files"),
            unsigned: vec![slug("kids")],
            refuses: false,
            refused: Vec::new(),
            items: vec![id(STORY)],
        }],
    });
    assert!(
        said.iter()
            .all(|output| !matches!(output, Output::Effect(Effect::ShowTiles { .. }))),
        "nothing changes: {said:?}"
    );
    assert!(played(&press(&mut core, STORY_KEY)));
}

/// The reason is one the rule log keeps and the API reads, in the words of both.
#[test]
fn the_rule_log_names_the_reason() {
    assert_eq!(
        serde_json::to_value(Reason::AuthorisationNeeded).unwrap(),
        json!("authorisation-needed")
    );
}

/// What a step asked the speaker to play.
fn asked(outputs: &[Output]) -> Option<(PlayId, ItemId)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { play, item, .. }) => Some((*play, *item)),
        _ => None,
    })
}

fn report(core: &mut Core, play: PlayId, state: Transport) -> Vec<Output> {
    core.step(Input::TransportChanged {
        output: output(),
        play,
        state,
    })
}

/// The item of `play` comes to its end by itself; what came of it.
fn ends(core: &mut Core, play: PlayId) -> Vec<Output> {
    core.step(Input::PositionChanged {
        output: output(),
        play,
        elapsed_ms: 59_000,
        duration_ms: Some(60_000),
    });
    report(core, play, Transport::Stopped)
}

fn switch(core: &mut Core, profile: &str) -> Vec<Output> {
    core.step(Input::SwitchProfile {
        station: key("hall"),
        profile: key(profile),
    })
}

fn key_of(outputs: &[Output], label: &str) -> usize {
    (tiles(outputs).iter())
        .position(|tile| match (&tile.icon, tile.label.as_str()) {
            (Some(jukelet_domain::tile::Icon::Emoji(icon)), "") => icon == label,
            (_, shown) => shown == label,
        })
        .unwrap_or_else(|| panic!("no key shows {label}"))
}

/// The household with a folder of the service on its sixth key, and keys of play and pause, next and "oops" on every
/// screen.
fn with_folder() -> Json {
    let mut document = document();
    document["screens"]["home"]["placements"]["folder"] = json!({ "order": 6, "item": FOLDER });
    document["templates"] = json!({ "player": { "slots": {
        "toggle": { "anchor": "row -1, column 1", "action": "playback.play-pause" },
        "oops": { "anchor": "row -1, column 2", "action": "playback.oops" },
        "next": { "anchor": "bottom-right", "action": "playback.next" }
    } } });
    document["household"] = json!({ "layout-template": "player" });
    document
}

/// The node of [`with_folder`], or of `document`, on a deck of three rows, and the tiles of its home screen.
fn start_with_folder(document: Json) -> (Core, Vec<Output>) {
    let config = config(document);
    let mut setup = setup(&config);
    let mut folder = track(FOLDER, "Songs", ItemType::Folder);
    (folder.forms, folder.has_children) = (Vec::new(), true);
    setup.items.push(folder);
    start_on(setup, 3)
}

/// Opens the folder of the service and plays its entry `label`, which the speaker makes audible.
fn play_entry(core: &mut Core, home: &[Output], label: &str) -> (PlayId, Vec<Output>) {
    core.step(Input::KeyPressed {
        surface: DECK,
        key: key_of(home, "Songs"),
    });
    let list = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![
            track(ONE, "One", ItemType::Track),
            track(TWO, "Two", ItemType::Track),
        ],
        released: Default::default(),
    });
    let pressed = press(core, key_of(&list, label));
    let (play, _) = asked(&pressed).expect("the entry is asked to play");
    report(core, play, Transport::Playing);
    (play, list)
}

fn needs(account: &str) -> Refusal {
    Refusal::AuthorisationNeeded {
        source: key("service"),
        account: Some(slug(account)),
    }
}

/// The key of play and pause plays nothing that waits for a sign-in: neither the item last asked for, played again
/// (D19), nor a paused session that goes on. The account is that of whoever the session is, or would be.
#[test]
fn play_and_pause_plays_nothing_that_waits_for_a_sign_in() {
    let (mut core, home) = start_with_folder(with_folder());
    // The key of play and pause is the first of the last of the three rows, as its slot says.
    let toggle = 10;
    // Mia plays the lullaby, and it is stopped: the key would play it again.
    let (play, _) = asked(&press(&mut core, key_of(&home, "Lullaby"))).unwrap();
    report(&mut core, play, Transport::Playing);
    core.step(Input::StopRequested {
        output: output(),
        user: jukelet_core::User::default(),
    });
    report(&mut core, play, Transport::Stopped);

    core.step(signed_out(&["kids"]));
    let again = press(&mut core, toggle);
    assert_eq!(refused(&again), Some(&needs("kids")), "{again:?}");
    assert!(!played(&again), "{again:?}");
    // Dad's account is signed in: for him the key plays it again.
    switch(&mut core, "dad");
    let again = press(&mut core, toggle);
    let (play, item) = asked(&again).expect("the lullaby plays again for Dad");
    assert_eq!(item, id(LULLABY));
    report(&mut core, play, Transport::Playing);

    // Paused, his session does not go on once his account is signed out, whoever presses the key.
    press(&mut core, toggle);
    report(&mut core, play, Transport::Paused);
    core.step(signed_out(&["family"]));
    switch(&mut core, "mia");
    let on = press(&mut core, toggle);
    assert_eq!(refused(&on), Some(&needs("family")), "{on:?}");
    assert!(
        (on.iter()).all(|output| !matches!(
            output,
            Output::Effect(Effect::Play { .. } | Effect::Resume { .. })
        )),
        "{on:?}"
    );
    // Signed in again, it goes on.
    core.step(signed_out(&[]));
    let on = press(&mut core, toggle);
    assert!(
        (on.iter()).any(|output| matches!(output, Output::Effect(Effect::Resume { .. }))),
        "{on:?}"
    );
}

/// A queue that goes on by itself acts for the session's owner: the next entry does not start while the owner's
/// account is not signed in, and the queue ends there, as it does at an entry that is offline.
#[test]
fn a_queue_does_not_go_on_to_an_entry_that_waits_for_a_sign_in() {
    let (mut core, home) = start_with_folder(with_folder());
    let (one, _) = play_entry(&mut core, &home, "One");
    // Dad is at the deck when Mia's entry ends; it is her account that the next entry needs.
    switch(&mut core, "dad");
    core.step(signed_out(&["kids"]));
    let ended = ends(&mut core, one);
    assert_eq!(refused(&ended), Some(&needs("kids")), "{ended:?}");
    assert!(!played(&ended), "{ended:?}");
    assert!(core.session(&output()).is_none(), "the queue ended");
    // That it ended there is said apart from the refusal, as nobody pressed.
    assert!(
        ended.contains(&Output::Event(Event::QueueEnded {
            output: output(),
            item: id(TWO),
            reason: needs("kids"),
        })),
        "{ended:?}"
    );
    // A press that is refused ends no queue.
    let pressed = press(&mut core, LULLABY_KEY);
    assert!(
        (pressed.iter()).all(|output| !matches!(output, Output::Event(Event::QueueEnded { .. }))),
        "{pressed:?}"
    );

    // An entry that is offline ends a queue the same way.
    let (mut core, home) = start_with_folder(with_folder());
    let (one, _) = play_entry(&mut core, &home, "One");
    core.step(Input::Connectivity {
        network: true,
        internet: true,
        unreached: vec![id(TWO)],
    });
    let ended = ends(&mut core, one);
    assert_eq!(refused(&ended), Some(&Refusal::Offline), "{ended:?}");
    assert!(!played(&ended), "{ended:?}");
}

/// A queue goes on for its owner also on an output that no station plays on any more, and waits for the same sign-in
/// there.
#[test]
fn a_queue_on_an_output_without_a_station_waits_for_the_sign_in_too() {
    let (mut core, home) = start_with_folder(with_folder());
    let (one, _) = play_entry(&mut core, &home, "One");
    // The station moves to another output; what plays on the first goes on there.
    let config = config(with_folder());
    let mut moved = setup(&config);
    moved.stations[0].output = key("speaker/two");
    let mut folder = track(FOLDER, "Songs", ItemType::Folder);
    (folder.forms, folder.has_children) = (Vec::new(), true);
    moved.items.push(folder);
    core.step(Input::SetupChanged {
        setup: Box::new(moved),
    });
    assert!(core.session(&output()).is_some(), "the session stays");
    core.step(signed_out(&["kids"]));
    let ended = ends(&mut core, one);
    assert_eq!(refused(&ended), Some(&needs("kids")), "{ended:?}");
    assert!(!played(&ended), "{ended:?}");

    // Signed in, it goes on there.
    let (mut core, home) = start_with_folder(with_folder());
    let (one, _) = play_entry(&mut core, &home, "One");
    let mut moved = setup(&config);
    moved.stations[0].output = key("speaker/two");
    core.step(Input::SetupChanged {
        setup: Box::new(moved),
    });
    let ended = ends(&mut core, one);
    assert_eq!(
        asked(&ended).map(|(_, item)| item),
        Some(id(TWO)),
        "{ended:?}"
    );
}

/// The account is the session owner's, whoever pressed: "next" moves the owner's queue on, and "oops" gives the
/// session that a press replaced back to its owner.
#[test]
fn next_and_oops_ask_for_the_account_of_the_session_s_owner() {
    // Mia's queue plays; Dad, whose account is signed in, presses next while hers is not.
    let (mut core, home) = start_with_folder(with_folder());
    play_entry(&mut core, &home, "One");
    let dad = switch(&mut core, "dad");
    core.step(signed_out(&["kids"]));
    let next = press(&mut core, key_of(&dad, "⏭"));
    assert_eq!(refused(&next), Some(&needs("kids")), "{next:?}");
    assert!(!played(&next), "{next:?}");
    // The other way round, his account does not matter to her queue.
    core.step(signed_out(&["family"]));
    let next = press(&mut core, key_of(&dad, "⏭"));
    assert_eq!(
        asked(&next).map(|(_, item)| item),
        Some(id(TWO)),
        "{next:?}"
    );

    // Dad's press replaces what Mia plays; "oops" would give it back to her, and needs her account.
    let (mut core, home) = start_with_folder(with_folder());
    play_entry(&mut core, &home, "One");
    let dad = switch(&mut core, "dad");
    let (jazz, _) = asked(&press(&mut core, key_of(&dad, "Jazz"))).expect("Dad plays the album");
    report(&mut core, jazz, Transport::Playing);
    core.step(signed_out(&["kids"]));
    let oops = press(&mut core, key_of(&dad, "⏪"));
    assert_eq!(refused(&oops), Some(&needs("kids")), "{oops:?}");
    assert!(!played(&oops), "{oops:?}");
    core.step(signed_out(&["family"]));
    let oops = press(&mut core, key_of(&dad, "⏪"));
    assert_eq!(
        asked(&oops).map(|(_, item)| item),
        Some(id(ONE)),
        "{oops:?}"
    );
}

/// The item a step asked to play, and the account its request names.
fn requested(outputs: &[Output]) -> Option<(ItemId, Option<Slug>)> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { item, account, .. }) => Some((*item, account.clone())),
        _ => None,
    })
}

/// A session streams with the account it started with (ADR 0014): a mode that names another account once the session
/// plays changes neither the account its next entries are asked for with nor the sign-in they wait for.
#[test]
fn a_session_keeps_its_account_when_a_mode_names_another() {
    let mut document = with_folder();
    document["modes"] = json!({ "evening": {
        "name": "Evening",
        "behaviours": { "core.account.service": "family" }
    } });
    let evening = Input::StartMode {
        station: key("hall"),
        mode: key("evening"),
        end: jukelet_core::rules::ModeEnd::Never,
    };
    // Mia's queue starts with her account, and the session says so.
    let (mut core, home) = start_with_folder(document.clone());
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    assert_eq!(
        core.session(&output()).expect("the entry plays").accounts,
        BTreeMap::from([(key("service"), slug("kids"))])
    );
    core.step(evening.clone());
    let ended = ends(&mut core, one);
    assert_eq!(
        requested(&ended),
        Some((id(TWO), Some(slug("kids")))),
        "{ended:?}"
    );

    // Its entries wait for the sign-in of that account, not of the one the mode names.
    let (mut core, home) = start_with_folder(document);
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    core.step(evening);
    core.step(signed_out(&["kids"]));
    let ended = ends(&mut core, one);
    assert_eq!(refused(&ended), Some(&needs("kids")), "{ended:?}");
    assert!(!played(&ended), "{ended:?}");
}

/// The household of [`with_folder`] with a key of "previous" too, and a mode in which everyone hears the service with
/// the family's account.
fn with_evening() -> Json {
    let mut document = with_folder();
    document["templates"]["player"]["slots"]["previous"] =
        json!({ "anchor": "row -1, column 4", "action": "playback.previous" });
    document["modes"] = json!({ "evening": {
        "name": "Evening",
        "behaviours": { "core.account.service": "family" }
    } });
    document
}

fn evening() -> Input {
    Input::StartMode {
        station: key("hall"),
        mode: key("evening"),
        end: jukelet_core::rules::ModeEnd::Never,
    }
}

/// What goes on in a session names the account the session took, whatever the mode says by then: "next",
/// "previous", "oops", and going on with what the output let go of while it was paused. Mia's queue takes her account
/// `kids` before the mode starts.
#[test]
fn what_goes_on_in_a_session_names_the_account_it_took() {
    // The key of play and pause is the first of the last of the three rows.
    const TOGGLE: usize = 10;
    type Act = fn(&mut Core, &[Output], PlayId) -> Vec<Output>;
    let cases: [(&str, &str, Act); 4] = [
        ("next", TWO, |core, list, _| press(core, key_of(list, "⏭"))),
        ("previous", ONE, |core, list, _| {
            press(core, key_of(list, "⏮"))
        }),
        ("oops", ONE, |core, _, _| {
            let dad = switch(core, "dad");
            let (jazz, _) = asked(&press(core, key_of(&dad, "Jazz"))).expect("Dad plays the album");
            report(core, jazz, Transport::Playing);
            press(core, key_of(&dad, "⏪"))
        }),
        ("let go of while paused", ONE, |core, _, one| {
            press(core, TOGGLE);
            report(core, one, Transport::Paused);
            report(core, one, Transport::Stopped);
            press(core, TOGGLE)
        }),
    ];
    for (case, item, act) in cases {
        let (mut core, home) = start_with_folder(with_evening());
        core.step(signed_out(&[]));
        let (one, list) = play_entry(&mut core, &home, "One");
        core.step(evening());
        let outputs = act(&mut core, &list, one);
        assert_eq!(
            requested(&outputs),
            Some((id(item), Some(slug("kids")))),
            "{case}: {outputs:?}"
        );
    }

    // Going on with what is paused waits for the sign-in of the account the session took.
    let (mut core, home) = start_with_folder(with_evening());
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    press(&mut core, TOGGLE);
    report(&mut core, one, Transport::Paused);
    core.step(evening());
    core.step(signed_out(&["kids"]));
    let on = press(&mut core, TOGGLE);
    assert_eq!(refused(&on), Some(&needs("kids")), "{on:?}");
}

/// What an announcement interrupted plays again with the account its session took, whatever the mode says by then.
#[test]
fn what_an_announcement_interrupted_plays_again_with_the_account_it_took() {
    let mut setup = setup(&config(with_evening()));
    // The lullaby is heard with nothing over it, so that the announcement stops it and plays it again after.
    setup.items[0].policy.no_overlap = true;
    let (mut core, home) = start_on(setup, 3);
    core.step(Input::OutputAnnounces {
        output: output(),
        strategies: Strategies {
            native_overlay: false,
            duck: true,
            pause_resume: true,
            when_silent: true,
        },
    });
    core.step(signed_out(&[]));
    let (lullaby, _) =
        asked(&press(&mut core, key_of(&home, "Lullaby"))).expect("the lullaby plays");
    report(&mut core, lullaby, Transport::Playing);
    core.step(evening());
    let said = core.step(Input::Announce {
        request: Request {
            output: output(),
            clip: Clip {
                forms: vec![Form::HttpStream {
                    scheme: Scheme::Http,
                    url: "//node.example/now-playing.wav".into(),
                    encoding: Encoding::default(),
                    live: false,
                }],
                title: "now-playing".into(),
            },
            kind: "now-playing".into(),
            priority: 1,
            within_ms: 10_000,
            surface: Some(DECK),
        },
    });
    let clip = (said.iter())
        .find_map(|output| match output {
            Output::Effect(Effect::PlayClip { play, .. }) => Some(*play),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the clip is played alone: {said:?}"));
    report(&mut core, lullaby, Transport::Stopped);
    report(&mut core, clip, Transport::Playing);
    let again = report(&mut core, clip, Transport::Stopped);
    assert_eq!(
        requested(&again),
        Some((id(LULLABY), Some(slug("kids")))),
        "{again:?}"
    );
}

/// A session takes a source's account at its first request for an item of the source, not before: a queue whose
/// first entry is of a source without accounts, as a radio station is, takes the service's account at its first entry
/// of the service, in the mode active then, and keeps it.
#[test]
fn a_queue_of_two_sources_takes_each_account_at_its_first_entry() {
    let (mut core, home) = start_with_folder(with_evening());
    // The host names the second entry as the service's, and not the first.
    core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("service"),
            unsigned: Vec::new(),
            refuses: false,
            refused: Vec::new(),
            items: vec![id(TWO)],
        }],
    });
    let (one, _) = play_entry(&mut core, &home, "One");
    assert_eq!(core.session(&output()).unwrap().accounts, BTreeMap::new());
    core.step(evening());
    let ended = ends(&mut core, one);
    assert_eq!(
        requested(&ended),
        Some((id(TWO), Some(slug("family")))),
        "{ended:?}"
    );
    assert_eq!(
        core.session(&output()).unwrap().accounts,
        BTreeMap::from([(key("service"), slug("family"))])
    );
}

/// The setup of `document` with the folder of the service, as [`start_with_folder`] has it.
fn setup_with_folder(document: Json) -> Setup {
    let mut setup = setup(&config(document));
    let mut folder = track(FOLDER, "Songs", ItemType::Folder);
    (folder.forms, folder.has_children) = (Vec::new(), true);
    setup.items.push(folder);
    setup
}

/// A session forgets the account it took when a change of the configuration takes the account away: its next entry
/// takes the account its owner hears the source with now, and waits for that one's sign-in, rather than naming one
/// that no sign-in mends. A change that leaves the account there leaves it to the session.
#[test]
fn a_session_forgets_an_account_that_the_configuration_takes_away() {
    // Mia's account `kids` goes, and she hears the service with `teens` instead.
    let mut without_kids = with_folder();
    without_kids["sources"]["service"]["accounts"] =
        json!({ "family": { "label": "Family" }, "teens": {} });
    without_kids["profiles"]["mia"]["behaviours"] = json!({ "core.account.service": "teens" });
    let (mut core, home) = start_with_folder(with_folder());
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    core.step(Input::SetupChanged {
        setup: Box::new(setup_with_folder(without_kids.clone())),
    });
    let session = core.session(&output()).expect("the entry plays on");
    assert_eq!(session.accounts, BTreeMap::new());
    core.step(signed_out(&["teens"]));
    let ended = ends(&mut core, one);
    assert_eq!(refused(&ended), Some(&needs("teens")), "{ended:?}");

    let (mut core, home) = start_with_folder(with_folder());
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    core.step(Input::SetupChanged {
        setup: Box::new(setup_with_folder(without_kids)),
    });
    core.step(signed_out(&[]));
    let ended = ends(&mut core, one);
    assert_eq!(
        requested(&ended),
        Some((id(TWO), Some(slug("teens")))),
        "{ended:?}"
    );

    // Mia hears the service with the family's account from now on, and `kids` stays: her session keeps it.
    let mut with_kids = with_folder();
    with_kids["profiles"]["mia"]["behaviours"] = json!({ "core.account.service": "family" });
    let (mut core, home) = start_with_folder(with_folder());
    core.step(signed_out(&[]));
    let (one, _) = play_entry(&mut core, &home, "One");
    core.step(Input::SetupChanged {
        setup: Box::new(setup_with_folder(with_kids)),
    });
    core.step(signed_out(&[]));
    let ended = ends(&mut core, one);
    assert_eq!(
        requested(&ended),
        Some((id(TWO), Some(slug("kids")))),
        "{ended:?}"
    );
}

/// The favourite records of a step.
fn favourites_kept(outputs: &[Output]) -> Vec<Record> {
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
            } if collection == "favourites" => Some(Record {
                key: key.clone(),
                value: value.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// After a restart the host does not know where a favourite came from until its source lists it again; the favourite's
/// record says it, so that the item waits for the sign-in all the same. A record written before records named
/// sources names none, and waits for none.
#[test]
fn a_favourite_keeps_its_source_across_a_restart() {
    let (mut core, home) = start_with_folder(with_folder());
    core.step(signed_out(&[]));
    play_entry(&mut core, &home, "One");
    let marked = core.step(Input::SetFavourite {
        profile: key("mia"),
        item: id(ONE),
        favourite: true,
    });
    let records = favourites_kept(&marked);
    assert_eq!(records.len(), 1, "{marked:?}");
    let kept: Json = serde_json::from_slice(&records[0].value).unwrap();
    assert_eq!(kept["source"], json!("service"));
    // The story is of a source that asks for no sign-in: its record names none.
    let story = core.step(Input::SetFavourite {
        profile: key("mia"),
        item: id(STORY),
        favourite: true,
    });
    let kept: Json = serde_json::from_slice(&favourites_kept(&story)[0].value).unwrap();
    assert_eq!(kept.get("source"), None);

    // Restarted, with the entry on a key and a host that names none of the service's items.
    let mut document = with_folder();
    document["screens"]["home"]["placements"]["one"] =
        json!({ "order": 7, "item": ONE, "label": "One" });
    let (mut core, _) = start_with_folder(document);
    core.step(Input::Restored {
        collection: "favourites".into(),
        records,
    });
    let said = core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("service"),
            unsigned: vec![slug("kids")],
            refuses: false,
            refused: Vec::new(),
            items: Vec::new(),
        }],
    });
    let one = key_of(&said, "One");
    assert_eq!(
        badges(&said)[one],
        Some(BadgeKind::AuthorisationNeeded),
        "the favourite's record names its source"
    );
    let pressed = press(&mut core, one);
    assert_eq!(refused(&pressed), Some(&needs("kids")), "{pressed:?}");
    assert!(!played(&pressed), "{pressed:?}");
}

/// A source that refuses whatever account is asked for makes all its items wait, for everyone: it has no accounts in
/// the configuration, or reports as signed in an account that its service refuses.
#[test]
fn a_source_that_refuses_without_naming_an_account_makes_all_its_items_wait() {
    let config = config(document());
    let mut core = start(&config);
    let refusing = |source: &str, items: Vec<ItemId>| Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key(source),
            unsigned: Vec::new(),
            refuses: true,
            refused: Vec::new(),
            items,
        }],
    };
    // The files have no accounts at all.
    let said = core.step(refusing("files", vec![id(STORY)]));
    assert_eq!(
        badges(&said)[STORY_KEY],
        Some(BadgeKind::AuthorisationNeeded)
    );
    let story = press(&mut core, STORY_KEY);
    assert_eq!(
        refused(&story),
        Some(&Refusal::AuthorisationNeeded {
            source: key("files"),
            account: None,
        }),
        "{story:?}"
    );
    assert!(!played(&story), "{story:?}");
    // The service says that its accounts are signed in, and refuses: Mia and Dad both wait.
    let said = core.step(refusing("service", vec![id(LULLABY), id(JAZZ)]));
    assert_eq!(
        badges(&said)[LULLABY_KEY],
        Some(BadgeKind::AuthorisationNeeded)
    );
    assert_eq!(badges(&said)[STORY_KEY], None, "the files answer again");
    let dad = press(&mut core, DAD_KEY);
    assert_eq!(badges(&dad)[JAZZ_KEY], Some(BadgeKind::AuthorisationNeeded));
}

/// The account is chosen in the station's active mode: a mode's values are above the household's and the profile's
/// (rung 10 of ADR 0010), for the tile and for the press alike.
#[test]
fn a_mode_can_name_the_account() {
    let mut document = document();
    document["modes"] = json!({ "evening": {
        "name": "Evening",
        "behaviours": { "core.account.service": "family" }
    } });
    let config = config(document);
    let mut core = start(&config);
    let out = core.step(signed_out(&["kids"]));
    assert_eq!(
        badges(&out)[LULLABY_KEY],
        Some(BadgeKind::AuthorisationNeeded)
    );
    let evening = core.step(Input::StartMode {
        station: key("hall"),
        mode: key("evening"),
        end: jukelet_core::rules::ModeEnd::Never,
    });
    assert_eq!(badges(&evening)[LULLABY_KEY], None, "{evening:?}");
    let lullaby = press(&mut core, LULLABY_KEY);
    assert!(
        played(&lullaby) && refused(&lullaby).is_none(),
        "{lullaby:?}"
    );
}

/// An item that its source refuses for itself waits for a sign-in, whoever listens, and the source's other items do
/// not. A listener whose own account is signed out is told that account, as that is what to mend.
#[test]
fn an_item_the_source_refuses_for_itself_waits_alone() {
    let config = config(document());
    let mut core = start(&config);
    let said = core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("service"),
            unsigned: Vec::new(),
            refuses: false,
            refused: vec![id(LULLABY)],
            items: vec![id(LULLABY), id(JAZZ)],
        }],
    });
    assert_eq!(
        badges(&said)[..STORY_KEY],
        [Some(BadgeKind::AuthorisationNeeded), None]
    );
    let lullaby = press(&mut core, LULLABY_KEY);
    assert_eq!(
        refused(&lullaby),
        Some(&Refusal::AuthorisationNeeded {
            source: key("service"),
            account: None,
        }),
        "{lullaby:?}"
    );
    assert!(played(&press(&mut core, JAZZ_KEY)));

    // Mia's account is signed out as well: her refusal names it; Dad's names none.
    core.step(Input::Authorisation {
        sources: vec![SourceSignIns {
            source: key("service"),
            unsigned: vec![slug("kids")],
            refuses: false,
            refused: vec![id(LULLABY)],
            items: vec![id(LULLABY), id(JAZZ)],
        }],
    });
    let lullaby = press(&mut core, LULLABY_KEY);
    assert_eq!(refused(&lullaby), Some(&needs("kids")), "{lullaby:?}");
    let dad = press(&mut core, DAD_KEY);
    assert_eq!(
        badges(&dad)[..STORY_KEY],
        [Some(BadgeKind::AuthorisationNeeded), None]
    );
}

/// A folder of the service is listed for the account of whoever opens it (plugin contract 0.11): while that account
/// is not signed in, a press on the folder is refused as a press that plays is, and the source is not asked; another
/// profile, whose account is signed in, opens it.
#[test]
fn a_folder_is_not_entered_for_an_account_that_is_not_signed_in() {
    let (mut core, home) = start_with_folder(with_folder());
    let folder = key_of(&home, "Songs");
    core.step(signed_out(&["kids"]));

    let pressed = press(&mut core, folder);
    assert_eq!(refused(&pressed), Some(&needs("kids")), "{pressed:?}");
    assert!(
        !(pressed.iter())
            .any(|output| matches!(output, Output::Effect(Effect::ListEntries { .. }))),
        "{pressed:?}"
    );
    assert_eq!(
        tiles(&pressed)[folder].live,
        jukelet_domain::tile::Live::Refused
    );

    // Dad hears the service with the account `family`, which is signed in.
    switch(&mut core, "dad");
    let pressed = press(&mut core, folder);
    assert_eq!(
        pressed,
        [Output::Effect(Effect::ListEntries {
            surface: DECK,
            item: id(FOLDER),
        })]
    );
}

/// A key whose list the host says it waits for is busy, in that step, until the list opens or the press is refused
/// (ADR 0038); a press elsewhere meanwhile takes the mark away, as the list will not open then. A list that comes in
/// the step of the press is not waited for, and the key is not drawn busy.
#[test]
fn a_key_whose_list_is_awaited_is_busy_until_it_comes() {
    let started = || start_with_folder(with_folder());
    let (mut core, home) = started();
    let folder = key_of(&home, "Songs");
    let live = |outputs: &[Output]| tiles(outputs)[folder].live;
    let awaited = |core: &mut Core| {
        let pressed = press(core, folder);
        assert!(
            !(pressed.iter())
                .any(|output| matches!(output, Output::Effect(Effect::ShowTiles { .. }))),
            "nothing is drawn before the host says whether the list is there: {pressed:?}"
        );
        core.step(Input::ListAwaited { surface: DECK })
    };
    assert_eq!(live(&awaited(&mut core)), Live::Starting);
    // The list comes: it is shown, and no key of it is busy.
    let list = core.step(Input::EntriesListed {
        surface: DECK,
        item: id(FOLDER),
        entries: vec![track(ONE, "One", ItemType::Track)],
        released: Default::default(),
    });
    assert!(
        tiles(&list).iter().all(|tile| tile.live != Live::Starting),
        "{list:?}"
    );

    // Refused: the busy mark gives way to the refusal's.
    let (mut core, _) = started();
    assert_eq!(live(&awaited(&mut core)), Live::Starting);
    let refused = core.step(Input::EntriesNotListed {
        surface: DECK,
        item: id(FOLDER),
    });
    assert_eq!(live(&refused), Live::Refused);

    // Another key pressed meanwhile: the list will not open, and the mark goes.
    let (mut core, _) = started();
    assert_eq!(live(&awaited(&mut core)), Live::Starting);
    let elsewhere = press(&mut core, LULLABY_KEY);
    assert_ne!(live(&elsewhere), Live::Starting);
    // Said of a surface that waits for nothing, or after the list came, it marks nothing.
    let (mut core, _) = started();
    assert_eq!(core.step(Input::ListAwaited { surface: DECK }), []);
}

/// The host asks a source for the account of whoever the call is made for (plugin contract 0.11): the active
/// profile of the surface's station, in its active mode, or nobody in particular; and for the item, when the
/// configuration names an account for one.
#[test]
fn the_core_says_the_account_a_source_is_asked_for() {
    let mut document = with_folder();
    document["items"] = json!({ JAZZ: { "core.account.service": "kids" } });
    let (mut core, _) = start_with_folder(document);
    let service = key("service");

    // Mia is at the station: her account. Nobody in particular: the default account.
    assert_eq!(core.account(&service, Some(DECK), None), Some(slug("kids")));
    assert_eq!(core.account(&service, None, None), Some(slug("family")));
    assert_eq!(
        core.account(&service, None, Some(id(LULLABY))),
        Some(slug("family"))
    );
    // The album is heard with the account `kids`, whoever listens.
    assert_eq!(
        core.account(&service, None, Some(id(JAZZ))),
        Some(slug("kids"))
    );
    switch(&mut core, "dad");
    assert_eq!(
        core.account(&service, Some(DECK), None),
        Some(slug("family"))
    );
    assert_eq!(
        core.account(&service, Some(DECK), Some(id(JAZZ))),
        Some(slug("kids"))
    );
    // A source without accounts has none to ask for, and neither has a surface the core does not know.
    assert_eq!(core.account(&key("files"), Some(DECK), None), None);
    assert_eq!(core.account(&service, Some(SurfaceId(9)), None), None);
}

/// Two stations share a speaker, and a mode is active at one of them only: a press is refused, or not, by the account
/// that the mode of the station pressed names, which is the account its tiles show and the one its source is asked
/// for, not by the mode of whichever station the output has first. A configuration gives an output to one station
/// only, so this is the core's own rule, kept the same in both places.
#[test]
fn a_press_asks_for_the_account_of_the_station_it_is_made_at() {
    const DEN: SurfaceId = SurfaceId(2);
    let mut document = document();
    document["modes"] = json!({ "evening": {
        "name": "Evening",
        "behaviours": { "core.account.service": "family" }
    } });
    let config = config(document);
    // The configuration gives an output to one station; the core takes a setup with two all the same.
    let mut setup = setup(&config);
    let den = StationSetup::new(key("den"), setup.stations[0].profiles.clone(), output());
    setup.stations.push(den);
    let (mut core, _) = start_on(setup, 1);
    core.step(Input::SurfaceAttached {
        surface: DEN,
        grid: Grid::new(1, 5).unwrap(),
        name: "den".into(),
        station: key("den"),
    });
    core.step(signed_out(&["kids"]));
    // The mode is active at the station that the output does not have first.
    {
        let (with_mode, surface, other) = ("den", DEN, DECK);
        core.step(Input::StartMode {
            station: key(with_mode),
            mode: key("evening"),
            end: jukelet_core::rules::ModeEnd::Never,
        });
        let service = key("service");
        assert_eq!(
            core.account(&service, Some(surface), None),
            Some(slug("family"))
        );
        assert_eq!(
            core.account(&service, Some(other), None),
            Some(slug("kids"))
        );
        let there = core.step(Input::KeyPressed {
            surface: other,
            key: LULLABY_KEY,
        });
        assert_eq!(
            refused(&there),
            Some(&needs("kids")),
            "{with_mode}: {there:?}"
        );
        let here = core.step(Input::KeyPressed {
            surface,
            key: LULLABY_KEY,
        });
        assert!(
            played(&here) && refused(&here).is_none(),
            "{with_mode}: {here:?}"
        );
    }
}

/// The account the speaker is asked to stream the item with, as a step asked it.
fn streams_with(outputs: &[Output]) -> Option<Option<Slug>> {
    outputs.iter().find_map(|output| match output {
        Output::Effect(Effect::Play { account, .. }) => Some(account.clone()),
        _ => None,
    })
}

/// What plays streams with the account of the profile it belongs to (F-SRC-10, ADR 0014), whoever acts: a user's play
/// with that of the user's acting profile or of the household's profile, and a rule's play with that of its owner, not
/// of the profile active on the station, whose rules it is checked against.
#[test]
fn what_plays_streams_with_its_owner_s_account_whoever_acts() {
    let mut written = document();
    written["screens"]["home"]["placements"]["louder"] =
        json!({ "order": 6, "action": "volume.step", "with": { "by": 5 } });
    written["screens"]["home"]["placements"]["quieter"] =
        json!({ "order": 7, "action": "volume.step", "with": { "by": -5 } });
    written["rules"] = json!({
        "lullaby-of-the-household": {
            "scope": "household",
            "when": { "press": "home/louder" },
            "then": [ { "do": "play", "with": { "item": LULLABY, "profile": "household" } } ]
        },
        "lullaby-on-a-press": {
            "scope": "household",
            "when": { "press": "home/quieter" },
            "then": [ { "do": "play", "with": { "item": LULLABY } } ]
        }
    });
    let config = config(written);
    let (mut core, _) = start_on(setup(&config), 2);
    core.step(signed_out(&[]));
    let user = |profile: Option<&str>| jukelet_core::User {
        name: Some("anna".into()),
        profile: profile.map(key),
    };
    // Each play is made audible before the next, which a start still under way would drop.
    let play = |core: &mut Core, profile: Option<&str>| {
        let outputs = core.step(Input::PlayRequested {
            output: output(),
            item: id(LULLABY),
            user: user(profile),
        });
        let (play, _) = asked(&outputs).expect("the user's play is asked for");
        report(core, play, Transport::Playing);
        streams_with(&outputs)
    };
    assert_eq!(play(&mut core, Some("mia")), Some(Some(slug("kids"))));
    assert_eq!(play(&mut core, Some("dad")), Some(Some(slug("family"))));
    assert_eq!(play(&mut core, None), Some(Some(slug("family"))));
    // Mia is active. The rule that says `household` plays the lullaby for the household's profile, which hears the
    // service with the default account; the other, which a press set off and names no profile, plays it for Mia, with
    // hers.
    let rule = |core: &mut Core, key: usize| {
        let outputs = press(core, key);
        let (play, _) = asked(&outputs).expect("the rule's play is asked for");
        report(core, play, Transport::Playing);
        streams_with(&outputs)
    };
    assert_eq!(rule(&mut core, 5), Some(Some(slug("family"))));
    assert_eq!(rule(&mut core, 6), Some(Some(slug("kids"))));
}
