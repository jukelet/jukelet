//! Reading configuration documents from YAML files (ADR 0005).
//!
//! The model and its validation are the core's ([`jukelet_core::config`]); this module is the YAML in front of
//! them. A document that cannot be read or does not validate is reported with the file, the place and the
//! reason (S-25), and nothing of it is applied.

use jukelet_core::config::{Config, Document, validate};
use serde_saphyr::granit_parser::{Event, Marker, Parser};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

/// One thing wrong with a configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    /// The line and column, counted from 1, where the reader knows them. A column counts characters (Unicode
    /// scalar values), as the YAML reader does; an editor that counts otherwise shows another number after an
    /// emoji on the same line.
    pub position: Option<(u64, u64)>,
    /// The keys that lead to the value, where the problem is in what the document says and not in how it is
    /// written: `stations.demo.output`.
    pub path: Option<String>,
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some((line, column)) = self.position {
            write!(f, ":{line}:{column}")?;
        }
        if let Some(path) = &self.path {
            write!(f, ": {path}")?;
        }
        write!(f, ": {}", self.message)
    }
}

/// Reads and validates the configuration document in a file.
pub fn read(path: impl AsRef<Path>) -> Result<Config, Vec<Diagnostic>> {
    let path = path.as_ref();
    let file = path.display().to_string();
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, &file),
        Err(error) => Err(vec![Diagnostic {
            file,
            position: None,
            path: None,
            message: format!("the file cannot be read: {error}"),
        }]),
    }
}

/// Reads and validates a configuration document. `file` names it in diagnostics.
///
/// A document that is not valid YAML or does not have the shape of the schema gives one diagnostic, at the
/// first such place. A document that reads but contradicts itself gives one for every contradiction.
pub fn parse(text: &str, file: &str) -> Result<Config, Vec<Diagnostic>> {
    let document: Document = serde_saphyr::from_str(text).map_err(|error| {
        let position = error
            .location()
            .map(|location| (location.line(), location.column()));
        // The reader's own text ends with the position; the diagnostic carries it itself.
        let message = error.without_snippet().to_string();
        let message = match position {
            Some((line, column)) => message
                .strip_suffix(&format!(" at line {line}, column {column}"))
                .unwrap_or(&message),
            None => &message,
        };
        vec![Diagnostic {
            file: file.into(),
            position,
            path: None,
            message: message.trim().into(),
        }]
    })?;
    validate(&document).map_err(|problems| {
        let places = places(text);
        problems
            .into_iter()
            .map(|problem| Diagnostic {
                file: file.into(),
                position: place(&places, &problem.path),
                path: Some(problem.path),
                message: problem.message,
            })
            .collect()
    })
}

/// Where the value at a path is written, or the nearest value around it that is: a problem with something
/// that is missing is shown at what it is missing from. Nothing for a path that names nothing in the file.
fn place(places: &BTreeMap<String, (u64, u64)>, path: &str) -> Option<(u64, u64)> {
    let mut path = path;
    loop {
        if let Some(place) = places.get(path) {
            return Some(*place);
        }
        let (around, name) = path.rsplit_once('.')?;
        // A value that a map takes over from another one, written in place: `<<: { home: stories }`.
        if let Some(place) = places.get(&format!("{around}.<<.{name}")) {
            return Some(*place);
        }
        path = around;
    }
}

/// Where every value of a YAML document starts, by the keys that lead to it, as [`Problem::path`] writes
/// them: `screens.stories.placements.sam.item`. Elements of a list are counted from 0. Lines and columns
/// count from 1.
///
/// The reader that fills the model does not say where a value was, so the text is gone through once more for
/// that, and only when a document has problems. What this does not follow (a key that is not plain text, an
/// alias, also one that a map takes its entries from) is left out, and a problem there is shown at what is
/// around it.
///
/// [`Problem::path`]: jukelet_core::config::Problem::path
fn places(text: &str) -> BTreeMap<String, (u64, u64)> {
    /// What the walk is inside of.
    enum Inside {
        /// A map; `true` while its next node is a key.
        Map(bool),
        /// A list, with the number of its next element.
        List(usize),
        /// A key that is itself a map or a list: nothing in it has a path.
        Key,
    }
    let mut places = BTreeMap::new();
    let mut inside: Vec<Inside> = Vec::new();
    let mut path: Vec<String> = Vec::new();
    // Where the key of the value at hand is: a value that starts on a later line than its key (a map or a
    // list in block style, a text in block style) is shown at its key, and so is every map and list.
    let mut key_at = None;

    for parsed in Parser::new_from_str(text) {
        // The document was read once already; if this reader gives up, what it found so far still helps.
        let Ok((event, span)) = parsed else { break };
        let (opens, closes, name) = match &event {
            Event::MappingStart(..) => (Some(Inside::Map(true)), false, None),
            Event::SequenceStart(..) => (Some(Inside::List(0)), false, None),
            Event::MappingEnd | Event::SequenceEnd => (None, true, None),
            Event::Scalar(value, ..) => (None, false, Some(value.to_string())),
            Event::Alias(..) => (None, false, None),
            _ => continue,
        };

        if closes {
            let closed = inside.pop();
            if matches!(closed, Some(Inside::Key)) {
                // The end of a key that was a map or a list, or of something inside one.
                if !matches!(inside.last(), Some(Inside::Key)) {
                    path.push("?".into());
                }
                continue;
            }
        } else {
            match inside.last_mut() {
                Some(Inside::Key) => {
                    if opens.is_some() {
                        inside.push(Inside::Key);
                    }
                    continue;
                }
                Some(Inside::Map(key)) if *key => {
                    *key = false;
                    key_at = Some(span.start);
                    match (name, opens) {
                        (_, Some(_)) => inside.push(Inside::Key),
                        (name, None) => path.push(name.unwrap_or_else(|| "?".into())),
                    }
                    continue;
                }
                Some(Inside::List(next)) => {
                    path.push(next.to_string());
                    *next += 1;
                    key_at = None;
                }
                Some(Inside::Map(_)) | None => {}
            }
            if !path.is_empty() {
                let below = |key: &Marker| opens.is_some() || span.start.line() > key.line();
                let start = key_at.take().filter(below).unwrap_or(span.start);
                let place = (start.line() as u64, start.col() as u64 + 1);
                places.entry(path.join(".")).or_insert(place);
            }
            if let Some(opened) = opens {
                inside.push(opened);
                continue;
            }
        }
        // A value is complete: its key or its number is behind, and a map awaits its next key.
        path.pop();
        if let Some(Inside::Map(key)) = inside.last_mut() {
            *key = true;
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::{place, places};

    #[test]
    fn places_follow_lists_block_texts_and_merged_maps() {
        let text = "\
a:
  - one
  - { b: two }
  -
    - three
text: |
  first line
folded:
  >-
  words
base: &base { home: gone }
copy:
  <<: *base
  name: C
inline:
  <<: { home: gone }
? [odd, key]
: value
after: last
";
        let found = places(text);
        let at = |path: &str| found.get(path).copied();
        // Elements of a list are counted from 0.
        assert_eq!(at("a"), Some((1, 1)));
        assert_eq!(at("a.0"), Some((2, 5)));
        assert_eq!(at("a.1.b"), Some((3, 10)));
        assert_eq!(at("a.2.0"), Some((5, 7)));
        // A text in block style is shown at its key, as a map is.
        assert_eq!(at("text"), Some((6, 1)));
        assert_eq!(at("folded"), Some((8, 1)));
        // What a map takes over in place is found; what it takes over through an alias is not, and the
        // problem is shown at the map.
        assert_eq!(place(&found, "inline.home"), Some((16, 15)));
        assert_eq!(place(&found, "copy.home"), Some((12, 1)));
        assert_eq!(place(&found, "copy.name"), Some((14, 9)));
        // A key that is not plain text does not stop the walk.
        assert_eq!(at("after"), Some((19, 8)));
        assert_eq!(place(&found, "nothing.like.it"), None);
    }
}
