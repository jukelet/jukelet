//! The audit trail (ADR 0017, ADR 0023): what callers change on the node is written with who did it and to what,
//! never with the content, and only a caller that may administer the node reads it.

mod common;

use common::*;
use jukelet_api::account::{BeginSignIn, FinishSignIn, SignOut};
use jukelet_api::audit::{Audited, Edited, Log, Trail, Who};
use jukelet_api::config::{Change, Edit};
use jukelet_api::error::ErrorKind;
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Caller, Grants, Role};
use jukelet_host::config::Layers;
use jukelet_host::config::managed::Managed;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_host::server::{Server, Tick};
use jukelet_plugin_simulators::Accounts;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

const RADIO: [&str; 5] = ["screens", "stories", "placements", "radio", "label"];

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).into()).collect()
}

/// A node that runs [`HOUSEHOLD`] from a folder of the test, with a managed layer that `config.change` changes.
fn managed(name: &str) -> Node {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("audit")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let managed = Managed::new(&folder, folder.join(".state/managed.yaml"));
    let config = Layers::read(&folder, Some(managed.path()))
        .unwrap()
        .config()
        .unwrap();
    let plugins = Simulators::default();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    node.set_configuration(Box::new(Kept { managed, plugins }));
    node
}

fn trail(node: &mut Node) -> Trail {
    node.audit_log(&Caller::local(), &Log::default())
        .expect("whoever uses this machine reads the trail")
}

/// What the trail says, entry by entry: who did what.
fn said(node: &mut Node) -> Vec<(Who, Audited)> {
    (trail(node).entries.into_iter())
        .map(|entry| (entry.who, entry.what))
        .collect()
}

fn user(name: &str, role: Role) -> Caller {
    Caller::user(name, role, None, BTreeSet::new(), BTreeSet::new())
        .expect("a user may act as no profile")
}

#[test]
fn a_change_of_the_configuration_is_written_by_its_paths_without_its_values() {
    let mut node = managed("change");
    let change = Change {
        edits: vec![
            Edit::Set {
                path: path(&RADIO),
                value: json!("Trójka"),
            },
            Edit::Drop {
                path: path(&["stations", "demo", "brightness"]),
            },
        ],
    };
    node.change_configuration(&Caller::local(), &change)
        .expect("the change is made");
    let changed = Audited::ConfigChanged {
        edits: vec![
            Edited::Set { path: path(&RADIO) },
            Edited::Drop {
                path: path(&["stations", "demo", "brightness"]),
            },
        ],
    };
    assert_eq!(said(&mut node), [(Who::Local, changed.clone())]);
    let written = trail(&mut node);
    assert_eq!(written.entries[0].position, 1);
    assert_eq!(written.more_after, None);
    // The value set is the content, and the trail does not have it.
    let json = serde_json::to_string(&written).unwrap();
    assert!(!json.contains("Trójka"), "{json}");

    // A change that is refused changed nothing, and a change of no edits changes nothing either.
    let broken = Change {
        edits: vec![Edit::Set {
            path: path(&["profiles", "family", "home"]),
            value: json!("nowhere"),
        }],
    };
    let refused = node
        .change_configuration(&Caller::local(), &broken)
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Validation);
    node.change_configuration(&Caller::local(), &Change { edits: Vec::new() })
        .unwrap();
    assert_eq!(said(&mut node).len(), 1);

    // A user's change says the user.
    let mum = user("mum", Role::Member);
    let back = Change {
        edits: vec![Edit::Drop { path: path(&RADIO) }],
    };
    node.change_configuration(&mum, &back).unwrap();
    assert_eq!(
        said(&mut node),
        [
            (Who::Local, changed),
            (
                Who::User { name: "mum".into() },
                Audited::ConfigChanged {
                    edits: vec![Edited::Drop { path: path(&RADIO) }],
                },
            ),
        ]
    );
}

#[test]
fn the_trail_is_read_only_by_a_caller_that_may_administer_the_node() {
    let mut node = managed("read");
    let refused = |node: &mut Node, caller: &Caller| {
        let error = node.audit_log(caller, &Log::default()).unwrap_err();
        (error.kind, error.reason)
    };
    let not_administering = (ErrorKind::Permission, Some("administration-needed".into()));

    // The administrator's role, with a user or on this machine without one.
    assert!(
        (node.audit_log(&user("dad", Role::Administrator), &Log::default()))
            .is_ok_and(|trail| trail.entries.is_empty())
    );
    assert!(node.audit_log(&Caller::local(), &Log::default()).is_ok());
    // A member and a guest may not.
    assert_eq!(
        refused(&mut node, &user("mum", Role::Member)),
        not_administering
    );
    assert_eq!(
        refused(&mut node, &user("visitor", Role::Guest)),
        not_administering
    );
    // Nor may an administrator's narrower caller, as a token without the scope of administration.
    let without = Grants {
        administer: false,
        ..Grants::every()
    };
    assert_eq!(
        refused(
            &mut node,
            &user("dad", Role::Administrator).within(&without)
        ),
        not_administering
    );
    assert_eq!(
        refused(&mut node, &Caller::local().within(&without)),
        not_administering
    );
}

/// A household with a streaming service whose accounts are signed in through the API.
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

#[test]
fn sign_ins_and_sign_outs_are_written_without_what_was_brought_or_who_the_service_knows() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let mut node = Node::start(&config, &plugins, None).expect("the node starts");
    let mum = user("mum", Role::Administrator);
    let kids = |account: &str| BeginSignIn {
        source: "streaming".parse().unwrap(),
        account: account.into(),
    };
    let finish = |answer: &str| FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: "kids".into(),
        answer: answer.into(),
    };

    // A sign-in that is begun, or refused, changed nothing.
    node.begin_sign_in(&mum, &kids("kids")).unwrap();
    let refused = node.finish_sign_in(&mum, &finish(Accounts::REFUSAL));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::Permission);
    assert!(said(&mut node).is_empty());
    node.begin_sign_in(&mum, &kids("kids")).unwrap();
    let signed_in = (node.finish_sign_in(&mum, &finish(&Accounts::answer("kids")))).unwrap();
    assert_eq!(signed_in.who.as_deref(), Some("simulated kids"));
    node.sign_out(
        &Caller::local(),
        &SignOut {
            source: "streaming".parse().unwrap(),
            account: "family".into(),
        },
    )
    .unwrap();

    let source: ConfigKey = "streaming".parse().unwrap();
    assert_eq!(
        said(&mut node),
        [
            (
                Who::User { name: "mum".into() },
                Audited::SignedIn {
                    source: source.clone(),
                    account: "kids".into(),
                },
            ),
            (
                Who::Local,
                Audited::SignedOut {
                    source,
                    account: "family".into(),
                },
            ),
        ]
    );
    let json = serde_json::to_string(&trail(&mut node)).unwrap();
    assert!(
        !json.contains("simulated") && !json.contains("sign-in.example"),
        "{json}"
    );
}

#[test]
fn the_api_answers_audit_log_from_this_machine() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("audit")
        .join("api");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let managed = Managed::new(&folder, folder.join(".state/managed.yaml"));
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = Layers::read(&folder, Some(managed.path())).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        node.set_configuration(Box::new(Kept { managed, plugins }));
        Ok((node, Box::new(|_: &mut Node| {}) as Tick))
    })
    .expect("the server starts");
    let at = server.address();
    let change = json!({ "edits": [{ "set": { "path": RADIO, "value": "Trójka" } }] });
    let made = post(at, "/api/v1/commands/config.change", change);
    assert_eq!(made.status, 200, "{}", String::from_utf8_lossy(&made.body));

    let read = get(at, "/api/v1/queries/audit.log").json();
    assert_eq!(read["entries"][0]["who"], json!({ "kind": "local" }));
    assert_eq!(
        read["entries"][0]["what"],
        json!({ "kind": "config-changed", "edits": [{ "set": { "path": RADIO } }] })
    );
    assert!(read.get("more-after").is_none(), "{read}");
    let after = get(at, "/api/v1/queries/audit.log?after=1").json();
    assert_eq!(after, json!({ "entries": [] }));
}
