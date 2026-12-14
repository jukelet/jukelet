//! Confirmations outside the conversation (ADR 0023, F-MCP-7, F-MCP-5, S-24): a call made with a token that a person
//! confirms first is kept and does nothing; a signed-in person approves it, and it is made exactly as asked, or denies
//! it; one nobody answers ends. No token approves anything, not even another of the same user.

mod common;

use common::*;
use jukelet_core::storage::{MemoryStore, Store, Write};
use jukelet_host::caller::Role;
use jukelet_host::node::Node;
use jukelet_host::server::{AccessClock, Listen, Local, Server, Tick};
use jukelet_host::users::Users;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;

/// The household with a mode, a key whose press sets off a rule that starts it, and a key beside it that opens another
/// screen.
const WITH_A_MODE: &str = r#"
schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      calm: { order: 10, item: { source: catalogue, path: sam/1 }, label: Calm }
      more: { order: 20, screen: quiet, label: More }
  quiet:
    name: Quiet
    placements:
      rain: { order: 10, item: { source: catalogue, path: sam/2 }, label: Rain }
modes:
  evening:
    name: Evening
rules:
  calm-down:
    scope: household
    when: { press: stories/calm }
    then: [{ do: mode.start, with: { mode: evening } }]
"#;

/// The node of [`WITH_A_MODE`] that has every caller sign in or carry a token, as one of the local network must, by
/// `clock`. Its users are ada, an administrator, and bob, a member.
fn serve(clock: AccessClock) -> Server {
    serve_household(WITH_A_MODE.to_owned(), clock)
}

/// The node of `household`, as [`serve`] serves [`WITH_A_MODE`].
fn serve_household(household: String, clock: AccessClock) -> Server {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    users
        .create("bob", Role::Member, "made-up password")
        .unwrap();
    let listen = Listen {
        local: Local::SignsIn,
        clock,
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::parse(&household, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// The headers of a command of the session that `name` signs in to.
fn signed_in(at: SocketAddr, name: &str) -> Vec<String> {
    let body = json!({ "name": name, "password": "made-up password" }).to_string();
    let reply = request(
        at,
        "POST",
        "/api/v1/commands/session.sign-in",
        &["Content-Type: application/json"],
        &body,
    );
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let cookie = (reply.head.lines())
        .find_map(|line| line.strip_prefix("set-cookie: jukelet-session="))
        .and_then(|line| line.split(';').next())
        .unwrap()
        .to_owned();
    let anti_forgery = reply.json()["anti-forgery"].as_str().unwrap().to_owned();
    vec![
        format!("Cookie: jukelet-session={cookie}"),
        format!("jukelet-anti-forgery: {anti_forgery}"),
        format!("Origin: http://{at}"),
        "Content-Type: application/json".into(),
    ]
}

fn command(at: SocketAddr, headers: &[String], name: &str, body: Value) -> Reply {
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    request(
        at,
        "POST",
        &format!("/api/v1/commands/{name}"),
        &headers,
        &body.to_string(),
    )
}

fn query(at: SocketAddr, headers: &[String], path: &str) -> Reply {
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    request(at, "GET", &format!("/api/v1/queries/{path}"), &headers, "")
}

fn bearer(secret: &str) -> Vec<String> {
    vec![
        format!("Authorization: Bearer {secret}"),
        "Content-Type: application/json".into(),
    ]
}

/// A token of `scopes` named `name` that the signed-in `session` makes; its secret.
fn token(at: SocketAddr, session: &[String], name: &str, scopes: Value) -> String {
    let made = command(
        at,
        session,
        "token.make",
        json!({ "name": name, "scopes": scopes }),
    );
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    made.json()["secret"].as_str().unwrap().to_owned()
}

fn status_and_reason(reply: &Reply) -> (u16, Value) {
    (reply.status, reply.json()["reason"].clone())
}

/// The identifier of a call that waits for a person, from the answer that says it waits.
fn waiting(reply: &Reply) -> String {
    assert_eq!(
        reply.status,
        202,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let answer = reply.json();
    assert_eq!(answer["kind"], "confirmation-pending", "{answer}");
    assert!(
        answer["message"].as_str().unwrap().contains("WebUI"),
        "{answer}"
    );
    answer["reason"].as_str().unwrap().to_owned()
}

/// The confirmation `id` as `headers` see it, if they see it.
fn confirmation(at: SocketAddr, headers: &[String], id: &str) -> Option<Value> {
    let listed = query(at, headers, &format!("confirmation.list?id={id}"));
    assert_eq!(
        listed.status,
        200,
        "{}",
        String::from_utf8_lossy(&listed.body)
    );
    listed.json()["confirmations"]
        .as_array()
        .unwrap()
        .first()
        .cloned()
}

fn active_mode(at: SocketAddr, headers: &[String]) -> Value {
    query(at, headers, "station.mode?station=demo").json()["active"].clone()
}

fn audited(at: SocketAddr, headers: &[String], kind: &str) -> Vec<Value> {
    let trail = query(at, headers, "audit.log").json();
    (trail["entries"].as_array().unwrap().iter())
        .filter(|entry| entry["what"]["kind"] == kind)
        .cloned()
        .collect()
}

/// A token's call that the command could not read is answered so at once, as when it is made, and nothing waits for a
/// person to approve what would only fail then, nor is counted against what may wait.
#[test]
fn a_call_the_command_cannot_read_is_refused_and_not_kept() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    for wrong in [
        json!({ "station": "demo", "mood": "evening" }),
        json!({ "station": "demo" }),
        json!({ "station": 7, "mode": "evening" }),
    ] {
        let refused = command(at, &assistant, "station.start-mode", wrong.clone());
        assert_eq!(
            status_and_reason(&refused),
            (400, json!("malformed")),
            "{wrong}: {}",
            String::from_utf8_lossy(&refused.body)
        );
    }
    let listed = query(at, &ada, "confirmation.list").json();
    assert_eq!(listed["confirmations"], json!([]), "{listed}");
    assert!(audited(at, &ada, "confirmation-asked").is_empty());
}

/// S-24, F-MCP-7: a token's start of a mode waits and does nothing; neither it nor another token, nor a program of the
/// node's machine without signing in, nor another member, approves it; the token's user, signed in, does, and the mode
/// starts exactly as asked. Each step is in the audit trail.
#[test]
fn a_token_s_call_waits_and_is_made_as_asked_once_a_person_approves_it() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let other = bearer(&token(
        at,
        &ada,
        "other",
        json!(["read", "control", "administration"]),
    ));

    let asked = json!({ "station": "demo", "mode": "evening" });
    let id = waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        asked.clone(),
    ));
    assert_eq!(active_mode(at, &ada), Value::Null);
    let waits = confirmation(at, &assistant, &id).unwrap();
    assert_eq!(waits["state"], "pending");
    assert_eq!(waits["operation"], "station.start-mode");
    assert_eq!(waits["arguments"], asked);
    assert_eq!(
        (&waits["user"], &waits["token"]),
        (&json!("ada"), &json!("assistant"))
    );

    // No token approves or denies it: neither the one that asked, nor another of the same user with more scopes.
    for token in [&assistant, &other] {
        for answer in ["confirmation.approve", "confirmation.deny"] {
            let refused = command(at, token, answer, json!({ "id": id }));
            assert_eq!(
                status_and_reason(&refused),
                (403, json!("person-needed")),
                "{answer}"
            );
        }
    }
    // Another token of the same user does not even see it.
    assert_eq!(confirmation(at, &other, &id), None);
    // Nor a program of this machine that has not signed in, which this node takes for nobody.
    let nobody = vec!["Content-Type: application/json".to_owned()];
    let refused = command(at, &nobody, "confirmation.approve", json!({ "id": id }));
    assert_eq!(status_and_reason(&refused), (401, json!("not-signed-in")));
    // Nor a member who is not the token's user, to whom it is as if it were not there.
    let bob = signed_in(at, "bob");
    let refused = command(at, &bob, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        status_and_reason(&refused),
        (400, json!("no-such-confirmation"))
    );
    assert_eq!(confirmation(at, &bob, &id), None);
    assert_eq!(active_mode(at, &ada), Value::Null);

    // The token's user, signed in, approves it: the mode starts.
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.status,
        200,
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(approved.json()["state"], "done", "{}", approved.json());
    assert_eq!(approved.json()["decided-by"], "ada");
    assert_eq!(active_mode(at, &ada)["key"], "evening");
    // Once, and no more.
    let again = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(status_and_reason(&again), (409, json!("not-pending")));
    assert_eq!(confirmation(at, &assistant, &id).unwrap()["state"], "done");

    let asked = audited(at, &ada, "confirmation-asked");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(
        asked[0]["who"],
        json!({ "kind": "user", "name": "ada", "token": "assistant" })
    );
    assert_eq!(asked[0]["what"]["operation"], "station.start-mode");
    assert!(
        !asked[0].to_string().contains("evening"),
        "no arguments: {}",
        asked[0]
    );
    let approved = audited(at, &ada, "confirmation-approved");
    assert_eq!(approved.len(), 1, "{approved:?}");
    assert_eq!(approved[0]["who"], json!({ "kind": "user", "name": "ada" }));
}

/// The owner's decision that a token's press that reaches a mode's start needs a person: the press waits and starts
/// nothing; denied, it is never made, and an approval after a denial is refused.
#[test]
fn a_token_s_press_that_would_start_a_mode_waits_and_a_denial_makes_nothing() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let surface = query(at, &ada, "node.overview").json()["surfaces"][0]
        .as_str()
        .unwrap()
        .to_owned();

    let id = waiting(&command(
        at,
        &assistant,
        "surface.press",
        json!({ "surface": surface, "key": 0 }),
    ));
    assert_eq!(active_mode(at, &ada), Value::Null);
    let playing = query(at, &ada, "playback.now-playing?output=browser/tab").json();
    assert_eq!(
        playing["now"],
        Value::Null,
        "the press played nothing: {playing}"
    );

    let denied = command(at, &ada, "confirmation.deny", json!({ "id": id }));
    assert_eq!(
        denied.status,
        200,
        "{}",
        String::from_utf8_lossy(&denied.body)
    );
    assert_eq!(denied.json()["state"], "denied");
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(status_and_reason(&approved), (409, json!("not-pending")));
    assert_eq!(active_mode(at, &ada), Value::Null);
    assert_eq!(
        confirmation(at, &assistant, &id).unwrap()["state"],
        "denied"
    );
    assert_eq!(audited(at, &ada, "confirmation-denied").len(), 1);

    // A press that reaches no mode is made at once, as before.
    let stop = command(
        at,
        &assistant,
        "playback.stop",
        json!({ "output": "browser/tab" }),
    );
    assert_eq!(stop.status, 200, "{}", String::from_utf8_lossy(&stop.body));
}

/// A press that waits for a person is made only while its key reaches what it reached when it was kept: approved as it
/// was, it starts the mode; approved after the surface turned to another screen, where the key does something else the
/// person never saw, it fails, and says why to the person and the token.
#[test]
fn an_approved_press_is_made_only_while_its_key_reaches_the_same() {
    let press = |at, headers: &[String], key: u32| {
        let surface = query(at, headers, "node.overview").json()["surfaces"][0]
            .as_str()
            .unwrap()
            .to_owned();
        command(
            at,
            headers,
            "surface.press",
            json!({ "surface": surface, "key": key }),
        )
    };
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let id = waiting(&press(at, &assistant, 0));
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(active_mode(at, &ada)["key"], "evening");
    drop(server);

    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let id = waiting(&press(at, &assistant, 0));
    // The person turns the surface to another screen, where the key shows something else.
    assert_eq!(press(at, &ada, 1).status, 200);
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "failed",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(approved.json()["error"]["reason"], "changed");
    assert_eq!(active_mode(at, &ada), Value::Null);
    let told = confirmation(at, &assistant, &id).unwrap();
    assert_eq!(told["state"], "failed");
    assert_eq!(told["error"]["reason"], "changed");
}

/// A press on a key that shows what plays is made once approved though what plays changed while it waited: the key
/// shows another title, and does what it did.
#[test]
fn an_approved_press_on_a_key_that_shows_what_plays_is_made_after_the_title_changed() {
    let household = WITH_A_MODE
        .replacen(
            "      calm: { order: 10,",
            "      playing: { order: 5, widget: now-playing, label: Cisza }\n      \
             radio: { order: 15, item: { source: catalogue, path: trojka }, label: Radio }\n      calm: { order: 10,",
            1,
        )
        .replacen("when: { press: stories/calm }", "when: { press: stories/playing }", 1);
    let server = serve_household(household, AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let surface = query(at, &ada, "node.overview").json()["surfaces"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let screen = format!("surface.screen?surface={surface}");
    let shown = |label: &Value| {
        (0..100)
            .map(|_| {
                let now = query(at, &ada, &screen).json()["keys"][0]["label"].clone();
                if now == *label {
                    std::thread::sleep(Duration::from_millis(50));
                }
                now
            })
            .find(|now| now != label)
    };
    // The person plays on the deck: calm at key 1, the radio at key 2.
    let play = |key: u32| {
        let pressed = command(
            at,
            &ada,
            "surface.press",
            json!({ "surface": surface, "key": key }),
        );
        assert_eq!(
            pressed.status,
            200,
            "{}",
            String::from_utf8_lossy(&pressed.body)
        );
    };

    play(1);
    let first = shown(&json!("Cisza")).expect("the key shows what plays");
    let id = waiting(&command(
        at,
        &assistant,
        "surface.press",
        json!({ "surface": surface, "key": 0 }),
    ));
    play(2);
    assert!(shown(&first).is_some(), "the key shows the other title");
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(active_mode(at, &ada)["key"], "evening");
}

/// S-24: a call nobody answers ends after a quarter of an hour, and is then not made.
#[test]
fn a_call_nobody_answers_ends_and_is_not_made() {
    let clock = AccessClock::held(None);
    let server = serve(clock.clone());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let id = waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    ));
    clock.advance(Duration::from_secs(14 * 60));
    assert_eq!(confirmation(at, &ada, &id).unwrap()["state"], "pending");
    clock.advance(Duration::from_secs(60));
    assert_eq!(
        confirmation(at, &assistant, &id).unwrap()["state"],
        "expired"
    );
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(status_and_reason(&approved), (409, json!("not-pending")));
    assert_eq!(active_mode(at, &ada), Value::Null);
    let expired = audited(at, &ada, "confirmation-expired");
    assert_eq!(expired.len(), 1, "{expired:?}");
    assert_eq!(expired[0]["who"], json!({ "kind": "local" }));
}

/// S-24: an agent with an administration token asks for a new token; nothing is made until its user approves it, and
/// then the token that asked, alone, is given the new secret.
#[test]
fn a_token_made_by_a_token_waits_and_its_secret_goes_to_the_token_alone() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let secret = token(
        at,
        &ada,
        "assistant",
        json!(["read", "control", "administration"]),
    );
    let assistant = bearer(&secret);
    let id = waiting(&command(
        at,
        &assistant,
        "token.make",
        json!({ "name": "more", "scopes": ["administration"], "days": 1 }),
    ));
    let tokens = |headers: &[String]| query(at, headers, "token.list").json()["tokens"].clone();
    assert_eq!(tokens(&ada).as_array().unwrap().len(), 1);

    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.status,
        200,
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(approved.json()["state"], "done");
    assert_eq!(
        approved.json()["result"],
        Value::Null,
        "the person is not given the secret"
    );
    assert_eq!(tokens(&ada).as_array().unwrap().len(), 2);
    let made = confirmation(at, &assistant, &id).unwrap();
    let new = made["result"]["secret"].as_str().unwrap();
    assert!(new.starts_with("jukelet-") && new != secret);
    assert_eq!(confirmation(at, &ada, &id).unwrap()["result"], Value::Null);
}

/// A token revoked while its call waits makes nothing when the call is approved; what a token may never make, as a
/// user with a password, does not wait at all; and what a token may not call by its scopes is refused, not kept.
#[test]
fn a_revoked_token_makes_nothing_and_what_no_token_makes_does_not_wait() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let reader = bearer(&token(at, &ada, "reader", json!(["read"])));
    let administers = bearer(&token(at, &ada, "administers", json!(["administration"])));

    let id = waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    ));
    let revoked = command(at, &ada, "token.revoke", json!({ "name": "assistant" }));
    assert_eq!(revoked.status, 200);
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.status,
        200,
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(approved.json()["state"], "failed");
    assert_eq!(approved.json()["error"]["reason"], "token-not-valid");
    assert_eq!(active_mode(at, &ada), Value::Null);

    let create = json!({ "name": "dan", "role": "guest", "password": "made-up password" });
    let refused = command(at, &administers, "user.create", create);
    assert_eq!(status_and_reason(&refused), (403, json!("person-needed")));
    let refused = command(
        at,
        &reader,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    );
    assert_eq!(status_and_reason(&refused), (403, json!("override-needed")));
    let listed = query(at, &ada, "confirmation.list").json();
    assert_eq!(
        listed["confirmations"].as_array().unwrap().len(),
        1,
        "{listed}"
    );
}

/// A member approves only what the member may make: a call of its own token that needs a grant the member lacks
/// waits on, refused for the member as for the call itself.
#[test]
fn a_person_approves_only_what_the_person_may_make() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let bob = signed_in(at, "bob");
    let assistant = bearer(&token(at, &bob, "assistant", json!(["read", "control"])));
    let id = waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    ));
    // A member may override restrictions, so bob approves his own token's call; an administrator may approve it too,
    // but only one of them makes it.
    let ada = signed_in(at, "ada");
    assert_eq!(confirmation(at, &ada, &id).unwrap()["user"], "bob");
    let approved = command(at, &bob, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(active_mode(at, &ada)["key"], "evening");
}

/// S-24: a token of the default scopes is refused a new token outright, and nothing waits; one of `administration` that
/// asks for a token that would give more than it does itself waits, and is not made even once a person approves it.
#[test]
fn a_token_cannot_have_a_person_grant_it_more_than_it_has() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let plain = bearer(&token(at, &ada, "plain", json!(["read", "control"])));
    let refused = command(
        at,
        &plain,
        "token.make",
        json!({ "name": "more", "scopes": ["administration"] }),
    );
    assert_eq!(
        status_and_reason(&refused),
        (403, json!("administration-needed"))
    );
    let listed = query(at, &ada, "confirmation.list").json();
    assert_eq!(listed["confirmations"], json!([]), "{listed}");

    let administers = bearer(&token(at, &ada, "administers", json!(["administration"])));
    let id = waiting(&command(
        at,
        &administers,
        "token.make",
        json!({ "name": "more", "scopes": ["read", "administration"] }),
    ));
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "failed",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(approved.json()["error"]["reason"], "token-gives-more");
    let tokens = query(at, &ada, "token.list").json()["tokens"].clone();
    assert_eq!(tokens.as_array().unwrap().len(), 2, "{tokens}");
}

/// S-24: a token does not make a token that outlives it, even once a person approves it: the new token would go on
/// granting what the asking token gives after the asking token ended. One that ends before it is made, and one asked
/// for without its days ends when the asking token ends, which the person is shown before approving it.
#[test]
fn a_token_cannot_have_a_person_make_a_token_that_outlives_it() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let made = command(
        at,
        &ada,
        "token.make",
        json!({ "name": "administers", "scopes": ["read", "administration"], "days": 30 }),
    );
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));
    let administers = bearer(made.json()["secret"].as_str().unwrap());
    let asker_ends = made.json()["token"]["expires"].clone();
    let approve = |asked: Value| {
        let id = waiting(&command(at, &administers, "token.make", asked));
        let shown = confirmation(at, &ada, &id).unwrap();
        let approved = command(at, &ada, "confirmation.approve", json!({ "id": id })).json();
        (shown, approved)
    };
    let (_, longer) = approve(json!({ "name": "longer", "scopes": ["read"], "days": 31 }));
    assert_eq!(longer["state"], "failed", "{longer}");
    assert_eq!(longer["error"]["reason"], "token-gives-more");
    let (_, shorter) = approve(json!({ "name": "shorter", "scopes": ["read"], "days": 29 }));
    assert_eq!(shorter["state"], "done", "{shorter}");
    let (shown, plain) = approve(json!({ "name": "plain", "scopes": ["read"] }));
    assert_eq!(plain["state"], "done", "{plain}");
    assert_eq!(shown["token-ends"], asker_ends, "{shown}");
    let tokens = query(at, &ada, "token.list").json()["tokens"].clone();
    let names: Vec<&str> = (tokens.as_array().unwrap().iter())
        .map(|token| token["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["administers", "plain", "shorter"], "{tokens}");
    assert_eq!(tokens[1]["expires"], asker_ends, "{tokens}");
}

/// A token made under the name of a revoked one is another token: it is not shown what the revoked one asked for, nor
/// given the secret of a token made for it, and its calls are counted apart.
#[test]
fn a_new_token_of_a_revoked_one_s_name_is_not_given_what_it_asked_for() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let scopes = json!(["read", "control", "administration"]);
    let first = bearer(&token(at, &ada, "assistant", scopes.clone()));
    let id = waiting(&command(
        at,
        &first,
        "token.make",
        json!({ "name": "more", "scopes": ["read"], "days": 1 }),
    ));
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert!(confirmation(at, &first, &id).unwrap()["result"]["secret"].is_string());

    let revoked = command(at, &ada, "token.revoke", json!({ "name": "assistant" }));
    assert_eq!(revoked.status, 200);
    let again = bearer(&token(at, &ada, "assistant", scopes));
    assert_eq!(confirmation(at, &again, &id), None);
    let listed = query(at, &again, "confirmation.list").json();
    assert_eq!(listed["confirmations"], json!([]), "{listed}");
}

/// The household of [`WITH_A_MODE`] with a private profile, `dad`, which the station may listen as.
fn with_a_private_profile() -> String {
    WITH_A_MODE.replacen(
        "  family: { name: Rodzina, home: stories }\n",
        "  family: { name: Rodzina, home: stories }\n  dad: { name: Dad, home: stories, visibility: private }\n",
        1,
    )
}

/// The node of [`with_a_private_profile`], whose programs of this machine are its local caller, as `jukeletd run`
/// takes them; its user is ada, an administrator.
fn serve_trusted() -> Server {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let household = with_a_private_profile();
    Server::start_with(Listen::at("127.0.0.1:0".parse().unwrap()), move |_media| {
        let config = jukelet_host::config::parse(&household, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut node = Node::start(&config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// A tool's call over MCP at `/mcp` with the token's secret, as an assistant of 2026-07-28 sends it; the text of its
/// result.
fn tool(at: SocketAddr, secret: &str, name: &str, arguments: Value) -> String {
    let message = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
                "io.modelcontextprotocol/clientInfo": { "name": "made-up-client", "version": "1.0.0" },
            },
        },
    });
    let authorization = format!("Authorization: Bearer {secret}");
    let named = format!("Mcp-Name: {name}");
    let headers = [
        "Content-Type: application/json",
        "Accept: application/json, text/event-stream",
        "MCP-Protocol-Version: 2026-07-28",
        "Mcp-Method: tools/call",
        named.as_str(),
        authorization.as_str(),
    ];
    let reply = request(at, "POST", "/mcp", &headers, &message.to_string());
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let answer = reply.json();
    let content = answer["result"]["content"].as_array().unwrap();
    content.last().unwrap()["text"].as_str().unwrap().to_owned()
}

/// F-PRF-3: an assistant's call that waited is held to the assistant's guard of private profiles again when a person
/// approves it. A mode start asked while the family listened is not made once the station listens as a private profile,
/// and the confirmation says why; asked and approved while the family listens, it is made.
#[test]
fn an_assistant_s_call_is_not_made_for_a_private_profile_that_listens_by_its_approval() {
    let server = serve_trusted();
    let at = server.address();
    let ada = signed_in(at, "ada");
    let secret = token(at, &ada, "assistant", json!(["read", "control"]));
    let local = vec!["Content-Type: application/json".to_owned()];
    let start = json!({ "station": "demo", "mode": "evening" });

    let said = tool(at, &secret, "station_start-mode", start.clone());
    assert!(
        said.starts_with("Not done yet: this waits for a person"),
        "{said}"
    );
    let id = said.rsplit('"').nth(1).unwrap().to_owned();
    let switched = command(
        at,
        &local,
        "station.switch-profile",
        json!({ "station": "demo", "profile": "dad" }),
    );
    assert_eq!(
        switched.status,
        200,
        "{}",
        String::from_utf8_lossy(&switched.body)
    );
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    let answer = approved.json();
    assert_eq!(answer["state"], "failed", "{answer}");
    assert_eq!(answer["error"]["reason"], "private-profile", "{answer}");
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("private profile")
    );
    assert_eq!(active_mode(at, &ada), Value::Null);
    let seen = confirmation(at, &bearer(&secret), &id).unwrap();
    assert_eq!(seen["error"]["reason"], "private-profile");

    let back = command(
        at,
        &local,
        "station.switch-profile",
        json!({ "station": "demo", "profile": "family" }),
    );
    assert_eq!(back.status, 200, "{}", String::from_utf8_lossy(&back.body));
    let said = tool(at, &secret, "station_start-mode", start);
    let id = said.rsplit('"').nth(1).unwrap().to_owned();
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    assert_eq!(active_mode(at, &ada)["key"], "evening");
}

/// The household of [`WITH_A_MODE`] that keeps a history, whose profile `family` has listened to `plays` plays.
fn serve_with_a_history(plays: u64) -> Server {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let listen = Listen {
        local: Local::SignsIn,
        clock: AccessClock::system(),
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let document = WITH_A_MODE.replacen(
        "schema: 1\n",
        "schema: 1\nhousehold: { history: true }\n",
        1,
    );
    Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::parse(&document, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let mut store = MemoryStore::default();
        let entry = |number: u64, entry: Value| Write::Append {
            journal: "history/family".into(),
            entry: serde_json::to_vec(&entry).unwrap_or_else(|_| unreachable!("{number}")),
        };
        let at = 1_796_299_200_000_u64;
        let batch = (1..=plays)
            .flat_map(|number| {
                let session = format!("ses_{number:0>26}");
                [
                    entry(
                        number,
                        json!({
                            "version": 1, "session": session, "at": at + number, "confidence": "trusted",
                            "entry": "started", "item": "itm_00000000000000000000000002",
                            "title": format!("Song {number}"), "owner": "family", "output": "tab",
                            "station": "demo", "origin": "device", "date": "2026-12-01",
                        }),
                    ),
                    entry(
                        number,
                        json!({
                            "version": 1, "session": session, "at": at + number + 1, "confidence": "trusted",
                            "entry": "ended", "heard-ms": 1_000, "finished": false,
                        }),
                    ),
                ]
            })
            .collect();
        store.apply(batch).map_err(|error| vec![error.to_string()])?;
        let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("confirmations")
            .join("with-a-history");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(|error| vec![error.to_string()])?;
        let mut node =
            Node::start_keeping(&folder, Box::new(store), &config, &Simulators::default(), None)?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// A token's deletion of a history waits for a person once, and the approval makes it whole: a history longer than one
/// part of a deletion is deleted to its end, with no part waiting for the person again.
#[test]
fn an_approved_deletion_of_a_history_is_made_whole() {
    let server = serve_with_a_history(1_250);
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(
        at,
        &ada,
        "assistant",
        json!(["read", "control", "administration"]),
    ));
    let id = waiting(&command(
        at,
        &assistant,
        "history.delete",
        json!({ "profile": "family" }),
    ));
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
    assert_eq!(
        approved.json()["state"],
        "done",
        "{}",
        String::from_utf8_lossy(&approved.body)
    );
    let told = confirmation(at, &assistant, &id).unwrap();
    assert_eq!(told["result"]["entries"], 2_500, "{told}");
    assert!(told["result"].get("more-after").is_none(), "{told}");
    let left = query(at, &ada, "history.list?profile=family").json();
    assert_eq!(left["plays"], json!([]), "{left}");
    // Nothing else waits for the person.
    let listed = query(at, &ada, "confirmation.list").json();
    assert_eq!(
        listed["confirmations"].as_array().unwrap().len(),
        1,
        "{listed}"
    );
}

/// One user's tokens do not fill the table: all of them together have at most 16 calls waiting, so another user's token
/// still has its call wait for a person.
#[test]
fn one_user_s_tokens_do_not_keep_another_s_calls_from_waiting() {
    let server = serve(AccessClock::system());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let start = json!({ "station": "demo", "mode": "evening" });
    let mut waited = 0;
    for name in ["first", "second", "third"] {
        let secret = bearer(&token(at, &ada, name, json!(["read", "control"])));
        for _ in 0..8 {
            let reply = command(at, &secret, "station.start-mode", start.clone());
            match reply.status {
                202 => waited += 1,
                _ => assert_eq!(status_and_reason(&reply), (409, json!("too-many-pending"))),
            }
        }
    }
    assert_eq!(waited, 16, "ada's tokens have 16 calls waiting at most");
    let bob = signed_in(at, "bob");
    let assistant = bearer(&token(at, &bob, "assistant", json!(["read", "control"])));
    waiting(&command(at, &assistant, "station.start-mode", start));
}

/// A household kept in a folder, so that a person changes its configuration through the API: a scene that sends a
/// request no key sends, which a token's run of waits for a person.
const WITH_A_SCENE: &str = r#"schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output, settings: { volume: true } }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
profiles:
  family: { name: Rodzina, home: stories }
screens:
  stories:
    name: Stories
    placements:
      calm: { order: 10, item: { source: catalogue, path: sam/1 }, label: Calm }
http-requests:
  heating: { method: POST, url: "http://127.0.0.1:9/down" }
  alarm: { method: POST, url: "http://127.0.0.1:9/alarm" }
scenes:
  warm:
    steps:
      - { do: volume.set, with: { percent: 40 } }
      - { do: http.request, with: { request: heating } }
"#;

/// The node of [`WITH_A_SCENE`], kept in the folder `name`, with ada, an administrator.
fn serve_with_a_scene(name: &str) -> Server {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("confirmations")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), WITH_A_SCENE).unwrap();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let listen = Listen {
        local: Local::SignsIn,
        clock: AccessClock::system(),
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    Server::start_with(listen, move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = jukelet_host::config::Layers::read(&folder).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        let mut editor = jukelet_host::config::editor::Editor::new(&folder);
        editor.start(true).map_err(|error| vec![error.message])?;
        node.set_configuration(Box::new(Kept { editor, plugins }));
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// A token's scene that waits for a person runs, once approved, only while it does what it did when it was kept: a
/// person who approves a scene approves its steps as they were. Approved as kept, it runs; approved after the scene was
/// changed to send another request, it fails (`changed`), and none of its steps runs.
#[test]
fn an_approved_scene_runs_only_while_it_does_the_same() {
    let server = serve_with_a_scene("scene-unchanged");
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let run = json!({ "station": "demo", "scene": "warm" });
    let id = waiting(&command(at, &assistant, "scene.run", run.clone()));
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id })).json();
    assert_eq!(approved["state"], "done", "{approved}");
    drop(server);

    let server = serve_with_a_scene("scene-changed");
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let volume =
        |at| query(at, &ada, "playback.now-playing?output=browser/tab").json()["volume"].clone();
    let before = volume(at);
    assert!(before.is_number(), "the output says its volume: {before}");
    let id = waiting(&command(at, &assistant, "scene.run", run));
    let steps = json!([
        { "do": "volume.set", "with": { "percent": 40 } },
        { "do": "http.request", "with": { "request": "heating" } },
        { "do": "http.request", "with": { "request": "alarm" } },
    ]);
    let changed = command(
        at,
        &ada,
        "config.change",
        json!({ "edits": [{ "set": { "path": ["scenes", "warm", "steps"], "value": steps } }] }),
    );
    assert_eq!(
        changed.status,
        200,
        "{}",
        String::from_utf8_lossy(&changed.body)
    );
    let approved = command(at, &ada, "confirmation.approve", json!({ "id": id })).json();
    assert_eq!(approved["state"], "failed", "{approved}");
    assert_eq!(approved["error"]["reason"], "changed");
    assert_eq!(
        confirmation(at, &assistant, &id).unwrap()["error"]["reason"],
        "changed"
    );
    assert_eq!(volume(at), before, "no step of the scene ran");
}

/// A token's change of the configuration that sets what can grant access, as a password in a plugin's settings or a
/// header of a request, is refused outright (`person-needed`), not kept: kept, it would be shown as it was sent in the
/// WebUI and to whoever lists what waits, though the configuration shows it to nobody. A change of the same sections
/// without such a value still waits for a person.
#[test]
fn a_change_that_sets_what_grants_access_is_never_kept_to_be_shown() {
    let server = serve_with_a_scene("secret-not-kept");
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(
        at,
        &ada,
        "assistant",
        json!(["read", "control", "administration"]),
    ));
    let set = |path: Value, value: Value| json!({ "edits": [{ "set": { "path": path, "value": value } }] });
    let header = set(
        json!(["http-requests", "heating", "headers", "Authorization"]),
        json!("Bearer jukelet-made-up-secret"),
    );
    let password = set(
        json!(["outputs", "browser", "settings", "password"]),
        json!("jukelet-made-up-secret"),
    );
    let address = set(
        json!(["http-requests", "heating", "url"]),
        json!("http://someone:jukelet-made-up-secret@127.0.0.1:9/down"),
    );
    for change in [header, password, address] {
        let refused = command(at, &assistant, "config.change", change);
        assert_eq!(status_and_reason(&refused), (403, json!("person-needed")));
        assert!(!String::from_utf8_lossy(&refused.body).contains("jukelet-made-up-secret"));
    }
    let listed = query(at, &ada, "confirmation.list").json();
    assert_eq!(listed["confirmations"], json!([]), "{listed}");
    // A change of the same section that grants nothing waits for a person, as before.
    waiting(&command(
        at,
        &assistant,
        "config.change",
        set(
            json!(["http-requests", "heating", "url"]),
            json!("http://127.0.0.1:9/up"),
        ),
    ));
}

/// A call nobody answers is in the audit trail as expired soon after its time is up, also while nobody asks the node
/// about what waits, and it says that it ended when its time was up.
#[test]
fn a_call_nobody_answers_is_audited_as_expired_while_nobody_asks() {
    let clock = AccessClock::held(None);
    let server = serve(clock.clone());
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    let id = waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    ));
    clock.advance(Duration::from_secs(16 * 60));
    // Only the audit trail is read: nothing asks about what waits.
    let mut expired = Vec::new();
    for _ in 0..150 {
        expired = audited(at, &ada, "confirmation-expired");
        if !expired.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        expired.len(),
        1,
        "the expiry was audited while nobody asked"
    );
    clock.advance(Duration::from_secs(30 * 60));
    let told = confirmation(at, &assistant, &id).unwrap();
    assert_eq!(told["state"], "expired");
    assert_eq!(told["decided"], told["expires"], "{told}");
}

/// The node of [`WITH_A_MODE`] that keeps its state, the audit trail among it, in the folder `name`, as it was left.
fn serve_keeping(folder: &std::path::Path) -> Server {
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let listen = Listen {
        local: Local::SignsIn,
        clock: AccessClock::system(),
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let folder = folder.to_owned();
    Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::parse(WITH_A_MODE, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let store = jukelet_host::storage::SqliteStore::open(folder.join("state.db"))
            .map_err(|error| vec![error.to_string()])?;
        let mut node = Node::start_keeping(
            &folder,
            Box::new(store),
            &config,
            &Simulators::default(),
            None,
        )?;
        node.use_users(users);
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

/// A call that waits as the node stops, which forgets it, is in the audit trail as expired: the trail has no call
/// asked for without an end where the node stopped as it should.
#[test]
fn a_call_that_waits_as_the_node_stops_is_audited_as_expired() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("confirmations")
        .join("stopped");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let server = serve_keeping(&folder);
    let at = server.address();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(at, &ada, "assistant", json!(["read", "control"])));
    waiting(&command(
        at,
        &assistant,
        "station.start-mode",
        json!({ "station": "demo", "mode": "evening" }),
    ));
    assert!(audited(at, &ada, "confirmation-expired").is_empty());
    drop(server);

    let server = serve_keeping(&folder);
    let at = server.address();
    let ada = signed_in(at, "ada");
    assert_eq!(audited(at, &ada, "confirmation-asked").len(), 1);
    assert_eq!(audited(at, &ada, "confirmation-expired").len(), 1);
}

/// The household of [`serve_with_files`]: a screen with two tiles and a second profile, in a document of its own.
const WITH_TILES: &str = r#"schema: 1
sources:
  catalogue: { plugin: simulated-source }
outputs:
  browser: { plugin: simulated-output }
stations:
  demo:
    surfaces:
      - { plugin: virtual-surface, settings: { rows: 2, columns: 3, size: 72 } }
    output: browser/tab
    default-profile: family
    selectable-profiles: [family, leo]
profiles:
  family: { name: Rodzina, home: stories }
  leo: { name: Leo, home: stories, screens: [stories] }
screens:
  stories:
    name: Stories
    placements:
      calm: { order: 10, item: { source: catalogue, path: sam/1 }, label: Calm }
      rain: { order: 20, item: { source: catalogue, path: sam/2 }, label: Rain }
"#;

/// The node of [`WITH_TILES`] read from a folder named `name`, whose documents its commands change, with the users of
/// [`serve`]; and the household's document.
fn serve_with_files(name: &str) -> (Server, std::path::PathBuf) {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("confirmations")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), WITH_TILES).unwrap();
    let users = Users::in_memory();
    users.create_first("ada", "made-up password").unwrap();
    let files = folder.clone();
    let listen = Listen {
        local: Local::SignsIn,
        ..Listen::at("127.0.0.1:0".parse().unwrap())
    };
    let server = Server::start_with(listen, move |_media| {
        let config = jukelet_host::config::Layers::read(&files)
            .and_then(|layers| layers.config())
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let plugins = Simulators::default();
        let mut node = Node::start(&config, &plugins, None)?;
        node.use_users(users);
        let editor = jukelet_host::config::editor::Editor::new(&files);
        node.set_configuration(Box::new(Kept { editor, plugins }));
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    (server, folder)
}

/// A token's removal of a tile, its key bound to a switch of profile and its change of who sees a tile wait for a person
/// and change nothing; approved, each is made as the person saw it, and one whose tile changed meanwhile is not made.
#[test]
fn a_token_s_change_of_a_tile_that_a_person_confirms_waits_for_the_person() {
    let (server, folder) = serve_with_files("tiles");
    let at = server.address();
    let home = || std::fs::read_to_string(folder.join("home.yaml")).unwrap();
    let ada = signed_in(at, "ada");
    let assistant = bearer(&token(
        at,
        &ada,
        "assistant",
        json!(["read", "control", "administration"]),
    ));
    let approve = |id: &str| {
        let approved = command(at, &ada, "confirmation.approve", json!({ "id": id }));
        assert_eq!(
            approved.status,
            200,
            "{}",
            String::from_utf8_lossy(&approved.body)
        );
        approved.json()
    };

    // A dry run of a removal, or of a key that switches the profile, changes nothing: it is answered and nothing
    // waits.
    for (name, body) in [
        (
            "tile.remove",
            json!({ "screen": "stories", "tile": "rain", "dry-run": true }),
        ),
        (
            "tile.bind",
            json!({ "screen": "stories", "tile": "calm", "gesture": "long-press",
            "action": { "do": "profile.switch", "with": { "profile": "leo" } }, "dry-run": true }),
        ),
    ] {
        let previewed = command(at, &assistant, name, body);
        assert_eq!(
            previewed.status,
            200,
            "{name}: {}",
            String::from_utf8_lossy(&previewed.body)
        );
        assert_eq!(previewed.json()["made"], false, "{name}");
    }
    let pending = query(at, &ada, "confirmation.list").json();
    assert_eq!(pending["confirmations"], json!([]), "{pending}");
    assert_eq!(home(), WITH_TILES);

    // A removal waits, by the command's own word.
    let id = waiting(&command(
        at,
        &assistant,
        "tile.remove",
        json!({ "screen": "stories", "tile": "rain" }),
    ));
    assert_eq!(home(), WITH_TILES);
    assert_eq!(approve(&id)["state"], "done");
    assert!(!home().contains("rain:"), "{}", home());

    // A key bound to a switch of profile waits, as the node finds once it has read the command; who sees a tile too.
    let binding = json!({ "screen": "stories", "tile": "calm", "gesture": "long-press",
        "action": { "do": "profile.switch", "with": { "profile": "leo" } } });
    let bound = waiting(&command(at, &assistant, "tile.bind", binding.clone()));
    let hidden = waiting(&command(
        at,
        &assistant,
        "tile.hide-for",
        json!({ "screen": "stories", "tile": "calm", "profile": "leo" }),
    ));
    // Another action is bound at once.
    let told = command(
        at,
        &assistant,
        "tile.bind",
        json!({ "screen": "stories", "tile": "calm", "gesture": "double-press",
            "action": { "do": "say.time" } }),
    );
    assert_eq!(told.status, 200, "{}", String::from_utf8_lossy(&told.body));
    // The person changes the tile the binding is for while it waits: the binding is not made, as the person confirmed
    // it for the tile as it was.
    let relabelled = command(
        at,
        &ada,
        "tile.update",
        json!({ "screen": "stories", "tile": "calm", "label": "Quiet" }),
    );
    assert_eq!(relabelled.status, 200);
    let answer = approve(&bound);
    assert_eq!(answer["state"], "failed", "{answer}");
    assert_eq!(answer["error"]["reason"], "changed");
    assert!(!home().contains("profile.switch"), "{}", home());
    // Asked again of the tile as it is now, it is made once approved.
    let bound = waiting(&command(at, &assistant, "tile.bind", binding));
    assert_eq!(approve(&bound)["state"], "done");
    assert!(home().contains("profile.switch"), "{}", home());
    // The list of the profile's screens is as it was, so its change is made.
    assert_eq!(approve(&hidden)["state"], "done");
    assert!(
        home().contains(r#"{"hidden-placements":["calm"],"screen":"stories"}"#),
        "{}",
        home()
    );
}
