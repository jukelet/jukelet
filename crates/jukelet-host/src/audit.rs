//! The audit trail (ADR 0017, ADR 0023): a journal of what callers of the API did on the node that an administrator
//! would want traced, each entry saying who, what and to what, never the content.
//!
//! The node writes an entry with one call, `Node::audit`, which takes the caller and what it did, and keeps the trail
//! as it keeps the journal of blocked interactions: every entry of the last 90 days, and older ones only while the
//! trail has no more than a thousand entries in all. The query `audit.log` reads it.

use crate::caller::Caller;
use jukelet_api::audit::{Audited, Edited, Who};
use jukelet_api::config::{Change, Edit};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_core::storage::{Store, StoreError, Write};

/// The journal of the audit trail, each entry a [`Journaled`] written as JSON.
pub(crate) const JOURNAL: &str = "audit";

/// An entry of [`JOURNAL`]: when, in milliseconds since 1970 in UTC as the time service had it, with its confidence
/// (none for the system's time before the node read a clock), who, and what to what.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Journaled {
    pub(crate) at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) confidence: Option<jukelet_core::time::Confidence>,
    pub(crate) who: Who,
    pub(crate) what: Audited,
}

/// Writes to the audit trail kept in `store`, the node's state, that this machine did `what`, at the system's time and
/// with no confidence in it: for a program of the node's machine that changes what the node keeps beside it, as
/// `jukeletd user password` does, while the node runs or not. The node keeps the trail to its length when it next
/// writes to it. Returns the entry's position.
pub fn write_local(store: &mut dyn Store, what: Audited) -> Result<u64, StoreError> {
    let at = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    let journaled = Journaled {
        at,
        confidence: None,
        who: Who::Local,
        what,
    };
    let entry = serde_json::to_vec(&journaled).expect("an entry is written as JSON");
    let positions = store.apply(vec![Write::Append {
        journal: JOURNAL.into(),
        entry,
    }])?;
    positions
        .first()
        .copied()
        .ok_or_else(|| StoreError::Failed("the store gave the entry no position".into()))
}

/// A change of the configuration that a caller asked for, while the configuration makes it. Its entry is written when
/// the node is first asked to apply it: after the change was found valid and its documents were written, before the
/// node runs it and before the step of the history is finished. A change the trail cannot record is
/// therefore not made, and one that is made always has its entry; one that is then not made after all gets a second
/// entry that says so.
pub(crate) struct Tracing {
    pub(crate) caller: Caller,
    pub(crate) what: Audited,
    /// Nothing before the node was asked to apply the change; then the entry's position, or nothing inside when the
    /// trail could not have it.
    pub(crate) written: Option<Option<u64>>,
    /// Why the node refused the change when it was first asked to apply it, before writing the entry, for what the
    /// change itself does: a token's change after which a key sends a request that no key sent.
    pub(crate) refused: Option<jukelet_api::error::Error>,
}

/// Who a caller is, as the trail names it: its user and the token it calls with, its integration, or the node's own
/// machine for a caller with neither.
pub(crate) fn who(caller: &Caller) -> Who {
    match (caller.user_name(), caller.integration_key()) {
        (Some(name), _) => Who::User {
            name: name.into(),
            token: caller.token().map(Into::into),
        },
        (None, Some(key)) => Who::Integration { key: key.clone() },
        (None, None) => Who::Local,
    }
}

/// The answer to a change that was `made` and that the audit trail could not record: the change stands, and whoever
/// asked learns that the trail lacks it. Why is the node's log's: the store's words may name where on the node it
/// keeps things, and the answer is shown to whoever asked.
pub(crate) fn not_audited(made: String) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: format!(
            "{made}, and the audit trail could not record it; the node's log says why"
        ),
        reason: Some("not-audited".into()),
    }
}

/// What a change of the configuration did, by the path of each edit: the values it set are content and stay out.
pub(crate) fn changed(change: &Change) -> Audited {
    Audited::ConfigChanged {
        edits: (change.edits.iter())
            .map(|edit| match edit {
                Edit::Set { path, .. } => Edited::Set { path: path.clone() },
                Edit::Drop { path } => Edited::Drop { path: path.clone() },
            })
            .collect(),
    }
}
