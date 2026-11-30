//! Checks the crate boundaries of ADR 0003 against the workspace's dependency graph (A-1).
//!
//! The compiler already rejects a cycle, and the portability build rejects `std` in a portable crate. This check
//! covers what neither sees: an edge that compiles but that the ADR does not allow, such as a plugin depending
//! on the host, and a new crate that nobody placed in a layer.
//!
//! The input is the output of `cargo metadata --no-deps`; `tests/workspace.rs` runs it on this repository.

use serde_json::Value;
use std::collections::BTreeSet;

/// The place of a workspace crate in the layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layer {
    /// Portable crates are `no_std` and are built for the Embedded targets.
    pub portable: bool,
    /// The workspace crates this crate may depend on directly.
    pub may_depend_on: &'static [&'static str],
    /// Whether the crate may also depend on any first-party plugin. A program is where the linked plugins of
    /// ADR 0004 are compiled in, so it is the one place that names them.
    pub links_plugins: bool,
}

/// The crates that must be `no_std`; the firmware placeholder depends on all of them.
pub const PORTABLE: &[&str] = &[
    "jukelet-domain",
    "jukelet-core",
    "jukelet-render",
    "jukelet-api",
    "jukelet-plugin-api",
];

/// The crate whose build for the Embedded targets is the portability check.
pub const FIRMWARE: &str = "jukelet-firmware";

/// The table "Crates and their rules" of ADR 0003. A crate that is not here has no layer and fails the check.
pub fn layer(name: &str) -> Option<Layer> {
    let (portable, may_depend_on): (bool, &'static [&'static str]) = match name {
        "jukelet-domain" => (true, &[]),
        "jukelet-core" | "jukelet-render" | "jukelet-api" => (true, &["jukelet-domain"]),
        "jukelet-plugin-api" => (true, &["jukelet-api"]),
        "jukelet-host" => (false, PORTABLE),
        // A program puts the parts together: it starts the host and hands it the plugins it was built with,
        // for which it needs the contract's traits and the domain's identifiers.
        "jukeletd" => (
            false,
            &[
                "jukelet-host",
                "jukelet-api",
                "jukelet-domain",
                "jukelet-plugin-api",
            ],
        ),
        // The command line reads a configuration as the host does and speaks the API to a running node. It
        // starts no node and links no plugin.
        "jukelet" => (false, &["jukelet-host", "jukelet-api"]),
        FIRMWARE => (true, PORTABLE),
        // The SDK is what a plugin author builds against: the contract and nothing behind it.
        "jukelet-sdk" => (false, &["jukelet-plugin-api"]),
        // Repository tooling stands outside the layers and uses none of them.
        "jukelet-boundary-check" => (false, &[]),
        // The portable protocol part of a first-party plugin (ADR 0003): what the device speaks, without a
        // transport, so that the plugin on a host and the firmware can share it.
        _ if protocol_part(name) => (true, &["jukelet-plugin-api"]),
        // First-party plugins see the plugin contract and nothing else of the project, apart from their own
        // protocol part, which `violations` allows.
        _ if name.starts_with("jukelet-plugin-") => (false, &["jukelet-plugin-api"]),
        _ => return None,
    };
    Some(Layer {
        portable,
        may_depend_on,
        links_plugins: name == "jukeletd",
    })
}

/// A workspace crate as far as the check needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    /// Names of the normal and build dependencies; development dependencies are not part of the layering.
    pub dependencies: BTreeSet<String>,
    /// The root source file of the library target, if the crate has one.
    pub library: Option<String>,
}

/// Reads the workspace crates from the JSON printed by `cargo metadata --format-version 1 --no-deps`.
pub fn packages(metadata: &Value) -> Result<Vec<Package>, String> {
    let list = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata: `packages` is missing")?;
    list.iter()
        .map(|package| {
            let name = package["name"]
                .as_str()
                .ok_or("cargo metadata: a package has no name")?;
            let dependencies = package["dependencies"]
                .as_array()
                .ok_or_else(|| format!("cargo metadata: `{name}` has no dependency list"))?
                .iter()
                .filter(|dependency| dependency["kind"].as_str() != Some("dev"))
                .filter_map(|dependency| dependency["name"].as_str())
                .map(str::to_owned)
                .collect();
            let library = package["targets"].as_array().and_then(|targets| {
                targets
                    .iter()
                    .find(|target| {
                        target["kind"]
                            .as_array()
                            .is_some_and(|kinds| kinds.iter().any(|kind| kind == "lib"))
                    })
                    .and_then(|target| target["src_path"].as_str())
                    .map(str::to_owned)
            });
            Ok(Package {
                name: name.to_owned(),
                dependencies,
                library,
            })
        })
        .collect()
}

/// Whether the crate is the portable protocol part of a first-party plugin: `jukelet-plugin-<name>-protocol`.
fn protocol_part(name: &str) -> bool {
    name.starts_with("jukelet-plugin-") && name.ends_with("-protocol")
}

/// Whether `dependency` is the protocol part of the plugin `package`, or of the plugin a program or the firmware
/// is built with.
fn own_protocol(package: &str, dependency: &str) -> bool {
    protocol_part(dependency)
        && (dependency.strip_suffix("-protocol") == Some(package) || package == FIRMWARE)
}

/// Returns one message per violation of the dependency rules; empty when the graph is allowed.
pub fn violations(packages: &[Package]) -> Vec<String> {
    let workspace: BTreeSet<&str> = packages
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    let mut found = Vec::new();

    for package in packages {
        let Some(layer) = layer(&package.name) else {
            found.push(format!(
                "`{}` has no layer: add it to `layer()` according to ADR 0003",
                package.name
            ));
            continue;
        };
        for dependency in &package.dependencies {
            let plugin =
                dependency.starts_with("jukelet-plugin-") && dependency != "jukelet-plugin-api";
            if workspace.contains(dependency.as_str())
                && !layer.may_depend_on.contains(&dependency.as_str())
                && !(layer.links_plugins && plugin)
                && !own_protocol(&package.name, dependency)
            {
                found.push(format!(
                    "`{}` must not depend on `{dependency}` (ADR 0003)",
                    package.name
                ));
            }
        }
    }

    for name in PORTABLE {
        if !workspace.contains(name) {
            found.push(format!(
                "the portable crate `{name}` is not in the workspace"
            ));
        }
    }
    if let Some(firmware) = packages.iter().find(|package| package.name == FIRMWARE) {
        for name in PORTABLE {
            if !firmware.dependencies.contains(*name) {
                found.push(format!(
                    "`{FIRMWARE}` must depend on `{name}`, or the portability check does not build it"
                ));
            }
        }
    } else {
        found.push(format!("`{FIRMWARE}` is not in the workspace"));
    }

    found
}

/// Whether a crate root declares `#![no_std]` unconditionally.
pub fn declares_no_std(source: &str) -> bool {
    source.lines().any(|line| line.trim() == "#![no_std]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(name: &str, dependencies: &[&str]) -> Package {
        Package {
            name: name.to_owned(),
            dependencies: dependencies.iter().map(|&d| d.to_owned()).collect(),
            library: None,
        }
    }

    /// The graph ADR 0003 describes, with one first-party plugin.
    fn allowed_graph() -> Vec<Package> {
        vec![
            package("jukelet-domain", &["serde"]),
            package("jukelet-core", &["jukelet-domain"]),
            package("jukelet-render", &["jukelet-domain"]),
            package("jukelet-api", &["jukelet-domain"]),
            package("jukelet-plugin-api", &["jukelet-api"]),
            package("jukelet-host", PORTABLE),
            package("jukeletd", &["jukelet-host", "jukelet-api"]),
            package(FIRMWARE, PORTABLE),
            package("jukelet-plugin-sonos", &["jukelet-plugin-api"]),
        ]
    }

    fn with_edge(from: &str, to: &str) -> Vec<Package> {
        let mut graph = allowed_graph();
        let package = graph.iter_mut().find(|p| p.name == from).unwrap();
        package.dependencies.insert(to.to_owned());
        graph
    }

    #[test]
    fn the_graph_of_adr_0003_is_allowed() {
        assert_eq!(violations(&allowed_graph()), Vec::<String>::new());
    }

    #[test]
    fn a_protocol_part_serves_its_own_plugin_and_the_firmware() {
        let mut graph = allowed_graph();
        graph.push(package("jukelet-plugin-sonos-protocol", &[]));
        graph.push(package(
            "jukelet-plugin-streamdeck",
            &["jukelet-plugin-api"],
        ));
        let edge = |from: &str| {
            let mut graph = graph.clone();
            let package = graph.iter_mut().find(|p| p.name == from).unwrap();
            let part = "jukelet-plugin-sonos-protocol".to_owned();
            package.dependencies.insert(part);
            violations(&graph)
        };
        assert_eq!(edge("jukelet-plugin-sonos"), Vec::<String>::new());
        assert_eq!(edge(FIRMWARE), Vec::<String>::new());
        assert_eq!(edge("jukeletd"), Vec::<String>::new(), "a program");
        assert_eq!(
            edge("jukelet-plugin-streamdeck"),
            [
                "`jukelet-plugin-streamdeck` must not depend on `jukelet-plugin-sonos-protocol` \
                 (ADR 0003)"
            ]
        );
        assert_eq!(
            edge("jukelet-host"),
            ["`jukelet-host` must not depend on `jukelet-plugin-sonos-protocol` (ADR 0003)"]
        );
        assert!(layer("jukelet-plugin-sonos-protocol").unwrap().portable);
        assert!(!layer("jukelet-plugin-sonos").unwrap().portable);
    }

    #[test]
    fn a_plugin_must_not_depend_on_the_host() {
        assert_eq!(
            violations(&with_edge("jukelet-plugin-sonos", "jukelet-host")),
            ["`jukelet-plugin-sonos` must not depend on `jukelet-host` (ADR 0003)"]
        );
    }

    #[test]
    fn the_core_must_not_depend_on_the_api_types() {
        assert_eq!(
            violations(&with_edge("jukelet-core", "jukelet-api")),
            ["`jukelet-core` must not depend on `jukelet-api` (ADR 0003)"]
        );
    }

    #[test]
    fn a_program_links_plugins_and_nothing_else_does() {
        assert_eq!(
            violations(&with_edge("jukeletd", "jukelet-plugin-sonos")),
            Vec::<String>::new()
        );
        assert_eq!(
            violations(&with_edge("jukelet-host", "jukelet-plugin-sonos")),
            ["`jukelet-host` must not depend on `jukelet-plugin-sonos` (ADR 0003)"]
        );
        // The core stays out of a program's reach except through the host.
        assert_eq!(
            violations(&with_edge("jukeletd", "jukelet-core")),
            ["`jukeletd` must not depend on `jukelet-core` (ADR 0003)"]
        );
    }

    #[test]
    fn a_crate_without_a_layer_is_reported() {
        let mut graph = allowed_graph();
        graph.push(package("jukelet-new", &[]));
        assert_eq!(
            violations(&graph),
            ["`jukelet-new` has no layer: add it to `layer()` according to ADR 0003"]
        );
    }

    #[test]
    fn the_firmware_must_cover_every_portable_crate() {
        let mut graph = allowed_graph();
        let firmware = graph.iter_mut().find(|p| p.name == FIRMWARE).unwrap();
        firmware.dependencies.remove("jukelet-render");
        assert_eq!(
            violations(&graph),
            [
                "`jukelet-firmware` must depend on `jukelet-render`, or the portability check does not build it"
            ]
        );
    }

    #[test]
    fn development_dependencies_are_not_edges() {
        let metadata = json!({ "packages": [{
            "name": "jukelet-core",
            "dependencies": [
                { "name": "jukelet-domain", "kind": null },
                { "name": "jukelet-host", "kind": "dev" },
                { "name": "cc", "kind": "build" },
            ],
            "targets": [{ "kind": ["lib"], "src_path": "/w/crates/jukelet-core/src/lib.rs" }],
        }]});
        let packages = packages(&metadata).unwrap();
        assert_eq!(
            packages,
            [Package {
                name: "jukelet-core".to_owned(),
                dependencies: ["cc", "jukelet-domain"].map(str::to_owned).into(),
                library: Some("/w/crates/jukelet-core/src/lib.rs".to_owned()),
            }]
        );
    }

    #[test]
    fn no_std_must_be_unconditional() {
        assert!(declares_no_std(
            "//! Docs.\n\n#![no_std]\n\nextern crate alloc;\n"
        ));
        assert!(!declares_no_std("#![cfg_attr(not(test), no_std)]\n"));
        assert!(!declares_no_std("// #![no_std]\n"));
    }
}
