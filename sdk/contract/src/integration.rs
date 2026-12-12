//! The contract suite for integrations (contract 0.17, F-ACT-12).

use jukelet_plugin_api::api::Kind;
use jukelet_plugin_api::api::document::names;
use jukelet_plugin_api::host_api::HostApi;
use jukelet_plugin_api::integration::Integration;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Something an integration asked of the host, with the number the host gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub request: u64,
    pub kind: Kind,
    pub name: String,
    pub input: String,
}

/// The host's side of an integration for tests: a [`HostApi`] that numbers the requests from 1 and remembers them.
/// Clones share what they remember, so a test keeps one and hands the plugin another, also on another thread.
#[derive(Clone, Default)]
pub struct Asking {
    asked: Arc<Mutex<(u64, Vec<Asked>)>>,
}

impl Asking {
    pub fn new() -> Self {
        Self::default()
    }

    /// What was asked since the last call, in order.
    pub fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut self.asked().1)
    }

    /// What was asked. A panic while the lock was held leaves nothing half done: each change is a count and a push.
    fn asked(&self) -> MutexGuard<'_, (u64, Vec<Asked>)> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&mut self, kind: Kind, name: String, input: String) -> u64 {
        let mut asked = self.asked();
        asked.0 += 1;
        let request = asked.0;
        asked.1.push(Asked {
            request,
            kind,
            name,
            input,
        });
        request
    }
}

impl HostApi for Asking {
    fn command(&mut self, name: String, input: String) -> u64 {
        self.ask(Kind::Command, name, input)
    }

    fn query(&mut self, name: String, input: String) -> u64 {
        self.ask(Kind::Query, name, input)
    }
}

/// An integration under test, with what a suite needs around it.
pub trait Harness {
    fn integration(&mut self) -> &mut dyn Integration;

    /// What the integration asked of the host since the last call.
    fn asked(&mut self) -> Vec<Asked>;

    /// Lets the integration work until it has nothing more to do: polls it, as the node does at each step, and lets
    /// its service answer; a test with a real service waits.
    fn settle(&mut self);

    /// Makes the integration's service ask the node for something, as a person does in a home automation system's
    /// app, if the harness can: a simulator can; a harness of a real service without a person at hand returns
    /// `false`, as this default does.
    fn provoke(&mut self) -> bool {
        false
    }
}

/// An event of each kind the stream has, as the JSON a message carries in its `event`, with made-up keys.
pub const EVENTS: [&str; 3] = [
    r#"{"event":"surface-changed","surface":"made-up-deck","screen":{"screen":"home","name":"Home","rows":1,"columns":1,"page":0,"pages":1,"keys":[],"long-press-ms":600,"double-press-ms":300}}"#,
    r#"{"event":"playback-changed","playing":{"output":"made-up-speaker","now":null}}"#,
    r#"{"event":"profile-changed","profiles":{"station":"made-up-room","active":{"key":"family","name":"Family"},"default":"family","selectable":[{"key":"family","name":"Family"}]}}"#,
];

/// An event of a kind a later version of the API may add, which an integration of today passes over.
pub const UNKNOWN_EVENT: &str =
    r#"{"event":"something-new","with":{"what":"a later version adds"}}"#;

/// The answer of the API to a request the node refused, as the JSON an integration is answered.
pub const REFUSED: &str =
    r#"{"kind":"permission","message":"the suite refuses every request","reason":"made-up"}"#;

/// Takes an integration through its contract. The suite hands it made-up events and answers, and refuses whatever it
/// asks; a harness of a real service may let the integration pass them on to it.
///
/// What an integration must do:
///
/// - Take an event of each kind of the API's stream, and one of a kind it does not know, without failing.
/// - Ask only operations of the API, each by its name and of its kind: a command as a command, a query as a query;
///   with its input as JSON, and a query's as a JSON object.
/// - Take the answer to each request, an output or an error of the API, and an answer to a number it never asked,
///   without failing; and take its turn ([`Integration::poll`]) with nothing to do.
/// - Where the harness can make its service ask for something ([`Harness::provoke`]), ask the node for it.
pub fn check(harness: &mut dyn Harness) {
    let operations = names();
    harness.settle();
    let mut asked = harness.asked();

    for event in EVENTS.into_iter().chain([UNKNOWN_EVENT]) {
        harness.integration().changed(event.into());
        harness.settle();
        asked.extend(harness.asked());
    }
    harness.integration().poll();
    asked.extend(harness.asked());
    check_asked(&operations, &asked);
    answer_all(harness, &asked);

    // An answer to a number it never asked is passed over.
    harness
        .integration()
        .answered(u64::MAX, Err(REFUSED.into()));
    harness.integration().answered(0, Ok("null".into()));
    harness.settle();
    let asked = harness.asked();
    check_asked(&operations, &asked);
    answer_all(harness, &asked);

    if harness.provoke() {
        harness.settle();
        let asked = harness.asked();
        assert!(
            !asked.is_empty(),
            "the integration asks the node for what its service asked"
        );
        check_asked(&operations, &asked);
        answer_all(harness, &asked);
    }
}

/// Fails unless every request names an operation of the API of its kind, with JSON as its input.
fn check_asked(operations: &[(&str, Kind)], asked: &[Asked]) {
    for Asked {
        request,
        kind,
        name,
        input,
    } in asked
    {
        let of = |wanted: Kind| match wanted {
            Kind::Command => "command",
            Kind::Query => "query",
        };
        assert!(
            operations
                .iter()
                .any(|(operation, its)| operation == name && its == kind),
            "request {request} asks the {} '{name}', which the API does not have",
            of(*kind)
        );
        let parsed: serde_json::Value = serde_json::from_str(input).unwrap_or_else(|error| {
            panic!("request {request} ('{name}') has an input that is not JSON: {error}")
        });
        if *kind == Kind::Query {
            assert!(
                parsed.is_object(),
                "request {request} ('{name}') gives a query's fields as something other than a JSON object"
            );
        }
    }
}

/// How many rounds of answers the suite gives an integration that asks again when it is answered.
const ROUNDS: usize = 8;

/// Answers every request, the first with nothing and each other refused, and lets the integration take the answers;
/// what it asks then is checked and answered the same way, for a few rounds.
fn answer_all(harness: &mut dyn Harness, asked: &[Asked]) {
    let operations = names();
    let mut asked = asked.to_vec();
    for _ in 0..ROUNDS {
        if asked.is_empty() {
            return;
        }
        for (index, asked) in asked.iter().enumerate() {
            let answer = match index {
                0 => Ok("null".into()),
                _ => Err(REFUSED.into()),
            };
            harness.integration().answered(asked.request, answer);
        }
        harness.settle();
        asked = harness.asked();
        check_asked(&operations, &asked);
    }
    assert!(
        asked.is_empty(),
        "the integration asks again whenever it is answered, {ROUNDS} rounds on: {asked:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use jukelet_plugin_api::api::stream::Event;

    #[test]
    fn the_suite_hands_events_of_the_api() {
        for event in EVENTS {
            serde_json::from_str::<Event>(event).unwrap_or_else(|error| panic!("{event}: {error}"));
        }
        assert!(serde_json::from_str::<Event>(UNKNOWN_EVENT).is_err());
        serde_json::from_str::<jukelet_plugin_api::api::error::Error>(REFUSED).unwrap();
    }
}
