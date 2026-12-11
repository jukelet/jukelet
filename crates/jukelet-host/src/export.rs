//! The portable export of the state (F-CFG-7, ADR 0006): every record of every collection and every entry of every
//! journal of a state database read at one moment ([`Snapshot`]), as JSON, with the version of the database's schema
//! and of the export's format. An import into another implementation of the storage port reads it back.
//!
//! It is written one record and one entry at a time as SQLite reads them, so a journal of any length is exported in
//! little memory. It names no collection and no journal: it gives whatever the database holds, also what a later
//! version of the program added. It holds no identity data: the state database never holds them (F-CFG-6). The node's
//! identifier is not one: it names the node, grants nothing, and an import needs it to be the same node. The reason an
//! HTTP request of a rule failed is kept in the rule log without the secrets the request named; the export also shows
//! every address in the rule log's entries as the log does, without what grants access to it (NF-OBS-2).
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
//!       {"position": <position>, "left-out": "<why>"},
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
//! bytes back exactly, except for a text of an entry of the rule log in which an address was shown without what grants
//! access to it. An entry of the rule log that is not JSON is given as `left-out`, with the reason, and not its bytes:
//! whether it names such an address cannot be told.
//!
//! The export is a copy: what is deleted from the state afterwards, such as a period of a profile's history a person
//! asked to have deleted (F-STAT-5), stays in an export made before. Its reader holds one read transaction for as long
//! as it reads, as a backup does, so a purge ([`jukelet_core::storage::Store::purge`]) meanwhile answers
//! [`jukelet_core::storage::Purge::Held`].

use crate::storage::Snapshot;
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
    /// The entries given without their content, as `left-out`.
    pub left_out: u64,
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
            match shown(journal, entry) {
                Shown::Entry(entry) => stored(out, &entry)?,
                Shown::LeftOut(reason) => {
                    out.write_all(b", \"left-out\": ")?;
                    string(out, reason)?;
                    counted.left_out += 1;
                }
            }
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

/// What the export gives of an entry.
enum Shown<'a> {
    /// The entry, as it is stored or with the addresses in its texts shown as the log shows them.
    Entry(Cow<'a, [u8]>),
    /// Nothing of the entry, for this reason.
    LeftOut(&'static str),
}

/// The entry `entry` of the journal `journal` as the export gives it. In the rule log, the reason an HTTP request
/// failed is kept without the secrets the request named, but an address written plainly in the configuration may still
/// carry a name and a password, a query or a token (NF-OBS-2, F-CFG-6). So every text of an entry of the rule log, in
/// whatever shape a version of the program wrote it, has its addresses shown as the log shows them, without what
/// grants access to them, and the rest of the entry stays as it is stored, character for character. An entry of the
/// rule log that is not JSON cannot be looked at so, and is left out. An entry of another journal is given as it is.
fn shown<'a>(journal: &str, entry: &'a [u8]) -> Shown<'a> {
    if journal != rule_log::JOURNAL {
        return Shown::Entry(Cow::Borrowed(entry));
    }
    let Some(text) = (std::str::from_utf8(entry).ok())
        .filter(|text| serde_json::from_str::<serde_json::Value>(text).is_ok())
    else {
        return Shown::LeftOut(
            "it is not JSON, so whether it names an address with what grants access to it cannot be told",
        );
    };
    match texts_shown(text) {
        Some(changed) => Shown::Entry(Cow::Owned(changed.into_bytes())),
        None => Shown::Entry(Cow::Borrowed(entry)),
    }
}

/// The JSON text `text` with every string in it, names of members too, as the log shows a text
/// ([`jukelet_plugin_api::log::text`]), and every other character as it is; nothing if no string changed. `text` must
/// be JSON.
fn texts_shown(text: &str) -> Option<String> {
    let mut changed = false;
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    // Outside a string, JSON has no quotation mark; inside one, a quotation mark or a backslash is escaped.
    while let Some(start) = rest.find('"') {
        shown.push_str(&rest[..start]);
        let mut end = start + 1;
        loop {
            match rest.as_bytes()[end] {
                b'\\' => end += 2,
                b'"' => break,
                _ => end += 1,
            }
        }
        let token = &rest[start..=end];
        let string: String = serde_json::from_str(token).expect("a string of JSON text is JSON");
        let without = jukelet_plugin_api::log::text(&string);
        if without == string {
            shown.push_str(token);
        } else {
            changed = true;
            shown.push_str(&serde_json::to_string(&without).expect("a string is written as JSON"));
        }
        rest = &rest[end + 1..];
    }
    shown.push_str(rest);
    changed.then_some(shown)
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

    /// What the export gives of the entry `entry` of the journal `journal`: its text, or that it is left out.
    fn given(journal: &str, entry: &[u8]) -> Result<String, &'static str> {
        match shown(journal, entry) {
            Shown::Entry(entry) => Ok(String::from_utf8(entry.into_owned()).unwrap()),
            Shown::LeftOut(reason) => Err(reason),
        }
    }

    #[test]
    fn every_address_in_an_entry_of_the_rule_log_is_given_without_what_grants_access_to_it() {
        let address = "http://made-up:planted-password@lamp.example/hook?key=planted-key";
        let cut = jukelet_plugin_api::log::text(address);
        assert!(
            !cut.contains("planted") && cut.contains("lamp.example"),
            "{cut}"
        );
        // An entry as this version writes it.
        let failed = [
            r#"{"at":1796753454000,"confidence":"trusted","what":{"kind":"request-done","rule":"lights","#,
            r#""station":"study","request":"lamp","outcome":{"result":"failed","reason":"ADDRESS refused"}}}"#,
        ]
        .concat();
        assert_eq!(
            given(
                rule_log::JOURNAL,
                failed.replace("ADDRESS", address).as_bytes()
            ),
            Ok(failed.replace("ADDRESS", &cut))
        );
        // An entry that another version wrote: a confidence this one does not know, members it does not know, an
        // address in one of them and in the name of one, and one written with escaped slashes. Every address is cut
        // and every other character stays as it is stored, the order of the members, spaces and escapes too.
        let other = [
            r#"{ "at": 1796753454000, "confidence": "made-up", "what": {"kind": "made-up-kind", "#,
            r#""tried": ["ADDRESS", 3], "ADDRESS": "ADDRESS!", "#,
            r#""escaped": "http:\/\/made-up:planted-password@lamp.example\/hook", "plain": "a \"quoted\" \\ text"}}"#,
        ]
        .concat();
        let given = given(
            rule_log::JOURNAL,
            other.replace("ADDRESS", address).as_bytes(),
        )
        .unwrap();
        assert!(!given.contains("planted"), "{given}");
        let escaped =
            jukelet_plugin_api::log::text("http://made-up:planted-password@lamp.example/hook");
        let expected = other
            .replace("ADDRESS\\u0021", &format!("{cut}!"))
            .replace("ADDRESS", &cut)
            .replace(
                r#""http:\/\/made-up:planted-password@lamp.example\/hook""#,
                &serde_json::to_string(&escaped).unwrap(),
            );
        assert_eq!(given, expected);
        // In another journal, or with no address to cut, an entry is given as it is stored.
        assert!(matches!(
            shown("blocked", failed.replace("ADDRESS", address).as_bytes()),
            Shown::Entry(Cow::Borrowed(_))
        ));
        let answered = concat!(
            r#"{"what":{"kind":"request-done","rule":"lights","station":"study","request":"lamp","#,
            r#""outcome":{"result":"answered","status":500}}, "via": "http://lamp.example/hook"}"#
        );
        assert!(matches!(
            shown(rule_log::JOURNAL, answered.as_bytes()),
            Shown::Entry(Cow::Borrowed(_))
        ));
    }

    #[test]
    fn an_entry_of_the_rule_log_that_is_not_json_is_left_out() {
        let text = b"request failed: http://made-up:planted-password@lamp.example/hook";
        assert!(given(rule_log::JOURNAL, text).is_err());
        assert!(given(rule_log::JOURNAL, &[0xff, 0x00]).is_err());
        assert!(given(rule_log::JOURNAL, b"{\"at\": ").is_err());
        // In another journal, it is given as it is.
        assert_eq!(
            given("blocked", text).as_deref(),
            Ok(std::str::from_utf8(text).unwrap())
        );
    }
}
