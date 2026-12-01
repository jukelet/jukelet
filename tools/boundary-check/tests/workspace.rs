//! Runs the boundary check of ADR 0003 on this repository's workspace.

use jukelet_boundary_check::{
    Package, core_code, declares_no_std, is_output, layer, mentions, packages, plugin_name,
    suites_run, text_files, violations,
};
use std::path::Path;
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

/// The exit criterion of milestone 0.1 (`roadmap.md`): two output types exist, Sonos and the node's own output, and
/// no core code names either. An output is a first-party plugin that its description calls one; core code is every
/// crate `core_code` names, every text file of it, tests and comments included.
#[test]
fn no_core_code_names_an_output() {
    let workspace = workspace();
    let folder = |package: &Package| Path::new(&package.manifest).parent().unwrap().to_path_buf();
    let outputs: Vec<String> = workspace
        .iter()
        .filter(|package| is_output(package))
        .filter_map(|package| plugin_name(&package.name).map(str::to_owned))
        .collect();
    assert_eq!(
        outputs,
        ["local-output", "sonos"],
        "the outputs of the workspace"
    );

    let mut found = Vec::new();
    let mut checked = 0;
    for package in workspace.iter().filter(|package| core_code(&package.name)) {
        checked += 1;
        for (path, text) in text_files(&folder(package)).unwrap() {
            for (line, name) in mentions(&text, &outputs) {
                found.push(format!(
                    "{}:{line}: names the output `{name}`",
                    path.display()
                ));
            }
        }
    }
    // The portable crates, the host, the command line, the SDK, its simulators and the firmware.
    assert_eq!(checked, 10);
    assert!(
        found.is_empty(),
        "core code must work the same with any output and name none:\n{}",
        found.join("\n")
    );
}

/// Every plugin runs the contract suite of its kind in a test of its own that runs on every change
/// (`test-strategy.md`, the layer "Contract"; row E2 of `plan-0.1.md`).
#[test]
fn every_plugin_runs_the_suite_of_its_kind() {
    let workspace = workspace();
    let tests = |package: &Package| {
        let folder = Path::new(&package.manifest).parent().unwrap().join("tests");
        match folder.is_dir() {
            true => text_files(&folder)
                .unwrap()
                .into_iter()
                .map(|(_, text)| text)
                .collect(),
            false => Vec::new(),
        }
    };
    let found = suites_run(&workspace, tests);
    assert!(
        found.is_empty(),
        "plugins that do not run their contract suite:\n{}",
        found.join("\n")
    );
}
