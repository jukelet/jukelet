//! Checks the crate boundaries of ADR 0003 against the workspace's dependency graph (A-1).
//!
//! The compiler already rejects a cycle, and the portability build rejects `std` in a portable crate. This check
//! covers what neither sees: an edge that compiles but that the ADR does not allow, such as a plugin depending
//! on the host, and a new crate that nobody placed in a layer.
//!
//! It also checks the exit criterion of milestone 0.1 that no core code names an output (`roadmap.md`): the
//! outputs are plugins, and the core, the host and the tools around them must work the same with any of them. And
//! it checks that every plugin runs the contract suite of its kind on every change (`test-strategy.md`, the layer
//! "Contract"), so that a new plugin cannot skip it.
//!
//! The input is the output of `cargo metadata --no-deps`; `tests/workspace.rs` runs it on this repository.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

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
        // The host for a web browser (ADR 0037) is a program as `jukeletd` is: it starts the host, without its
        // native parts, with the plugins the demo needs.
        "jukelet-web" => (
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
        // The migration of the PoC's configuration reads what it wrote as a node reads it, checks a speaker's
        // address as the plugin of the household's speakers does, and names a device by the word of the contract's
        // naming: it uses their code and nothing uses it.
        "jukelet-poc-migration" => (
            false,
            &["jukelet-host", "jukelet-plugin-api", "jukelet-plugin-sonos"],
        ),
        // Other repository tooling stands outside the layers and uses none of them.
        name if TOOLING.contains(&name) => (false, &[]),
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
        links_plugins: matches!(name, "jukeletd" | "jukelet-web"),
    })
}

/// Repository tooling (ADR 0019, `tools/`): programs for work on the repository and, with the migration of the
/// PoC's configuration (C-16), on the reference household. None is part of what is released, and none is core
/// code: the migration names the output of the household it migrates.
pub const TOOLING: &[&str] = &["jukelet-boundary-check", "jukelet-poc-migration"];

/// A workspace crate as far as the check needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    /// Names of the normal and build dependencies; development dependencies are not part of the layering.
    pub dependencies: BTreeSet<String>,
    /// The root source file of the library target, if the crate has one.
    pub library: Option<String>,
    /// The crate's `Cargo.toml`.
    pub manifest: String,
    /// The crate's description; a first-party plugin says its kind in its first words (`Jukelet output plugin:`).
    pub description: String,
    /// The outputs that a plugin of more than one kind names in its manifest (`[package.metadata.jukelet]`,
    /// `outputs = ["…"]`): the slugs a configuration calls them by.
    pub outputs: Vec<String>,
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
            let manifest = package["manifest_path"]
                .as_str()
                .ok_or_else(|| format!("cargo metadata: `{name}` has no manifest path"))?
                .to_owned();
            let description = package["description"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let outputs = (package["metadata"]["jukelet"]["outputs"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|output| output.as_str().map(str::to_owned))
                .collect();
            Ok(Package {
                name: name.to_owned(),
                dependencies,
                library,
                manifest,
                description,
                outputs,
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

/// The SDK's simulators: one crate with a simulated source, output and surface, which tests and demo mode use in
/// place of every plugin of a kind. The host and the programs may name them.
pub const SIMULATORS: &str = "jukelet-plugin-simulators";

/// The name of a first-party plugin, as a configuration writes it (`plugin: sonos`): its crate's name without
/// `jukelet-plugin-`. `None` for a crate that is no such plugin: the contract, a protocol part, the simulators and
/// any crate of the layers.
pub fn plugin_name(crate_name: &str) -> Option<&str> {
    let name = crate_name.strip_prefix("jukelet-plugin-")?;
    (name != "api" && crate_name != SIMULATORS && !protocol_part(crate_name)).then_some(name)
}

/// Whether a crate is core code, which must work the same with any output: every crate of the layers that is not a
/// first-party plugin, not a program that links the plugins (`Layer::links_plugins`) and not repository tooling.
/// The contract, the SDK and its simulators, the host, the command line and the firmware are core code.
pub fn core_code(crate_name: &str) -> bool {
    let plugin = crate_name.starts_with("jukelet-plugin-")
        && crate_name != "jukelet-plugin-api"
        && crate_name != SIMULATORS;
    layer(crate_name).is_some_and(|layer| !layer.links_plugins)
        && !plugin
        && !TOOLING.contains(&crate_name)
}

/// Whether a first-party plugin is an output alone, as the first words of its description say. The description is
/// the plugin's own statement of its kind, which a test double in its sources cannot change.
pub fn is_output(package: &Package) -> bool {
    plugin_name(&package.name).is_some()
        && package.description.starts_with("Jukelet output plugin:")
}

/// The names of the outputs a first-party plugin is, which core code may not say: the plugin's name for an output
/// alone; for a plugin of more than one kind, as a service's source and output, the outputs its manifest names,
/// since its own name is the service's, which the core says as the name of a service (the service `spotify` of a
/// playable form). None for a plugin that is no output.
pub fn output_names(package: &Package) -> Vec<String> {
    if is_output(package) {
        return plugin_name(&package.name)
            .map(str::to_owned)
            .into_iter()
            .collect();
    }
    match kinds(package).contains(&"output") {
        true => package.outputs.clone(),
        false => Vec::new(),
    }
}

/// The spellings of a plugin's name: as written, with underscores, with spaces, and joined, as in an identifier
/// (`local-output`, `local_output`, "local output", `LocalOutput`), all in lower case.
fn spellings(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let mut spellings = vec![
        name.clone(),
        name.replace('-', "_"),
        name.replace('-', " "),
        name.replace('-', ""),
    ];
    spellings.dedup();
    spellings
}

/// Whether `spelling` (in lower case) stands at `at` in `line` as a word of its own: the characters around it are
/// no letters or digits, or the case changes there, as between the words of `SonosSpeaker`. So `global_output`
/// does not name `local_output`.
fn stands_at(line: &[char], at: usize, spelling: &[char]) -> bool {
    let end = at + spelling.len();
    let fits = line.get(at..end).is_some_and(|part| {
        part.iter()
            .zip(spelling)
            .all(|(c, s)| c.to_ascii_lowercase() == *s)
    });
    if !fits {
        return false;
    }
    let left = at.checked_sub(1).map(|i| line[i]);
    let right = line.get(end).copied();
    let left_free =
        left.is_none_or(|l| !l.is_alphanumeric() || (!l.is_uppercase() && line[at].is_uppercase()));
    let right_free = right.is_none_or(|r| {
        !r.is_alphanumeric() || (r.is_uppercase() && !line[end - 1].is_uppercase())
    });
    left_free && right_free
}

/// The lines of a text that name one of `names`, as `(line number from 1, name)`, in any of their [`spellings`] and
/// whatever the case, as a word of its own ([`stands_at`]). Comments count: a comment that explains the core by one
/// output is what the check is for.
pub fn mentions<'a>(text: &str, names: &'a [String]) -> Vec<(usize, &'a str)> {
    let names: Vec<(Vec<Vec<char>>, &str)> = names
        .iter()
        .map(|name| {
            let spellings = spellings(name)
                .iter()
                .map(|s| s.chars().collect())
                .collect();
            (spellings, name.as_str())
        })
        .collect();
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line: Vec<char> = line.chars().collect();
        for (spellings, name) in &names {
            let named = (0..line.len()).any(|at| {
                spellings
                    .iter()
                    .any(|spelling| stands_at(&line, at, spelling))
            });
            if named {
                found.push((index + 1, *name));
            }
        }
    }
    found
}

/// Files that are not text and are known not to be: pictures, fonts, certificates and sound. Any other file that is
/// not UTF-8 is an error, so that no text escapes the check by its encoding.
const BINARY: &[&str] = &[
    "png", "jpg", "jpeg", "ttf", "otf", "der", "mp3", "ogg", "opus", "flac", "wav", "m4a", "aac",
];

/// Every text file under a crate's folder, with its contents, leaving out build output (`target`) and the
/// [`BINARY`] files. A link, or another file that is not UTF-8, is an error: the check would not see what it holds.
pub fn text_files(folder: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries =
            std::fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if kind.is_dir() {
                if entry.file_name() != "target" {
                    folders.push(path);
                }
            } else if kind.is_file() {
                let bytes =
                    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
                match String::from_utf8(bytes) {
                    Ok(text) => found.push((path, text)),
                    Err(_) if binary(&path) => {}
                    Err(_) => {
                        return Err(format!(
                            "{}: is neither UTF-8 nor a known binary file",
                            path.display()
                        ));
                    }
                }
            } else {
                return Err(format!(
                    "{}: is a link, which the check does not follow",
                    path.display()
                ));
            }
        }
    }
    found.sort();
    Ok(found)
}

fn binary(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| BINARY.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The kinds of plugin, each with its contract suite in the SDK (`jukelet_sdk::<kind>::check`).
pub const KINDS: &[&str] = &["source", "output", "surface", "integration"];

/// The plugins that implement no interface of their kind yet, and so cannot run its suite: the MQTT plugin, which so
/// far is its client of a broker and no integration (F-ACT-12). A plugin leaves this list when it implements its
/// kind's interface, and must then run the suite as every other does.
pub const NOT_IMPLEMENTED_YET: &[&str] = &["jukelet-plugin-mqtt"];

/// The kinds a first-party plugin says it is in the first words of its description (`Jukelet output plugin:`, or
/// for a plugin of two kinds `Jukelet source and output plugin:`); the simulators are one of each. Empty for a crate
/// that is no plugin, and for a plugin that names no kind, or a word that is no kind, which [`suites_run`] reports.
pub fn kinds(package: &Package) -> Vec<&'static str> {
    if package.name == SIMULATORS {
        return KINDS.to_vec();
    }
    if plugin_name(&package.name).is_none() {
        return Vec::new();
    }
    let Some(said) = (package.description.strip_prefix("Jukelet "))
        .and_then(|rest| rest.split_once(" plugin:"))
        .map(|(said, _)| said)
    else {
        return Vec::new();
    };
    let named: Vec<Option<&'static str>> = (said.split(" and "))
        .map(|word| KINDS.iter().copied().find(|kind| *kind == word))
        .collect();
    named
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Whether a test file runs the contract suite of a kind in a test that runs, and must pass, on every change: a call
/// `<kind>::check(` in code, not in a comment, inside a function marked `#[test]` and neither `#[ignore]` (also not
/// through `cfg_attr`) nor `#[should_panic]`, which passes only when the suite fails. A suite that runs only on a
/// real device, by hand, does not count.
pub fn runs_suite(source: &str, kind: &str) -> bool {
    let call = format!("{kind}::check(");
    let lines: Vec<&str> = source.lines().collect();
    lines.iter().enumerate().any(|(index, line)| {
        let code = line.split("//").next().unwrap_or_default().trim_start();
        if code.starts_with("/*") || code.starts_with('*') || !code.contains(&call) {
            return false;
        }
        // The function the call is in.
        let Some(start) = (0..index).rev().find(|&i| {
            let line = lines[i].trim_start();
            line.starts_with("fn ") || line.starts_with("pub fn ") || line.starts_with("async fn ")
        }) else {
            return false;
        };
        // What stands above it up to the item before: its attributes, also those written over several lines, and
        // its comments.
        let above: Vec<&str> = (0..start)
            .rev()
            .map(|i| lines[i].trim())
            .take_while(|line| !(line.is_empty() || line.ends_with('}') || line.ends_with(';')))
            .collect();
        let attributes: Vec<&str> = above
            .into_iter()
            .filter(|line| !line.starts_with("//"))
            .collect();
        let text = attributes.join(" ");
        attributes.contains(&"#[test]")
            && !text.contains("#[ignore")
            && !text.contains("#[should_panic")
            && !(text.contains("cfg_attr(") && text.contains("ignore"))
    })
}

/// One message for every plugin that names no kind, for a plugin of more than one kind that is an output and names
/// no output in its manifest, whose outputs core code could then name unseen, and for every kind of a plugin whose
/// suite none of the plugin's tests runs, unless the plugin is one of [`NOT_IMPLEMENTED_YET`]. `tests` gives the text
/// files of a crate's `tests` folder.
pub fn suites_run(packages: &[Package], tests: impl Fn(&Package) -> Vec<String>) -> Vec<String> {
    let mut found = Vec::new();
    for package in packages {
        let plugin = plugin_name(&package.name).is_some() || package.name == SIMULATORS;
        if !plugin {
            continue;
        }
        let kinds = kinds(package);
        if kinds.is_empty() {
            found.push(format!(
                "`{}` names no kind: its description must begin `Jukelet <source|output|surface|integration> plugin:`",
                package.name
            ));
            continue;
        }
        // The simulators are one of each kind for tests, and core code names none of them.
        let several = kinds.len() > 1 && package.name != SIMULATORS;
        if several && kinds.contains(&"output") && package.outputs.is_empty() {
            found.push(format!(
                "`{}` is an output among other kinds and names no output: its manifest must list them as \
                 `outputs = [\"…\"]` under `[package.metadata.jukelet]`",
                package.name
            ));
        }
        if NOT_IMPLEMENTED_YET.contains(&package.name.as_str()) {
            continue;
        }
        let files = tests(package);
        for kind in kinds {
            if !files.iter().any(|text| runs_suite(text, kind)) {
                found.push(format!(
                    "`{}` must run `{kind}::check` in a test that runs on every change, and none of its tests does",
                    package.name
                ));
            }
        }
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
            manifest: format!("/w/{name}/Cargo.toml"),
            description: String::new(),
            outputs: Vec::new(),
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
            "manifest_path": "/w/crates/jukelet-core/Cargo.toml",
            "description": "Jukelet application core",
        }]});
        let packages = packages(&metadata).unwrap();
        assert_eq!(
            packages,
            [Package {
                name: "jukelet-core".to_owned(),
                dependencies: ["cc", "jukelet-domain"].map(str::to_owned).into(),
                library: Some("/w/crates/jukelet-core/src/lib.rs".to_owned()),
                manifest: "/w/crates/jukelet-core/Cargo.toml".to_owned(),
                description: "Jukelet application core".to_owned(),
                outputs: Vec::new(),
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

    #[test]
    fn a_plugin_is_named_as_a_configuration_writes_it() {
        assert_eq!(plugin_name("jukelet-plugin-sonos"), Some("sonos"));
        assert_eq!(
            plugin_name("jukelet-plugin-local-output"),
            Some("local-output")
        );
        assert_eq!(plugin_name("jukelet-plugin-api"), None);
        assert_eq!(plugin_name("jukelet-plugin-streamdeck-protocol"), None);
        assert_eq!(plugin_name(SIMULATORS), None);
        assert_eq!(plugin_name("jukelet-host"), None);
    }

    #[test]
    fn core_code_is_every_crate_that_neither_is_nor_links_a_plugin() {
        for name in [
            "jukelet-domain",
            "jukelet-core",
            "jukelet-host",
            "jukelet-plugin-api",
            "jukelet-sdk",
            SIMULATORS,
            "jukelet",
            FIRMWARE,
        ] {
            assert!(core_code(name), "{name}");
        }
        for name in [
            "jukeletd",
            "jukelet-plugin-sonos",
            "jukelet-plugin-streamdeck-protocol",
            "jukelet-boundary-check",
            "jukelet-poc-migration",
            "jukelet-new",
        ] {
            assert!(!core_code(name), "{name}");
        }
    }

    #[test]
    fn an_output_is_known_by_its_description() {
        let described = |name: &str, description: &str| Package {
            description: description.to_owned(),
            ..package(name, &[])
        };
        let sonos = "Jukelet output plugin: Sonos speakers on the local network";
        assert!(is_output(&described("jukelet-plugin-sonos", sonos)));
        assert!(!is_output(&described(
            "jukelet-plugin-radio",
            "Jukelet source plugin: radio stations"
        )));
        assert!(!is_output(&described(
            SIMULATORS,
            "Jukelet output plugin: a simulated one"
        )));
        assert!(!is_output(&described("jukelet-host", sonos)));
    }

    #[test]
    fn a_name_is_found_in_every_spelling() {
        let names = ["sonos".to_owned(), "local-output".to_owned()];
        let text = "first line\n\
                    /// Sonos made a stream audible\n\
                    fn local_output() {}\n\
                    the node's local output\n\
                    use jukelet_plugin_local_output::LocalOutput;\n\
                    an output of the node, a vocal output, it is on OS X\n\
                    \"plugin: sonos\" for the local-output\n\
                    global_output, GlobalOutput, the global output, sonoset, personos\n\
                    SonosSpeaker, SONOS_HOSTS, a fooSonos, sonos2";
        assert_eq!(
            mentions(text, &names),
            [
                (2, "sonos"),
                (3, "local-output"),
                (4, "local-output"),
                (5, "local-output"),
                (7, "sonos"),
                (7, "local-output"),
                (9, "sonos"),
            ]
        );
    }

    #[test]
    fn text_files_leave_out_build_output_and_known_binaries() {
        let root = std::env::temp_dir().join(format!("boundary-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["src", "target/debug", ".cargo"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), "//! sonos\n").unwrap();
        std::fs::write(
            root.join("src/icon.png"),
            [0x89, b'P', b'N', b'G', 0xff, 0xfe],
        )
        .unwrap();
        std::fs::write(root.join("target/debug/out.rs"), "sonos").unwrap();
        std::fs::write(root.join(".cargo/config.toml"), "sonos").unwrap();
        let found: Vec<PathBuf> = text_files(&root)
            .unwrap()
            .into_iter()
            .map(|(path, _)| path.strip_prefix(&root).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            found,
            [
                PathBuf::from(".cargo/config.toml"),
                PathBuf::from("Cargo.toml"),
                PathBuf::from("src/lib.rs")
            ]
        );

        // Text in another encoding is not passed over.
        std::fs::write(root.join("src/fixture.yaml"), b"plugin: \xff sonos").unwrap();
        let error = text_files(&root).unwrap_err();
        assert!(
            error.ends_with("fixture.yaml: is neither UTF-8 nor a known binary file"),
            "{error}"
        );
        std::fs::remove_file(root.join("src/fixture.yaml")).unwrap();

        // Nor is a link.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("Cargo.toml"), root.join("src/linked.toml"))
                .unwrap();
            let error = text_files(&root).unwrap_err();
            assert!(
                error.ends_with("linked.toml: is a link, which the check does not follow"),
                "{error}"
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_plugin_has_the_kinds_its_description_names() {
        let described = |name: &str, description: &str| Package {
            description: description.to_owned(),
            ..package(name, &[])
        };
        let radio = described(
            "jukelet-plugin-radio",
            "Jukelet source plugin: radio stations",
        );
        assert_eq!(kinds(&radio), ["source"]);
        assert_eq!(kinds(&described(SIMULATORS, "Jukelet simulators")), KINDS);
        assert_eq!(
            kinds(&described("jukelet-plugin-new", "A plugin")),
            Vec::<&str>::new()
        );
        assert_eq!(
            kinds(&described("jukelet-host", "Jukelet output plugin: no")),
            Vec::<&str>::new()
        );
        let both = described(
            "jukelet-plugin-service",
            "Jukelet source and output plugin: a service",
        );
        assert_eq!(kinds(&both), ["source", "output"]);
        let broker = described(
            "jukelet-plugin-broker",
            "Jukelet integration plugin: a broker",
        );
        assert_eq!(kinds(&broker), ["integration"]);
        assert!(!is_output(&both));
        assert_eq!(output_names(&both), Vec::<String>::new());
        let named = Package {
            outputs: vec!["service-connect".into()],
            ..both.clone()
        };
        assert_eq!(output_names(&named), ["service-connect"]);
        let source = Package {
            outputs: vec!["service-connect".into()],
            ..described("jukelet-plugin-radio", "Jukelet source plugin: radio")
        };
        assert_eq!(output_names(&source), Vec::<String>::new());
        assert_eq!(
            output_names(&described(
                "jukelet-plugin-sonos",
                "Jukelet output plugin: Sonos"
            )),
            ["sonos"]
        );
        for unknown in [
            "Jukelet source and speaker plugin: no",
            "Jukelet source and plugin: no",
            "Jukelet sources plugin: no",
        ] {
            assert_eq!(
                kinds(&described("jukelet-plugin-new", unknown)),
                Vec::<&str>::new(),
                "{unknown}"
            );
        }
    }

    #[test]
    fn a_suite_counts_in_a_test_that_runs_on_every_change() {
        let direct = "#[test]\nfn it_passes() {\n    output::check(&mut room());\n}\n";
        assert!(runs_suite(direct, "output"));
        assert!(!runs_suite(direct, "source"));
        let full_path = "#[test]\n// The suite.\nfn it_passes() {\n    jukelet_sdk::source::check(&mut s, \"x\");\n}\n";
        assert!(runs_suite(full_path, "source"));
        let ignored = "#[test]\n#[ignore = \"needs a speaker\"]\nfn on_a_speaker() {\n    output::check(&mut s);\n}\n";
        assert!(!runs_suite(ignored, "output"));
        let helper = "fn helper() {\n    output::check(&mut s);\n}\n";
        assert!(!runs_suite(helper, "output"));
        let commented = "#[test]\nfn it_passes() {\n    // output::check(&mut room());\n}\n";
        assert!(!runs_suite(commented, "output"));
        let trailing = "#[test]\nfn it_passes() {\n    room(); // output::check(&mut room());\n}\n";
        assert!(!runs_suite(trailing, "output"));
        let block =
            "#[test]\nfn it_passes() {\n    /*\n     * output::check(&mut room());\n     */\n}\n";
        assert!(!runs_suite(block, "output"));
        let failing = "#[test]\n#[should_panic(expected = \"x\")]\nfn fails() {\n    output::check(&mut s);\n}\n";
        assert!(!runs_suite(failing, "output"));
        let failing_long = "#[test]\n#[should_panic(\n    expected = \"x\"\n)]\nfn fails() {\n    output::check(&mut s);\n}\n";
        assert!(!runs_suite(failing_long, "output"));
        let conditional = "#[test]\n#[cfg_attr(not(feature = \"speaker\"), ignore)]\nfn on() {\n    output::check(&mut s);\n}\n";
        assert!(!runs_suite(conditional, "output"));
        let after_another = "#[test]\n#[ignore]\nfn other() {}\n#[test]\nfn it_passes() {\n    output::check(&mut s);\n}\n";
        assert!(runs_suite(after_another, "output"));
        let named_only = "#[test]\nfn it_passes() {\n    // output::check is run elsewhere\n}\n";
        assert!(!runs_suite(named_only, "output"));
    }

    #[test]
    fn a_plugin_without_its_suite_is_reported() {
        let described = |name: &str, description: &str| Package {
            description: description.to_owned(),
            ..package(name, &[])
        };
        let packages = [
            described("jukelet-plugin-radio", "Jukelet source plugin: radio"),
            described("jukelet-plugin-sonos", "Jukelet output plugin: Sonos"),
            described("jukelet-plugin-new", "Something"),
            described(
                "jukelet-plugin-streamdeck-protocol",
                "Jukelet Stream Deck plugin, portable part",
            ),
            described("jukelet-host", "Jukelet host"),
            described(
                "jukelet-plugin-service",
                "Jukelet source and output plugin: a service",
            ),
            // An integration whose tests run no suite.
            described(
                "jukelet-plugin-broker",
                "Jukelet integration plugin: a broker",
            ),
            // One that implements no interface of its kind yet.
            described(
                "jukelet-plugin-mqtt",
                "Jukelet integration plugin: a client of a broker",
            ),
        ];
        let tests = |package: &Package| {
            match package.name.as_str() {
            "jukelet-plugin-radio" => {
                vec!["#[test]\nfn s() {\n    source::check(&mut r, \"x\");\n}\n".to_owned()]
            }
            "jukelet-plugin-service" => vec![
                "#[test]\nfn s() {\n    source::check(&mut r, \"x\");\n    output::check(&mut r);\n}\n"
                    .to_owned(),
            ],
            _ => vec!["#[test]\n#[ignore]\nfn s() {\n    output::check(&mut r);\n}\n".to_owned()],
        }
        };
        assert_eq!(
            suites_run(&packages, tests),
            [
                "`jukelet-plugin-sonos` must run `output::check` in a test that runs on every change, and none \
                 of its tests does",
                "`jukelet-plugin-new` names no kind: its description must begin `Jukelet \
                 <source|output|surface|integration> plugin:`",
                "`jukelet-plugin-service` is an output among other kinds and names no output: its manifest must \
                 list them as `outputs = [\"…\"]` under `[package.metadata.jukelet]`",
                "`jukelet-plugin-broker` must run `integration::check` in a test that runs on every change, and \
                 none of its tests does",
            ]
        );
    }
}
