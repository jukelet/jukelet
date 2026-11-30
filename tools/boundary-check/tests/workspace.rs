//! Runs the boundary check of ADR 0003 on this repository's workspace.

use jukelet_boundary_check::{Package, declares_no_std, layer, packages, violations};
use std::process::Command;

fn workspace() -> Vec<Package> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");
    let output = Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
            manifest,
        ])
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata = serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON");
    packages(&metadata).expect("cargo metadata has the expected shape")
}

#[test]
fn crate_dependencies_follow_adr_0003() {
    let found = violations(&workspace());
    assert!(
        found.is_empty(),
        "forbidden crate boundaries:\n{}",
        found.join("\n")
    );
}

#[test]
fn portable_crates_declare_no_std() {
    let mut checked = 0;
    for package in workspace() {
        if !layer(&package.name).is_some_and(|layer| layer.portable) {
            continue;
        }
        let path = package.library.unwrap_or_else(|| {
            panic!(
                "the portable crate `{}` has no library target",
                package.name
            )
        });
        let source =
            std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        assert!(
            declares_no_std(&source),
            "`{}` is portable and must declare `#![no_std]` in {path}",
            package.name
        );
        checked += 1;
    }
    // The five portable crates, the firmware placeholder and the protocol part of the Stream Deck plugin.
    assert_eq!(checked, 7);
}
