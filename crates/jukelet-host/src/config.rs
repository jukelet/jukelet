//! Reading configuration documents from YAML files (ADR 0005).
//!
//! The model and its validation are the core's ([`jukelet_core::config`]); this module is the YAML in front of
//! them. A document that cannot be read or does not validate is reported with the file, the place and the
//! reason (S-25), and nothing of it is applied.

use jukelet_core::config::{Config, Document, validate};
use std::fmt;
use std::path::Path;

/// One thing wrong with a configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    /// The line and column, counted from 1, where the reader knows them.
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
        problems
            .into_iter()
            .map(|problem| Diagnostic {
                file: file.into(),
                position: None,
                path: Some(problem.path),
                message: problem.message,
            })
            .collect()
    })
}
