//! `jukelet config`: a configuration on disk, read as a node reads it (ADR 0005), and the schema it is written to.

use crate::Said;
use jukelet_host::config::{
    Diagnostic, Effect, Layers, LeftOut, Overridden, folder_of, schema, visible,
};
use jukelet_host::pictures;
use serde_json::Value;
use std::fmt::Write as _;
use std::path::Path;

/// The diagnostics as lines, and how many there are, in words.
pub(crate) fn problems(diagnostics: &[Diagnostic], what: &str) -> String {
    let mut text = String::new();
    // A diagnostic may quote what someone else wrote, as a pack's names and the names of its files.
    for diagnostic in diagnostics {
        let _ = writeln!(text, "{}", visible(&diagnostic.to_string()));
    }
    let count = match diagnostics.len() {
        1 => "1 problem".to_string(),
        count => format!("{count} problems"),
    };
    let _ = writeln!(text, "{count}; {what}");
    text
}

/// What a person should know about how the configuration was read, with nothing being wrong: the folders
/// that were passed over, and a managed file that was named and is not there.
fn notes(layers: Option<&Layers>, managed: Option<&Path>) -> String {
    let passed: String = (layers.map(Layers::passed_over).unwrap_or_default().iter())
        .map(|line| format!("jukelet: {line}\n"))
        .collect();
    passed + &absent(managed)
}

/// Lines as the program says them.
fn said(lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| format!("jukelet: {line}\n"))
        .collect()
}

/// A word about a managed file that was named and is not there. It is no problem, since nothing may have been
/// changed through the program yet; but a mistyped path must not pass for that.
fn absent(managed: Option<&Path>) -> String {
    match managed {
        Some(path) if !path.exists() => format!(
            "jukelet: {} is not there; the configuration is read without a managed layer\n",
            path.display()
        ),
        _ => String::new(),
    }
}

/// What a node would do with a configuration whose only problems are packs that fail their checks, and what is no pack
/// in their folder.
fn leaves_out(left_out: &[LeftOut]) -> (Vec<Diagnostic>, String) {
    let packs: Vec<String> = (left_out.iter())
        .filter_map(LeftOut::namespace)
        .map(|namespace| format!("'{namespace}'"))
        .collect();
    let others: Vec<String> = (left_out.iter())
        .filter(|left_out| !left_out.pack)
        .map(|left_out| format!("'{}'", left_out.path.display()))
        .collect();
    let mut what = Vec::new();
    match packs.len() {
        0 => {}
        1 => what.push(format!("leave out the pack {}", packs[0])),
        _ => what.push(format!("leave out the packs {}", packs.join(", "))),
    }
    if !others.is_empty() {
        what.push(format!("read no pack from {}", others.join(", ")));
    }
    let problems = left_out.iter().flat_map(LeftOut::said).collect();
    (
        problems,
        format!("a node would {} and run the rest", what.join(", ")),
    )
}

/// What is wrong with the configuration, and what a node would do with it; nothing when it is valid.
fn verdict(layers: &Layers) -> String {
    match layers.running() {
        Ok(running) if running.left_out.is_empty() => String::new(),
        Ok(running) => {
            let (diagnostics, what) = leaves_out(&running.left_out);
            problems(&diagnostics, &what)
        }
        Err(diagnostics) => problems(&diagnostics, "a node would not apply this configuration"),
    }
}

/// `config check`: whether a node would apply the configuration. A pack that fails its checks is a problem, which a
/// node would leave out.
pub fn check(files: &Path, managed: Option<&Path>, packs: Option<&Path>) -> Said {
    let layers = match Layers::read_with_packs(files, managed, packs) {
        Ok(layers) => layers,
        Err(diagnostics) => {
            return Said {
                problems: problems(&diagnostics, "a node would not apply this configuration"),
                notes: notes(None, managed),
                ..Said::default()
            };
        }
    };
    match layers.running() {
        Ok(running) if !running.left_out.is_empty() => {
            let (diagnostics, what) = leaves_out(&running.left_out);
            Said {
                problems: problems(&diagnostics, &what),
                notes: notes(Some(&layers), managed) + &said(&running.notes),
                ..Said::default()
            }
        }
        Ok(running) => {
            let config = running.config;
            let count = |count: usize, one: &str| match count {
                1 => format!("1 {one}"),
                count => format!("{count} {one}s"),
            };
            // A picture that cannot be shown does not keep a node from applying the configuration: its tiles show
            // what stands in for it. It is said here, as the node would say it, so that it is found before.
            let folder = folder_of(files);
            let unshown: String = (pictures::in_config(&config).iter())
                .filter_map(|image| {
                    let reason = pictures::read(&folder, image).err()?;
                    let name = pictures::name(image);
                    Some(format!(
                        "jukelet: {name}: the picture cannot be shown, and its tiles show what stands in for it: \
                         {reason}\n"
                    ))
                })
                .collect();
            // So is a recording that cannot be played: a profile's voice says its text instead (F-ACT-11).
            let unplayed: String = (config.recordings.iter())
                .filter_map(|((language, text), recording)| {
                    let reason = jukelet_host::speech::recording(&folder, &recording.file).err()?;
                    Some(format!(
                        "jukelet: the recording of '{text}' in '{language}', '{}', cannot be played, and its text \
                         is said in the profile's voice instead, if it has one: {reason}\n",
                        recording.file
                    ))
                })
                .collect();
            Said {
                out: format!(
                    "The configuration is valid: {}, {}, {} with {}.\n",
                    count(config.sources.len(), "source"),
                    count(config.outputs.len(), "output"),
                    count(config.screens.len(), "screen"),
                    count(config.items.len(), "item"),
                ),
                notes: notes(Some(&layers), managed) + &said(&running.notes) + &unshown + &unplayed,
                ..Said::default()
            }
        }
        Err(diagnostics) => Said {
            problems: problems(&diagnostics, "a node would not apply this configuration"),
            notes: notes(Some(&layers), managed),
            ..Said::default()
        },
    }
}

/// A value on one line, shortened if it is long.
fn brief(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 60 {
        let start: String = text.chars().take(57).collect();
        format!("{start}...")
    } else {
        text
    }
}

/// The values of a document that are not maps, and the maps that are empty, by the keys that lead to them.
fn leaves<'a>(value: &'a Value, path: String, found: &mut Vec<(String, &'a Value)>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                let below = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                leaves(value, below, found);
            }
        }
        _ => found.push((path, value)),
    }
}

/// `config show`: the effective configuration, as JSON or as one line per value with where it is written.
/// The merge is printed also when it is not valid, and then what is wrong with it is said as well.
pub fn show(files: &Path, managed: Option<&Path>, packs: Option<&Path>, origins: bool) -> Said {
    let layers = match Layers::read_with_packs(files, managed, packs) {
        Ok(layers) => layers,
        Err(diagnostics) => {
            return Said {
                problems: problems(&diagnostics, "there is no configuration to show"),
                notes: notes(None, managed),
                ..Said::default()
            };
        }
    };
    let effective = match layers.effective() {
        Ok(effective) => effective,
        Err(diagnostics) => {
            return Said {
                problems: problems(&diagnostics, "there is no configuration to show"),
                notes: notes(Some(&layers), managed),
                ..Said::default()
            };
        }
    };
    let document = Value::Object(effective.document().clone());
    let mut out = String::new();
    if origins {
        let mut found = Vec::new();
        leaves(&document, String::new(), &mut found);
        for (path, value) in found {
            let _ = write!(out, "{path}: {}", brief(value));
            match effective.origin(&path) {
                // The schema of the merge is the program's, whatever a document says.
                Some(origin) if path != "schema" => {
                    let _ = writeln!(out, "  # {}: {origin}", origin.layer.name());
                }
                _ => out.push('\n'),
            }
        }
    } else {
        let text = serde_json::to_string_pretty(&document).expect("a document is plain data");
        out = format!("{text}\n");
    }
    let problems = verdict(&layers);
    Said {
        out,
        problems,
        notes: notes(Some(&layers), managed),
    }
}

/// One override, as a line.
fn line(found: &Overridden) -> String {
    let (path, at) = (&found.change.path, &found.at);
    let before = found.change.before.as_ref().map(brief).unwrap_or_default();
    let after = found.change.after.as_ref().map(brief).unwrap_or_default();
    let below = match &found.below {
        Some(below) => format!(" ({below})"),
        None => String::new(),
    };
    match found.change.effect() {
        Effect::Adds => format!("{at}: {path}: adds {after}"),
        Effect::Changes => format!("{at}: {path}: {before}{below} -> {after}"),
        Effect::Removes => format!("{at}: {path}: removes {before}{below}"),
        Effect::ChangesNothing => {
            format!("{at}: {path}: {after} is what the configuration says already{below}")
        }
        Effect::RemovesNothing => format!("{at}: {path}: removes nothing; there is no such value"),
    }
}

/// `config diff`: what the managed layer overrides, value by value. The overrides are listed also when the
/// configuration is not valid, and then what is wrong with it is said as well: a marker that is written wrongly
/// is no override, and an override may be the reason that a node refuses the configuration.
pub fn diff(files: &Path, managed: &Path, packs: Option<&Path>) -> Said {
    let unlisted = |diagnostics: Vec<Diagnostic>| Said {
        problems: problems(&diagnostics, "the overrides cannot be listed"),
        ..Said::default()
    };
    let layers = match Layers::read_with_packs(files, Some(managed), packs) {
        Ok(layers) => layers,
        Err(diagnostics) => return unlisted(diagnostics),
    };
    // A document in a folder that was passed over is not below the overrides that are listed.
    let notes = notes(Some(&layers), None);
    let overrides = match layers.overrides() {
        Ok(overrides) => overrides,
        Err(diagnostics) => {
            return Said {
                notes,
                ..unlisted(diagnostics)
            };
        }
    };
    let mut out = String::new();
    for found in &overrides {
        let _ = writeln!(out, "{}", line(found));
    }
    let idle = (overrides.iter())
        .filter(|found| {
            matches!(
                found.change.effect(),
                Effect::ChangesNothing | Effect::RemovesNothing
            )
        })
        .count();
    let name = managed.display();
    let count = match overrides.len() {
        1 => "1 override".to_string(),
        count => format!("{count} overrides"),
    };
    let _ = match (overrides.len(), idle) {
        (0, _) if !managed.exists() => writeln!(out, "No overrides: {name} is not there."),
        (0, _) => writeln!(out, "No overrides in {name}."),
        (_, 0) => writeln!(out, "{count} in {name}."),
        (1, _) => writeln!(out, "{count} in {name}; it changes nothing."),
        (_, 1) => writeln!(out, "{count} in {name}; 1 of them changes nothing."),
        (_, idle) => writeln!(out, "{count} in {name}; {idle} of them change nothing."),
    };
    let problems = verdict(&layers);
    Said {
        out,
        problems,
        notes,
    }
}

/// `config schema`: the JSON Schema of the configuration, whole or one section. Without `node` it is this program's,
/// from its own build; with `node` it is what that node answers to `config.schema`, the schema of the program that
/// reads the household's configuration, where the two are of different builds. A node of another version than this
/// program is named in a note, so that the schema on standard output stays what the node answered.
pub fn schema(section: Option<&str>, node: Option<&str>) -> Said {
    let mut notes = String::new();
    let printed = match (node, section) {
        // The generated file, as it is written.
        (None, None) => Ok(schema::TEXT.to_owned()),
        (None, Some(section)) => (schema::section(section))
            .map(|schema| pretty(&schema))
            .map_err(|refused| refused.to_string()),
        (Some(node), section) => {
            let argument = match section {
                None => Ok(String::new()),
                Some(section) => serde_urlencoded::to_string([("section", section)])
                    .map(|encoded| format!("?{encoded}"))
                    .map_err(|error| error.to_string()),
            };
            argument.and_then(|argument| {
                crate::status::query_or_reason(node, "config.schema", &argument)
                    .map(|schema| {
                        notes = other_version(&schema);
                        pretty(&schema)
                    })
                    .map_err(|problem| problem.said)
            })
        }
    };
    match printed {
        Ok(out) => Said {
            out,
            notes,
            ..Said::default()
        },
        Err(problem) => Said {
            problems: format!("jukelet: {problem}\n"),
            ..Said::default()
        },
    }
}

/// A word about a node's schema of another version than this program's: the node's is the one that counts for the
/// household's configuration, and this program's own may differ from it.
fn other_version(schema: &Value) -> String {
    let ours = env!("CARGO_PKG_VERSION");
    match schema.get(schema::VERSION).and_then(Value::as_str) {
        Some(theirs) if theirs != ours => format!(
            "jukelet: the node runs Jukelet {theirs} and this program is of {ours}; the schema is the node's\n"
        ),
        _ => String::new(),
    }
}

/// A schema as indented JSON, as the generated file writes it, with a line's end after it.
fn pretty(schema: &Value) -> String {
    let text = serde_json::to_string_pretty(schema).expect("a schema is plain data");
    format!("{text}\n")
}
