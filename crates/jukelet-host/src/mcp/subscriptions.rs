//! What an assistant is told of its own accord: that what an output plays changed (F-MCP-4).
//!
//! A client asks to be told with `resources/subscribe` of the revisions with `initialize`, or with
//! `subscriptions/listen` of 2026-07-28, naming the resource of `playback.now-playing` for an output,
//! `jukelet://queries/playback.now-playing?output=<output>`. When the output's playback changes, as the node's event
//! stream says, the resource is read under every guard of a read, and where the read shows other than when the
//! client was last told, or began to watch, the client is sent `notifications/resources/updated` with that address
//! alone, and reads the resource again. A notice names no profile, no item and nothing that plays, and is sent only
//! when a read changed: of a private profile's session, which a read shows as its state and `private`, a client is
//! told when it starts, pauses or stops, not when it plays another item.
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

/// The most listens open at once: of one token over HTTP, each a stream the node holds open and reads for, and of one
/// client on standard input and output.
pub const LISTENS_AT_MOST: usize = 4;

/// The reason of the refusal of a listen beyond [`LISTENS_AT_MOST`].
pub const TOO_MANY_LISTENS: &str = "too-many-listens";

/// The refusal of the listen of the request `id` beyond [`LISTENS_AT_MOST`]: a JSON-RPC error of the server's own
/// range, whose data names the reason, so that a client closes a listen before it opens another.
pub fn too_many_listens(id: &Value) -> Value {
    let message = format!(
        "at most {LISTENS_AT_MOST} listens are open at once; cancel one before opening another"
    );
    let data = json!({ "reason": TOO_MANY_LISTENS, "at-most": LISTENS_AT_MOST });
    crate::mcp::failure(id, TOO_MANY_LISTENS_CODE, &message, Some(data))
}

/// The JSON-RPC code of [`too_many_listens`], in the range JSON-RPC leaves to a server.
pub const TOO_MANY_LISTENS_CODE: i64 = -32001;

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

/// A resource watched: the output it is of, and what a read of it showed when the client was last told of it, or
/// when it began to watch it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub output: String,
    pub view: Value,
}

/// What one client watches: each resource by the address it gave.
#[derive(Debug, Default)]
pub struct Watched {
    /// By `resources/subscribe`, of the revisions with `initialize`.
    subscribed: BTreeMap<String, Entry>,
    /// By `subscriptions/listen`, each by the id of its request, in the order they came.
    listens: Vec<(Value, BTreeMap<String, Entry>)>,
}

/// What a client watches, shared by the server that takes its requests and what follows the node's stream for it.
pub type Shared = Arc<Mutex<Watched>>;

impl Watched {
    /// Watches `uri` for `resources/subscribe`; false where as many are watched as may be.
    pub fn subscribe(&mut self, uri: &str, entry: Entry) -> bool {
        if !self.subscribed.contains_key(uri) && self.subscribed.len() >= AT_MOST {
            return false;
        }
        self.subscribed.insert(uri.to_owned(), entry);
        true
    }

    /// Watches `uri` no longer for `resources/subscribe`.
    pub fn unsubscribe(&mut self, uri: &str) {
        self.subscribed.remove(uri);
    }

    /// Takes a listen of the request `id`, watching `resources` by their addresses; one of the same id is replaced.
    pub fn listen(&mut self, id: &Value, resources: BTreeMap<String, Entry>) {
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

    fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        (self.subscribed.iter()).chain(self.listens.iter().flat_map(|(_, watched)| watched.iter()))
    }

    /// The outputs whose playback is watched.
    pub fn outputs(&self) -> BTreeSet<String> {
        (self.entries())
            .map(|(_, entry)| entry.output.clone())
            .collect()
    }

    /// The resources watched of what `output` plays.
    pub fn uris_of(&self, output: &str) -> BTreeSet<String> {
        (self.entries())
            .filter(|(_, entry)| entry.output == output)
            .map(|(uri, _)| uri.clone())
            .collect()
    }

    /// Whether nothing is watched.
    pub fn is_empty(&self) -> bool {
        self.subscribed.is_empty() && self.listens.is_empty()
    }

    /// The notices to send now that reads of the resources of `views` show what they hold: one for each resource
    /// watched whose read shows other than when its watcher was last told, each in its listen's words or in those of
    /// `resources/subscribe`. A change that a read does not show, as another item of a session the read names only
    /// as `private`, is not told.
    pub fn changed(&mut self, views: &BTreeMap<String, Value>) -> Vec<Value> {
        let mut notices = Vec::new();
        let differs = |uri: &String, entry: &mut Entry| match views.get(uri) {
            Some(view) if *view != entry.view => {
                entry.view = view.clone();
                true
            }
            _ => false,
        };
        for (uri, entry) in &mut self.subscribed {
            if differs(uri, entry) {
                notices.push(notice(json!({ "uri": uri })));
            }
        }
        for (id, resources) in &mut self.listens {
            for (uri, entry) in resources {
                if differs(uri, entry) {
                    let params = json!({ "_meta": { SUBSCRIPTION_ID: id }, "uri": uri });
                    notices.push(notice(params));
                }
            }
        }
        notices
    }
}

/// What a transport does when what `output` plays may have changed: reads each resource watched of it with `seen`,
/// outside the lock, and gives the notices of those whose read changed ([`Watched::changed`]).
pub fn told(watched: &Shared, output: &str, seen: &mut dyn FnMut(&str) -> Value) -> Vec<Value> {
    let uris = watched
        .lock()
        .map(|watched| watched.uris_of(output))
        .unwrap_or_default();
    if uris.is_empty() {
        return Vec::new();
    }
    let views: BTreeMap<String, Value> = (uris.into_iter())
        .map(|uri| (uri.clone(), seen(&uri)))
        .collect();
    watched
        .lock()
        .map(|mut watched| watched.changed(&views))
        .unwrap_or_default()
}

/// A notification of the server with `params`, that a resource changed.
fn notice(params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": UPDATED, "params": params })
}

/// The notice that the listen of the request `id` is taken, with the resources it watches.
pub fn acknowledged<'a>(id: &Value, resources: impl Iterator<Item = &'a String>) -> Value {
    let uris: Vec<&String> = resources.collect();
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

    fn entry(output: &str, view: Value) -> Entry {
        Entry {
            output: output.into(),
            view,
        }
    }

    #[test]
    fn a_change_is_told_to_each_that_watches_it_in_its_own_words() {
        let mut watched = Watched::default();
        let tab = "jukelet://queries/playback.now-playing?output=browser/tab";
        let kitchen = "jukelet://queries/playback.now-playing?output=speaker/kitchen";
        let silent = json!({ "now": null });
        assert!(watched.subscribe(tab, entry("browser/tab", silent.clone())));
        let resources = BTreeMap::from([
            (tab.to_owned(), entry("browser/tab", silent.clone())),
            (kitchen.to_owned(), entry("speaker/kitchen", silent.clone())),
        ]);
        assert_eq!(
            acknowledged(&json!(7), resources.keys())["params"]["notifications"]["resourceSubscriptions"],
            json!([tab, kitchen])
        );
        watched.listen(&json!(7), resources);
        assert_eq!(
            watched.outputs(),
            BTreeSet::from(["browser/tab".to_owned(), "speaker/kitchen".to_owned()])
        );
        assert_eq!(
            watched.uris_of("browser/tab"),
            BTreeSet::from([tab.to_owned()])
        );
        let playing = json!({ "now": { "state": "playing", "title": "Radio" } });
        let views = BTreeMap::from([(tab.to_owned(), playing.clone())]);
        let notices = watched.changed(&views);
        assert_eq!(
            notices,
            [
                json!({ "jsonrpc": "2.0", "method": UPDATED, "params": { "uri": tab } }),
                json!({ "jsonrpc": "2.0", "method": UPDATED,
                        "params": { "_meta": { SUBSCRIPTION_ID: 7 }, "uri": tab } }),
            ]
        );
        // A notice names the resource and nothing else.
        for notice in &notices {
            let params = notice["params"].as_object().unwrap();
            assert!(
                params.keys().all(|key| key == "uri" || key == "_meta"),
                "{notice}"
            );
        }
        // Told once: the same read again is no change.
        assert!(watched.changed(&views).is_empty());
        let kitchen_views = BTreeMap::from([(kitchen.to_owned(), playing)]);
        assert_eq!(watched.changed(&kitchen_views).len(), 1);

        assert!(watched.cancel(&json!(7)));
        assert!(!watched.cancel(&json!(7)));
        watched.unsubscribe(tab);
        assert!(watched.is_empty());
        assert!(watched.changed(&views).is_empty());
    }

    /// What a read shows of a private profile's session is its state: another item, its title or its position in it
    /// is no change to tell, while a pause is.
    #[test]
    fn only_a_change_that_a_read_shows_is_told() {
        let watched = Shared::default();
        let tab = uri_of("browser/tab");
        let private = json!({ "now": { "state": "playing", "owner": "private" } });
        let taken =
            (watched.lock().unwrap()).subscribe(&tab, entry("browser/tab", private.clone()));
        assert!(taken);
        let mut shown = private.clone();
        let mut seen = |_: &str| shown.clone();
        // Another item of the session: the node says it changed, the read shows the same.
        assert!(told(&watched, "browser/tab", &mut seen).is_empty());
        assert!(told(&watched, "speaker/hall", &mut seen).is_empty());
        shown = json!({ "now": { "state": "paused", "owner": "private" } });
        let mut seen = |_: &str| shown.clone();
        assert_eq!(told(&watched, "browser/tab", &mut seen).len(), 1);
        assert!(told(&watched, "browser/tab", &mut seen).is_empty());
    }

    /// A change made while a client began to watch is told where the read it began with does not show it yet.
    #[test]
    fn a_change_after_the_first_read_is_told() {
        let watched = Shared::default();
        let tab = uri_of("browser/tab");
        let first = json!({ "now": null });
        assert!((watched.lock().unwrap()).subscribe(&tab, entry("browser/tab", first.clone())));
        let mut seen = |_: &str| first.clone();
        assert!(told(&watched, "browser/tab", &mut seen).is_empty());
        let mut seen = |_: &str| json!({ "now": { "state": "playing" } });
        assert_eq!(told(&watched, "browser/tab", &mut seen).len(), 1);
    }

    #[test]
    fn subscriptions_are_bounded() {
        let mut watched = Watched::default();
        let at = |n: &str| entry(&format!("out/{n}"), Value::Null);
        for n in 0..AT_MOST {
            assert!(watched.subscribe(&uri_of(&format!("out/{n}")), at(&n.to_string())));
        }
        assert!(!watched.subscribe(&uri_of("out/more"), at("more")));
        // One watched already is watched again.
        assert!(watched.subscribe(&uri_of("out/0"), at("0")));
    }
}
