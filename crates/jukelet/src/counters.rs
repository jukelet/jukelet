//! `jukelet counters reset`: sets a profile's count of a counter to 0 for today, as a parent who gives one more does
//! (F-RULE-1, D108), through the command `counters.reset` of a running node.

use crate::Said;
use crate::status::command;
use serde_json::json;

pub fn reset(node: &str, counter: &str, profile: &str) -> Said {
    let body = json!({ "counter": counter, "profile": profile });
    match command(node, "counters.reset", &body) {
        Ok(_) => Said {
            out: format!("The count of {counter} for {profile} is 0 for today.\n"),
            ..Said::default()
        },
        Err(problem) => Said {
            problems: format!("jukelet: {problem}\n"),
            ..Said::default()
        },
    }
}
