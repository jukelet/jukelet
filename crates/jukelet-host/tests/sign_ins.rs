//! A sign-in begun on the node's page and completed with the answer the project's relay page sends that page back
//! with (ADR 0039): the state the node gives it, the origin it names, and an answer taken once, within its time. The
//! simulated service stands in for a real one; every address, code and account here is made up.

mod common;

use common::*;
use jukelet_api::account::{BeginSignIn, CompleteSignIn, FinishSignIn, SignInState, SignOut};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_host::caller::{Caller, Role};
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_simulators::Accounts;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

const STREAMING: &str = r#"
schema: 1
sources:
  streaming:
    plugin: simulated-source
    settings: { service: true }
    accounts:
      family: {}
      kids: {}
    default-account: family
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
      tune: { order: 10, item: { source: streaming, path: tune } }
"#;

/// The origin of the node's page in these tests: an address of a documentation network would not do, as it is not
/// a local one, so a private address stands for the household's.
const PAGE: &str = "http://192.168.0.7:7878";

/// The simulated service with the accounts `family`, signed in, and `kids`, whose sign-in ran out.
fn simulators() -> Simulators {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    plugins
}

fn node() -> (Node, Simulators) {
    let plugins = simulators();
    let config = parse(STREAMING, "home.yaml").unwrap();
    let node = Node::start(&config, &plugins, None).expect("the node starts");
    (node, plugins)
}

fn begin(account: &str, origin: Option<&str>) -> BeginSignIn {
    BeginSignIn {
        source: "streaming".parse().unwrap(),
        account: account.into(),
        origin: origin.map(str::to_owned),
    }
}

/// The state in the address a sign-in was begun at.
fn state_of(open: &str) -> String {
    let (_, state) = open
        .split_once("&state=")
        .expect("the address has the state");
    state.to_owned()
}

fn code(state: &str, code: &str) -> CompleteSignIn {
    CompleteSignIn {
        state: state.into(),
        code: Some(code.into()),
        error: None,
    }
}

fn reason(answer: Result<impl std::fmt::Debug, Error>) -> (ErrorKind, String) {
    let error = answer.unwrap_err();
    (error.kind, error.reason.unwrap_or_default())
}

#[test]
fn a_sign_in_begun_on_a_page_is_completed_by_its_state_alone() {
    let (mut node, _plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    // The state is a random check and, after a dot, the page's origin in base64url, which the relay page reads.
    let state = state_of(&begun.open);
    let (check, origin) = state.split_once('.').expect("the state names the origin");
    assert_eq!(check.len(), 22, "{state}");
    assert!(
        (check.bytes()).all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
        "{state}"
    );
    assert_eq!(origin, "aHR0cDovLzE5Mi4xNjguMC43Ojc4Nzg");
    // Begun again, the state is new.
    let again = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let state = state_of(&again.open);
    assert_ne!(state, state_of(&begun.open));
    // The earlier state answers nothing now.
    assert_eq!(
        reason(node.complete_sign_in(
            &local,
            &code(&state_of(&begun.open), &Accounts::code("kids"))
        )),
        (ErrorKind::Conflict, "not-begun".into())
    );

    // The answer names neither the source nor the account: the node finds them by the state.
    let completed = node
        .complete_sign_in(&local, &code(&state, &Accounts::code("kids")))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&completed).unwrap(),
        json!({
            "source": "streaming",
            "account": "kids",
            "state": "signed-in",
            "who": "simulated kids",
        })
    );
    // The same answer again, as from a page that lost the first reply, is told the same; another is refused.
    let repeated = node.complete_sign_in(&local, &code(&state, &Accounts::code("kids")));
    assert_eq!(repeated.unwrap().account, "kids");
    assert_eq!(
        reason(node.complete_sign_in(&local, &code(&state, "signed-in-family"))),
        (ErrorKind::Conflict, "answered".into())
    );
    // What was brought is not in the log, and the sign-in is in it once.
    let log = node.take_log().join("\n");
    assert!(
        !log.contains(&state) && !log.contains("signed-in-kids"),
        "{log}"
    );
    assert_eq!(
        (log.matches("the account 'kids' of the source 'streaming' was signed in")).count(),
        1,
        "{log}"
    );
}

#[test]
fn the_answer_comes_back_only_to_the_page_that_asks_on_a_local_network() {
    let (mut node, _plugins) = node();
    let local = Caller::local();
    // An origin that is not the page's that asks, or without a page, as a program that is no browser.
    for (origin, page) in [
        (PAGE, None),
        (PAGE, Some("http://192.168.0.8:7878")),
        ("http://192.168.0.8:7878", Some(PAGE)),
    ] {
        assert_eq!(
            reason(node.begin_sign_in_from(&local, &begin("kids", Some(origin)), page)),
            (ErrorKind::Validation, "origin-not-the-page".into()),
            "{origin} {page:?}"
        );
    }
    assert_eq!(
        reason(node.begin_sign_in(&local, &begin("kids", Some(PAGE)))),
        (ErrorKind::Validation, "origin-not-the-page".into())
    );
    // A page that is not on a local network, as the relay page tells one.
    for origin in [
        "http://192.0.2.7:7878",
        "http://198.51.100.7",
        "http://[2001:db8::7]:7878",
        "https://jukebox.example",
        "http://jukebox.example.org",
    ] {
        assert_eq!(
            reason(node.begin_sign_in_from(&local, &begin("kids", Some(origin)), Some(origin))),
            (ErrorKind::Validation, "origin-not-local".into()),
            "{origin}"
        );
    }
    // Refused, nothing was begun: the source was not asked.
    assert!(
        !node
            .take_log()
            .iter()
            .any(|line| line.contains("was begun")),
        "nothing was begun"
    );
    // Names a household gives its node on its network are taken.
    for origin in [
        "http://jukebox.local",
        "http://jukebox:7878",
        "http://[fd00::7]:7878",
    ] {
        let begun = node.begin_sign_in_from(&local, &begin("kids", Some(origin)), Some(origin));
        assert!(begun.is_ok(), "{origin}: {begun:?}");
    }
    // An account or a source the configuration does not have is said first.
    assert_eq!(
        reason(node.begin_sign_in_from(&local, &begin("guests", Some(PAGE)), Some(PAGE))),
        (ErrorKind::Validation, "unknown-account".into())
    );
}

#[test]
fn an_answer_is_taken_within_ten_minutes_and_with_its_state_only() {
    let (mut node, _plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let state = state_of(&begun.open);
    // A state of no sign-in, or a part of one, finds none.
    let (check, _) = state.split_once('.').unwrap();
    for other in [check, &state[..state.len() - 1], &format!("{state}A"), ""] {
        assert_eq!(
            reason(node.complete_sign_in(&local, &code(other, &Accounts::code("kids")))),
            (ErrorKind::Conflict, "not-begun".into()),
            "{other}"
        );
    }
    // An answer is a code or a refusal, one of them.
    for (code, error) in [
        (None, None),
        (Some("made-up"), Some("access_denied")),
        (Some(""), None),
    ] {
        let complete = CompleteSignIn {
            state: state.clone(),
            code: code.map(str::to_owned),
            error: error.map(str::to_owned),
        };
        assert_eq!(
            reason(node.complete_sign_in(&local, &complete)),
            (ErrorKind::Validation, "malformed".into())
        );
    }
    // Ten minutes later, the sign-in takes no answer, from the page nor from the command line.
    node.advance(Duration::from_secs(10 * 60));
    assert_eq!(
        reason(node.complete_sign_in(&local, &code(&state, &Accounts::code("kids")))),
        (ErrorKind::Conflict, "not-begun".into())
    );
    let finish = FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: "kids".into(),
        answer: Accounts::answer(&begun.open),
    };
    assert_eq!(
        reason(node.finish_sign_in(&local, &finish)),
        (ErrorKind::Conflict, "not-begun".into())
    );
    // One begun on the command line has a state without an origin, and is finished with the whole address.
    let begun = node.begin_sign_in(&local, &begin("kids", None)).unwrap();
    assert!(!state_of(&begun.open).contains('.'), "{}", begun.open);
    let finish = FinishSignIn {
        answer: Accounts::answer(&begun.open),
        ..finish
    };
    assert_eq!(
        node.finish_sign_in(&local, &finish).unwrap().who.as_deref(),
        Some("simulated kids")
    );
}

#[test]
fn the_services_refusal_ends_the_sign_in_and_a_sign_out_ends_one_that_waits() {
    let (mut node, _plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("family", Some(PAGE)), Some(PAGE))
        .unwrap();
    let state = state_of(&begun.open);
    let refusal = CompleteSignIn {
        state: state.clone(),
        code: None,
        error: Some("access_denied".into()),
    };
    let refused = node.complete_sign_in(&local, &refusal).unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Permission, Some("refused-by-service"))
    );
    assert_eq!(
        reason(node.complete_sign_in(&local, &code(&state, &Accounts::code("family")))),
        (ErrorKind::Conflict, "not-begun".into())
    );

    let begun = node
        .begin_sign_in_from(&local, &begin("family", Some(PAGE)), Some(PAGE))
        .unwrap();
    node.sign_out(
        &local,
        &SignOut {
            source: "streaming".parse().unwrap(),
            account: "family".into(),
        },
    )
    .unwrap();
    assert_eq!(
        reason(node.complete_sign_in(
            &local,
            &code(&state_of(&begun.open), &Accounts::code("family"))
        )),
        (ErrorKind::Conflict, "not-begun".into())
    );
}

#[test]
fn only_an_administrator_completes_a_sign_in() {
    let (mut node, _plugins) = node();
    let begun = node
        .begin_sign_in_from(&Caller::local(), &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let complete = code(&state_of(&begun.open), &Accounts::code("kids"));
    let member = Caller::user("bob", Role::Member, None, BTreeSet::new(), BTreeSet::new())
        .expect("a user may act as no profile");
    for (caller, kind) in [
        (Caller::anonymous(), ErrorKind::Authentication),
        (member, ErrorKind::Permission),
    ] {
        let refused = node.complete_sign_in(&caller, &complete).unwrap_err();
        assert_eq!(refused.kind, kind);
    }
    // Refused, the answer was not taken: the administrator's completes the sign-in.
    assert_eq!(
        node.complete_sign_in(&Caller::local(), &complete)
            .unwrap()
            .account,
        "kids"
    );
}

#[test]
fn the_overview_names_where_a_sources_service_sends_a_sign_in_back() {
    let (node, _plugins) = node();
    let overview = node.overview(&Caller::local()).unwrap();
    let redirects: Vec<(String, Option<String>)> = (overview.sources.iter())
        .map(|source| (source.source.to_string(), source.redirect.clone()))
        .collect();
    assert_eq!(
        redirects,
        [(
            "streaming".to_owned(),
            Some("https://sign-in.example/back".to_owned())
        )]
    );
}

fn finish(account: &str, answer: &str) -> FinishSignIn {
    FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: account.into(),
        answer: answer.into(),
    }
}

#[test]
fn the_first_answer_counts_whether_the_page_or_the_command_line_brought_it() {
    let (mut node, plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let state = state_of(&begun.open);
    // The source asks its service about the page's answer.
    plugins.accounts.answer_after(2);
    let completed = node
        .complete_sign_in(&local, &code(&state, &Accounts::code("kids")))
        .unwrap();
    assert_eq!(completed.state, SignInState::Pending);
    // Meanwhile another answer with the same state, pasted on the command line, is refused; so is a code alone,
    // which leaves the first answer as the one that counts.
    let another = format!("https://sign-in.example/back?code=signed-in-family&state={state}");
    for (answer, refused) in [
        (another.as_str(), (ErrorKind::Conflict, "answered")),
        ("signed-in-kids", (ErrorKind::Validation, "not-the-answer")),
        (another.as_str(), (ErrorKind::Conflict, "answered")),
    ] {
        assert_eq!(
            reason(node.finish_sign_in(&local, &finish("kids", answer))),
            (refused.0, refused.1.into()),
            "{answer}"
        );
    }
    // The same answer, whole or as its query, goes on until the source has its service's answer.
    let same = Accounts::answer(&begun.open);
    let finished = (0..10)
        .map(|_| node.finish_sign_in(&local, &finish("kids", &same)).unwrap())
        .find(|finished| finished.state != SignInState::Pending)
        .expect("the source answers once its service has");
    assert_eq!(finished.who.as_deref(), Some("simulated kids"));

    // The other way round: an answer brought on the command line first counts for the page as well.
    plugins.accounts.answer_after(1);
    let begun = node.begin_sign_in(&local, &begin("family", None)).unwrap();
    let state = state_of(&begun.open);
    let first = node
        .finish_sign_in(&local, &finish("family", &Accounts::answer(&begun.open)))
        .unwrap();
    assert_eq!(first.state, SignInState::Pending);
    assert_eq!(
        reason(node.complete_sign_in(&local, &code(&state, "signed-in-kids"))),
        (ErrorKind::Conflict, "answered".into())
    );
    // An address of another account's sign-in is not this one's answer, and is not taken for that one either.
    let kids = node.begin_sign_in(&local, &begin("kids", None)).unwrap();
    let theirs = format!(
        "https://sign-in.example/back?code=signed-in-family&state={}",
        state_of(&kids.open)
    );
    assert_eq!(
        reason(node.finish_sign_in(&local, &finish("family", &theirs))),
        (ErrorKind::Validation, "not-the-answer".into())
    );
    plugins.accounts.answer_after(0);
    let kids = node
        .finish_sign_in(&local, &finish("kids", &Accounts::answer(&kids.open)))
        .unwrap();
    assert_eq!(kids.state, SignInState::SignedIn);
    // What is no answer of a sign-in is refused before the source is asked.
    let state = state_of(&begun.open);
    for answer in [
        format!("?code=a&code=b&state={state}"),
        format!("?code=a&state={state}&state={state}"),
        format!("?code=a&error=access_denied&state={state}"),
        format!("?state={state}"),
        format!("?code=%ZZ&state={state}"),
        "https://sign-in.example/back".to_owned(),
    ] {
        assert_eq!(
            reason(node.finish_sign_in(&local, &finish("family", &answer))),
            (ErrorKind::Validation, "not-the-answer".into()),
            "{answer}"
        );
    }
}

#[test]
fn an_answer_the_source_could_not_ask_its_service_about_leaves_room_for_another() {
    let (mut node, plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let state = state_of(&begun.open);
    plugins.unanswered.set(1);
    assert_eq!(
        reason(node.complete_sign_in(&local, &code(&state, "made-up-code-1"))),
        (ErrorKind::Unavailable, "unreachable".into())
    );
    // A fresh code for the same sign-in is taken, from the page as from the command line.
    plugins.unanswered.set(1);
    let fresh = format!("https://sign-in.example/back?code=made-up-code-2&state={state}");
    assert_eq!(
        reason(node.finish_sign_in(&local, &finish("kids", &fresh))),
        (ErrorKind::Unavailable, "unreachable".into())
    );
    let completed = node
        .complete_sign_in(&local, &code(&state, &Accounts::code("kids")))
        .unwrap();
    assert_eq!(completed.state, SignInState::SignedIn);
}

#[test]
fn a_sign_in_whose_source_asks_its_service_waits_as_long_again_at_most() {
    let (mut node, plugins) = node();
    let local = Caller::local();
    let begun = node
        .begin_sign_in_from(&local, &begin("kids", Some(PAGE)), Some(PAGE))
        .unwrap();
    let answer = code(&state_of(&begun.open), &Accounts::code("kids"));
    plugins.accounts.answer_after(u32::MAX);
    assert_eq!(
        node.complete_sign_in(&local, &answer).unwrap().state,
        SignInState::Pending
    );
    // Past its ten minutes, it waits on while the source asks its service.
    node.advance(Duration::from_secs(19 * 60));
    assert_eq!(
        node.complete_sign_in(&local, &answer).unwrap().state,
        SignInState::Pending
    );
    // Twenty minutes after it was begun, it is over.
    node.advance(Duration::from_secs(60));
    assert_eq!(
        reason(node.complete_sign_in(&local, &answer)),
        (ErrorKind::Conflict, "not-begun".into())
    );
    assert_eq!(
        reason(node.finish_sign_in(&local, &finish("kids", &Accounts::answer(&begun.open)))),
        (ErrorKind::Conflict, "not-begun".into())
    );
}

/// A server whose node has the streaming source; requests come from this machine, as the guard lets through.
fn serve() -> Server {
    Server::start("127.0.0.1:0".parse().unwrap(), |_media| {
        let config = parse(STREAMING, "home.yaml")
            .map_err(|problems| problems.iter().map(ToString::to_string).collect::<Vec<_>>())?;
        let node = Node::start(&config, &simulators(), None)?;
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts")
}

fn command(address: std::net::SocketAddr, name: &str, origin: Option<&str>, body: Value) -> Reply {
    let origin = origin.map(|origin| format!("Origin: {origin}"));
    let mut headers = vec!["Content-Type: application/json"];
    headers.extend(origin.as_deref());
    request(
        address,
        "POST",
        &format!("/api/v1/commands/{name}"),
        &headers,
        &body.to_string(),
    )
}

#[test]
fn a_page_begins_and_completes_a_sign_in_over_http() {
    let server = serve();
    let at = server.address();
    let page = format!("http://{at}");
    let begun = command(
        at,
        "account.sign-in.begin",
        Some(&page),
        json!({ "source": "streaming", "account": "kids", "origin": page }),
    );
    assert_eq!(
        begun.status,
        200,
        "{}",
        String::from_utf8_lossy(&begun.body)
    );
    let open = begun.json()["open"].as_str().unwrap().to_owned();
    let state = state_of(&open);
    let (_, origin) = state.split_once('.').expect("the state names the page");
    assert_eq!(
        origin.len(),
        page.len().div_ceil(3) * 4 - (3 - page.len() % 3) % 3
    );

    // A begin whose origin is not the page that sends it, or that is sent by no page, is refused.
    for asking in [None, Some("http://localhost:1")] {
        let refused = command(
            at,
            "account.sign-in.begin",
            asking,
            json!({ "source": "streaming", "account": "kids", "origin": page }),
        );
        assert_eq!(
            (refused.status, refused.json()["reason"].as_str()),
            if asking.is_some() {
                (403, Some("foreign-origin"))
            } else {
                (400, Some("origin-not-the-page"))
            },
            "{asking:?}"
        );
    }

    // The page completes it with the fields it was opened with.
    let completed = command(
        at,
        "account.sign-in.complete",
        Some(&page),
        json!({ "state": state, "code": Accounts::code("kids") }),
    );
    assert_eq!(
        (completed.status, completed.json()),
        (
            200,
            json!({ "source": "streaming", "account": "kids", "state": "signed-in", "who": "simulated kids" })
        )
    );
    // A body that cannot be read is not said back: it may hold the code.
    let malformed = command(
        at,
        "account.sign-in.complete",
        Some(&page),
        json!({ "state": "made-up-state", "code": "made-up-code", "more": 1 }),
    );
    assert_eq!(malformed.status, 400);
    assert!(!String::from_utf8_lossy(&malformed.body).contains("made-up"));
}
