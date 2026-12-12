//! `jukeletd user password`: a user's new password, set in the node's state folder by whoever can log in to the
//! machine, as when it is lost, and written to the node's audit trail in that folder.

use jukelet_core::storage::Store;
use jukelet_host::storage::SqliteStore;
use jukelet_host::users::{Role, Users};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn password(name: &str, state: &Path, input: &str) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["user", "password", name])
        .arg("--state")
        .arg(state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    // A program that refuses its arguments may end before it reads its input.
    match (program.stdin.take().unwrap()).write_all(input.as_bytes()) {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
        written => written.unwrap(),
    }
    program.wait_with_output().unwrap()
}

/// Who did what in each entry of the audit trail in `store`, and the whole of each entry as written.
fn trail(store: &SqliteStore) -> Vec<(Value, Value, String)> {
    (store.read("audit", 1, 100).unwrap().into_iter())
        .map(|entry| {
            let written: Value = serde_json::from_slice(&entry.entry).unwrap();
            (
                written["who"].clone(),
                written["what"].clone(),
                written.to_string(),
            )
        })
        .collect()
}

fn state(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    folder.join("node")
}

#[test]
fn a_lost_password_is_replaced_in_the_state_folder() {
    let state = state("user-password");
    // As a running node keeps its users: it reads them each time, so it takes the new password at once.
    let node = Users::in_folder(&state);
    node.create_first("ada", "made-up password").unwrap();
    node.create("bob", Role::Member, "another made-up one")
        .unwrap();
    // As a running node holds its state database open, and reads what the command wrote there.
    let held = SqliteStore::open(state.join("state.db")).unwrap();
    // Ada and Bob are signed in, each on a browser the node remembers.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let ada = node.open_session("ada", now, None, false).unwrap();
    let bob = node.open_session("bob", now, None, false).unwrap();

    let set = password("ada", &state, "a new made-up one\n");
    assert!(set.status.success(), "{set:?}");
    let said = String::from_utf8_lossy(&set.stdout);
    assert!(said.contains("'ada' has a new password"), "{said}");
    assert!(node.check("ada", "a new made-up one").unwrap().is_some());
    assert_eq!(node.check("ada", "made-up password"), Ok(None));
    // Ada's sessions ended, and her browser is no longer one she signed in on; Bob's are as they were.
    assert_eq!(node.session(&ada.token, now).unwrap(), None);
    assert_eq!(node.device_of(&ada.device, "ada", now).unwrap(), None);
    assert!(node.session(&bob.token, now).unwrap().is_some());
    assert!(node.device_of(&bob.device, "bob", now).unwrap().is_some());
    // Spaces are part of a password; only the end of the line is not.
    let set = password("bob", &state, " spaced out \r\n");
    assert!(set.status.success(), "{set:?}");
    assert!(node.check("bob", " spaced out ").unwrap().is_some());

    let written = std::fs::read_to_string(state.join("identity.json")).unwrap();
    assert!(!written.contains("made-up"), "{written}");
    assert!(!written.contains("spaced"), "{written}");

    // Each change is in the node's audit trail, by this machine, without the password.
    let trail = trail(&held);
    let changes: Vec<_> = (trail.iter())
        .map(|(who, what, _)| (who.clone(), what.clone()))
        .collect();
    assert_eq!(
        changes,
        [
            (
                json!({ "kind": "local" }),
                json!({ "kind": "user-password-set", "user": "ada" })
            ),
            (
                json!({ "kind": "local" }),
                json!({ "kind": "user-password-set", "user": "bob" })
            ),
        ]
    );
    for (_, _, written) in &trail {
        assert!(!written.contains("made-up"), "{written}");
        assert!(!written.contains("spaced"), "{written}");
    }
    let _ = std::fs::remove_dir_all(state.parent().unwrap());
}

/// A change written to the audit trail whose identity data then cannot be written is said not made, in the trail and
/// to whoever ran the command. Here the state folder takes no new file, as the identity data are written beside and
/// moved into place, while the state database, held open as a running node holds it, takes its entries.
#[cfg(unix)]
#[test]
fn a_password_that_cannot_be_kept_is_said_not_made_in_the_trail() {
    use std::os::unix::fs::PermissionsExt;

    let state = state("user-password-unkept");
    let node = Users::in_folder(&state);
    node.create_first("ada", "made-up password").unwrap();
    let held = SqliteStore::open(state.join("state.db")).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(state.join("probe"), "").is_ok() {
        // Whoever runs this test may write everywhere, as root does; there is nothing to try then.
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let refused = password("ada", &state, "a new made-up one\n");
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("cannot be written"), "{said}");
    assert!(node.check("ada", "made-up password").unwrap().is_some());
    let changes: Vec<_> = (trail(&held).into_iter())
        .map(|(who, what, _)| (who, what))
        .collect();
    assert_eq!(
        changes,
        [
            (
                json!({ "kind": "local" }),
                json!({ "kind": "user-password-set", "user": "ada" })
            ),
            (
                json!({ "kind": "local" }),
                json!({ "kind": "users-not-changed", "entry": 1 })
            ),
        ]
    );
    let _ = std::fs::remove_dir_all(state.parent().unwrap());
}

/// A change the node's audit trail cannot record is not made: here the state database cannot be opened, as a folder
/// stands in its place.
#[test]
fn a_password_the_audit_trail_cannot_record_is_not_set() {
    let state = state("user-password-untraced");
    let node = Users::in_folder(&state);
    node.create_first("ada", "made-up password").unwrap();
    std::fs::create_dir_all(state.join("state.db")).unwrap();

    let refused = password("ada", &state, "a new made-up one\n");
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("nothing was changed"), "{said}");
    assert!(node.check("ada", "made-up password").unwrap().is_some());
    assert_eq!(node.check("ada", "a new made-up one"), Ok(None));
    let _ = std::fs::remove_dir_all(state.parent().unwrap());
}

#[test]
fn a_password_that_breaks_the_rules_or_a_name_that_is_no_users_is_refused() {
    let state = state("user-password-refused");
    let node = Users::in_folder(&state);
    node.create_first("ada", "made-up password").unwrap();
    for (name, input, expected) in [
        ("ada", "short\n", "a password has 8 to 128 characters"),
        ("ada", "", "a password has 8 to 128 characters"),
        ("carol", "made-up password\n", "there is no user 'carol'"),
    ] {
        let refused = password(name, &state, input);
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(said.contains(expected), "{said}");
        assert!(!said.contains("short"), "{said}");
    }
    assert!(node.check("ada", "made-up password").unwrap().is_some());
    assert_eq!(node.list().unwrap().len(), 1);
    // What is refused before the change writes no trail.
    assert!(!state.join("state.db").exists());

    // A state folder without identity data has no user, and none is made.
    let empty = self::state("user-password-empty");
    let refused = password("ada", &empty, "made-up password\n");
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(!empty.join("identity.json").exists());

    let without = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["user", "password", "ada"])
        .output()
        .unwrap();
    assert_eq!(without.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&without.stderr).contains("user password needs --state"));
    let _ = std::fs::remove_dir_all(state.parent().unwrap());
    let _ = std::fs::remove_dir_all(empty.parent().unwrap());
}
