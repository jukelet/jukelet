//! The sign-in and the client against a stand-in for the service's two hosts on this machine, reached through the
//! node's own client (ADR 0031). Every client ID, code, token and account here is made up, and no test reaches the
//! service.

use jukelet_plugin_spotify::Spotify;
use jukelet_plugin_spotify::client::{Client, Clock, Failure, Me, RENEW_BEFORE, WAIT_UNSAID, Why};
use jukelet_plugin_spotify::http::{Exchange, Method, Request, Response, fields};
use jukelet_plugin_spotify::pkce;
use jukelet_plugin_spotify::sign_in::{App, Hosts, NotACode, Pending, REDIRECT, begin};
use jukelet_plugin_spotify::tokens::{InMemory, Kept, Standing, TokenStore};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const CLIENT_ID: &str = "0123456789abcdef0123456789abcdef";
const ACCOUNT: &str = "family";
const DAY: u64 = 24 * 60 * 60;
/// The time the tests start at.
const START: u64 = 1_800_000_000;

/// A request as a stand-in host received it.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    fn field(&self, name: &str) -> Option<String> {
        (fields(&self.body).into_iter())
            .find(|(field, _)| field == name)
            .map(|(_, value)| value)
    }
}

/// An answer of a stand-in host: the status, further header lines, the body.
type Reply = (u16, Vec<&'static str>, String);

fn json(status: u16, body: &str) -> Reply {
    (status, Vec::new(), body.to_owned())
}

/// A stand-in for one host of the service: it gives the answers it was told to, in their order, and remembers what
/// it was asked.
#[derive(Clone)]
struct Host {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    replies: Arc<Mutex<Vec<Reply>>>,
}

impl Host {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = Host {
            url: format!("http://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
            replies: Arc::default(),
        };
        let (seen, replies) = (host.seen.clone(), host.replies.clone());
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
                seen.lock().unwrap().push(Seen {
                    line: line.trim_end().to_owned(),
                    headers,
                    body: String::from_utf8(body).unwrap(),
                });
                let mut replies = replies.lock().unwrap();
                let (status, lines, body) = match replies.is_empty() {
                    true => json(500, "{\"error\":\"the test told the host no answer\"}"),
                    false => replies.remove(0),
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
                let _ = reader.get_mut().write_all(answer.as_bytes());
            }
        });
        host
    }

    fn will_say(&self, reply: Reply) -> &Self {
        self.replies.lock().unwrap().push(reply);
        self
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// The node's client, as the host will hand it to the plugin.
fn exchange() -> Exchange {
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

/// A store whose contents the test can read while the client holds it.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<InMemory>>);

impl TokenStore for Shared {
    fn load(&self, account: &str) -> Result<Option<String>, String> {
        self.0.lock().unwrap().load(account)
    }
    fn save(&mut self, account: &str, text: &str) -> Result<(), String> {
        self.0.lock().unwrap().save(account, text)
    }
    fn clear(&mut self, account: &str) -> Result<(), String> {
        self.0.lock().unwrap().clear(account)
    }
}

impl Shared {
    fn kept(&self) -> Option<Kept> {
        (self.load(ACCOUNT).unwrap()).map(|text| Kept::from_text(&text).unwrap())
    }
}

/// The two hosts, a clock the test moves, a store, and the client of one account over them.
struct World {
    accounts: Host,
    api: Host,
    now: Arc<AtomicU64>,
    store: Shared,
    app: App,
    hosts: Hosts,
    client: Client,
}

fn world() -> World {
    let (accounts, api) = (Host::start(), Host::start());
    let now = Arc::new(AtomicU64::new(START));
    let clock: Clock = {
        let now = now.clone();
        Arc::new(move || now.load(Ordering::SeqCst))
    };
    let store = Shared::default();
    let app = App {
        client_id: CLIENT_ID.into(),
        redirect: REDIRECT.into(),
    };
    let hosts = Hosts {
        accounts: accounts.url.clone(),
        api: api.url.clone(),
    };
    let client = Client::new(
        app.clone(),
        hosts.clone(),
        ACCOUNT,
        exchange(),
        clock,
        Box::new(store.clone()),
    );
    World {
        accounts,
        api,
        now,
        store,
        app,
        hosts,
        client,
    }
}

impl World {
    fn pending(&self) -> Pending {
        begin(
            &self.app,
            &self.hosts,
            &[3; pkce::VERIFIER_BYTES],
            &[5; pkce::STATE_BYTES],
        )
    }

    fn later(&self, seconds: u64) {
        self.now.fetch_add(seconds, Ordering::SeqCst);
    }

    /// Signs the account in at the time of the clock, with tokens numbered 1.
    fn signed_in(mut self) -> Self {
        self.accounts.will_say(granted(1, true));
        self.api.will_say(me());
        let pending = self.pending();
        let pasted = format!("{REDIRECT}?code=made-up-code&state={}", pending.state());
        self.client.finish(&pending, &pasted).expect("the sign-in");
        self
    }
}

/// The token endpoint's answer with tokens of a number, an hour long, with or without a new refresh token.
fn granted(number: u32, refresh: bool) -> Reply {
    let refresh = match refresh {
        true => format!(",\"refresh_token\":\"made-up-refresh-{number}\""),
        false => String::new(),
    };
    json(
        200,
        &format!(
            "{{\"access_token\":\"made-up-access-{number}\",\"token_type\":\"Bearer\",\"expires_in\":3600,\
             \"scope\":\"user-library-read user-read-playback-state\"{refresh}}}"
        ),
    )
}

fn me() -> Reply {
    json(
        200,
        "{\"account_id\":\"made-up-account-1\",\"id\":\"made-up-user\",\"display_name\":\"Made Up\"}",
    )
}

fn invalid_grant() -> Reply {
    json(
        400,
        "{\"error\":\"invalid_grant\",\"error_description\":\"made up\"}",
    )
}

fn bearer(seen: &Seen) -> &str {
    seen.header("authorization").expect("a bearer token")
}

#[test]
fn the_source_passes_the_source_suite() {
    jukelet_sdk::source::check(&mut Spotify, "spotify:track:made-up");
}

#[test]
fn a_pasted_address_signs_the_account_in() {
    let mut world = world();
    world.accounts.will_say(granted(1, true));
    world.api.will_say(me());
    let pending = world.pending();
    assert!(
        pending
            .address
            .starts_with(&format!("{}/authorize?", world.accounts.url))
    );

    let pasted = format!("{REDIRECT}?code=made-up-code&state={}", pending.state());
    assert_eq!(
        world.client.finish(&pending, &pasted),
        Ok(Me {
            account: "made-up-account-1".into(),
            name: Some("Made Up".into()),
        })
    );

    // The code is changed for tokens with the proof key, and without a secret.
    let asked = world.accounts.seen();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].line, "POST /api/token HTTP/1.1");
    assert_eq!(
        asked[0].header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(asked[0].header("authorization"), None);
    assert_eq!(
        asked[0].field("grant_type").as_deref(),
        Some("authorization_code")
    );
    assert_eq!(asked[0].field("code").as_deref(), Some("made-up-code"));
    assert_eq!(asked[0].field("redirect_uri").as_deref(), Some(REDIRECT));
    assert_eq!(asked[0].field("client_id").as_deref(), Some(CLIENT_ID));
    assert_eq!(asked[0].field("client_secret"), None);
    let verifier = asked[0].field("code_verifier").expect("the verifier");
    assert_eq!(verifier, pkce::verifier(&[3; pkce::VERIFIER_BYTES]));
    assert!(pending.address.contains(&pkce::challenge(&verifier)));

    // The tokens are kept with the time of the sign-in, and the first question is who signed in.
    assert_eq!(
        world.store.kept(),
        Some(Kept {
            access: "made-up-access-1".into(),
            access_until: START + 3600,
            refresh: "made-up-refresh-1".into(),
            signed_in: START,
            scope: "user-library-read user-read-playback-state".into(),
        })
    );
    let asked = world.api.seen();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].line, "GET /v1/me HTTP/1.1");
    assert_eq!(bearer(&asked[0]), "Bearer made-up-access-1");
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    );
}

#[test]
fn what_is_not_a_code_asks_the_service_nothing() {
    let mut world = world();
    let pending = world.pending();
    assert_eq!(
        world
            .client
            .finish(&pending, &format!("{REDIRECT}?code=made-up&state=another")),
        Err(Failure::NotACode(NotACode::AnotherSignIn))
    );
    assert_eq!(
        world.client.finish(
            &pending,
            &format!("{REDIRECT}?error=access_denied&state={}", pending.state())
        ),
        Err(Failure::NotACode(NotACode::Refused("access_denied".into())))
    );
    assert!(world.accounts.seen().is_empty());
    assert_eq!(world.store.kept(), None);
    assert_eq!(world.client.standing(), Ok(None));
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert!(world.api.seen().is_empty());
}

#[test]
fn a_code_the_service_refuses_keeps_nothing() {
    let mut world = world();
    world.accounts.will_say(json(
        400,
        "{\"error\":\"invalid_grant\",\"error_description\":\"made up\"}",
    ));
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, "made-up-code"),
        Err(Failure::CodeRefused)
    );
    assert_eq!(world.store.kept(), None);
    assert!(world.api.seen().is_empty());

    // Another refusal is said by its word, cut to what a word is.
    world
        .accounts
        .will_say(json(400, "{\"error\":\"invalid_client\\n injected line\"}"));
    assert_eq!(
        world.client.finish(&pending, "made-up-code"),
        Err(Failure::Unexpected {
            status: 400,
            said: "invalid_clientinjectedline".into(),
        })
    );
}

#[test]
fn an_access_token_is_renewed_before_it_ends() {
    let mut world = world().signed_in();

    // While it holds, nothing is renewed.
    world.later(3600 - RENEW_BEFORE - 1);
    world.api.will_say(me());
    world.client.me().unwrap();
    assert_eq!(world.accounts.seen().len(), 1);

    // A minute before its end it is, and the service gives a new refresh token, which replaces the old one.
    world.later(1);
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    world.client.me().unwrap();
    let asked = world.accounts.seen();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].line, "POST /api/token HTTP/1.1");
    assert_eq!(
        asked[1].field("grant_type").as_deref(),
        Some("refresh_token")
    );
    assert_eq!(
        asked[1].field("refresh_token").as_deref(),
        Some("made-up-refresh-1")
    );
    assert_eq!(asked[1].field("client_id").as_deref(), Some(CLIENT_ID));
    assert_eq!(asked[1].header("authorization"), None);
    assert_eq!(
        bearer(world.api.seen().last().unwrap()),
        "Bearer made-up-access-2"
    );
    let kept = world.store.kept().unwrap();
    assert_eq!(kept.refresh, "made-up-refresh-2");
    assert_eq!(kept.access_until, START + 3600 - RENEW_BEFORE + 3600);
    // The six months still count from the sign-in.
    assert_eq!(kept.signed_in, START);

    // An answer without a refresh token keeps the one there is.
    world.later(3600);
    world.accounts.will_say(granted(3, false));
    world.api.will_say(me());
    world.client.me().unwrap();
    assert_eq!(
        world.accounts.seen()[2].field("refresh_token").as_deref(),
        Some("made-up-refresh-2")
    );
    let kept = world.store.kept().unwrap();
    assert_eq!(kept.access, "made-up-access-3");
    assert_eq!(kept.refresh, "made-up-refresh-2");
    assert_eq!(kept.signed_in, START);
}

#[test]
fn a_token_the_api_does_not_take_is_renewed_once() {
    let mut world = world().signed_in();
    world.api.will_say(json(
        401,
        "{\"error\":{\"status\":401,\"message\":\"The access token expired\"}}",
    ));
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    let asked = world.api.seen();
    assert_eq!(bearer(&asked[1]), "Bearer made-up-access-1");
    assert_eq!(bearer(&asked[2]), "Bearer made-up-access-2");

    // A token just given and still refused ends the sign-in instead of asking for ever.
    world.api.will_say(json(401, "{}"));
    world.accounts.will_say(granted(3, true));
    world.api.will_say(json(401, "{}"));
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::TakenBack))
    );
    assert_eq!(world.store.kept(), None);
    assert_eq!(world.api.seen().len(), 5);
}

#[test]
fn a_sign_in_that_ran_out_is_known_from_invalid_grant() {
    let mut world = world().signed_in();
    world.later(179 * DAY);
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::EndsSoon { days: 1 }))
    );

    // On the day it is taken to end the tokens are still used: the service decides.
    world.later(DAY);
    assert_eq!(world.client.standing(), Ok(Some(Standing::Due)));
    world.accounts.will_say(granted(2, true));
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.client.standing(), Ok(Some(Standing::Due)));

    // When the service refuses the refresh token, the sign-in ran out and the tokens are forgotten.
    world.later(3 * DAY);
    world.accounts.will_say(invalid_grant());
    assert_eq!(world.client.me(), Err(Failure::SignInNeeded(Why::RanOut)));
    assert_eq!(world.store.kept(), None);
    assert_eq!(world.client.standing(), Ok(None));

    // After that the service is asked nothing until someone signs in.
    let (accounts, api) = (world.accounts.seen().len(), world.api.seen().len());
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::NeverSignedIn))
    );
    assert_eq!(world.accounts.seen().len(), accounts);
    assert_eq!(world.api.seen().len(), api);

    // Signing in again starts six new months.
    let world = world.signed_in();
    assert_eq!(
        world.client.standing(),
        Ok(Some(Standing::Holds { days: 180 }))
    );
    assert_eq!(world.store.kept().unwrap().signed_in, START + 183 * DAY);
}

#[test]
fn a_refresh_token_refused_early_was_taken_back() {
    let mut world = world().signed_in();
    world.later(30 * DAY);
    world.accounts.will_say(invalid_grant());
    assert_eq!(
        world.client.me(),
        Err(Failure::SignInNeeded(Why::TakenBack))
    );
    assert_eq!(world.store.kept(), None);
}

#[test]
fn too_many_requests_are_waited_out() {
    let mut world = world().signed_in();
    world.api.will_say((
        429,
        vec!["Retry-After: 7"],
        "{\"error\":{\"status\":429,\"message\":\"API rate limit exceeded\"}}".into(),
    ));
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 7 }));

    // Until the time has passed the service is not asked again.
    let asked = world.api.seen().len();
    world.later(4);
    assert_eq!(world.client.me(), Err(Failure::RateLimited { seconds: 3 }));
    assert_eq!(world.api.seen().len(), asked);
    world.later(3);
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(world.api.seen().len(), asked + 1);
}

#[test]
fn a_quota_is_told_from_the_rate_limit() {
    let mut world = world().signed_in();
    world.api.will_say((
        429,
        vec!["Retry-After: 120"],
        "{\"status\":429,\"message\":\"Too many requests\",\"reason\":\"QUOTA_EXCEEDED\"}".into(),
    ));
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded { seconds: 120 })
    );
    world.later(119);
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded { seconds: 1 })
    );

    // An answer that names no time is waited for a minute.
    world.later(1);
    world.api.will_say(json(
        429,
        "{\"error\":{\"status\":429,\"message\":\"Too many requests\",\"reason\":\"QUOTA_EXCEEDED\"}}",
    ));
    assert_eq!(
        world.client.me(),
        Err(Failure::QuotaExceeded {
            seconds: WAIT_UNSAID
        })
    );
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::QuotaExceeded { seconds: 60 }),
        jukelet_plugin_api::types::Error::RateLimited(60)
    );
}

#[test]
fn an_account_the_service_refuses_is_said_so_and_stays_signed_in() {
    let mut world = world();
    world.accounts.will_say(granted(1, true));
    world.api.will_say(json(
        403,
        "{\"error\":{\"status\":403,\"message\":\"The account may not use this app\"}}",
    ));
    let pending = world.pending();
    assert_eq!(
        world.client.finish(&pending, "made-up-code"),
        Err(Failure::NotAllowed(
            "The account may not use this app".into()
        ))
    );
    // The tokens are kept: once the household has put the account on the app's list, it need not sign in again.
    assert!(world.store.kept().is_some());
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
}

#[test]
fn a_service_that_cannot_be_reached_is_said_without_a_token() {
    let mut world = world().signed_in();
    let nowhere = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let mut client = Client::new(
        world.app.clone(),
        Hosts {
            accounts: nowhere.clone(),
            api: nowhere,
        },
        ACCOUNT,
        exchange(),
        {
            let now = world.now.clone();
            Arc::new(move || now.load(Ordering::SeqCst))
        },
        Box::new(world.store.clone()),
    );
    let Err(Failure::Unreachable(said)) = client.me() else {
        panic!("the service is not there");
    };
    assert!(!said.contains("made-up"), "{said}");
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::Unreachable(said.clone())),
        jukelet_plugin_api::types::Error::Unreachable(said)
    );
    // Its tokens are kept, and it answers when the service is back.
    world.api.will_say(me());
    assert!(world.client.me().is_ok());
    assert_eq!(
        jukelet_plugin_api::types::Error::from(Failure::SignInNeeded(Why::RanOut)),
        jukelet_plugin_api::types::Error::AuthorisationNeeded
    );
}
