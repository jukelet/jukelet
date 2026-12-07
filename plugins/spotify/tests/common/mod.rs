//! What the tests of the plugin share: a stand-in for a host of the service on this machine, reached through the
//! node's own client (ADR 0031), and a store of tokens a test can look into. Every identifier, token and answer is
//! made up.

#![allow(dead_code)]

use jukelet_plugin_spotify::http::{Exchange, Method, Request, Response, fields};
use jukelet_plugin_spotify::tokens::{InMemory, Kept, TokenStore};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The key of the account the tests sign in.
pub const ACCOUNT: &str = "family";

/// A request as a stand-in host received it.
#[derive(Debug, Clone)]
pub struct Seen {
    pub line: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// When the host had read the request and answered it.
    pub at: std::time::Instant,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn field(&self, name: &str) -> Option<String> {
        (fields(&self.body).into_iter())
            .find(|(field, _)| field == name)
            .map(|(_, value)| value)
    }
}

/// An answer of a stand-in host: the status, further header lines, the body.
pub type Reply = (u16, Vec<&'static str>, String);

pub fn json(status: u16, body: &str) -> Reply {
    (status, Vec::new(), body.to_owned())
}

/// A stand-in for one host of the service: it gives the answers it was told to, in their order, and remembers what
/// it was asked.
#[derive(Clone)]
pub struct Host {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Arc<Mutex<Vec<Reply>>>,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    held: Arc<Mutex<Vec<Held>>>,
    /// How many milliseconds the host takes over every request before it answers, as a service far away does.
    slow: Arc<AtomicU64>,
}

/// An answer the host keeps back until the test lets it go, so that a test decides what happens while a request
/// is under way, without counting on how long anything takes.
#[derive(Clone, Default)]
pub struct Held(Arc<AtomicBool>);

impl Held {
    pub fn let_go(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Asks until `done` gives something, for a minute at most: for what another thread does in its own time.
pub fn until<T>(what: &str, mut done: impl FnMut() -> Option<T>) -> T {
    let began = std::time::Instant::now();
    loop {
        if let Some(done) = done() {
            return done;
        }
        assert!(
            began.elapsed() < std::time::Duration::from_secs(60),
            "waited a minute for {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// What a stand-in host answers at a path, whatever is asked and however often.
#[derive(Clone)]
pub enum Route {
    /// This object.
    One(Value),
    /// A list paged by `limit` and `offset`, as the service pages most lists; `most` is the largest `limit` it
    /// takes, and a larger one is answered 400.
    Paged { items: Vec<Value>, most: u64 },
    /// The artists an account follows, paged by `limit` and `after`, the identifier of the last artist before.
    Followed(Vec<Value>),
    /// A refusal.
    Refused(u16, Value),
    /// The service's search over these things: those of the `type` asked whose name has every word of `q` in it,
    /// ignoring case, paged by `limit` (ten at most) and `offset` (a thousand at most).
    Search(Vec<Value>),
    /// A change, as `PUT` or `DELETE` on the library, answered with no body.
    Changed,
}

/// The answer of a route to a request with this query.
fn routed(route: &Route, query: &str) -> Reply {
    let fields = fields(query);
    let field = |name: &str| {
        (fields.iter())
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    };
    let number =
        |name: &str, unsaid: u64| field(name).map_or(Some(unsaid), |text| text.parse().ok());
    let refused = |status: u16| {
        json(
            status,
            &serde_json::json!({"error": {"status": status, "message": "made up: not taken"}})
                .to_string(),
        )
    };
    match route {
        Route::One(value) => json(200, &value.to_string()),
        Route::Refused(status, value) => json(*status, &value.to_string()),
        Route::Paged { items, most } => {
            let (Some(limit), Some(offset)) = (number("limit", 20), number("offset", 0)) else {
                return refused(400);
            };
            if limit == 0 || limit > *most {
                return refused(400);
            }
            let from = usize::try_from(offset).unwrap().min(items.len());
            let to = (from + usize::try_from(limit).unwrap()).min(items.len());
            let next = match to < items.len() {
                true => Value::String("https://api.example/made-up-next".into()),
                false => Value::Null,
            };
            let body = serde_json::json!({
                "href": "https://api.example/made-up", "limit": limit, "offset": offset,
                "previous": null, "next": next, "total": items.len(), "items": items[from..to],
            });
            json(200, &body.to_string())
        }
        Route::Changed => (200, Vec::new(), String::new()),
        Route::Search(things) => {
            let (Some(limit), Some(offset)) = (number("limit", 20), number("offset", 0)) else {
                return refused(400);
            };
            let (Some(query), Some(kind)) = (field("q"), field("type")) else {
                return refused(400);
            };
            if limit == 0 || limit > 10 || offset > 1000 || kind.contains(',') {
                return refused(400);
            }
            let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
            let found: Vec<&Value> = (things.iter())
                .filter(|thing| thing["type"] == kind)
                .filter(|thing| {
                    let name = thing["name"].as_str().unwrap_or_default().to_lowercase();
                    words.iter().all(|word| name.contains(word.as_str()))
                })
                .collect();
            let from = usize::try_from(offset).unwrap().min(found.len());
            let to = (from + usize::try_from(limit).unwrap()).min(found.len());
            let next = match to < found.len() {
                true => Value::String("https://api.example/made-up-next".into()),
                false => Value::Null,
            };
            let body = serde_json::json!({format!("{kind}s"): {
                "href": "https://api.example/made-up", "limit": limit, "offset": offset,
                "previous": null, "next": next, "total": found.len(), "items": found[from..to],
            }});
            json(200, &body.to_string())
        }
        Route::Followed(artists) => {
            let Some(limit) = number("limit", 20).filter(|limit| (1..=50).contains(limit)) else {
                return refused(400);
            };
            let from = match field("after") {
                Some(after) => match artists.iter().position(|artist| artist["id"] == after) {
                    Some(at) => at + 1,
                    None => return refused(400),
                },
                None => 0,
            };
            let to = (from + usize::try_from(limit).unwrap()).min(artists.len());
            let (next, after) = match to < artists.len() {
                true => (
                    Value::String("https://api.example/made-up-next".into()),
                    artists[to - 1]["id"].clone(),
                ),
                false => (Value::Null, Value::Null),
            };
            let body = serde_json::json!({"artists": {
                "href": "https://api.example/made-up", "limit": limit, "next": next,
                "cursors": {"after": after}, "total": artists.len(), "items": artists[from..to],
            }});
            json(200, &body.to_string())
        }
    }
}

impl Host {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = Host {
            url: format!("http://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
            replies: Arc::default(),
            routes: Arc::default(),
            held: Arc::default(),
            slow: Arc::default(),
        };
        let held = host.held.clone();
        let (seen, replies) = (host.seen.clone(), host.replies.clone());
        let routes = host.routes.clone();
        let slow = host.slow.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let Some((name, value)) = header.trim_end().split_once(':') else {
                        break;
                    };
                    headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
                }
                let length = (headers.iter())
                    .find(|(name, _)| name == "content-length")
                    .map_or(0, |(_, value)| value.parse().unwrap());
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(
                    slow.load(Ordering::SeqCst),
                ));
                seen.lock().unwrap().push(Seen {
                    line: line.trim_end().to_owned(),
                    headers,
                    body: String::from_utf8(body).unwrap(),
                    at: std::time::Instant::now(),
                });
                // A path the test gave a route is answered by it; any other by the answers the test lined up,
                // and when there are none, as a thing the service does not have if the host has routes.
                let asked = line.split(' ').nth(1).unwrap_or_default().to_owned();
                let (path, query) = asked.split_once('?').unwrap_or((&asked, ""));
                let (route, routes) = {
                    let routes = routes.lock().unwrap();
                    (routes.get(path).cloned(), !routes.is_empty())
                };
                let mut replies = replies.lock().unwrap();
                let (status, lines, body) = match route {
                    Some(route) => {
                        drop(replies);
                        routed(&route, query)
                    }
                    None if !replies.is_empty() => replies.remove(0),
                    None if routes => json(
                        404,
                        "{\"error\":{\"status\":404,\"message\":\"made up: no such thing\"}}",
                    ),
                    None => json(500, "{\"error\":\"the test told the host no answer\"}"),
                };

                let mut answer = format!(
                    "HTTP/1.1 {status} Said\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for line in lines {
                    answer.push_str(line);
                    answer.push_str("\r\n");
                }
                answer.push_str("\r\n");
                answer.push_str(&body);
                // The answer is decided when the request comes; one the test holds is sent when it lets go,
                // and the host takes further requests meanwhile.
                let held = {
                    let mut held = held.lock().unwrap();
                    (!held.is_empty()).then(|| held.remove(0))
                };
                match held {
                    Some(held) => {
                        std::thread::spawn(move || {
                            until("a held answer to be let go", || {
                                held.0.load(Ordering::SeqCst).then_some(())
                            });
                            let _ = reader.get_mut().write_all(answer.as_bytes());
                        });
                    }
                    None => {
                        let _ = reader.get_mut().write_all(answer.as_bytes());
                    }
                }
            }
        });
        host
    }

    /// Takes `millis` milliseconds over every request from now on before it answers; one request at a time.
    pub fn slow(&self, millis: u64) -> &Self {
        self.slow.store(millis, Ordering::SeqCst);
        self
    }

    /// Answers every request for `path`, a path without its query, as the route says.
    pub fn at(&self, path: &str, route: Route) -> &Self {
        self.routes.lock().unwrap().insert(path.to_owned(), route);
        self
    }

    /// The request lines of what was asked, without `GET` and the version, in their order.
    pub fn asked(&self) -> Vec<String> {
        (self.seen().iter())
            .map(|seen| seen.line.split(' ').nth(1).unwrap_or_default().to_owned())
            .collect()
    }

    /// Keeps back the answer to the next request that comes, until the test lets it go.
    pub fn hold(&self) -> Held {
        let held = Held::default();
        self.held.lock().unwrap().push(held.clone());
        held
    }

    pub fn will_say(&self, reply: Reply) -> &Self {
        self.replies.lock().unwrap().push(reply);
        self
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// The node's client, as the host will hand it to the plugin.
pub fn exchange() -> Exchange {
    jukelet_host::http::reach_this_machine();
    Arc::new(|request: &Request| {
        use jukelet_core::request::Method as Sent;
        let answer = jukelet_host::http::exchange(&jukelet_host::http::Outgoing {
            method: match request.method {
                Method::Get => Sent::Get,
                Method::Post => Sent::Post,
                Method::Put => Sent::Put,
                Method::Delete => Sent::Delete,
            },
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: request.body.clone(),
        })
        .map_err(|failed| failed.kind)?;
        Ok(Response {
            status: answer.status,
            headers: answer.headers,
            body: answer.body,
        })
    })
}

/// A store whose contents the test can read while the client holds it, and which the test can make refuse what
/// it is given.
#[derive(Clone, Default)]
pub struct Shared(
    Arc<Mutex<InMemory>>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
    Arc<AtomicBool>,
);

impl TokenStore for Shared {
    fn load(&self, account: &str) -> Result<Option<String>, String> {
        if self.3.load(Ordering::SeqCst) {
            return Err("the made-up store cannot be read".into());
        }
        self.0.lock().unwrap().load(account)
    }
    fn save(&mut self, account: &str, text: &str) -> Result<(), String> {
        if self.1.load(Ordering::SeqCst) {
            return Err("the made-up store is full".into());
        }
        self.0.lock().unwrap().save(account, text)
    }
    fn clear(&mut self, account: &str) -> Result<(), String> {
        if self.2.load(Ordering::SeqCst) {
            return Err("the made-up store forgets nothing".into());
        }
        self.0.lock().unwrap().clear(account)
    }
}

impl Shared {
    /// Makes the store fail to forget, or forget again.
    pub fn forgets_nothing(&self, nothing: bool) {
        self.2.store(nothing, Ordering::SeqCst);
    }

    /// Makes the store fail to say what it keeps, or say it again.
    #[allow(dead_code)]
    pub fn cannot_be_read(&self, cannot: bool) {
        self.3.store(cannot, Ordering::SeqCst);
    }

    pub fn refuses(&self, refuses: bool) {
        self.1.store(refuses, Ordering::SeqCst);
    }

    pub fn kept(&self) -> Option<Kept> {
        (self.load(ACCOUNT).unwrap()).map(|text| Kept::from_text(&text).unwrap())
    }
}
