//! What of the configuration a caller of the API is not shown (F-CFG-6, threat model 4.8 and 4.9): what can grant
//! access, and the keys of the profiles it may not be told of.
//!
//! Secrets are kept apart from the configuration and named in it as `{ secret: <name> }`, but nothing stops a person
//! from writing one into a document: a password in a plugin's settings, a token in an address or a header. So what
//! `config.get` answers is the configuration with these values left out, each by a rule of what it is, not by a guess
//! of the household's:
//!
//! - a text value of a header of an HTTP request (`http-requests.<key>.headers.<name>`), where credentials go;
//! - every value of a member whose name says it holds a password, a token, a secret, a credential or a private or API
//!   key, as a plugin's `password` or `client-secret`, unless it is a map that names a secret;
//! - of every address in a text, what the node's log leaves out of it ([`jukelet_plugin_api::log::text`]): the name
//!   and password before its host, its query and fragment, and a segment of its path that looks like a token;
//! - a text that is the key of a profile the caller may not be told of, which reads `private`, as a device shows it.
//!
//! A secret written plainly elsewhere, as in a request's body or under a member named otherwise, is not recognised,
//! as the log does not recognise it.

use jukelet_plugin_api::log;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// What stands for a value that can grant access, as the node's log writes it.
pub const SECRET: &str = "[secret]";

/// What stands for the key of a profile the caller may not be told of, as a device shows it.
pub const PRIVATE: &str = "private";

/// Parts of the name of a member that holds what grants access, in lower case.
const CREDENTIAL_NAMES: [&str; 9] = [
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "credential",
    "api-key",
    "apikey",
    "private-key",
];

/// Whether a member of this name holds what grants access.
fn credential(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('_', "-");
    name == "authorization" || CREDENTIAL_NAMES.iter().any(|part| name.contains(part))
}

/// Whether a value names a secret, `{ secret: <name> }`, which is no secret itself.
fn names_a_secret(value: &Value) -> bool {
    matches!(value, Value::Object(map) if map.len() == 1 && map.get("secret").is_some_and(Value::is_string))
}

/// Leaves out of `document` what the rules of this module say, in place, and puts the path of each value it changed
/// into `withheld`. `hidden` are the keys of the profiles the caller may not be told of.
pub fn withhold(
    document: &mut Map<String, Value>,
    hidden: &BTreeSet<String>,
    withheld: &mut Vec<Vec<String>>,
) {
    let mut path = Vec::new();
    for (key, value) in document.iter_mut() {
        path.push(key.clone());
        walk(value, &mut path, false, hidden, withheld);
        path.pop();
    }
}

fn walk(
    value: &mut Value,
    path: &mut Vec<String>,
    secret: bool,
    hidden: &BTreeSet<String>,
    withheld: &mut Vec<Vec<String>>,
) {
    if names_a_secret(value) {
        return;
    }
    let header = matches!(path.as_slice(), [requests, _, headers, _]
        if requests == "http-requests" && headers == "headers");
    match value {
        Value::Object(map) => {
            for (key, value) in map.iter_mut() {
                let below = secret || credential(key);
                path.push(key.clone());
                walk(value, path, below, hidden, withheld);
                path.pop();
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter_mut().enumerate() {
                path.push(index.to_string());
                walk(value, path, secret, hidden, withheld);
                path.pop();
            }
        }
        // Whether something is on grants nothing.
        Value::Null | Value::Bool(_) => {}
        Value::String(_) | Value::Number(_) if secret || header => {
            *value = Value::String(SECRET.into());
            withheld.push(path.clone());
        }
        Value::String(text) => {
            let shown = match hidden.contains(text.as_str()) {
                true => PRIVATE.to_owned(),
                false => log::text(text),
            };
            if shown != *text {
                *text = shown;
                withheld.push(path.clone());
            }
        }
        Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn withheld(document: Value, hidden: &[&str]) -> (Value, Vec<String>) {
        let Value::Object(mut document) = document else {
            panic!("a document is a map")
        };
        let hidden = hidden.iter().map(|key| (*key).to_owned()).collect();
        let mut paths = Vec::new();
        withhold(&mut document, &hidden, &mut paths);
        let paths = paths.into_iter().map(|path| path.join(".")).collect();
        (Value::Object(document), paths)
    }

    #[test]
    fn what_grants_access_is_left_out_and_said() {
        let (shown, paths) = withheld(
            json!({
                "http-requests": { "lights-off": {
                    "method": "POST",
                    "url": "https://hub.example/api/webhook/lights?token=made-up-token-1234",
                    "headers": {
                        "Authorization": "Bearer made-up-0123456789",
                        "X-Api-Key": { "secret": "hub-key" },
                    },
                    "body": "{\"state\":\"off\"}",
                } },
                "integrations": { "mqtt": {
                    "plugin": "mqtt",
                    "settings": {
                        "broker": "mqtt://jukelet:hunter2@broker.example:1883",
                        "user": "jukelet",
                        "password": "hunter2",
                    },
                } },
                "sources": { "spotify": {
                    "plugin": "spotify",
                    "settings": { "client-id": "0123456789abcdef", "client-secret": { "secret": "spotify" } },
                } },
                "outputs": { "kitchen": { "plugin": "made-up", "settings": { "api_token": 1234, "tokens": ["a", "b"] } } },
            }),
            &[],
        );
        assert_eq!(
            shown,
            json!({
                "http-requests": { "lights-off": {
                    "method": "POST",
                    "url": "https://hub.example/api/webhook/lights?…",
                    "headers": { "Authorization": SECRET, "X-Api-Key": { "secret": "hub-key" } },
                    "body": "{\"state\":\"off\"}",
                } },
                "integrations": { "mqtt": {
                    "plugin": "mqtt",
                    "settings": {
                        "broker": "mqtt://…@broker.example:1883",
                        "user": "jukelet",
                        "password": SECRET,
                    },
                } },
                "sources": { "spotify": {
                    "plugin": "spotify",
                    "settings": { "client-id": "0123456789abcdef", "client-secret": { "secret": "spotify" } },
                } },
                "outputs": { "kitchen": { "plugin": "made-up", "settings": { "api_token": SECRET, "tokens": [SECRET, SECRET] } } },
            })
        );
        let mut paths = paths;
        paths.sort();
        assert_eq!(
            paths,
            [
                "http-requests.lights-off.headers.Authorization",
                "http-requests.lights-off.url",
                "integrations.mqtt.settings.broker",
                "integrations.mqtt.settings.password",
                "outputs.kitchen.settings.api_token",
                "outputs.kitchen.settings.tokens.0",
                "outputs.kitchen.settings.tokens.1",
            ]
        );
    }

    #[test]
    fn a_profile_that_may_not_be_told_of_reads_private() {
        let (shown, paths) = withheld(
            json!({ "rules": { "quiet": { "if": { "profile": "ola" } }, "loud": { "if": { "profile": "sam" } } } }),
            &["ola"],
        );
        assert_eq!(shown["rules"]["quiet"]["if"]["profile"], PRIVATE);
        assert_eq!(shown["rules"]["loud"]["if"]["profile"], "sam");
        assert_eq!(paths, ["rules.quiet.if.profile"]);
    }

    #[test]
    fn what_grants_nothing_is_shown_as_written() {
        let document = json!({
            "screens": { "stories": { "name": "Stories", "placements": { "radio": { "label": "Radio" } } } },
            "items": { "rain": { "source": "radio", "uri": "https://radio.example/live.aac" } },
            "household": { "configuration-history": true, "timezone": "Europe/Warsaw" },
        });
        let (shown, paths) = withheld(document.clone(), &["ola"]);
        assert_eq!(shown, document);
        assert!(paths.is_empty());
    }
}
