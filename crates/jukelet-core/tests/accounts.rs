//! Source accounts (F-SRC-10; row B1 of 0.4): a source's configuration names its accounts, and the behaviour
//! `core.account.<source>` says which of them a listener hears the source with.

use jukelet_core::behaviour::{BehaviourKey, Context, Place, Value};
use jukelet_core::config::{Config, validate};
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::playback::{Encoding, Form, Scheme};
use serde_json::{Value as Json, json};

const LULLABY: &str = "itm_0000000000000000000000001a";
const JAZZ: &str = "itm_0000000000000000000000001b";
const STORY: &str = "itm_0000000000000000000000000c";
const GONE: &str = "itm_0000000000000000000000000d";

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
