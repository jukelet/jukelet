//! The audit trail (ADR 0017, ADR 0023): a journal of what callers of the API did on the node that an administrator
//! would want traced, each entry saying who, what and to what, never the content.
//!
//! The node writes an entry with one call, `Node::audit`, which takes the caller and what it did, and keeps the trail
//! as it keeps the journal of blocked interactions: every entry of the last 90 days, and older ones only while the
//! trail has no more than a thousand entries in all. The query `audit.log` reads it.

use crate::caller::Caller;
use jukelet_api::audit::{Audited, Edited, Who};
use jukelet_api::config::{Change, Edit};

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

/// Who a caller is, as the trail names it: its user, or the node's own machine for a caller without one.
pub(crate) fn who(caller: &Caller) -> Who {
    match caller.user_name() {
        Some(name) => Who::User { name: name.into() },
        None => Who::Local,
    }
}

/// What a change of the managed layer did, by the path of each edit: the values it set are content and stay out.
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
