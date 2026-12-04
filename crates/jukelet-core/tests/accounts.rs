//! Source accounts and the state "authorisation needed" (F-SRC-9, F-SRC-10; row B1 of 0.4): a source's configuration
//! names its accounts, the behaviour `core.account.<source>` says which of them a listener hears the source with, and
//! while that account is not signed in the tiles of the source's items show the badge and a press on one is refused at
//! once. Everything else plays as before, and the badge goes when the account is signed in again.

use jukelet_core::behaviour::{BehaviourKey, Context, Place, Value};
use jukelet_core::config::{Config, validate};
use jukelet_core::rule_log::Reason;
use jukelet_core::{
    Core, Effect, Event, Input, NeedsSignIn, Output, Refusal, Setup, StationSetup, SurfaceId,
};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Encoding, Form, Scheme};
use jukelet_domain::tile::{Badge, BadgeKind, Corner, Tile};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const LULLABY: &str = "itm_0000000000000000000000001a";
const JAZZ: &str = "itm_0000000000000000000000001b";
const STORY: &str = "itm_0000000000000000000000000c";
const GONE: &str = "itm_0000000000000000000000000d";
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

/// A node with its speaker and its deck attached; the lullaby and the album of jazz are the service's, the story a
/// file, and the fourth key names an item of the service that the node was not given.
fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: config.stations[0].key.clone(),
            profiles: config.stations[0].profiles.clone(),
            output: output(),
            light: None,
        }],
        screens: config.screens.clone(),
        items: vec![
            track(LULLABY, "Lullaby", ItemType::Track),
            track(JAZZ, "Jazz", ItemType::Album),
            track(STORY, "Story", ItemType::File),
        ],
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        modes: Vec::new(),
        rules: config.rules.clone(),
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
    core
}

/// The host says that these accounts of the service are not signed in.
fn signed_out(accounts: &[&str]) -> Input {
    Input::Authorisation {
        needed: match accounts {
            [] => Vec::new(),
            accounts => vec![NeedsSignIn {
                source: key("service"),
                accounts: accounts.iter().map(|account| slug(account)).collect(),
                items: vec![id(LULLABY), id(JAZZ), id(GONE)],
            }],
        },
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
                account: slug("kids"),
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
            Some(Refusal::AuthorisationNeeded { account, .. }) if *account == slug("family")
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
        needed: vec![NeedsSignIn {
            source: key("files"),
            accounts: vec![slug("kids")],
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
