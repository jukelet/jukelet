//! `jukelet pack`: a content pack in a folder, read as a node reads one before it imports it (F-COL-2).

use crate::Said;
use crate::config::problems;
use jukelet_host::config::pack::{self, Checked, PERMITTED};
use serde_json::Value;
use std::path::Path;

/// What a pack brings, in words: how many entities of each section, in the order of the sections.
fn brings(checked: &Checked) -> String {
    let mut said = Vec::new();
    for (section, one) in PERMITTED {
        let count = match checked.document.get(section) {
            Some(Value::Object(entities)) => entities.len(),
            _ => 0,
        };
        // Of the words for one, only "series" is its own plural.
        let many = match one {
            "series" => "series".to_string(),
            one => format!("{one}s"),
        };
        match count {
            0 => {}
            1 => said.push(format!("1 {one}")),
            count => said.push(format!("{count} {many}")),
        }
    }
    if said.is_empty() {
        "it brings nothing".into()
    } else {
        said.join(", ")
    }
}

/// What a pack plays from the household's sources, a line for each plugin: what it names there, folders among them,
/// which a node plays from the household's source of the plugin.
fn plays(checked: &Checked) -> String {
    let mut said = String::new();
    for (plugin, names) in &checked.sources {
        let names: Vec<String> = names.iter().map(|name| format!("'{name}'")).collect();
        let names = match names.split_last() {
            None => continue,
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        };
        said.push_str(&format!(
            "It plays from the household's source of the plugin '{plugin}' what it names there: {names}.\n"
        ));
    }
    said
}

/// `pack check`: whether the pack in a folder may be imported, or everything that is wrong with it.
pub fn check(folder: &Path) -> Said {
    match pack::check(folder) {
        Ok(checked) => Said {
            out: format!(
                "The pack {} {} is valid: {}.\n{}",
                checked.manifest.namespace,
                checked.manifest.version,
                brings(&checked),
                plays(&checked)
            ),
            ..Said::default()
        },
        Err(diagnostics) => Said {
            problems: problems(&diagnostics, "the pack cannot be imported"),
            ..Said::default()
        },
    }
}
