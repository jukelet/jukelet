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
        let count = match (checked.document.get(section), section) {
            (Some(Value::Object(speech)), "speech") => {
                (speech.get("recorded").and_then(Value::as_array)).map_or(0, Vec::len)
            }
            (Some(Value::Object(entities)), _) => entities.len(),
            _ => 0,
        };
        let one = match section {
            "items" => "item with behaviour values",
            "speech" => "recording",
            _ => one,
        };
        // Of the words for one, only "series" is its own plural.
        let many = match one {
            "series" => "series".to_string(),
            "item with behaviour values" => "items with behaviour values".to_string(),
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

/// `pack check`: whether the pack in a folder may be imported, or everything that is wrong with it.
pub fn check(folder: &Path) -> Said {
    match pack::check(folder) {
        Ok(checked) => Said {
            out: format!(
                "The pack {} {} is valid: {}.\n",
                checked.manifest.namespace,
                checked.manifest.version,
                brings(&checked)
            ),
            ..Said::default()
        },
        Err(diagnostics) => Said {
            problems: problems(&diagnostics, "the pack cannot be imported"),
            ..Said::default()
        },
    }
}
