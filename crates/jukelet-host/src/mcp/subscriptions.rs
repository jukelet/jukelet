//! What an assistant is told of its own accord: that what an output plays changed (F-MCP-4).
//!
//! A client asks to be told with `resources/subscribe` of the revisions with `initialize`, or with
//! `subscriptions/listen` of 2026-07-28, naming the resource of `playback.now-playing` for an output,
//! `jukelet://queries/playback.now-playing?output=<output>`. When the output's playback changes, as the node's event
//! stream says, the client is sent `notifications/resources/updated` with that address alone, and reads the resource
//! again, which every guard of a read holds: a notice names no profile, no item and nothing that plays, so it tells a
//! client nothing of a private profile's session that a read would not.
//!
//! This module keeps what is watched; the transport follows the node's stream and sends the notices: `jukelet mcp`
//! on standard output, the node over Streamable HTTP on the event stream that answers `subscriptions/listen`.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// The notice that a resource changed.
pub const UPDATED: &str = "notifications/resources/updated";

/// The notice that a listen is taken, which comes before any other of it.
pub const ACKNOWLEDGED: &str = "notifications/subscriptions/acknowledged";

/// The key of `_meta` that names the listen a notice belongs to.
pub const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";

/// The most resources a client watches at once: by `resources/subscribe` all told, and by one listen.
pub const AT_MOST: usize = 64;

/// The query whose resource is watched, by its output.
const WATCHED_QUERY: &str = "playback.now-playing";

/// The output whose playback `uri` is, if it is the resource of `playback.now-playing` with its one field `output`.
pub fn output_of(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix(super::catalogue::RESOURCES)?;
    let fields = rest.strip_prefix(WATCHED_QUERY)?.strip_prefix('?')?;
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(fields).ok()?;
    match pairs.as_slice() {
        [(field, output)] if field == "output" && !output.is_empty() => Some(output.clone()),
        _ => None,
    }
}

/// The resource of what `output` plays, as a client is told of it where it named none itself.
pub fn uri_of(output: &str) -> String {
    let fields = serde_urlencoded::to_string([("output", output)]).unwrap_or_default();
    format!("{}{WATCHED_QUERY}?{fields}", super::catalogue::RESOURCES)
}

/// What one client watches: each resource by the address it gave, and the output it is of.
#[derive(Debug, Default)]
pub struct Watched {
    /// By `resources/subscribe`, of the revisions with `initialize`.
    subscribed: BTreeMap<String, String>,
    /// By `subscriptions/listen`, each by the id of its request, in the order they came.
    listens: Vec<(Value, BTreeMap<String, String>)>,
}

/// What a client watches, shared by the server that takes its requests and what follows the node's stream for it.
pub type Shared = Arc<Mutex<Watched>>;

impl Watched {
    /// Watches `uri`, of `output`, for `resources/subscribe`; false where as many are watched as may be.
    pub fn subscribe(&mut self, uri: &str, output: String) -> bool {
        if !self.subscribed.contains_key(uri) && self.subscribed.len() >= AT_MOST {
            return false;
        }
        self.subscribed.insert(uri.to_owned(), output);
        true
    }

    /// Watches `uri` no longer for `resources/subscribe`.
    pub fn unsubscribe(&mut self, uri: &str) {
        self.subscribed.remove(uri);
    }

    /// Takes a listen of the request `id`, watching `resources`, each address with its output; one of the same id
    /// is replaced.
    pub fn listen(&mut self, id: &Value, resources: BTreeMap<String, String>) {
        self.cancel(id);
        self.listens.push((id.clone(), resources));
    }

    /// Ends the listen of the request `id`, if there is one; whether there was.
    pub fn cancel(&mut self, id: &Value) -> bool {
        let before = self.listens.len();
        self.listens.retain(|(listening, _)| listening != id);
        self.listens.len() != before
    }

    /// The ids of the listens, in the order they came.
    pub fn listens(&self) -> Vec<Value> {
        self.listens.iter().map(|(id, _)| id.clone()).collect()
    }

    /// The outputs whose playback is watched.
    pub fn outputs(&self) -> BTreeSet<String> {
        (self.subscribed.values())
            .chain(
                self.listens
                    .iter()
                    .flat_map(|(_, watched)| watched.values()),
            )
            .cloned()
            .collect()
    }

    /// Whether nothing is watched.
    pub fn is_empty(&self) -> bool {
        self.subscribed.is_empty() && self.listens.is_empty()
    }

    /// The notices to send now that what `output` plays changed: one for each resource of it that is watched, each
    /// in its listen's words or in those of `resources/subscribe`.
    pub fn changed(&self, output: &str) -> Vec<Value> {
        let mut notices = Vec::new();
        for (uri, watched) in &self.subscribed {
            if watched == output {
                notices.push(notice(json!({ "uri": uri })));
            }
        }
        for (id, resources) in &self.listens {
            for (uri, watched) in resources {
                if watched == output {
                    let params = json!({ "_meta": { SUBSCRIPTION_ID: id }, "uri": uri });
                    notices.push(notice(params));
                }
            }
        }
        notices
    }
}

/// A notification of the server with `params`, that a resource changed.
fn notice(params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": UPDATED, "params": params })
}

/// The notice that the listen of the request `id` is taken, with the resources it watches.
pub fn acknowledged(id: &Value, resources: &BTreeMap<String, String>) -> Value {
    let uris: Vec<&String> = resources.keys().collect();
    json!({
        "jsonrpc": "2.0",
        "method": ACKNOWLEDGED,
        "params": {
            "_meta": { SUBSCRIPTION_ID: id },
            "notifications": { "resourceSubscriptions": uris },
        },
    })
}

/// The answer to the request of a listen that the server ends of its own accord, as when the caller it was opened as
/// may no longer read: the listen ended, not the connection.
pub fn ended(id: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "resultType": "complete", "_meta": { SUBSCRIPTION_ID: id } },
    })
}

/// What an output plays, as each change of it is told: the last state told of each output, so that a change is told
/// once and the state a stream gives when it is subscribed to, or again after it was lost, is told only where it
/// differs from what was told before.
#[derive(Debug, Default)]
pub struct Played(BTreeMap<String, Value>);

impl Played {
    /// Whether `playing`, the playback of `output` as the stream gives it, is a change to tell: it differs from the
    /// last state of `output` taken, which is not a change where none was taken yet.
    pub fn changed(&mut self, output: &str, playing: Value) -> bool {
        match self.0.insert(output.to_owned(), playing.clone()) {
            Some(before) => before != playing,
            None => false,
        }
    }

    /// Forgets the outputs no longer watched, so that one watched again starts anew.
    pub fn keep_only(&mut self, outputs: &BTreeSet<String>) {
        self.0.retain(|output, _| outputs.contains(output));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_playback_of_an_output_is_watched() {
        let uri = "jukelet://queries/playback.now-playing?output=browser%2Ftab";
        assert_eq!(output_of(uri).as_deref(), Some("browser/tab"));
        assert_eq!(
            output_of("jukelet://queries/playback.now-playing?output=browser/tab").as_deref(),
            Some("browser/tab")
        );
        for not in [
            "jukelet://queries/playback.now-playing",
            "jukelet://queries/playback.now-playing?",
            "jukelet://queries/playback.now-playing?output=",
            "jukelet://queries/playback.now-playing?output=a&output=b",
            "jukelet://queries/playback.now-playing?station=demo",
            "jukelet://queries/station.profile?station=demo",
            "jukelet://queries/node.overview",
            "file:///playback.now-playing?output=a",
        ] {
            assert_eq!(output_of(not), None, "{not}");
        }
        assert_eq!(
            output_of(&uri_of("browser/tab")).as_deref(),
            Some("browser/tab")
        );
    }

    #[test]
    fn a_change_is_told_to_each_that_watches_it_in_its_own_words() {
        let mut watched = Watched::default();
        let tab = "jukelet://queries/playback.now-playing?output=browser/tab";
        let kitchen = "jukelet://queries/playback.now-playing?output=speaker/kitchen";
        assert!(watched.subscribe(tab, "browser/tab".into()));
        let resources = BTreeMap::from([
            (tab.to_owned(), "browser/tab".to_owned()),
            (kitchen.to_owned(), "speaker/kitchen".to_owned()),
        ]);
        watched.listen(&json!(7), resources.clone());
        assert_eq!(
            watched.outputs(),
            BTreeSet::from(["browser/tab".to_owned(), "speaker/kitchen".to_owned()])
        );
        assert_eq!(
            watched.changed("browser/tab"),
            [
                json!({ "jsonrpc": "2.0", "method": UPDATED, "params": { "uri": tab } }),
                json!({ "jsonrpc": "2.0", "method": UPDATED,
                        "params": { "_meta": { SUBSCRIPTION_ID: 7 }, "uri": tab } }),
            ]
        );
        assert_eq!(watched.changed("speaker/kitchen").len(), 1);
        assert!(watched.changed("speaker/hall").is_empty());
        // A notice names the resource and nothing else.
        for notice in watched.changed("browser/tab") {
            let params = notice["params"].as_object().unwrap();
            assert!(
                params.keys().all(|key| key == "uri" || key == "_meta"),
                "{notice}"
            );
        }
        assert_eq!(
            acknowledged(&json!(7), &resources)["params"]["notifications"]["resourceSubscriptions"],
            json!([tab, kitchen])
        );

        assert!(watched.cancel(&json!(7)));
        assert!(!watched.cancel(&json!(7)));
        watched.unsubscribe(tab);
        assert!(watched.is_empty());
        assert!(watched.changed("browser/tab").is_empty());
    }

    #[test]
    fn subscriptions_are_bounded() {
        let mut watched = Watched::default();
        for n in 0..AT_MOST {
            assert!(watched.subscribe(&uri_of(&format!("out/{n}")), format!("out/{n}")));
        }
        assert!(!watched.subscribe(&uri_of("out/more"), "out/more".into()));
        // One watched already is watched again.
        assert!(watched.subscribe(&uri_of("out/0"), "out/0".into()));
    }

    #[test]
    fn the_first_state_of_an_output_is_no_change() {
        let mut played = Played::default();
        assert!(!played.changed("browser/tab", json!({ "now": null })));
        assert!(!played.changed("browser/tab", json!({ "now": null })));
        assert!(played.changed("browser/tab", json!({ "now": { "state": "playing" } })));
        played.keep_only(&BTreeSet::new());
        assert!(!played.changed("browser/tab", json!({ "now": null })));
    }
}
