//! `jukeletd user password`: a user's new password, set in the node's state folder by whoever can log in to the
//! machine, as when it is lost.

use jukelet_host::users::{Role, Users};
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

    let set = password("ada", &state, "a new made-up one\n");
    assert!(set.status.success(), "{set:?}");
    let said = String::from_utf8_lossy(&set.stdout);
    assert!(said.contains("'ada' has a new password"), "{said}");
    assert!(node.check("ada", "a new made-up one").unwrap().is_some());
    assert_eq!(node.check("ada", "made-up password"), Ok(None));
    // Spaces are part of a password; only the end of the line is not.
    let set = password("bob", &state, " spaced out \r\n");
    assert!(set.status.success(), "{set:?}");
    assert!(node.check("bob", " spaced out ").unwrap().is_some());

    let written = std::fs::read_to_string(state.join("identity.json")).unwrap();
    assert!(!written.contains("made-up"), "{written}");
    assert!(!written.contains("spaced"), "{written}");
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
