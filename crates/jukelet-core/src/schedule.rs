//! The rules' schedules (ADR 0018, D103): which triggers of the time of day fire as the time service's time moves on.
//!
//! The service's time never goes back, so the schedules look at what came between the last time they were handled
//! and now: each moment a trigger names in that span fires once. A trigger that does not fire while the time is
//! uncertain looks from the last trusted time, so that when the time jumps forward to a trusted one, a moment missed
//! in between is found: it fires if it is no older than the rule's `catch-up`, and is skipped and said otherwise.
//! Where the schedules were handled is kept in the store when one fires or is skipped, so that after a restart the
//! time the node was off counts as such a span.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};

use crate::rules::{self, Due, Rules};
use crate::storage::{Record, Write};
use crate::time::{Confidence, Date, Now};

/// The collection that keeps how far the schedules were handled, under [`KEY`].
pub const COLLECTION: &str = "schedules";

/// The key of the one record of [`COLLECTION`].
pub const KEY: &str = "handled";

/// Why a schedule did not fire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Skipped {
    /// Its time came while the time is uncertain, and the rule does not say `when-uncertain: fire`. It may still fire
    /// when the time is trusted, within its `catch-up`.
    Uncertain,
    /// Its time came longer ago than the rule's `catch-up`, as after a jump of the clock or while the node was off.
    Late,
}

/// How far the schedules were handled, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    trusted_ms: u64,
    any_ms: u64,
}

/// What the schedules did when the time moved on.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Passed {
    /// The rules whose triggers fire, by their index in [`Rules`].
    pub(crate) fire: Vec<usize>,
    /// The rules whose moments were skipped, with the moment in milliseconds since 1970 in UTC and why.
    pub(crate) skipped: Vec<(ConfigKey, u64, Skipped)>,
    /// What keeps how far the schedules were handled, when one fired or was skipped as late.
    pub(crate) write: Option<Write>,
}

/// How far the schedules were handled.
#[derive(Debug, Clone, Default)]
pub(crate) struct Schedules {
    /// The time up to which those that fire only on trusted time were handled: the last trusted time.
    trusted_ms: Option<u64>,
    /// The time up to which those that fire on any time were handled, and up to which the others were said to be
    /// uncertain.
    any_ms: Option<u64>,
    /// The household's day each rule last fired on: a schedule fires at most once a day, also when a change of the
    /// zone's offset brings its time of day again.
    fired_on: BTreeMap<ConfigKey, Date>,
}

impl Schedules {
    /// What becomes of the schedules of `rules` as the time is now `now`. Before any time was handled, the first is
    /// where they start: nothing earlier fires.
    pub(crate) fn pass(&mut self, rules: &Rules, now: &Now) -> Passed {
        let trusted = now.confidence == Confidence::Trusted;
        let any_from = *self.any_ms.get_or_insert(now.unix_ms);
        let trusted_from = *self.trusted_ms.get_or_insert(now.unix_ms);
        let mut passed = Passed::default();
        let mut changed = false;
        for (index, rule) in rules.triggered() {
            let (from, trusted) = match (rule.fire_when_uncertain, trusted) {
                (true, trusted) => (any_from, trusted),
                (false, true) => (trusted_from, true),
                // Only said: it is looked at again from the last trusted time once the time is trusted.
                (false, false) => (any_from, false),
            };
            match rule.due(from, now.unix_ms, now.offset_s, trusted) {
                Due::No => {}
                Due::Fire { at } => {
                    let day = rules::date_of(at, now.offset_s);
                    if self.fired_on.get(&rule.key) == Some(&day) {
                        continue;
                    }
                    self.fired_on.insert(rule.key.clone(), day);
                    passed.fire.push(index);
                    changed = true;
                }
                Due::Uncertain { at } => {
                    (passed.skipped).push((rule.key.clone(), at, Skipped::Uncertain))
                }
                Due::Missed { at } => {
                    passed.skipped.push((rule.key.clone(), at, Skipped::Late));
                    changed = true;
                }
            }
        }
        let any_ms = any_from.max(now.unix_ms);
        self.any_ms = Some(any_ms);
        if trusted {
            self.trusted_ms = Some(trusted_from.max(now.unix_ms));
        }
        let trusted_ms = self.trusted_ms.unwrap_or(any_ms);
        passed.write = changed.then(|| Write::Put {
            collection: COLLECTION.into(),
            key: KEY.into(),
            value: serde_json::to_vec(&Kept { trusted_ms, any_ms })
                .expect("how far the schedules were handled is written as JSON"),
        });
        passed
    }

    /// How far the schedules were handled, as the store has it; returns the keys of the records it could not read.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<alloc::string::String> {
        let mut unread = Vec::new();
        for record in records {
            match (record.key == KEY)
                .then(|| serde_json::from_slice::<Kept>(&record.value).ok())
                .flatten()
            {
                // The earlier of what is kept and what a reading of the clock before it set: a moment between them
                // that was handled was kept with it, and the days fired on keep one from firing twice.
                Some(kept) => {
                    self.trusted_ms = Some(
                        self.trusted_ms
                            .map_or(kept.trusted_ms, |ms| ms.min(kept.trusted_ms)),
                    );
                    self.any_ms = Some(self.any_ms.map_or(kept.any_ms, |ms| ms.min(kept.any_ms)));
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}
