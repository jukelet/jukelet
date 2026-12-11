//! The portable export of the state (F-CFG-7, ADR 0006): every record of every collection and every entry of every
//! journal of a state database read at one moment ([`Snapshot`]), as JSON, with the version of the database's schema
//! and of the export's format. An import into another implementation of the storage port reads it back.
//!
//! It is written one record and one entry at a time as SQLite reads them, so a journal of any length is exported in
//! little memory. It holds no identity data: the state database never holds them (F-CFG-6). The reason an HTTP request
//! of a rule failed is kept in the rule log without the secrets the request named; the export also shows every address
//! in it as the log does, without what grants access to it (NF-OBS-2).
//!
//! The format, version [`VERSION`]:
//!
//! ```text
//! {
//!   "format": "jukelet-state",
//!   "version": 1,
//!   "schema": 1,
//!   "collections": {
//!     "<collection>": [
//!       {"key": "<key>", "json": <the value>},
//!       ...
//!     ],
//!     ...
//!   },
//!   "journals": {
//!     "<journal>": {"last": <position>, "entries": [
//!       {"position": <position>, "json": <the entry>},
//!       ...
//!     ]},
//!     ...
//!   }
//! }
//! ```
//!
//! `schema` is the version of the database's tables. Collections and journals are in the order of their names, records
//! in the order of their keys and entries in the order of their positions, names and keys ordered by their bytes.
//! `last` is the position of the last entry ever appended to the journal, also when it has been dropped since: the next
//! entry goes after it. A value or an entry is stored as bytes and given in one of three ways: `json`, the bytes, when
//! they are JSON text, as they are, character for character; `text`, a JSON string of them, when they are other UTF-8
//! text; `bytes`, them in hexadecimal, otherwise. So an import that takes the text of `json` as it stands gets the
//! bytes back exactly, except for a reason of the rule log in which an address was shown without what grants access to
//! it.

use crate::storage::Snapshot;
use jukelet_core::RequestOutcome;
use jukelet_core::rule_log;
use jukelet_core::storage::StoreError;
use std::borrow::Cow;
use std::io::Write;

/// What the export says it is.
const FORMAT: &str = "jukelet-state";

/// The version of the export's format, raised by a change that an import of this version would read wrongly.
pub const VERSION: u64 = 1;

/// How much an export holds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    pub collections: u64,
    pub records: u64,
    pub journals: u64,
    pub entries: u64,
}

/// Why an export stopped.
#[derive(Debug)]
pub enum Stopped {
    /// The database could not be read.
    Read(StoreError),
    /// What was read could not be written.
    Written(std::io::Error),
}

impl From<StoreError> for Stopped {
    fn from(error: StoreError) -> Self {
        Self::Read(error)
    }
}

impl From<std::io::Error> for Stopped {
    fn from(error: std::io::Error) -> Self {
        Self::Written(error)
    }
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(error) => write!(f, "the state database cannot be read: {error}"),
            Self::Written(error) => write!(f, "{error}"),
        }
    }
}

/// Writes the export of `snapshot` to `out`, in the format of this module, and says how much it holds.
pub fn written(snapshot: &Snapshot, out: &mut impl Write) -> Result<Counted, Stopped> {
    write!(
        out,
        "{{\n  \"format\": \"{FORMAT}\",\n  \"version\": {VERSION},\n  \"schema\": {},\n  \"collections\": {{",
        snapshot.schema()
    )?;
    let mut counted = Counted::default();
    // The collection whose records are being written.
    let mut open: Option<String> = None;
    snapshot.records(|collection, key, value| -> Result<(), Stopped> {
        if open.as_deref() == Some(collection) {
            out.write_all(b",")?;
        } else {
            match open {
                Some(_) => out.write_all(b"\n    ],\n    ")?,
                None => out.write_all(b"\n    ")?,
            }
            string(out, collection)?;
            out.write_all(b": [")?;
            open = Some(collection.to_owned());
            counted.collections += 1;
        }
        out.write_all(b"\n      {\"key\": ")?;
        string(out, key)?;
        stored(out, value)?;
        out.write_all(b"}")?;
        counted.records += 1;
        Ok(())
    })?;
    if open.is_some() {
        out.write_all(b"\n    ]\n  ")?;
    }
    out.write_all(b"},\n  \"journals\": {")?;
    let journals = snapshot.journals()?;
    for (journal, last) in &journals {
        if counted.journals > 0 {
            out.write_all(b",")?;
        }
        out.write_all(b"\n    ")?;
        string(out, journal)?;
        write!(out, ": {{\"last\": {last}, \"entries\": [")?;
        let mut any = false;
        snapshot.entries(journal, |position, entry| -> Result<(), Stopped> {
            if any {
                out.write_all(b",")?;
            }
            write!(out, "\n      {{\"position\": {position}")?;
            stored(out, &shown(journal, entry))?;
            out.write_all(b"}")?;
            any = true;
            counted.entries += 1;
            Ok(())
        })?;
        if any {
            out.write_all(b"\n    ")?;
        }
        out.write_all(b"]}")?;
        counted.journals += 1;
    }
    if !journals.is_empty() {
        out.write_all(b"\n  ")?;
    }
    out.write_all(b"}\n}\n")?;
    Ok(counted)
}

/// Writes `text` as a JSON string.
fn string(out: &mut impl Write, text: &str) -> std::io::Result<()> {
    serde_json::to_writer(&mut *out, text).map_err(std::io::Error::from)
}

/// Writes the stored bytes `bytes` as the member of a JSON object that gives them, after a comma: `json`, `text` or
/// `bytes`.
fn stored(out: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    match std::str::from_utf8(bytes) {
        Ok(text) if json(text) => {
            out.write_all(b", \"json\": ")?;
            out.write_all(bytes)
        }
        Ok(text) => {
            out.write_all(b", \"text\": ")?;
            string(out, text)
        }
        Err(_) => {
            out.write_all(b", \"bytes\": \"")?;
            for byte in bytes {
                write!(out, "{byte:02x}")?;
            }
            out.write_all(b"\"")
        }
    }
}

/// Whether `text` is one JSON value and nothing else, not even white space around it, which a reader of JSON would not
/// give back.
fn json(text: &str) -> bool {
    let bare = text.trim_matches([' ', '\t', '\n', '\r']);
    !bare.is_empty()
        && bare.len() == text.len()
        && serde_json::from_str::<serde_json::Value>(text).is_ok()
}

/// The entry `entry` of the journal `journal` as the export gives it: an entry of the rule log that says why an HTTP
/// request failed, with every address in the reason shown as the log shows it, without what grants access to it. The
/// node keeps the reason without the secrets the request named, but an address written plainly in the configuration
/// may still carry a name and a password or a token (NF-OBS-2, F-CFG-6). Any other entry is given as it is.
fn shown<'a>(journal: &str, entry: &'a [u8]) -> Cow<'a, [u8]> {
    if journal != rule_log::JOURNAL {
        return Cow::Borrowed(entry);
    }
    let Ok(mut logged) = serde_json::from_slice::<rule_log::Entry>(entry) else {
        return Cow::Borrowed(entry);
    };
    let rule_log::What::RequestDone {
        outcome: RequestOutcome::Failed { reason },
        ..
    } = &mut logged.what
    else {
        return Cow::Borrowed(entry);
    };
    let without = jukelet_plugin_api::log::text(reason);
    if without == *reason {
        return Cow::Borrowed(entry);
    }
    *reason = without;
    Cow::Owned(serde_json::to_vec(&logged).expect("an entry of the rule log is written as JSON"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_bytes_are_given_as_json_as_text_or_in_hexadecimal() {
        let given = |bytes: &[u8]| {
            let mut out = Vec::new();
            stored(&mut out, bytes).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert_eq!(given(br#"{"b":1,"a":[2]}"#), r#", "json": {"b":1,"a":[2]}"#);
        assert_eq!(given(b"7"), r#", "json": 7"#);
        assert_eq!(
            given(b"spotify 1796753454"),
            r#", "text": "spotify 1796753454""#
        );
        assert_eq!(given(b"3:"), r#", "text": "3:""#);
        // White space around JSON is kept, as text.
        assert_eq!(given(b"{} "), r#", "text": "{} ""#);
        assert_eq!(given(b""), r#", "text": """#);
        assert_eq!(given(&[0, 0xff, 0x7f]), r#", "bytes": "00ff7f""#);
    }

    #[test]
    fn a_failed_request_of_the_rule_log_is_given_without_what_grants_access_to_its_address() {
        let failed = concat!(
            r#"{"at":1796753454000,"confidence":"trusted","what":{"kind":"request-done","rule":"lights","#,
            r#""station":"study","request":"lamp","outcome":{"result":"failed","#,
            r#""reason":"http://made-up:planted-password@lamp.example/hook?key=planted-key refused"}}}"#
        )
        .as_bytes();
        let given = String::from_utf8(shown(rule_log::JOURNAL, failed).into_owned()).unwrap();
        assert!(!given.contains("planted"), "{given}");
        assert!(given.contains("lamp.example"), "{given}");
        assert!(given.contains("refused"), "{given}");
        // In another journal, or with nothing to leave out, an entry is given as it is.
        assert!(matches!(shown("blocked", failed), Cow::Borrowed(_)));
        let answered = concat!(
            r#"{"what":{"kind":"request-done","rule":"lights","station":"study","request":"lamp","#,
            r#""outcome":{"result":"answered","status":500}}}"#
        )
        .as_bytes();
        assert!(matches!(
            shown(rule_log::JOURNAL, answered),
            Cow::Borrowed(_)
        ));
    }
}
