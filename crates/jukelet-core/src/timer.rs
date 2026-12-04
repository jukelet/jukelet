//! Timers (ADR 0009, D102): named, of a station, started and cancelled by the actions of rules, and run out at a
//! deadline in the time service's time, which never goes back.
//!
//! A timer is kept in the store under the key `<station>/<timer>` with its deadline, so that it survives a restart: it
//! runs out once the time service reports its deadline, which after a restart is when the rest of its time has passed,
//! or at once when the clock moved on further meanwhile. Starting a timer that runs starts it again; cancelling one
//! that does not run does nothing. A timer started by `playback.stop` with `after` stops what plays on its station
//! when it runs out (D127); the latest start of a timer says whether it does.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::{ConfigKey, Slug};
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps the timers, under the key `<station>/<timer>`.
pub const COLLECTION: &str = "timers";

/// A timer as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When it runs out, in milliseconds since 1970 in UTC, as the time service reports the time.
    deadline_ms: u64,
    /// Whether it stops what plays on its station when it runs out (D127).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    stops: bool,
}

/// A timer that runs: when it runs out, and whether it then stops what plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Running {
    deadline_ms: u64,
    stops: bool,
}

/// The timers that run, by station and name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Timers {
    deadlines: BTreeMap<(ConfigKey, Slug), Running>,
}

impl Timers {
    /// Starts the timer, or starts it again: it runs out at `deadline_ms`, and then stops what plays on the station if
    /// `stops` says so. Returns the write that keeps it.
    pub(crate) fn start(
        &mut self,
        station: &ConfigKey,
        timer: &Slug,
        deadline_ms: u64,
        stops: bool,
    ) -> Write {
        let running = Running { deadline_ms, stops };
        (self.deadlines).insert((station.clone(), timer.clone()), running);
        let kept = Kept { deadline_ms, stops };
        Write::Put {
            collection: COLLECTION.into(),
            key: key(station, timer),
            value: serde_json::to_vec(&kept).expect("a timer is written as JSON"),
        }
    }

    /// Stops the timer without its running out; nothing if it does not run.
    pub(crate) fn cancel(&mut self, station: &ConfigKey, timer: &Slug) -> Option<Write> {
        (self.deadlines.remove(&(station.clone(), timer.clone()))).map(|_| delete(station, timer))
    }

    /// The timers whose deadlines `now_ms` reached, in the order of their deadlines, each with whether it stops what
    /// plays on its station, and the writes that forget them.
    pub(crate) fn run_out(&mut self, now_ms: u64) -> (Vec<(ConfigKey, Slug, bool)>, Vec<Write>) {
        let mut due: Vec<((ConfigKey, Slug), Running)> = (self.deadlines.iter())
            .filter(|(_, running)| running.deadline_ms <= now_ms)
            .map(|(at, running)| (at.clone(), *running))
            .collect();
        due.sort_by_key(|(_, running)| running.deadline_ms);
        let mut writes = Vec::new();
        let due = (due.into_iter())
            .map(|((station, timer), running)| {
                self.deadlines.remove(&(station.clone(), timer.clone()));
                writes.push(delete(&station, &timer));
                (station, timer, running.stops)
            })
            .collect();
        (due, writes)
    }

    /// When the station's timer runs out, if it runs.
    #[cfg(test)]
    pub(crate) fn deadline(&self, station: &ConfigKey, timer: &Slug) -> Option<u64> {
        self.deadlines
            .get(&(station.clone(), timer.clone()))
            .map(|running| running.deadline_ms)
    }

    /// The timers as the store has them; returns the keys of the records it could not read, which are passed over.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let at = (record.key.rsplit_once('/'))
                .and_then(|(station, timer)| Some((station.parse().ok()?, timer.parse().ok()?)));
            let kept = serde_json::from_slice::<Kept>(&record.value).ok();
            match at.zip(kept) {
                Some((at, kept)) => {
                    let (deadline_ms, stops) = (kept.deadline_ms, kept.stops);
                    self.deadlines.insert(at, Running { deadline_ms, stops });
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn key(station: &ConfigKey, timer: &Slug) -> String {
    format!("{station}/{timer}")
}

fn delete(station: &ConfigKey, timer: &Slug) -> Write {
    Write::Delete {
        collection: COLLECTION.into(),
        key: key(station, timer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn station() -> ConfigKey {
        "hall".parse().unwrap()
    }

    fn timer(name: &str) -> Slug {
        name.parse().unwrap()
    }

    #[test]
    fn a_timer_runs_out_once_at_its_deadline_and_survives_a_restore() {
        let mut timers = Timers::default();
        let write = timers.start(&station(), &timer("sleep"), 5_000, true);
        timers.start(&station(), &timer("early"), 1_000, false);
        assert_eq!(timers.run_out(999), (vec![], vec![]));
        let (due, writes) = timers.run_out(1_000);
        assert_eq!(due, [(station(), timer("early"), false)]);
        assert!(matches!(&writes[..], [Write::Delete { key, .. }] if key == "hall/early"));

        let Write::Put { key, value, .. } = write else {
            unreachable!()
        };
        let mut restored = Timers::default();
        let unread = restored.restore(vec![
            Record { key, value },
            Record {
                key: "nothing".into(),
                value: b"{}".to_vec(),
            },
        ]);
        assert_eq!(unread, ["nothing"]);
        assert_eq!(restored.deadline(&station(), &timer("sleep")), Some(5_000));
        // It still stops what plays when it runs out (D127).
        assert_eq!(
            restored.run_out(9_000).0,
            [(station(), timer("sleep"), true)]
        );
        assert_eq!(restored.run_out(9_000).0, []);
    }

    #[test]
    fn a_timer_started_again_moves_and_one_cancelled_is_gone() {
        let mut timers = Timers::default();
        timers.start(&station(), &timer("sleep"), 1_000, true);
        timers.start(&station(), &timer("sleep"), 3_000, false);
        assert_eq!(timers.run_out(2_000).0, []);
        assert!(timers.cancel(&station(), &timer("sleep")).is_some());
        assert!(timers.cancel(&station(), &timer("sleep")).is_none());
        assert_eq!(timers.run_out(5_000).0, []);
    }

    /// The latest start of a timer says whether it stops what plays (D127), and a timer kept before 0.3 had the flag
    /// does not.
    #[test]
    fn the_latest_start_says_whether_a_timer_stops_playback() {
        let mut timers = Timers::default();
        timers.start(&station(), &timer("sleep"), 1_000, true);
        timers.start(&station(), &timer("sleep"), 2_000, false);
        assert_eq!(
            timers.run_out(2_000).0,
            [(station(), timer("sleep"), false)]
        );
        let mut restored = Timers::default();
        let record = Record {
            key: "hall/sleep".into(),
            value: br#"{"deadline-ms":5000}"#.to_vec(),
        };
        assert_eq!(restored.restore(vec![record]), Vec::<String>::new());
        assert_eq!(
            restored.run_out(5_000).0,
            [(station(), timer("sleep"), false)]
        );
    }
}
