//! `jukeletd pin`: the PIN of a profile, set and taken away in the node's state folder (F-PRF-4, D26).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn pin(arguments: &[&str], state: &Path, input: &str) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .arg("pin")
        .args(arguments)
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
fn a_pin_is_set_as_a_hash_in_the_state_folder_and_taken_away() {
    let state = state("pin-set");

    let set = pin(&["leo"], &state, "2468\n");
    assert!(set.status.success(), "{set:?}");
    let written = std::fs::read_to_string(state.join("identity.json")).unwrap();
    assert!(written.contains("\"leo\": \"$argon2id$"), "{written}");
    assert!(!written.contains("2468"));

    let cleared = pin(&["leo", "--clear"], &state, "");
    assert!(cleared.status.success(), "{cleared:?}");
    let said = String::from_utf8_lossy(&cleared.stdout);
    assert!(said.contains("has no PIN now"), "{said}");
    assert!(
        !std::fs::read_to_string(state.join("identity.json"))
            .unwrap()
            .contains("leo")
    );
}

#[test]
fn a_pin_that_is_not_four_digits_or_a_profile_that_is_no_key_is_refused() {
    let state = state("pin-refused");
    for (arguments, input, expected) in [
        (&["leo"][..], "123\n", "a PIN is 4 digits"),
        (&["leo"][..], "", "a PIN is 4 digits"),
        (&["Leo!"][..], "1234\n", "is not the key of a profile"),
    ] {
        let refused = pin(arguments, &state, input);
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(said.contains(expected), "{said}");
    }
    assert!(!state.join("identity.json").exists());

    let without = Command::new(env!("CARGO_BIN_EXE_jukeletd"))
        .args(["pin", "leo"])
        .output()
        .unwrap();
    assert_eq!(without.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&without.stderr).contains("pin needs --state"));
}
