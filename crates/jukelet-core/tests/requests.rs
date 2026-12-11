//! HTTP actions (F-ACT-4, row C2 of the plan for 0.3, D45): the configuration's `http-requests`, each with its method,
//! URL, headers and body, any of them but the method a secret by name; a rule's `http.request` asks the host to send
//! one, and the core says what came of it.
//!
//! And incoming webhooks: a rule with `when: { webhook: <name> }` fires on every station it binds when the host says
//! the webhook of that name was called.

use jukelet_core::config::{Config, Problem, validate};
use jukelet_core::request::{Method, Request, Value};
use jukelet_core::rule_log::{self, Entry, What};
use jukelet_core::storage::Write;
use jukelet_core::time::Reading;
use jukelet_core::{
    Core, Effect, Event, Input, Output, RequestOutcome, Setup, StationSetup, SurfaceId,
};
use jukelet_domain::id::ConfigKey;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, Scheme};
use serde_json::{Value as Json, json};

const DECK: SurfaceId = SurfaceId(1);
const SONG: &str = "itm_0000000000000000000000000b";

fn key(text: &str) -> ConfigKey {
    text.parse().unwrap()
}

/// Mia's station with one key of a song; `requests` and `rules` as given.
fn document(requests: Json, rules: Json) -> Json {
    json!({
        "schema": 1,
        "outputs": { "speaker": { "plugin": "simulated-output" } },
        "stations": { "hall": { "output": "speaker/one", "default-profile": "mia" } },
        "profiles": { "mia": { "name": "Mia", "home": "home" } },
        "screens": { "home": { "name": "Home", "placements": { "song": { "order": 1, "item": SONG } } } },
        "http-requests": requests,
        "rules": rules
    })
}

fn lights() -> Json {
    json!({
        "lights-off": {
            "method": "POST",
            "url": "http://lights.example:8123/api/services/light/turn_off",
            "headers": {
                "Authorization": { "secret": "lights-token" },
                "Content-Type": "application/json"
            },
            "body": "{\"entity_id\": \"light.kids_room\"}"
        }
    })
}

fn on_song() -> Json {
    json!({
        "lights-with-the-song": {
            "scope": "household",
            "when": { "press": "home/song" },
            "then": [ { "do": "http.request", "with": { "request": "lights-off" } } ]
        }
    })
}

fn config(requests: Json, rules: Json) -> Config {
    validate(&serde_json::from_value(document(requests, rules)).unwrap())
        .expect("the document is valid")
}

fn problems(requests: Json, rules: Json) -> Vec<(String, String)> {
    match serde_json::from_value(document(requests, rules)) {
        Err(error) => vec![(String::new(), error.to_string())],
        Ok(document) => match validate(&document) {
            Ok(_) => Vec::new(),
            Err(problems) => (problems.into_iter())
                .map(|Problem { path, message }| (path, message))
                .collect(),
        },
    }
}

fn start(config: &Config) -> Core {
    let mut core = Core::new(Setup {
        stations: vec![StationSetup {
            key: key("hall"),
            profiles: config.stations[0].profiles.clone(),
            output: key("speaker/one"),
            light: None,
        }],
        screens: config.screens.clone(),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    core.step(Input::OutputAttached {
        output: key("speaker/one"),
        accepts: Accepts {
            schemes: vec![Scheme::Http],
            ..Accepts::default()
        },
    });
    core.step(Input::SurfaceAttached {
        surface: DECK,
        grid: Grid::new(1, 1).unwrap(),
        name: "deck".into(),
        station: key("hall"),
    });
    core
}

#[test]
fn a_request_is_read_with_its_secrets_by_name() {
    let config = config(lights(), json!({}));
    assert_eq!(
        config.requests.get(&key("lights-off")),
        Some(&Request {
            method: Method::Post,
            url: Value::Text("http://lights.example:8123/api/services/light/turn_off".into()),
            headers: vec![
                (
                    "Authorization".into(),
                    Value::Secret("lights-token".parse().unwrap())
                ),
                (
                    "Content-Type".into(),
                    Value::Text("application/json".into())
                ),
            ],
            body: Some(Value::Text("{\"entity_id\": \"light.kids_room\"}".into())),
        })
    );
}

/// A press that sets the rule off asks the host to send the request, after the press is handled, and what the host
/// says came of it is said again by the core.
#[test]
fn a_rule_asks_the_host_to_send_its_request_and_hears_what_came_of_it() {
    let config = config(lights(), on_song());
    let mut core = start(&config);
    let outputs = core.step(Input::KeyPressed {
        surface: DECK,
        key: 0,
    });
    let asked: Vec<&Effect> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(effect @ Effect::SendRequest { .. }) => Some(effect),
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [&Effect::SendRequest {
            rule: Some(key("lights-with-the-song")),
            station: key("hall"),
            request: key("lights-off"),
        }]
    );
    let outcome = RequestOutcome::Answered { status: 200 };
    let outputs = core.step(Input::RequestDone {
        rule: Some(key("lights-with-the-song")),
        station: key("hall"),
        request: key("lights-off"),
        outcome: outcome.clone(),
    });
    assert_eq!(
        outputs[0],
        Output::Event(Event::HttpRequestDone {
            rule: Some(key("lights-with-the-song")),
            station: key("hall"),
            request: key("lights-off"),
            outcome: outcome.clone(),
        })
    );
    // The rule log keeps it too (F-RULE-6), in the form the API serves it in.
    assert_eq!(
        serde_json::to_value(What::RequestDone {
            rule: key("bell"),
            station: key("hall"),
            request: key("lights-off"),
            outcome: RequestOutcome::Failed {
                reason: "io: connection refused".into()
            },
        })
        .unwrap(),
        json!({ "kind": "request-done", "rule": "bell", "station": "hall", "request": "lights-off",
                "outcome": { "result": "failed", "reason": "io: connection refused" } })
    );
    let logged: Vec<Entry> = (outputs.iter())
        .filter_map(|output| match output {
            Output::Effect(Effect::Store { batch }) => Some(batch),
            _ => None,
        })
        .flatten()
        .filter_map(|write| match write {
            Write::Append { journal, entry } if journal == rule_log::JOURNAL => {
                Some(serde_json::from_slice(entry).expect("an entry of the rule log"))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        logged.iter().map(|entry| &entry.what).collect::<Vec<_>>(),
        [&What::RequestDone {
            rule: key("lights-with-the-song"),
            station: key("hall"),
            request: key("lights-off"),
            outcome,
        }]
    );
}

#[test]
fn what_a_request_may_not_be_is_refused_where_it_is_written() {
    let wrong = json!({
        "a": { "method": "post", "url": "http://lights.example/" },
        "b": { "method": "GET", "url": "ftp://files.example/" },
        "c": { "method": "GET", "url": "http://lights.example/", "headers": { "Host": "other.example" } },
        "d": { "method": "GET", "url": "http://lights.example/", "headers": { "X-Two": "a\nb" } },
        "e": { "method": "GET", "url": "http://lights.example/", "body": "x" },
        "f": { "method": "GET", "url": { "secret": "Not A Name" } },
        "g": { "method": "GET", "url": "http://lights.example/", "headers": { "Bad Name": "x" } },
        "h": { "method": "GET", "url": "http://lights.example/", "headers": { "X-Key": "a", "x-key": "b" } }
    });
    let found = problems(wrong, json!({}));
    let paths: Vec<&str> = found.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "http-requests.a.method",
            "http-requests.b.url",
            "http-requests.c.headers.Host",
            "http-requests.d.headers.X-Two",
            "http-requests.e.body",
            "http-requests.f.url.secret",
            "http-requests.g.headers.Bad Name",
            "http-requests.h.headers.x-key",
        ],
        "{found:?}"
    );
}

#[test]
fn a_rule_sends_only_a_request_of_the_configuration() {
    let rule = |with: Json| {
        json!({ "r": { "scope": "household", "when": { "press": "home/song" },
            "then": [ { "do": "http.request", "with": with } ] } })
    };
    assert_eq!(
        problems(lights(), rule(json!({ "request": "other" }))),
        [(
            "rules.r.then.0.with.request".into(),
            "there is no request 'other' in http-requests".into()
        )]
    );
    assert_eq!(
        problems(lights(), rule(json!({}))),
        [(
            "rules.r.then.0.with".into(),
            "`http.request` needs `request` in `with`".into()
        )]
    );
}

/// A household rule that fires on two stations at once sends its request once.
#[test]
fn a_rule_that_fires_on_two_stations_sends_its_request_once() {
    let mut document = document(
        lights(),
        json!({
            "lights-at-eight": {
                "scope": "household",
                "when": { "time": "20:00" },
                "then": [ { "do": "http.request", "with": { "request": "lights-off" } } ]
            }
        }),
    );
    document["outputs"]["kitchen"] = json!({ "plugin": "simulated-output" });
    document["stations"]["kitchen"] = json!({ "output": "kitchen/one", "default-profile": "mia" });
    let config = validate(&serde_json::from_value(document).unwrap()).expect("valid");
    let mut core = Core::new(Setup {
        stations: (config.stations.iter())
            .map(|station| StationSetup {
                key: station.key.clone(),
                profiles: station.profiles.clone(),
                output: key(&format!("{}/{}", station.output, station.device)),
                light: None,
            })
            .collect(),
        screens: config.screens.clone(),
        items: Vec::new(),
        transformers: Vec::new(),
        behaviours: config.behaviours.clone(),
        household_slots: config.household_slots.clone(),
        finished_rule: config.finished_rule,
        gestures: config.gestures,
        series: Vec::new(),
        collections: Vec::new(),
        trees: Vec::new(),
        rules: config.rules.clone(),
        modes: Vec::new(),
        output_accounts: Default::default(),
    });
    // 19:59 and then 20:00 in a household an hour ahead of UTC.
    const AT_1959: u64 = 1_796_324_340_000;
    let read = |unix_ms: u64| Input::ClockRead {
        reading: Reading {
            running_ms: unix_ms - AT_1959 + 1_000,
            unix_ms,
            synchronised: true,
            offset_s: 3600,
        },
    };
    core.step(read(AT_1959));
    let outputs = core.step(read(AT_1959 + 60_000));
    let fired = (outputs.iter())
        .filter(|output| matches!(output, Output::Event(Event::RuleFired { .. })))
        .count();
    let sent = (outputs.iter())
        .filter(|output| matches!(output, Output::Effect(Effect::SendRequest { .. })))
        .count();
    assert_eq!((fired, sent), (2, 1));
}

fn on_bell() -> Json {
    json!({
        "lights-with-the-bell": {
            "scope": "household",
            "when": { "webhook": "door-bell" },
            "then": [ { "do": "http.request", "with": { "request": "lights-off" } } ]
        }
    })
}

/// A webhook called sets off the rules it triggers, once each; another webhook sets off none of them.
#[test]
fn a_webhook_called_sets_off_its_rules() {
    let config = config(lights(), on_bell());
    let mut core = start(&config);
    let outputs = core.step(Input::WebhookCalled {
        hook: "other-hook".parse().unwrap(),
    });
    assert_eq!(
        outputs,
        [Output::Event(Event::WebhookCalled {
            hook: "other-hook".parse().unwrap()
        })]
    );
    let outputs = core.step(Input::WebhookCalled {
        hook: "door-bell".parse().unwrap(),
    });
    assert!(outputs.contains(&Output::Event(Event::RuleFired {
        rule: key("lights-with-the-bell"),
        station: key("hall"),
    })));
    let asked = (outputs.iter())
        .filter(|output| matches!(output, Output::Effect(Effect::SendRequest { .. })))
        .count();
    assert_eq!(asked, 1);
}

#[test]
fn a_webhook_is_named_by_one_word_and_is_a_trigger_of_its_own() {
    let rules = |when: Json| json!({ "bell": { "scope": "household", "when": when, "then": [ { "do": "playback.stop" } ] } });
    assert_eq!(
        problems(lights(), rules(json!({ "webhook": "Door Bell" }))),
        [(
            "rules.bell.when.webhook".into(),
            "a webhook is named by one lower-case word; found 'Door Bell'".into()
        )]
    );
    let found = problems(
        lights(),
        rules(json!({ "webhook": "bell", "timer": "nap" })),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "rules.bell.when");
}
