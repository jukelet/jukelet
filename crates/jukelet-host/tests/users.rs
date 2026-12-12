//! The setup of a node without users and its users (ADR 0023, F-USR-1): the setup code, the first administrator, and
//! the operations on users, on a node with its simulated devices.

mod common;

use common::*;
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::setup::FinishSetup;
use jukelet_api::surface::Screen;
use jukelet_api::user::{CreateUser, RemoveUser, Role, SetPassword, SetRole};
use jukelet_host::caller::Caller;
use jukelet_host::node::Node;
use jukelet_host::users::Users;

/// The sentence that gives the setup code, in the log and on the console.
const SAID: &str = "No one is set up yet. Open Jukelet's web page and enter the setup code ";

/// The setup code a line gives, if it is the line that gives one.
fn code_in(line: &str) -> Option<String> {
    let code = line.strip_prefix(SAID)?.strip_suffix('.')?;
    Some(code.to_owned())
}

/// The setup code the node said on its console since it was last asked; it says the same in its log.
fn said_code(node: &mut Node) -> String {
    let console = node.take_console();
    assert_eq!(console.len(), 1, "{console:?}");
    let code = code_in(&console[0]).unwrap_or_else(|| panic!("{console:?}"));
    let log = node.take_log();
    assert!(log.contains(&console[0]), "{log:?}");
    code
}

fn finish(code: &str, name: &str, password: &str) -> FinishSetup {
    FinishSetup {
        code: code.into(),
        name: name.into(),
        password: password.into(),
    }
}

fn refused<T: std::fmt::Debug>(answer: Result<T, Error>) -> (ErrorKind, String) {
    let error = answer.unwrap_err();
    (error.kind, error.reason.unwrap_or_default())
}

/// What the deck shows, key by key, in words.
fn deck(node: &Node) -> Vec<String> {
    let surface = "deck".parse().unwrap();
    let shown = node.screen(&Caller::local(), &Screen { surface }).unwrap();
    shown.keys.into_iter().map(|key| key.text).collect()
}

fn state(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("jukelet-users-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn a_node_without_users_says_its_setup_code_and_makes_its_first_administrator_with_it() {
    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    let caller = Caller::local();
    node.use_users(Users::in_memory());
    let code = said_code(node);
    assert_eq!(code.len(), 9, "{code}");
    assert!(node.setup_status(&caller).unwrap().needed);

    // Only the setup makes the first user.
    let create = CreateUser {
        name: "bob".into(),
        role: Role::Member,
        password: "made-up password".into(),
    };
    assert_eq!(
        refused(node.create_user(&caller, &create)),
        (ErrorKind::Conflict, "setup-needed".into())
    );
    // A name or a password that breaks the rules is refused before the code is looked at.
    assert_eq!(
        refused(node.finish_setup(&caller, &finish(&code, "Ada", "made-up password"))),
        (ErrorKind::Validation, "invalid-name".into())
    );
    assert_eq!(
        refused(node.finish_setup(&caller, &finish(&code, "ada", "short"))),
        (ErrorKind::Validation, "invalid-password".into())
    );
    assert_eq!(
        refused(node.finish_setup(&caller, &finish("0000-0000", "ada", "made-up password"))),
        (ErrorKind::Permission, "setup-code-wrong".into())
    );

    // The code as a person may type it off a key: small letters, a space for the hyphen, O for 0 and I for 1.
    let typed = (code.to_lowercase().replace('-', " "))
        .replace('0', "o")
        .replace('1', "i");
    let ada = node
        .finish_setup(&caller, &finish(&typed, "ada", "made-up password"))
        .unwrap();
    assert_eq!((ada.name.as_str(), ada.role), ("ada", Role::Administrator));
    let log = node.take_log().join("\n");
    assert!(
        log.contains("'ada' is the node's first administrator"),
        "{log}"
    );
    assert!(!log.contains("made-up"), "{log}");
    assert!(node.take_console().is_empty());

    // Set up: no code any more, and none is shown.
    assert!(!node.setup_status(&caller).unwrap().needed);
    assert_eq!(
        refused(node.show_setup_code(&caller)),
        (ErrorKind::Conflict, "setup-done".into())
    );
    assert_eq!(
        refused(node.finish_setup(&caller, &finish(&code, "eve", "made-up password"))),
        (ErrorKind::Conflict, "setup-done".into())
    );
    let users = node.list_users(&caller).unwrap();
    let listed = serde_json::to_string(&users).unwrap();
    assert!(listed.contains("\"administrator\""), "{listed}");
    assert!(!listed.contains("password"), "{listed}");
    assert!(!listed.contains("argon2"), "{listed}");
}

#[test]
fn the_setup_code_shows_on_the_surfaces_and_five_wrong_ones_make_a_new_one() {
    let mut home = household(HOUSEHOLD);
    let caller = Caller::local();
    home.node.use_users(Users::in_memory());
    let code = said_code(&mut home.node);
    let groups = |code: &str| code.split('-').map(String::from).collect::<Vec<_>>();
    let before = deck(&home.node);

    // Six keys have no room for a group on a row: the words, then each group on a key of its own.
    home.node.show_setup_code(&caller).unwrap();
    let shown = deck(&home.node);
    assert_eq!(shown[0], "Setup code");
    assert_eq!(shown[1..3], groups(&code)[..]);

    for left in (1..=4).rev() {
        let wrong = home
            .node
            .finish_setup(&caller, &finish("0000-0000", "ada", "made-up password"))
            .unwrap_err();
        assert!(
            wrong.message.contains(&format!("after {left} more")),
            "{wrong:?}"
        );
        assert!(home.node.take_console().is_empty());
    }
    let fifth = home
        .node
        .finish_setup(&caller, &finish("0000-0000", "ada", "made-up password"))
        .unwrap_err();
    assert_eq!(fifth.reason.as_deref(), Some("setup-code-wrong"));
    assert!(fifth.message.contains("made a new one"), "{fifth:?}");
    let console = home.node.take_console();
    let new = code_in(&console[0]).unwrap();
    let log = home.node.take_log();
    assert!(
        log.iter()
            .any(|line| line.contains("entered wrong 5 times")),
        "{log:?}"
    );
    assert!(log.contains(&console[0]), "{log:?}");
    assert_ne!(new, code);
    // The surfaces that show the code show the new one.
    assert_eq!(deck(&home.node)[1..3], groups(&new)[..]);
    assert_eq!(
        refused(
            home.node
                .finish_setup(&caller, &finish(&code, "ada", "made-up password"))
        ),
        (ErrorKind::Permission, "setup-code-wrong".into())
    );

    // A press on the deck leaves the code there; the code still makes the administrator.
    home.press(0, 2);
    assert_eq!(deck(&home.node), before);
    home.node
        .finish_setup(&caller, &finish(&new, "ada", "made-up password"))
        .unwrap();
}

#[test]
fn the_setup_code_leaves_the_surfaces_when_the_administrator_is_made() {
    let mut home = household(HOUSEHOLD);
    let caller = Caller::local();
    // A node that was not given where its users are keeps them in memory, and makes its code when it is first needed.
    assert!(home.node.take_console().is_empty());
    let before = deck(&home.node);
    home.node.show_setup_code(&caller).unwrap();
    let code = said_code(&mut home.node);
    assert_ne!(deck(&home.node), before);
    home.node
        .finish_setup(&caller, &finish(&code, "ada", "made-up password"))
        .unwrap();
    assert_eq!(deck(&home.node), before);
}

#[test]
fn users_are_made_changed_and_taken_away_and_the_last_administrator_stays() {
    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    let caller = Caller::local();
    node.use_users(Users::in_memory());
    let code = said_code(node);
    node.finish_setup(&caller, &finish(&code, "ada", "made-up password"))
        .unwrap();
    node.take_log();

    let create = |name: &str, role, password: &str| CreateUser {
        name: name.into(),
        role,
        password: password.into(),
    };
    let bob = node
        .create_user(&caller, &create("bob", Role::Member, "another made-up one"))
        .unwrap();
    assert_eq!((bob.name.as_str(), bob.role), ("bob", Role::Member));
    assert!(bob.acting_profile.is_none() && bob.own_profiles.is_empty());
    for (create, expected) in [
        (
            create("bob", Role::Guest, "made-up password"),
            (ErrorKind::Conflict, "user-exists"),
        ),
        (
            create("Bob", Role::Guest, "made-up password"),
            (ErrorKind::Validation, "invalid-name"),
        ),
        (
            create("carol", Role::Guest, "short"),
            (ErrorKind::Validation, "invalid-password"),
        ),
    ] {
        assert_eq!(
            refused(node.create_user(&caller, &create)),
            (expected.0, expected.1.into())
        );
    }

    let set_role = |name: &str, role| SetRole {
        name: name.into(),
        role,
    };
    let remove = |name: &str| RemoveUser { name: name.into() };
    let last = (ErrorKind::Conflict, "last-administrator".to_owned());
    assert_eq!(
        refused(node.set_user_role(&caller, &set_role("ada", Role::Member))),
        last
    );
    assert_eq!(refused(node.remove_user(&caller, &remove("ada"))), last);
    node.set_user_role(&caller, &set_role("bob", Role::Administrator))
        .unwrap();
    node.set_user_role(&caller, &set_role("ada", Role::Guest))
        .unwrap();
    assert_eq!(refused(node.remove_user(&caller, &remove("bob"))), last);
    node.remove_user(&caller, &remove("ada")).unwrap();
    let no_one = (ErrorKind::Validation, "no-such-user".to_owned());
    assert_eq!(refused(node.remove_user(&caller, &remove("ada"))), no_one);
    assert_eq!(
        refused(node.set_user_role(&caller, &set_role("ada", Role::Member))),
        no_one
    );

    let set_password = |name: &str, password: &str| SetPassword {
        name: name.into(),
        password: password.into(),
        current_password: None,
    };
    node.set_user_password(&caller, &set_password("bob", "a new made-up one"))
        .unwrap();
    assert_eq!(
        refused(node.set_user_password(&caller, &set_password("bob", "short"))),
        (ErrorKind::Validation, "invalid-password".into())
    );
    assert_eq!(
        refused(node.set_user_password(&caller, &set_password("ada", "made-up password"))),
        no_one
    );

    let names: Vec<String> = (node.list_users(&caller).unwrap().users.into_iter())
        .map(|user| user.name)
        .collect();
    assert_eq!(names, ["bob"]);
    let log = node.take_log().join("\n");
    for said in [
        "the user 'bob' is made, a member",
        "the user 'bob' is an administrator now",
        "the user 'ada' is taken away",
        "the user 'bob' has a new password",
    ] {
        assert!(log.contains(said), "{said}: {log}");
    }
    assert!(!log.contains("made-up"), "{log}");
}

/// Users are read at each call, so a node whose users were all taken out of its identity data while it runs waits for
/// its first administrator again, with a new code, and makes no other user meanwhile.
#[test]
fn a_node_whose_users_are_gone_waits_for_its_first_administrator_again() {
    let folder = state("gone");
    let caller = Caller::local();
    let mut home = household(HOUSEHOLD);
    let node = &mut home.node;
    node.use_users(Users::in_folder(&folder));
    let code = said_code(node);
    node.finish_setup(&caller, &finish(&code, "ada", "made-up password"))
        .unwrap();
    assert!(!node.setup_status(&caller).unwrap().needed);
    assert!(node.take_console().is_empty());

    // The users taken out of the file by hand, the rest of it kept.
    let file = folder.join("identity.json");
    let mut identity: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    identity.as_object_mut().unwrap().remove("users").unwrap();
    std::fs::write(&file, identity.to_string()).unwrap();

    let create = CreateUser {
        name: "eve".into(),
        role: Role::Administrator,
        password: "made-up password".into(),
    };
    assert_eq!(
        refused(node.create_user(&caller, &create)),
        (ErrorKind::Conflict, "setup-needed".into())
    );
    let new = said_code(node);
    assert_ne!(new, code);
    assert!(node.setup_status(&caller).unwrap().needed);
    assert!(node.take_console().is_empty(), "the code is said once");
    assert!(node.list_users(&caller).unwrap().users.is_empty());
    node.show_setup_code(&caller).unwrap();
    assert_eq!(deck(node)[0], "Setup code");
    let bea = node
        .finish_setup(&caller, &finish(&new, "bea", "made-up password"))
        .unwrap();
    assert_eq!(bea.role, Role::Administrator);
    assert_ne!(deck(node)[0], "Setup code");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_node_that_keeps_its_users_in_its_state_folder_makes_a_code_only_without_one() {
    let folder = state("node");
    let caller = Caller::local();

    let mut first = household(HOUSEHOLD);
    first.node.use_users(Users::in_folder(&folder));
    let code = said_code(&mut first.node);
    first
        .node
        .finish_setup(&caller, &finish(&code, "ada", "made-up password"))
        .unwrap();

    // Started again with a user, a node makes no code and waits for no setup.
    let mut again = household(HOUSEHOLD);
    again.node.use_users(Users::in_folder(&folder));
    assert!(again.node.take_console().is_empty());
    assert!(!again.node.setup_status(&caller).unwrap().needed);
    let users = again.node.list_users(&caller).unwrap().users;
    assert_eq!(users[0].name, "ada");
    let _ = std::fs::remove_dir_all(&folder);
}
