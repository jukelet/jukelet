//! The audit trail (ADR 0017, ADR 0023): what callers change on the node is written with who did it and to what,
//! never with the content, and only a caller that may administer the node reads it.

mod common;

use common::*;
use jukelet_api::account::{BeginSignIn, FinishSignIn, SignOut};
use jukelet_api::audit::{Audited, Edited, Log, Trail, Who};
use jukelet_api::config::{Change, Edit};
use jukelet_api::error::ErrorKind;
use jukelet_api::setup::FinishSetup;
use jukelet_api::user::{CreateUser, RemoveUser, Role as UserRole, SetPassword, SetRole};
use jukelet_core::storage::{Entry, MemoryStore, Purge, Record, Store, StoreError, Write};
use jukelet_domain::id::ConfigKey;
use jukelet_host::caller::{Caller, Grants, Role};
use jukelet_host::config::Layers;
use jukelet_host::config::editor::Editor;
use jukelet_host::config::parse;
use jukelet_host::node::Node;
use jukelet_host::server::{Server, Tick};
use jukelet_host::setup::WRONG_ENTRIES;
use jukelet_host::users::Users;
use jukelet_plugin_simulators::Accounts;
use serde_json::json;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const RADIO: [&str; 5] = ["screens", "stories", "placements", "radio", "label"];

fn path(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).into()).collect()
}

/// A node that runs [`HOUSEHOLD`] from a folder of the test, whose documents `config.change` changes.
fn managed(name: &str) -> Node {
    managed_keeping(name, None).0
}

/// [`managed`], keeping the node's state in `store` when one is given; with the folder of the test.
fn managed_keeping(name: &str, store: Option<Box<dyn Store>>) -> (Node, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("audit")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("home.yaml"), HOUSEHOLD).unwrap();
    let editor = Editor::new(&folder);
    let config = Layers::read(&folder).unwrap().config().unwrap();
    let plugins = Simulators::default();
    let mut node = match store {
        Some(store) => Node::start_keeping(&folder.join("node"), store, &config, &plugins, None),
        None => Node::start(&config, &plugins, None),
    }
    .expect("the node starts");
    node.set_configuration(Box::new(Kept { editor, plugins }));
    (node, folder)
}

/// A store that refuses to append to the audit trail while `refusing` is set, and keeps everything else. Its
/// words name where it keeps things, as a real store's may.
#[derive(Default)]
struct Refusing {
    kept: MemoryStore,
    refusing: Rc<Cell<bool>>,
}

impl Store for Refusing {
    fn get(&self, collection: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.kept.get(collection, key)
    }
    fn scan(&self, collection: &str, from: &str, limit: usize) -> Result<Vec<Record>, StoreError> {
        self.kept.scan(collection, from, limit)
    }
    fn read(&self, journal: &str, from: u64, limit: usize) -> Result<Vec<Entry>, StoreError> {
        self.kept.read(journal, from, limit)
    }
    fn last(&self, journal: &str) -> Result<u64, StoreError> {
        self.kept.last(journal)
    }
    fn purge(&mut self) -> Result<Purge, StoreError> {
        self.kept.purge()
    }
    fn apply(&mut self, batch: Vec<Write>) -> Result<Vec<u64>, StoreError> {
        let audited =
            |write: &Write| matches!(write, Write::Append { journal, .. } if journal == "audit");
        if self.refusing.get() && batch.iter().any(audited) {
            return Err(StoreError::Failed("/srv/jukelet/state is full".into()));
        }
        self.kept.apply(batch)
    }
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
        session: None,
        description: None,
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
        session: None,
        description: None,
    };
    let refused = node
        .change_configuration(&Caller::local(), &broken)
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Validation);
    node.change_configuration(
        &Caller::local(),
        &Change {
            edits: Vec::new(),
            session: None,
            description: None,
        },
    )
    .unwrap();
    assert_eq!(said(&mut node).len(), 1);

    // A user's change says the user.
    let mum = user("mum", Role::Member);
    let back = Change {
        edits: vec![Edit::Drop { path: path(&RADIO) }],
        session: None,
        description: None,
    };
    node.change_configuration(&mum, &back).unwrap();
    assert_eq!(
        said(&mut node),
        [
            (Who::Local, changed),
            (
                Who::User {
                    name: "mum".into(),
                    token: None
                },
                Audited::ConfigChanged {
                    edits: vec![Edited::Drop { path: path(&RADIO) }],
                },
            ),
        ]
    );
}

/// A change is written before the node runs it, and one the node then cannot run gets a second entry that says it
/// was not made.
#[test]
fn a_change_the_node_cannot_run_is_written_and_then_said_not_made() {
    let mut node = managed("not-run");
    let kitchen = path(&["outputs", "kitchen"]);
    let refused = node
        .change_configuration(
            &Caller::local(),
            &Change {
                edits: vec![Edit::Set {
                    path: kitchen.clone(),
                    value: json!({ "plugin": "no-such-plugin" }),
                }],
                session: None,
                description: None,
            },
        )
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("not-applied"));
    assert_eq!(
        said(&mut node),
        [
            (
                Who::Local,
                Audited::ConfigChanged {
                    edits: vec![Edited::Set { path: kitchen }],
                },
            ),
            (Who::Local, Audited::ConfigNotChanged { entry: 1 }),
        ]
    );
}

/// A privileged change is never made without a trace: one the trail cannot record is not made, and the answer says
/// why without the store's words, which the node's log has.
#[test]
fn a_change_the_trail_cannot_record_is_not_made() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let (mut node, folder) = managed_keeping("untraced", Some(Box::new(store)));
    refusing.set(true);
    let before = node.config().clone();
    node.take_log();
    let change = Change {
        edits: vec![Edit::Set {
            path: path(&RADIO),
            value: json!("Trójka"),
        }],
        session: None,
        description: None,
    };
    let refused = node
        .change_configuration(&Caller::local(), &change)
        .unwrap_err();
    assert_eq!(
        (
            refused.kind,
            refused.reason.as_deref(),
            refused.message.as_str()
        ),
        (
            ErrorKind::Unavailable,
            Some("not-audited"),
            "the change was not made: the audit trail could not record it; the node's log says why"
        )
    );
    assert_eq!(node.config(), &before);
    let state: Vec<_> = std::fs::read_dir(folder.join(".state"))
        .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
        .unwrap_or_default();
    assert_eq!(state, [] as [std::ffi::OsString; 0], "nothing was written");
    let log = node.take_log();
    assert!(
        log.iter().any(|line| line
            == "an entry of the audit trail was not written: the store failed: /srv/jukelet/state is full"),
        "{log:?}"
    );

    // Once the trail takes it, the same change is made, and its entry is the trail's first.
    refusing.set(false);
    node.change_configuration(&Caller::local(), &change)
        .expect("the change is made");
    assert_ne!(node.config(), &before);
    assert_eq!(trail(&mut node).entries[0].position, 1);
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
        origin: None,
    };
    let finish = |answer: &str| FinishSignIn {
        source: "streaming".parse().unwrap(),
        account: "kids".into(),
        answer: answer.into(),
    };

    // A sign-in that is begun, or refused, changed nothing.
    let begun = node.begin_sign_in(&mum, &kids("kids")).unwrap();
    let refused = node.finish_sign_in(&mum, &finish(&Accounts::refusal(&begun.open)));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::Permission);
    assert!(said(&mut node).is_empty());
    let begun = node.begin_sign_in(&mum, &kids("kids")).unwrap();
    let signed_in = (node.finish_sign_in(&mum, &finish(&Accounts::answer(&begun.open)))).unwrap();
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
                Who::User {
                    name: "mum".into(),
                    token: None
                },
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

/// A sign-in or a sign-out is made by the source before the node can write it: one the trail cannot record is
/// answered as such, so that it is not made silently.
#[test]
fn a_sign_in_or_out_the_trail_cannot_record_is_answered_so() {
    let plugins = Simulators::default();
    plugins.accounts.sign_in("family");
    plugins.accounts.run_out("kids");
    let config = parse(STREAMING, "home.yaml").unwrap();
    let store = Refusing::default();
    store.refusing.set(true);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/untraced-sign-in");
    let _ = std::fs::remove_dir_all(&folder);
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let source: ConfigKey = "streaming".parse().unwrap();
    let begun = node
        .begin_sign_in(
            &Caller::local(),
            &BeginSignIn {
                source: source.clone(),
                account: "kids".into(),
                origin: None,
            },
        )
        .unwrap();
    let finished = node.finish_sign_in(
        &Caller::local(),
        &FinishSignIn {
            source: source.clone(),
            account: "kids".into(),
            answer: Accounts::answer(&begun.open),
        },
    );
    let refused = finished.unwrap_err();
    assert_eq!(
        (
            refused.kind,
            refused.reason.as_deref(),
            refused.message.as_str()
        ),
        (
            ErrorKind::Unavailable,
            Some("not-audited"),
            "the account 'kids' of the source 'streaming' was signed in, and the audit trail could not record it; \
             the node's log says why"
        )
    );
    let out = node.sign_out(
        &Caller::local(),
        &SignOut {
            source,
            account: "family".into(),
        },
    );
    let refused = out.unwrap_err();
    assert_eq!(
        (refused.reason.as_deref(), refused.message.as_str()),
        (
            Some("not-audited"),
            "the account 'family' of the source 'streaming' is signed out, and the audit trail could not record \
             it; the node's log says why"
        )
    );
    assert!(said(&mut node).is_empty());
}

/// The setup code a node without users said on its console, which a person at the device reads.
fn setup_code(node: &mut Node) -> String {
    let console = node.take_console();
    let said = "No one is set up yet. Open Jukelet's web page and enter the setup code ";
    (console.iter())
        .find_map(|line| line.strip_prefix(said)?.strip_suffix('.'))
        .unwrap_or_else(|| panic!("{console:?}"))
        .to_owned()
}

/// Passwords a test gives, none of which may come into the trail.
const PASSWORDS: [&str; 3] = [
    "made-up password",
    "another made-up one",
    "a third made-up one",
];

/// The setup and each change of the users are written with who asked, the user and its role, and never a password or
/// the setup code; what is refused, as a wrong code or taking the last administrator away, and what changes nothing, as
/// a role the user has already, is not written.
#[test]
fn the_setup_and_each_change_of_users_are_written_without_a_password_or_the_code() {
    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    let local = Caller::local();
    node.use_users(Users::in_memory());
    let code = setup_code(node);
    let wrong = FinishSetup {
        code: "0000-0000".into(),
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    assert_eq!(
        node.finish_setup(&local, &wrong).unwrap_err().kind,
        ErrorKind::Permission
    );
    // The node wrote that it made a code, not the code; the wrong one is not written.
    assert_eq!(said(node), [(Who::Local, Audited::SetupCodeMade)]);

    let setup = FinishSetup {
        code: code.clone(),
        ..wrong
    };
    node.finish_setup(&local, &setup).unwrap();
    let ada = user("ada", Role::Administrator);
    let bob = |role| CreateUser {
        name: "bob".into(),
        role,
        password: PASSWORDS[1].into(),
    };
    node.create_user(&ada, &bob(UserRole::Member)).unwrap();
    assert_eq!(
        node.create_user(&ada, &bob(UserRole::Guest))
            .unwrap_err()
            .reason
            .as_deref(),
        Some("user-exists")
    );
    let named = |name: &str| name.to_owned();
    let guest = SetRole {
        name: named("bob"),
        role: UserRole::Guest,
    };
    node.set_user_role(&ada, &guest).unwrap();
    // The role bob has already changes nothing, and is not written.
    node.set_user_role(&ada, &guest).unwrap();
    node.set_user_password(
        &local,
        &SetPassword {
            name: named("bob"),
            password: PASSWORDS[2].into(),
            current_password: None,
        },
    )
    .unwrap();
    node.remove_user(&ada, &RemoveUser { name: named("bob") })
        .unwrap();
    let last = node.remove_user(&ada, &RemoveUser { name: named("ada") });
    assert_eq!(
        last.unwrap_err().reason.as_deref(),
        Some("last-administrator")
    );

    let by_ada = Who::User {
        name: named("ada"),
        token: None,
    };
    let bob = named("bob");
    assert_eq!(
        said(node),
        [
            (Who::Local, Audited::SetupCodeMade),
            (Who::Local, Audited::SetupFinished { user: named("ada") }),
            (
                by_ada.clone(),
                Audited::UserCreated {
                    user: bob.clone(),
                    role: UserRole::Member,
                },
            ),
            (
                by_ada.clone(),
                Audited::UserRoleSet {
                    user: bob.clone(),
                    role: UserRole::Guest,
                },
            ),
            (Who::Local, Audited::UserPasswordSet { user: bob.clone() }),
            (by_ada, Audited::UserRemoved { user: bob }),
        ]
    );
    let json = serde_json::to_string(&trail(node)).unwrap();
    for secret in PASSWORDS.iter().chain([&code.as_str()]) {
        assert!(!json.contains(*secret), "{secret} in {json}");
    }
    assert!(!json.contains(&code.replace('-', "")), "{json}");
}

/// A change of the users that its caller may not ask for is refused before anything is written: a member that makes,
/// takes away or changes another user, and nobody that sets up a node that has its administrator, leave no entry.
#[test]
fn a_change_of_users_refused_to_its_caller_is_not_written() {
    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    let local = Caller::local();
    node.use_users(Users::in_memory());
    let code = setup_code(node);
    let setup = FinishSetup {
        code,
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    node.finish_setup(&local, &setup).unwrap();
    let create = |name: &str, role| CreateUser {
        name: name.into(),
        role,
        password: PASSWORDS[1].into(),
    };
    node.create_user(&local, &create("bob", UserRole::Member))
        .unwrap();
    let before = said(node);
    // The setup code, the setup, and Bob.
    assert_eq!(before.len(), 3, "{before:?}");

    let bob = user("bob", Role::Member);
    let refusals = [
        node.create_user(&bob, &create("cat", UserRole::Administrator))
            .unwrap_err(),
        node.remove_user(&bob, &RemoveUser { name: "ada".into() })
            .unwrap_err(),
        node.set_user_role(
            &bob,
            &SetRole {
                name: "bob".into(),
                role: UserRole::Administrator,
            },
        )
        .unwrap_err(),
        node.set_user_password(
            &bob,
            &SetPassword {
                name: "ada".into(),
                password: PASSWORDS[2].into(),
                current_password: None,
            },
        )
        .unwrap_err(),
        node.finish_setup(&Caller::anonymous(), &setup).unwrap_err(),
    ];
    for refused in &refusals {
        assert!(
            matches!(
                refused.kind,
                ErrorKind::Permission | ErrorKind::Authentication
            ),
            "{refused:?}"
        );
    }
    assert_eq!(said(node), before);
}

/// A change of the users is written before the users are kept, and one the trail cannot record is not made: no setup,
/// no user, no role and no password that the trail does not have.
#[test]
fn a_change_of_users_the_trail_cannot_record_is_not_made() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/untraced-users");
    let _ = std::fs::remove_dir_all(&folder);
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let local = Caller::local();
    let users = Users::in_memory();
    node.use_users(users.clone());
    let code = setup_code(&mut node);
    let not_audited = |answer: Result<(), jukelet_api::error::Error>| {
        let error = answer.unwrap_err();
        assert_eq!(
            (error.kind, error.reason.as_deref(), error.message.as_str()),
            (
                ErrorKind::Unavailable,
                Some("not-audited"),
                "the change was not made: the audit trail could not record it; the node's log says why"
            )
        );
    };

    let setup = FinishSetup {
        code,
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    refusing.set(true);
    not_audited(node.finish_setup(&local, &setup).map(drop));
    assert!(node.setup_status(&local).unwrap().needed);
    assert_eq!(users.list().unwrap(), []);
    // The code is still the one: it was not entered wrong.
    refusing.set(false);
    node.finish_setup(&local, &setup).unwrap();
    let create = CreateUser {
        name: "bob".into(),
        role: UserRole::Member,
        password: PASSWORDS[1].into(),
    };
    node.create_user(&local, &create).unwrap();

    refusing.set(true);
    let carol = CreateUser {
        name: "carol".into(),
        ..create
    };
    not_audited(node.create_user(&local, &carol).map(drop));
    let set = SetRole {
        name: "bob".into(),
        role: UserRole::Guest,
    };
    not_audited(node.set_user_role(&local, &set));
    let set = SetPassword {
        name: "bob".into(),
        password: PASSWORDS[2].into(),
        current_password: None,
    };
    not_audited(node.set_user_password(&local, &set));
    not_audited(node.remove_user(&local, &RemoveUser { name: "bob".into() }));
    let kept: Vec<_> = (users.list().unwrap().into_iter())
        .map(|user| (user.name, user.role))
        .collect();
    assert_eq!(
        kept,
        [
            ("ada".to_owned(), jukelet_host::caller::Role::Administrator),
            ("bob".to_owned(), jukelet_host::caller::Role::Member)
        ]
    );
    assert!(users.check("bob", PASSWORDS[1]).unwrap().is_some());
    refusing.set(false);
    let written: Vec<Audited> = said(&mut node).into_iter().map(|(_, what)| what).collect();
    assert_eq!(
        written,
        [
            Audited::SetupCodeMade,
            Audited::SetupFinished { user: "ada".into() },
            Audited::UserCreated {
                user: "bob".into(),
                role: UserRole::Member,
            },
        ]
    );
}

#[test]
fn a_token_the_trail_cannot_record_is_not_made_or_revoked_and_its_calls_wait() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/untraced-tokens");
    let _ = std::fs::remove_dir_all(&folder);
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let users = Users::in_memory();
    users.create_first("ada", PASSWORDS[0]).unwrap();
    node.use_users(users.clone());
    let ada = user("ada", Role::Administrator);
    let make: jukelet_api::token::MakeToken =
        serde_json::from_value(json!({ "name": "assistant", "scopes": ["read"], "days": 1 }))
            .unwrap();
    let not_audited = |error: jukelet_api::error::Error| {
        assert_eq!(
            (error.kind, error.reason.as_deref()),
            (ErrorKind::Unavailable, Some("not-audited")),
            "{}",
            error.message
        );
    };

    refusing.set(true);
    not_audited(node.make_token(&ada, &make).unwrap_err());
    assert_eq!(users.tokens(None, 0).unwrap(), []);
    refusing.set(false);
    let made = node.make_token(&ada, &make).unwrap();
    let carried = users.token(&made.secret, 0).unwrap().unwrap();
    let with_token = ada
        .clone()
        .with_token(&carried.name, &carried.limit)
        .unwrap();

    refusing.set(true);
    let revoke = serde_json::from_value(json!({ "name": "assistant" })).unwrap();
    not_audited(node.revoke_token(&ada, &revoke).unwrap_err());
    assert_eq!(users.tokens(None, 0).unwrap().len(), 1);
    // A call made with a token is counted, and its entry waits until the trail takes it; a caller without a token
    // writes nothing for its commands.
    node.token_used(&with_token, "playback.stop");
    node.token_used(&ada, "playback.stop");
    let log_lines = |node: &mut Node| {
        (node.take_log().into_iter())
            .filter(|line| line.contains("an entry of the audit trail was not written"))
            .count()
    };
    node.take_log();
    assert_eq!(
        said(&mut node).len(),
        1,
        "only the token's making is written"
    );
    assert_eq!(log_lines(&mut node), 1, "the failure is said once");

    refusing.set(false);
    node.token_used(&with_token, "playback.stop");
    node.revoke_token(&ada, &revoke).unwrap();
    let written = said(&mut node);
    let by_ada = Who::User {
        name: "ada".into(),
        token: None,
    };
    let with_it = Who::User {
        name: "ada".into(),
        token: Some("assistant".into()),
    };
    assert_eq!(
        written,
        [
            (
                by_ada.clone(),
                Audited::TokenMade {
                    user: "ada".into(),
                    name: "assistant".into(),
                    scopes: vec![jukelet_api::token::Scope::Read],
                    profiles: None,
                    expires: made.token.expires.clone(),
                }
            ),
            (
                by_ada,
                Audited::TokenRevoked {
                    user: "ada".into(),
                    name: "assistant".into()
                }
            ),
            (
                with_it,
                Audited::TokenUsed {
                    operation: "playback.stop".into(),
                    calls: 2,
                    since: since(&written),
                }
            ),
        ]
    );
}

/// When the calls of the entry `token-used` in `written` began, as it says.
fn since(written: &[(Who, Audited)]) -> String {
    (written.iter())
        .find_map(|(_, what)| match what {
            Audited::TokenUsed { since, .. } => Some(since.clone()),
            _ => None,
        })
        .expect("the trail has an entry token-used")
}

#[test]
fn the_calls_of_a_token_are_written_once_an_hour_with_their_count() {
    let mut node = managed("token-uses");
    let users = Users::in_memory();
    users.create_first("ada", PASSWORDS[0]).unwrap();
    node.use_users(users.clone());
    let ada = user("ada", Role::Administrator);
    let make: jukelet_api::token::MakeToken =
        serde_json::from_value(json!({ "name": "assistant", "scopes": ["control"] })).unwrap();
    let made = node.make_token(&ada, &make).unwrap();
    let carried = users.token(&made.secret, 0).unwrap().unwrap();
    let with_token = ada
        .clone()
        .with_token(&carried.name, &carried.limit)
        .unwrap();
    let uses = |written: Vec<(Who, Audited)>| -> Vec<(String, u64)> {
        (written.into_iter())
            .filter_map(|(_, what)| match what {
                Audited::TokenUsed {
                    operation, calls, ..
                } => Some((operation, calls)),
                _ => None,
            })
            .collect()
    };
    let start = said(&mut node).len();

    // A program that calls a command a thousand times, refused or not, writes one entry for it.
    for _ in 0..1000 {
        node.token_used(&with_token, "playback.stop");
    }
    for _ in 0..3 {
        node.token_used(&with_token, "surface.press");
    }
    let written = said(&mut node);
    assert_eq!(written.len(), start + 2);
    assert_eq!(
        uses(written),
        [
            ("playback.stop".to_owned(), 1000),
            ("surface.press".to_owned(), 3)
        ]
    );

    // Calls an hour apart are two entries; reading the trail in between is not needed.
    for _ in 0..5 {
        node.token_used(&with_token, "playback.stop");
    }
    node.advance(Duration::from_secs(59 * 60));
    node.token_used(&with_token, "playback.stop");
    node.advance(Duration::from_secs(60));
    for _ in 0..4 {
        node.token_used(&with_token, "playback.stop");
    }
    let written = said(&mut node);
    assert_eq!(written.len(), start + 4);
    assert_eq!(
        uses(written)[2..],
        [
            ("playback.stop".to_owned(), 6),
            ("playback.stop".to_owned(), 4)
        ]
    );
}

/// A change of the users written to the trail whose users then cannot be kept gets a second entry that says it was
/// not made.
#[cfg(unix)]
#[test]
fn a_change_of_users_that_cannot_be_kept_is_said_not_made() {
    use std::os::unix::fs::PermissionsExt;

    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    let local = Caller::local();
    let state = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/unkept-users");
    let _ = std::fs::remove_dir_all(&state);
    let users = Users::in_folder(&state);
    node.use_users(users.clone());
    let setup = FinishSetup {
        code: setup_code(node),
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    node.finish_setup(&local, &setup).unwrap();
    // The identity data can be read and held, and not written again: the folder takes no new file.
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(state.join("probe"), "").is_ok() {
        // Whoever runs this test may write everywhere, as root does; there is nothing to try then.
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let create = CreateUser {
        name: "bob".into(),
        role: UserRole::Member,
        password: PASSWORDS[1].into(),
    };
    let refused = node.create_user(&local, &create).unwrap_err();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(refused.reason.as_deref(), Some("users-not-kept"));
    assert_eq!(users.get("bob").unwrap(), None);
    let written: Vec<Audited> = said(node).into_iter().map(|(_, what)| what).collect();
    assert_eq!(
        written,
        [
            Audited::SetupCodeMade,
            Audited::SetupFinished { user: "ada".into() },
            Audited::UserCreated {
                user: "bob".into(),
                role: UserRole::Member,
            },
            Audited::UsersNotChanged { entry: 3 },
        ]
    );
}

/// A node writes each setup code it makes: as it begins to wait for its first administrator, at a start without users
/// and when its users are all gone, and in place of one entered wrong too often. A code the trail cannot record is not
/// made, and is made once the trail takes it; the log says the failure once, however often it is tried.
#[test]
fn a_setup_code_is_written_when_the_node_begins_to_wait() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/setup-code");
    let _ = std::fs::remove_dir_all(&folder);
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let local = Caller::local();
    let state = folder.join("users");
    node.use_users(Users::in_folder(&state));
    let code = setup_code(&mut node);
    let wrong = FinishSetup {
        code: "0000-0000".into(),
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    for _ in 0..WRONG_ENTRIES {
        let _ = node.finish_setup(&local, &wrong);
    }
    let replaced = setup_code(&mut node);
    assert_ne!(replaced, code);
    let setup = FinishSetup {
        code: replaced,
        ..wrong
    };
    node.finish_setup(&local, &setup).unwrap();
    assert!(!node.setup_status(&local).unwrap().needed);

    // The users are taken away by hand while the node runs, and the trail cannot be written, while a page asks again
    // and again.
    std::fs::remove_file(state.join("identity.json")).unwrap();
    refusing.set(true);
    node.take_lines();
    for _ in 0..3 {
        let refused = node.setup_status(&local).unwrap_err();
        assert_eq!(
            (refused.kind, refused.reason.as_deref()),
            (ErrorKind::Unavailable, Some("not-audited"))
        );
    }
    assert_eq!(node.take_console(), Vec::<String>::new());
    let lines = node.take_lines();
    let failed = (lines.iter())
        .filter(|line| line.starts_with("an entry of the audit trail was not written"))
        .count();
    assert_eq!(failed, 1, "{lines:?}");
    refusing.set(false);
    assert!(node.setup_status(&local).unwrap().needed);
    setup_code(&mut node);

    let written: Vec<(Who, Audited)> = said(&mut node);
    assert_eq!(
        written,
        [
            (Who::Local, Audited::SetupCodeMade),
            (Who::Local, Audited::SetupCodeReplaced { wrong: 5 }),
            (Who::Local, Audited::SetupFinished { user: "ada".into() }),
            (Who::Local, Audited::SetupCodeMade),
        ]
    );
}

/// A code entered wrong too often is void at once, also when no new one can be made in its place, as when the trail
/// cannot record it: the guessed code makes no administrator, a further wrong code is counted as one, and the next code
/// is made once the trail takes it.
#[test]
fn a_code_entered_wrong_too_often_is_void_without_a_new_one() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let config = parse(HOUSEHOLD, "home.yaml").unwrap();
    let plugins = Simulators::default();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit/void-code");
    let _ = std::fs::remove_dir_all(&folder);
    let mut node = Node::start_keeping(&folder, Box::new(store), &config, &plugins, None)
        .expect("the node starts");
    let local = Caller::local();
    node.use_users(Users::in_memory());
    let guessed = setup_code(&mut node);
    let wrong = FinishSetup {
        code: "0000-0000".into(),
        name: "ada".into(),
        password: PASSWORDS[0].into(),
    };
    for _ in 1..WRONG_ENTRIES {
        let _ = node.finish_setup(&local, &wrong);
    }
    refusing.set(true);
    let fifth = node.finish_setup(&local, &wrong).unwrap_err();
    assert_eq!(fifth.reason.as_deref(), Some("setup-code-wrong"));
    assert!(
        fifth.message.contains("no new one could be made yet"),
        "{fifth:?}"
    );
    // Neither another wrong code nor the guessed one does anything while there is no code.
    for code in ["0000-0000", guessed.as_str()] {
        let tried = FinishSetup {
            code: code.into(),
            ..wrong.clone()
        };
        let refused = node.finish_setup(&local, &tried).unwrap_err();
        assert_eq!(
            refused.reason.as_deref(),
            Some("not-audited"),
            "{refused:?}"
        );
    }
    refusing.set(false);
    let guessed_again = FinishSetup {
        code: guessed.clone(),
        ..wrong.clone()
    };
    let refused = node.finish_setup(&local, &guessed_again).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("setup-code-wrong"));
    let new = setup_code(&mut node);
    assert_ne!(new, guessed);
    node.finish_setup(&local, &FinishSetup { code: new, ..wrong })
        .unwrap();
    let written: Vec<Audited> = said(&mut node).into_iter().map(|(_, what)| what).collect();
    assert_eq!(
        written,
        [
            Audited::SetupCodeMade,
            Audited::SetupCodeReplaced { wrong: 5 },
            Audited::SetupFinished { user: "ada".into() },
        ]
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
    let editor = Editor::new(&folder);
    let server = Server::start("127.0.0.1:0".parse().unwrap(), move |_media| {
        let said = |problems: Vec<_>| problems.iter().map(ToString::to_string).collect::<Vec<_>>();
        let layers = Layers::read(&folder).map_err(said)?;
        let plugins = Simulators::default();
        let mut node = Node::start(&layers.config().map_err(said)?, &plugins, None)?;
        node.set_configuration(Box::new(Kept { editor, plugins }));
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

/// What the program says it replaced, for the tests of clearing it.
fn replaced() -> jukelet_api::node::StateReplaced {
    jukelet_api::node::StateReplaced {
        damage: "database disk image is malformed".into(),
        kept_as: "state-damaged-000002-2026-12-01T03-00-00Z.db".into(),
        snapshot: Some("state-000001-2026-11-30T03-00-00Z.db".into()),
        undone: Some(
            "What was done after 2026-11-30T03:00:00Z, when it was taken, is undone".into(),
        ),
    }
}

/// A way to clear the program's record that counts how often it was asked, and answers `answers` in turn, then that
/// it cleared it.
fn clearing(answers: Vec<std::io::Error>) -> (jukelet_host::node::ClearReplaced, Rc<Cell<u32>>) {
    let asked = Rc::new(Cell::new(0));
    let counted = asked.clone();
    let mut answers = answers.into_iter();
    let clear = move || {
        counted.set(counted.get() + 1);
        answers.next().map_or(Ok(()), Err)
    };
    (Box::new(clear), asked)
}

/// Clearing a replacement the node says is written to the trail before the program's record of it is cleared; the
/// node then says no replacement, and clearing again changes nothing and writes nothing.
#[test]
fn a_cleared_replacement_is_written_before_it_is_cleared() {
    let mut node = managed("cleared");
    let (clear, asked) = clearing(Vec::new());
    node.say_state_replaced(replaced(), clear);
    node.take_log();

    let admin = user("ada", Role::Administrator);
    assert_eq!(node.clear_state_replaced(&admin), Ok(()));
    assert_eq!(asked.get(), 1);
    assert_eq!(node.overview(&admin).unwrap().state_replaced, None);
    assert_eq!(
        said(&mut node),
        [(
            Who::User {
                name: "ada".into(),
                token: None
            },
            Audited::StateReplacedCleared
        )]
    );
    assert_eq!(
        node.take_log(),
        [
            "What the node said of the damaged state database it replaced is cleared, as asked through the API"
        ]
    );

    assert_eq!(node.clear_state_replaced(&admin), Ok(()));
    assert_eq!(asked.get(), 1, "nothing is cleared twice");
    assert_eq!(said(&mut node).len(), 1);
}

/// A clearing the trail cannot record is not made: the record is not touched and the node still says the replacement.
/// One whose record then cannot be cleared is followed by an entry that says so, and the node still says it.
#[test]
fn a_clearing_the_trail_cannot_record_or_the_program_cannot_make_is_not_made() {
    let store = Refusing::default();
    let refusing = store.refusing.clone();
    let (mut node, _) = managed_keeping("not-cleared", Some(Box::new(store)));
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    let (clear, asked) = clearing(vec![denied]);
    node.say_state_replaced(replaced(), clear);
    node.take_log();

    refusing.set(true);
    let refused = node.clear_state_replaced(&Caller::local()).unwrap_err();
    assert_eq!(
        (refused.kind, refused.reason.as_deref()),
        (ErrorKind::Unavailable, Some("not-audited"))
    );
    assert_eq!(asked.get(), 0, "nothing is cleared without its entry");
    assert_eq!(
        node.overview(&Caller::local()).unwrap().state_replaced,
        Some(replaced())
    );
    refusing.set(false);

    let failed = node.clear_state_replaced(&Caller::local()).unwrap_err();
    assert_eq!(
        (failed.kind, failed.reason.as_deref()),
        (ErrorKind::Unavailable, Some("not-cleared"))
    );
    assert_eq!(asked.get(), 1);
    assert_eq!(
        node.overview(&Caller::local()).unwrap().state_replaced,
        Some(replaced())
    );
    assert_eq!(
        said(&mut node),
        [
            (Who::Local, Audited::StateReplacedCleared),
            (Who::Local, Audited::StateReplacedNotCleared { entry: 1 }),
        ]
    );

    // Asked again, the program clears it.
    assert_eq!(node.clear_state_replaced(&Caller::local()), Ok(()));
    assert_eq!(
        node.overview(&Caller::local()).unwrap().state_replaced,
        None
    );
}
