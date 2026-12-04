//! What a migration says of itself: what was carried over, and each element that was not, with the reason.

use crate::migrate::{Migration, PENDING};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The report as text. Its first two parts are counts only; the third names each pending element.
pub fn text(migration: &Migration) -> String {
    let mut text = String::from("Carried over into the documents:\n");
    for (what, count) in &migration.carried {
        let _ = writeln!(text, "  {count:>4}  {what}");
    }
    let mut kinds: BTreeMap<&str, (usize, &str)> = BTreeMap::new();
    for element in &migration.pending {
        kinds
            .entry(element.kind)
            .or_insert((0, element.waits_for))
            .0 += 1;
    }
    let _ = writeln!(
        text,
        "\nNot carried over yet, {} in all, kept in {PENDING}:",
        migration.pending.len()
    );
    for (kind, (count, waits_for)) in &kinds {
        let _ = writeln!(text, "  {count:>4}  {kind}: waits for {waits_for}");
    }
    if !migration.pending.is_empty() {
        text.push_str("\nEach element that was not carried over:\n");
    }
    for element in &migration.pending {
        let _ = writeln!(
            text,
            "  [{}] {} -> {}\n      {}\n      Waits for {}.",
            element.kind, element.from, element.at, element.reason, element.waits_for
        );
    }
    text.push_str("\nNotes:\n");
    for note in &migration.notes {
        let _ = writeln!(text, "  - {note}");
    }
    text
}
