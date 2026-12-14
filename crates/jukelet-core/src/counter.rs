//! Counters (F-RULE-1, row B3 of 0.3, D105 to D108): how many items a profile has played today, for limits such as
//! "three stories a day".
//!
//! A counter belongs to a rule and has a name unique in the household. It counts, for each profile, the items its
//! filter selects (the filter of D95) that played in that profile's sessions, by the household date of the time
//! service: a count is of one date, and reads as 0 on any other. Under an uncertain time the date does not move, so the
//! count does not reset; when a trusted time brings another date it resets once (S-27, ADR 0033). The counts are kept
//! in the store with their dates, so that a restart without a network keeps them (S-16).
//!
//! An item counts once it has been audible for the rule's grace period, as the PoC's story limit counts (D107): time
//! paused or interrupted by an announcement is not heard. One that ends before that, in any way, does not count; so a
//! story replaced by another within the grace period, a mistake, costs nothing, also when the limit is nearly reached.
//! Without a grace period an item counts when it becomes audible. Every listening counts, a repeat too (D106). Items
//! that started by themselves (a queue going on) count unless the counter says otherwise. "Oops", which plays again
//! what a press replaced, goes on with the time that one was heard, and one that counted does not count again.
//!
//! Before the node has read a clock there is no date, and nothing counts: an item heard then counts once there is one.
//!
//! A counter of time (D132) counts instead the time its items are heard, in the same sessions and with the same filter,
//! paused and interrupted time not heard; its count is the whole minutes, which conditions read with
//! `at-least-minutes`. The time is kept with the count as each minute is full, so that a restart loses less than one.
//! It has no grace period: a second heard is a second heard.

use crate::rules::{ItemFilter, Played};
use crate::storage::{Record, Write};
use crate::time::Date;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use serde::{Deserialize, Serialize};

/// The collection of the counts.
pub const COLLECTION: &str = "counter";

/// A counter as the configuration sets it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counter {
    /// Unique in the household.
    pub name: Slug,
    /// The items it counts.
    pub filter: ItemFilter,
    /// Whether an item that started by itself, a queue going on, counts.
    pub automatic: bool,
    /// How long an item must be heard before it counts, in milliseconds.
    pub grace_ms: u64,
    /// Whether it counts the minutes its items are heard rather than the items (D132).
    pub time: bool,
}

/// The count of a counter for a profile, of one date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The household date, in days since 1970-01-01.
    date: i32,
    /// For a counter of time, the whole minutes of `heard_ms`.
    count: u32,
    /// For a counter of time, the milliseconds heard (D132).
    #[serde(default, skip_serializing_if = "is_zero")]
    heard_ms: u64,
    /// Whether the profile's history of the date was deleted: its count then goes to no statistics, also when it grows
    /// after the deletion, so that the deletion is not undone by the count of the date.
    #[serde(default, skip_serializing_if = "is_false")]
    withheld: bool,
}

impl Kept {
    fn new(date: Date) -> Self {
        Self {
            date: date.days(),
            count: 0,
            heard_ms: 0,
            withheld: false,
        }
    }
}

fn is_zero(ms: &u64) -> bool {
    *ms == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A minute, in milliseconds.
const MINUTE_MS: u64 = 60_000;

/// What an output's session is now, as the counters see it.
#[derive(Debug, Clone)]
pub(crate) struct Seen<'a> {
    pub(crate) output: &'a ConfigKey,
    /// Which session it is: another number is another session.
    pub(crate) session: u64,
    pub(crate) owner: &'a ConfigKey,
    pub(crate) played: Played<'a>,
    /// Whether it is heard now: playing, not paused or interrupted.
    pub(crate) heard: bool,
    /// Whether it started by itself.
    pub(crate) by_itself: bool,
}

/// A session being heard, and the counters that wait for its grace period.
#[derive(Debug, Clone)]
struct Listening {
    session: u64,
    item: ItemId,
    owner: ConfigKey,
    heard: bool,
    heard_ms: u64,
    /// The counters it may still count for.
    waiting: Vec<Slug>,
    /// The counters of time it counts for (D132).
    timing: Vec<Slug>,
    /// The time heard that the counters of time have not counted yet.
    untimed_ms: u64,
}

/// A count that changed, for the events of the step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Counted {
    pub(crate) counter: Slug,
    pub(crate) profile: ConfigKey,
    pub(crate) count: u32,
}

/// The count of a counter for a profile on a date that ended, as the counts were last kept of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ended {
    pub(crate) profile: ConfigKey,
    pub(crate) counter: Slug,
    pub(crate) date: Date,
    pub(crate) count: u32,
}

/// A counter's count for a profile today, as the API says it (D108).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Count {
    pub counter: Slug,
    /// The rule that keeps it.
    pub rule: ConfigKey,
    /// Items, or for a counter of time the whole minutes heard.
    pub count: u32,
    /// The counts the rules' conditions compare it with (`at-least`, `at-least-minutes`), lowest first.
    pub at_least: Vec<u32>,
    /// Whether it counts minutes heard rather than items (D132).
    pub minutes: bool,
}

/// The counts of one date, which conditions read (D106).
#[derive(Debug, Clone, Copy)]
pub struct Today<'a> {
    kept: Option<&'a BTreeMap<(ConfigKey, Slug), Kept>>,
    date: Option<Date>,
}

impl Today<'_> {
    /// No counts at all, for a context without counters.
    pub const NONE: Today<'static> = Today {
        kept: None,
        date: None,
    };

    /// How many items `profile` has played today of `counter`.
    pub fn count(&self, profile: &ConfigKey, counter: &Slug) -> u32 {
        let (Some(kept), Some(date)) = (self.kept, self.date) else {
            return 0;
        };
        (kept.get(&(profile.clone(), counter.clone())))
            .filter(|kept| kept.date == date.days())
            .map_or(0, |kept| kept.count)
    }
}

/// The counters and their counts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Counters {
    counters: Vec<Counter>,
    kept: BTreeMap<(ConfigKey, Slug), Kept>,
    /// The date the counts were last settled at.
    date: Option<Date>,
    /// The counts of dates that ended, dropped by the last settling and not taken yet.
    ended: Vec<Ended>,
    /// What each output's session is, while it has one.
    listening: BTreeMap<ConfigKey, Listening>,
    /// What each output's last session was, which "oops" may play again.
    left: BTreeMap<ConfigKey, Listening>,
    /// The outputs where "oops" just played again what a press replaced.
    again: Vec<ConfigKey>,
}

impl Counters {
    pub(crate) fn new(counters: Vec<Counter>) -> Self {
        Self {
            counters,
            ..Self::default()
        }
    }

    /// The counters from now on, as a new configuration sets them up; the counts stay, and a session that plays goes
    /// on counting for the counters it may still count for.
    pub(crate) fn set(&mut self, counters: Vec<Counter>) {
        // A counter that now counts the other way is left: a session counts it from its next start.
        let kept = |name: &Slug, time: bool| {
            (counters.iter()).any(|counter| counter.name == *name && counter.time == time)
        };
        for listening in self.listening.values_mut().chain(self.left.values_mut()) {
            listening.waiting.retain(|name| kept(name, false));
            listening.timing.retain(|name| kept(name, true));
        }
        self.counters = counters;
    }

    /// The counter of this name, if the household has it.
    pub(crate) fn counter(&self, name: &Slug) -> Option<&Counter> {
        self.counters.iter().find(|counter| counter.name == *name)
    }

    /// The counts of dates that ended since the last call: those a settling at another date dropped, also at the first
    /// date after the node started, so that a date that ended while the node was off is told as it starts.
    pub(crate) fn take_ended(&mut self) -> Vec<Ended> {
        core::mem::take(&mut self.ended)
    }

    /// The history of `profile` was deleted, of the dates from `from` to `to` (both in it, either open) or all of it:
    /// the counts of those dates go to no statistics when their dates end. Returns the writes that keep it so.
    pub(crate) fn erased(
        &mut self,
        profile: &ConfigKey,
        from: Option<Date>,
        to: Option<Date>,
    ) -> Vec<Write> {
        let mut writes = Vec::new();
        for (key, kept) in self.kept.iter_mut() {
            let date = Date::from_days(kept.date);
            if key.0 != *profile
                || kept.withheld
                || from.is_some_and(|from| date < from)
                || to.is_some_and(|to| date > to)
            {
                continue;
            }
            kept.withheld = true;
            writes.push(put(key, *kept));
        }
        writes
    }

    /// Whether the household has a counter of this name.
    pub(crate) fn has(&self, name: &Slug) -> bool {
        self.counters.iter().any(|counter| counter.name == *name)
    }

    /// The counts of `date`.
    pub(crate) fn today(&self, date: Option<Date>) -> Today<'_> {
        Today {
            kept: Some(&self.kept),
            date,
        }
    }

    /// "Oops" played again on `output` what a press there replaced: the session that comes of it goes on with that one's
    /// time heard and counts.
    pub(crate) fn again(&mut self, output: &ConfigKey) {
        self.again.push(output.clone());
    }

    /// Whether a session that is heard waits for a grace period or counts time: then the core wants to be told that
    /// time passes.
    pub(crate) fn waits(&self) -> bool {
        (self.listening.values())
            .filter(|listening| listening.heard)
            .any(|listening| {
                !listening.timing.is_empty()
                    || (listening.waiting.iter()).any(|name| {
                        (self.counters.iter()).any(|counter| {
                            counter.name == *name && counter.grace_ms > listening.heard_ms
                        })
                    })
            })
    }

    /// Time went by: the sessions that were heard were heard that much longer.
    pub(crate) fn pass(&mut self, millis: u32) {
        for listening in self
            .listening
            .values_mut()
            .filter(|listening| listening.heard)
        {
            listening.heard_ms = listening.heard_ms.saturating_add(u64::from(millis));
            if !listening.timing.is_empty() {
                listening.untimed_ms = listening.untimed_ms.saturating_add(u64::from(millis));
            }
        }
    }

    /// Follows the sessions as they are after a step, on `date`, and counts the items heard for long enough. Returns
    /// the writes that keep what changed and the counts that changed. A date other than the last one drops the counts
    /// of other dates, so that a date that goes back does not keep the counts of a later one (ADR 0033).
    pub(crate) fn settle(
        &mut self,
        date: Option<Date>,
        seen: &[Seen<'_>],
    ) -> (Vec<Write>, Vec<Counted>) {
        let mut writes = Vec::new();
        if let Some(date) = date
            && self.date != Some(date)
        {
            self.date = Some(date);
            let old: Vec<_> = (self.kept.iter())
                .filter(|(_, kept)| kept.date != date.days())
                .map(|(key, _)| key.clone())
                .collect();
            for key in old {
                // Only a date before this one ended: the counts of a later one, as after a clock that went back, are
                // dropped and go to no statistics (ADR 0033).
                if let Some(kept) = self.kept.get(&key)
                    && kept.count > 0
                    && kept.date < date.days()
                    && !kept.withheld
                {
                    self.ended.push(Ended {
                        profile: key.0.clone(),
                        counter: key.1.clone(),
                        date: Date::from_days(kept.date),
                        count: kept.count,
                    });
                }
                self.kept.remove(&key);
                writes.push(Write::Delete {
                    collection: COLLECTION.into(),
                    key: record_key(&key.0, &key.1),
                });
            }
        }
        // The time heard counts for the counters of time, also that of a session that ended in the step (D132).
        let mut counted = Vec::new();
        if let Some(date) = date {
            for listening in self.listening.values_mut() {
                let heard_ms = core::mem::take(&mut listening.untimed_ms);
                if heard_ms == 0 {
                    continue;
                }
                for name in &listening.timing {
                    let key = (listening.owner.clone(), name.clone());
                    let kept = self.kept.entry(key.clone()).or_insert(Kept::new(date));
                    if kept.date != date.days() {
                        *kept = Kept::new(date);
                    }
                    kept.heard_ms = kept.heard_ms.saturating_add(heard_ms);
                    let minutes = u32::try_from(kept.heard_ms / MINUTE_MS).unwrap_or(u32::MAX);
                    if minutes != kept.count {
                        kept.count = minutes;
                        writes.push(put(&key, *kept));
                        counted.push(Counted {
                            counter: key.1,
                            profile: key.0,
                            count: minutes,
                        });
                    }
                }
            }
        }
        // Sessions that ended, or that another replaced, are left once the new ones are found: "oops" plays again the
        // one before the mistake, not the mistake.
        let gone: Vec<ConfigKey> = (self.listening.iter())
            .filter(|(output, listening)| {
                !(seen.iter())
                    .any(|seen| seen.output == *output && seen.session == listening.session)
            })
            .map(|(output, _)| output.clone())
            .collect();
        let gone: Vec<(ConfigKey, Listening)> = (gone.into_iter())
            .filter_map(|output| Some((output.clone(), self.listening.remove(&output)?)))
            .collect();
        let again = core::mem::take(&mut self.again);
        for seen in seen {
            let listening = match self.listening.get_mut(seen.output) {
                Some(listening) => listening,
                None => {
                    let left = (self.left.get(seen.output)).filter(|left| {
                        again.contains(seen.output) && left.item == seen.played.item
                    });
                    let listening = match left {
                        Some(left) => Listening {
                            session: seen.session,
                            heard: false,
                            ..left.clone()
                        },
                        None => {
                            let (timing, waiting) = (self.counters.iter())
                                .filter(|counter| counter.automatic || !seen.by_itself)
                                .filter(|counter| counter.filter.selects(&seen.played))
                                .partition::<Vec<_>, _>(|counter| counter.time);
                            let names = |counters: Vec<&Counter>| {
                                (counters.into_iter())
                                    .map(|counter| counter.name.clone())
                                    .collect()
                            };
                            Listening {
                                session: seen.session,
                                item: seen.played.item,
                                owner: seen.owner.clone(),
                                heard: false,
                                heard_ms: 0,
                                waiting: names(waiting),
                                timing: names(timing),
                                untimed_ms: 0,
                            }
                        }
                    };
                    self.listening
                        .entry(seen.output.clone())
                        .or_insert(listening)
                }
            };
            listening.heard = seen.heard;
        }
        self.left.extend(gone);
        // Nothing counts before there is a date: it waits for one.
        let Some(date) = date else {
            return (writes, counted);
        };
        for listening in self.listening.values_mut() {
            let heard = listening.heard || listening.heard_ms > 0;
            let counters = &self.counters;
            let (now, later): (Vec<Slug>, Vec<Slug>) = core::mem::take(&mut listening.waiting)
                .into_iter()
                .partition(|name| {
                    let grace_ms = (counters.iter())
                        .find(|counter| counter.name == *name)
                        .map_or(0, |counter| counter.grace_ms);
                    heard && listening.heard_ms >= grace_ms
                });
            listening.waiting = later;
            for name in now {
                let key = (listening.owner.clone(), name);
                let kept = self.kept.entry(key.clone()).or_insert(Kept::new(date));
                if kept.date != date.days() {
                    *kept = Kept::new(date);
                }
                kept.count = kept.count.saturating_add(1);
                writes.push(put(&key, *kept));
                counted.push(Counted {
                    counter: key.1,
                    profile: key.0,
                    count: kept.count,
                });
            }
        }
        (writes, counted)
    }

    /// Sets the count of `counter` for `profile` to 0, as a user who allows one more does. Returns the write, if there
    /// was a count. A session that plays still counts when its grace period is over.
    pub(crate) fn reset(&mut self, profile: &ConfigKey, counter: &Slug) -> Option<Write> {
        self.kept
            .remove(&(profile.clone(), counter.clone()))
            .map(|_| Write::Delete {
                collection: COLLECTION.into(),
                key: record_key(profile, counter),
            })
    }

    /// Takes the counts the store kept. A record that cannot be read is passed over and named in the result.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let read =
                parse_key(&record.key).zip(serde_json::from_slice::<Kept>(&record.value).ok());
            match read {
                Some((key, kept)) => {
                    self.kept.insert(key, kept);
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn put(key: &(ConfigKey, Slug), kept: Kept) -> Write {
    Write::Put {
        collection: COLLECTION.into(),
        key: record_key(&key.0, &key.1),
        value: serde_json::to_vec(&kept).expect("a count is written as JSON"),
    }
}

fn record_key(profile: &ConfigKey, counter: &Slug) -> String {
    alloc::format!("{profile}/{counter}")
}

fn parse_key(key: &str) -> Option<(ConfigKey, Slug)> {
    let (profile, counter) = key.rsplit_once('/')?;
    Some((profile.parse().ok()?, counter.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_key_reads_back() {
        let profile: ConfigKey = "family/mia".parse().unwrap();
        let counter: Slug = "stories-today".parse().unwrap();
        assert_eq!(
            parse_key(&record_key(&profile, &counter)),
            Some((profile, counter))
        );
    }

    /// A counter that a new configuration makes count the other way is not counted the old way by a session that
    /// plays: its count of items is not taken for minutes.
    #[test]
    fn a_counter_that_counts_the_other_way_after_a_change_keeps_its_count() {
        let name: Slug = "stories".parse().unwrap();
        let counter = |time| Counter {
            name: name.clone(),
            filter: ItemFilter::default(),
            automatic: true,
            grace_ms: 0,
            time,
        };
        let output: ConfigKey = "speaker/one".parse().unwrap();
        let mia: ConfigKey = "mia".parse().unwrap();
        let item: ItemId = "itm_0000000000000000000000001a".parse().unwrap();
        let seen = [Seen {
            output: &output,
            session: 1,
            owner: &mia,
            played: Played {
                item,
                item_type: None,
                ancestors: &[],
                through: &[],
            },
            heard: true,
            by_itself: false,
        }];
        let date = Some(Date::from_days(20_000));
        let mut counters = Counters::new(alloc::vec![counter(true)]);
        counters.settle(date, &seen);
        counters.pass(120_000);
        counters.settle(date, &seen);
        assert_eq!(counters.today(date).count(&mia, &name), 2, "two minutes");
        counters.set(alloc::vec![counter(false)]);
        counters.pass(120_000);
        let (writes, counted) = counters.settle(date, &seen);
        assert!(writes.is_empty() && counted.is_empty());
        assert_eq!(counters.today(date).count(&mia, &name), 2);
    }
}
