//! Incoming webhooks (F-ACT-4, row C2 of 0.3, D45): a listener of its own on the local network takes
//! `POST /hooks/{token}` and nothing else; the token of a webhook kept in the identity data sets off the rules with
//! `when: { webhook: <name> }`, and any other is answered 404.

mod common;

use common::*;
use jukelet_host::identity::Identity;
use jukelet_host::node::Node;
use jukelet_host::server::{Pages, Server, Tick};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const RULES: &str = r#"rules:
  bell-stops-the-music:
    scope: household
    when: { webhook: door-bell }
    then:
      - do: playback.stop
"#;

fn folder(test: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("webhooks")
        .join(test);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A server with the household of the tests and a listener of webhooks on this machine, whose node has the webhook
/// `door-bell` with the token it returns; the lines the node logs are gathered.
fn serve(folder: &Path) -> (Server, String, Arc<Mutex<Vec<String>>>) {
    let token = Identity::open(folder)
        .unwrap()
        .make_webhook("door-bell")
        .unwrap();
    let logged = Arc::new(Mutex::new(Vec::new()));
    let gathered = logged.clone();
    let folder = folder.to_owned();
    let server = Server::start_listening(
        "127.0.0.1:0".parse().unwrap(),
        Pages::None,
        None,
        Some("127.0.0.1:0".parse().unwrap()),
        move |media| {
            let config = jukelet_host::config::parse(&format!("{HOUSEHOLD}{RULES}"), "home.yaml")
                .expect("the household is valid");
            let plugins = Simulators::default();
            let mut node = Node::start(&config, &plugins, Some(media))?;
            node.use_identity(Identity::open(&folder).map_err(|reason| vec![reason])?);
            let tick = move |node: &mut Node| gathered.lock().unwrap().extend(node.take_log());
            Ok((node, Box::new(tick) as Tick))
        },
    )
    .expect("the server starts");
    (server, token, logged)
}

/// Waits until a logged line holds `text`, for at most five seconds.
fn logged(lines: &Mutex<Vec<String>>, text: &str) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if lines.lock().unwrap().iter().any(|line| line.contains(text)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn the_token_of_a_webhook_sets_off_its_rules() {
    let folder = folder("called");
    let (server, token, lines) = serve(&folder);
    let hooks = server.hooks_address().expect("the server takes webhooks");
    let called = request(
        hooks,
        "POST",
        &format!("/hooks/{token}"),
        &[],
        "{\"any\": \"body\"}",
    );
    assert_eq!(called.status, 204);
    assert!(logged(&lines, "the webhook 'door-bell' was called"));
    assert!(logged(
        &lines,
        "the rule 'bell-stops-the-music' fired on the station 'demo'"
    ));
    server.stop();
}

#[test]
fn the_listener_takes_nothing_but_a_webhook_with_its_token() {
    let folder = folder("refused");
    let (server, token, lines) = serve(&folder);
    let hooks = server.hooks_address().unwrap();
    let wrong = format!("/hooks/{}", "0".repeat(64));
    assert_eq!(request(hooks, "POST", &wrong, &[], "").status, 404);
    assert_eq!(
        request(hooks, "GET", &format!("/hooks/{token}"), &[], "").status,
        405
    );
    assert_eq!(get(hooks, "/api/v1/queries/node.overview").status, 404);
    assert_eq!(get(hooks, "/media/anything").status, 404);
    // The API does not take webhooks.
    assert_eq!(
        request(
            server.address(),
            "POST",
            &format!("/hooks/{token}"),
            &[],
            ""
        )
        .status,
        404
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(!(lines.lock().unwrap().iter()).any(|line| line.contains("the webhook")));
    server.stop();
}
