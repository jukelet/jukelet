//! `jukelet matrix`: which of the items a running node knows of its sources each of its outputs plays (F-OUT-5),
//! from the query `node.compatibility`. The node makes the answer from what its outputs declare and from the forms of
//! the items it knows (ADR 0015); this prints it.

use crate::Said;
use crate::status::read;
use jukelet_api::node::{Cell, Compatible, OutputAccepts, Plays, SourceOffers};
use std::fmt::Write as _;

pub fn matrix(node: &str) -> Said {
    match read::<Compatible>(node, "node.compatibility", "") {
        Ok(matrix) => Said {
            out: written(node, &matrix),
            ..Said::default()
        },
        Err(problem) => Said {
            problems: format!("jukelet: {problem}\n"),
            ..Said::default()
        },
    }
}

/// "1 item", "3 items".
fn items(count: u32) -> String {
    match count {
        1 => "1 item".to_owned(),
        count => format!("{count} items"),
    }
}

/// A list in words, or `nothing` in its place.
fn listed(words: &[String], nothing: &str) -> String {
    match words {
        [] => nothing.to_owned(),
        words => words.join(", "),
    }
}

/// A cell of the grid: how much of the source the output plays.
fn cell(cell: &Cell) -> String {
    let all: u32 = cell.playable + cell.unplayable.iter().map(|not| not.items).sum::<u32>();
    match cell.plays {
        Plays::All => format!("all {all}"),
        Plays::Some => format!("{} of {all}", cell.playable),
        Plays::None => format!("none of {all}"),
        Plays::Unknown => "?".to_owned(),
    }
}

fn written(node: &str, matrix: &Compatible) -> String {
    let mut out = format!(
        "What the outputs of the node at {node} play of the items it knows of its sources.\n\
         An output's line is what its plugin declares. A source's line is what the node knows of it now:\n\
         the items its screens name and those listed lately, not all the source has.\n\nSources:\n"
    );
    if matrix.sources.is_empty() {
        out.push_str("  the configuration has none\n");
    }
    for source in &matrix.sources {
        let _ = match (source.items, source.undescribed) {
            (0, 0) => writeln!(
                out,
                "  {}: nothing of it is placed or listed",
                source.source
            ),
            (0, placed) => writeln!(
                out,
                "  {}: {} placed, which the source has not described",
                source.source,
                items(placed)
            ),
            (count, 0) => writeln!(
                out,
                "  {}: {} known, as {}",
                source.source,
                items(count),
                source.forms.join(", ")
            ),
            (count, placed) => writeln!(
                out,
                "  {}: {} known, as {}; {placed} more placed, which the source has not described",
                source.source,
                items(count),
                source.forms.join(", ")
            ),
        };
    }
    out.push_str("\nOutputs:\n");
    if matrix.outputs.is_empty() {
        out.push_str("  none is attached\n");
    }
    for output in &matrix.outputs {
        let _ = writeln!(
            out,
            "  {}: fetches {}; services: {}; {}; containers: {}; codecs: {}",
            output.output,
            listed(&output.schemes, "nothing"),
            listed(&output.services, "none"),
            match output.local_files {
                true => "reads files of the node",
                false => "reads no files of the node",
            },
            listed(&output.containers, "none named"),
            listed(&output.codecs, "none named"),
        );
    }
    let _ = writeln!(
        out,
        "\nTransformers: {}",
        listed(&matrix.transformers, "none")
    );
    if matrix.sources.is_empty() || matrix.outputs.is_empty() {
        return out;
    }

    // The grid: a row for each source, a column for each output.
    let found = |source: &SourceOffers, output: &OutputAccepts| {
        (matrix.cells.iter())
            .find(|cell| cell.source == source.source && cell.output == output.output)
    };
    let names = (matrix.sources.iter()).map(|source| source.source.to_string().chars().count());
    let first = names.max().unwrap_or(0);
    let columns: Vec<(String, usize)> = (matrix.outputs.iter())
        .map(|output| {
            let name = output.output.to_string();
            let cells = (matrix.sources.iter())
                .filter_map(|source| found(source, output))
                .map(|found| cell(found).chars().count());
            let width = cells.max().unwrap_or(0).max(name.chars().count());
            (name, width)
        })
        .collect();
    let row = |out: &mut String, name: &str, cells: Vec<String>| {
        let mut line = format!("  {name:first$}");
        for (cell, (_, width)) in cells.iter().zip(&columns) {
            let _ = write!(line, "  {cell:width$}");
        }
        let _ = writeln!(out, "{}", line.trim_end());
    };
    out.push('\n');
    row(
        &mut out,
        "",
        columns.iter().map(|(name, _)| name.clone()).collect(),
    );
    for source in &matrix.sources {
        let cells = (matrix.outputs.iter())
            .map(|output| found(source, output).map_or("?".to_owned(), cell))
            .collect();
        row(&mut out, &source.source.to_string(), cells);
    }

    // What stands behind the cells: the transformers used, and why what is not played is not.
    let mut notes = String::new();
    for cell in &matrix.cells {
        if !cell.through.is_empty() {
            let _ = writeln!(
                notes,
                "  {} on {}: through {}",
                cell.source,
                cell.output,
                cell.through.join(", ")
            );
        }
        if cell.opened > 0 {
            let _ = writeln!(
                notes,
                "  {} on {}: {} opened and not played whole: a press plays or lists what is in it",
                cell.source,
                cell.output,
                items(cell.opened)
            );
        }
        for not in &cell.unplayable {
            let _ = writeln!(
                notes,
                "  {} on {}: {} not played: {}",
                cell.source,
                cell.output,
                items(not.items),
                not.reason
            );
        }
    }
    if !notes.is_empty() {
        let _ = write!(out, "\n{notes}");
    }
    if matrix.cells.iter().any(|cell| cell.plays == Plays::Unknown) {
        out.push_str(
            "\n?: the node knows no item of the source that a press plays or refuses, so nothing can be said.\n",
        );
    }
    out
}
