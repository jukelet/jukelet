//! Timers (ADR 0009, D102): named, of a station, started and cancelled by the actions of rules, and run out at a
//! deadline in the time service's time, which never goes back.
//!
//! A timer is kept in the store under the key `<station>/<timer>` with its deadline, so that it survives a restart: it
//! runs out once the time service reports its deadline, which after a restart is when the rest of its time has passed,
//! or at once when the clock moved on further meanwhile. Starting a timer that runs starts it again; cancelling one
//! that does not run does nothing. A timer started by `playback.stop` with `after` stops what plays on its station
//! when it runs out (D127), fading it out first if it says so (D133), and with `from: last-press` every press on the
//! station starts it again (D134); the latest start of a timer says what it does.
//!
//! The overruns of `play: deny` (D132) are kept beside them, under the key `<station> <rule>` in their own collection:
//! the time when what plays on a station, which a rule's restriction started to deny, is to fade out and stop.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps the timers, under the key `<station>/<timer>`.
pub const COLLECTION: &str = "timers";

/// The collection that keeps the overruns, under the key `<station> <rule>` (D132).
pub const OVERRUNS: &str = "overruns";

/// A timer as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// When it runs out, in milliseconds since 1970 in UTC, as the time service reports the time.
    deadline_ms: u64,
    /// Whether it stops what plays on its station when it runs out (D127).
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    stops: bool,
    /// Over how long it fades out what it stops, in milliseconds (D133).
    #[serde(default, skip_serializing_if = "is_zero")]
    fade_ms: u32,
    /// How long after a press on the station it runs out, if a press starts it again (D134).
    #[serde(default, skip_serializing_if = "is_zero")]
    again_ms: u32,
}

fn is_zero(ms: &u32) -> bool {
    *ms == 0
}

/// How a timer of `playback.stop` stops what plays (D127, D133, D134).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stopping {
    /// Over how long it fades out first; at once for 0.
    pub(crate) fade_ms: u32,
    /// How long after a press on the station it runs out, if a press starts it again; 0 if not.
    pub(crate) again_ms: u32,
}

/// A timer that runs: when it runs out, and whether and how it then stops what plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Running {
    deadline_ms: u64,
    stop: Option<Stopping>,
}

impl Running {
    fn kept(self) -> Kept {
        let stop = self.stop.unwrap_or_default();
        Kept {
            deadline_ms: self.deadline_ms,
            stops: self.stop.is_some(),
            fade_ms: stop.fade_ms,
            again_ms: stop.again_ms,
        }
    }
}

/// The timers that run, by station and name, and the overruns, by station and rule.
#[derive(Debug, Clone, Default)]
pub(crate) struct Timers {
    deadlines: BTreeMap<(ConfigKey, ConfigKey), Running>,
    overruns: BTreeMap<(ConfigKey, ConfigKey), u64>,
}

impl Timers {
    /// Starts the timer, or starts it again: it runs out at `deadline_ms`, and then stops what plays on the station if
    /// `stop` says so, and how. Returns the write that keeps it.
    pub(crate) fn start(
        &mut self,
        station: &ConfigKey,
        timer: &ConfigKey,
        deadline_ms: u64,
        stop: Option<Stopping>,
    ) -> Write {
        let running = Running { deadline_ms, stop };
        (self.deadlines).insert((station.clone(), timer.clone()), running);
        put(station, timer, running)
    }

    /// Someone pressed a key of the station at `now_ms`: the timers that a press starts again run out that long after
    /// it (D134). Returns each with its new deadline and the write that keeps it.
    pub(crate) fn pressed(
        &mut self,
        station: &ConfigKey,
        now_ms: u64,
    ) -> Vec<(ConfigKey, u64, Write)> {
        let mut moved = Vec::new();
        for ((at, timer), running) in &mut self.deadlines {
            let again_ms = running.stop.map_or(0, |stop| stop.again_ms);
            if at == station && again_ms > 0 {
                running.deadline_ms = now_ms.saturating_add(u64::from(again_ms));
                let write = put(station, timer, *running);
                moved.push((timer.clone(), running.deadline_ms, write));
            }
        }
        moved
    }

    /// Whether the station's timer runs.
    pub(crate) fn runs(&self, station: &ConfigKey, timer: &ConfigKey) -> bool {
        (self.deadlines).contains_key(&(station.clone(), timer.clone()))
    }

    /// Stops the timer without its running out; nothing if it does not run.
    pub(crate) fn cancel(&mut self, station: &ConfigKey, timer: &ConfigKey) -> Option<Write> {
        (self.deadlines.remove(&(station.clone(), timer.clone()))).map(|_| delete(station, timer))
    }

    /// The timers whose deadlines `now_ms` reached, in the order of their deadlines, each with whether and how it stops
    /// what plays on its station, and the writes that forget them.
    #[allow(clippy::type_complexity)]
    pub(crate) fn run_out(
        &mut self,
        now_ms: u64,
    ) -> (Vec<(ConfigKey, ConfigKey, Option<Stopping>)>, Vec<Write>) {
        let mut due: Vec<((ConfigKey, ConfigKey), Running)> = (self.deadlines.iter())
            .filter(|(_, running)| running.deadline_ms <= now_ms)
            .map(|(at, running)| (at.clone(), *running))
            .collect();
        due.sort_by_key(|(_, running)| running.deadline_ms);
        let mut writes = Vec::new();
        let due = (due.into_iter())
            .map(|((station, timer), running)| {
                self.deadlines.remove(&(station.clone(), timer.clone()));
                writes.push(delete(&station, &timer));
                (station, timer, running.stop)
            })
            .collect();
        (due, writes)
    }

    /// When the station's timer runs out, if it runs.
    #[cfg(test)]
    pub(crate) fn deadline(&self, station: &ConfigKey, timer: &ConfigKey) -> Option<u64> {
        self.deadlines
            .get(&(station.clone(), timer.clone()))
            .map(|running| running.deadline_ms)
    }

    /// The timers as the store has them. Returns the keys of the records it could not read, which are passed over,
    /// and the writes that keep a record kept under the key of before under the key of now, so that the timer's
    /// later writes, which name the key of now, replace and delete it.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> (Vec<String>, Vec<Write>) {
        let (mut unread, mut writes) = (Vec::new(), Vec::new());
        for record in records {
            let before = !record.key.contains(BETWEEN);
            let at = (record.key.split_once(BETWEEN))
                .or_else(|| record.key.rsplit_once('/'))
                .and_then(|(station, timer)| Some((station.parse().ok()?, timer.parse().ok()?)));
            let kept = serde_json::from_slice::<Kept>(&record.value).ok();
            match at.zip(kept) {
                Some(((station, timer), kept)) => {
                    let stop = kept.stops.then_some(Stopping {
                        fade_ms: kept.fade_ms,
                        again_ms: kept.again_ms,
                    });
                    let running = Running {
                        deadline_ms: kept.deadline_ms,
                        stop,
                    };
                    if before {
                        writes.push(Write::Delete {
                            collection: COLLECTION.into(),
                            key: record.key,
                        });
                        writes.push(put(&station, &timer, running));
                    }
                    self.deadlines.insert((station, timer), running);
                }
                None => unread.push(record.key),
            }
        }
        (unread, writes)
    }

    /// When what plays on the station, which the rule started to deny, is to fade out and stop, if it has an overrun
    /// (D132).
    pub(crate) fn overrun(&self, station: &ConfigKey, rule: &ConfigKey) -> Option<u64> {
        (self.overruns.get(&(station.clone(), rule.clone()))).copied()
    }

    /// The rules that have an overrun on the station.
    pub(crate) fn overrunning(&self, station: &ConfigKey) -> Vec<ConfigKey> {
        (self.overruns.keys())
            .filter(|(at, _)| at == station)
            .map(|(_, rule)| rule.clone())
            .collect()
    }

    /// The rule's overrun on the station ends at `deadline_ms`. Returns the write that keeps it.
    pub(crate) fn start_overrun(
        &mut self,
        station: &ConfigKey,
        rule: &ConfigKey,
        deadline_ms: u64,
    ) -> Write {
        (self.overruns).insert((station.clone(), rule.clone()), deadline_ms);
        Write::Put {
            collection: OVERRUNS.into(),
            key: format!("{station} {rule}"),
            value: serde_json::to_vec(&deadline_ms).expect("a deadline is written as JSON"),
        }
    }

    /// The rule no longer holds on the station: its overrun is forgotten.
    pub(crate) fn end_overrun(&mut self, station: &ConfigKey, rule: &ConfigKey) -> Option<Write> {
        (self.overruns.remove(&(station.clone(), rule.clone()))).map(|_| Write::Delete {
            collection: OVERRUNS.into(),
            key: format!("{station} {rule}"),
        })
    }

    /// The overruns as the store has them; returns the keys of the records it could not read, which are passed over.
    pub(crate) fn restore_overruns(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let at = (record.key.split_once(' '))
                .and_then(|(station, rule)| Some((station.parse().ok()?, rule.parse().ok()?)));
            match at.zip(serde_json::from_slice::<u64>(&record.value).ok()) {
                Some((at, deadline_ms)) => {
                    self.overruns.insert(at, deadline_ms);
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn put(station: &ConfigKey, timer: &ConfigKey, running: Running) -> Write {
    Write::Put {
        collection: COLLECTION.into(),
        key: key(station, timer),
        value: serde_json::to_vec(&running.kept()).expect("a timer is written as JSON"),
    }
}

/// What stands between the station and the timer in the key of a record. Not `/`, which a pack's timer has after its
/// namespace; a record kept before a timer could have a namespace has `/` and is read as well.
const BETWEEN: char = ' ';

fn key(station: &ConfigKey, timer: &ConfigKey) -> String {
    format!("{station}{BETWEEN}{timer}")
}

fn delete(station: &ConfigKey, timer: &ConfigKey) -> Write {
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

    fn timer(name: &str) -> ConfigKey {
        name.parse().unwrap()
    }

    #[test]
    fn a_timer_runs_out_once_at_its_deadline_and_survives_a_restore() {
        let mut timers = Timers::default();
        let write = timers.start(
            &station(),
            &timer("sleep"),
            5_000,
            Some(Stopping::default()),
        );
        timers.start(&station(), &timer("early"), 1_000, None);
        assert_eq!(timers.run_out(999), (vec![], vec![]));
        let (due, writes) = timers.run_out(1_000);
        assert_eq!(due, [(station(), timer("early"), None)]);
        assert!(matches!(&writes[..], [Write::Delete { key, .. }] if key == "hall early"));

        let Write::Put { key, value, .. } = write else {
            unreachable!()
        };
        let mut restored = Timers::default();
        let (unread, writes) = restored.restore(vec![
            Record { key, value },
            Record {
                key: "nothing".into(),
                value: b"{}".to_vec(),
            },
        ]);
        assert_eq!(unread, ["nothing"]);
        assert_eq!(writes, []);
        assert_eq!(restored.deadline(&station(), &timer("sleep")), Some(5_000));
        // It still stops what plays when it runs out (D127).
        assert_eq!(
            restored.run_out(9_000).0,
            [(station(), timer("sleep"), Some(Stopping::default()))]
        );
        assert_eq!(restored.run_out(9_000).0, []);
    }

    #[test]
    fn a_pack_s_timer_is_kept_and_restored_by_its_namespaced_name() {
        let mut timers = Timers::default();
        let Write::Put { key, value, .. } =
            timers.start(&station(), &timer("classic-tales/sleep"), 5_000, None)
        else {
            unreachable!()
        };
        // Kept before a timer could have a namespace.
        let older = Record {
            key: "hall/early".into(),
            value: value.clone(),
        };
        let mut restored = Timers::default();
        let (unread, writes) = restored.restore(vec![Record { key, value }, older]);
        assert_eq!(unread, Vec::<String>::new());
        let sleep = timer("classic-tales/sleep");
        assert_eq!(restored.deadline(&station(), &sleep), Some(5_000));
        assert_eq!(restored.deadline(&station(), &timer("early")), Some(5_000));
        // The older record is kept under the key of now, which the timer's later writes name.
        assert!(
            matches!(&writes[..], [Write::Delete { key: gone, .. }, Write::Put { key: kept, .. }]
                if gone == "hall/early" && kept == "hall early"),
            "{writes:?}"
        );
        let (_, writes) = restored.run_out(5_000);
        assert!(
            writes
                .iter()
                .any(|write| matches!(write, Write::Delete { key, .. } if key == "hall early")),
            "{writes:?}"
        );
    }

    #[test]
    fn a_timer_started_again_moves_and_one_cancelled_is_gone() {
        let mut timers = Timers::default();
        timers.start(
            &station(),
            &timer("sleep"),
            1_000,
            Some(Stopping::default()),
        );
        timers.start(&station(), &timer("sleep"), 3_000, None);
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
        timers.start(
            &station(),
            &timer("sleep"),
            1_000,
            Some(Stopping::default()),
        );
        timers.start(&station(), &timer("sleep"), 2_000, None);
        assert_eq!(timers.run_out(2_000).0, [(station(), timer("sleep"), None)]);
        let mut restored = Timers::default();
        let record = Record {
            key: "hall/sleep".into(),
            value: br#"{"deadline-ms":5000}"#.to_vec(),
        };
        assert_eq!(restored.restore(vec![record]).0, Vec::<String>::new());
        assert_eq!(
            restored.run_out(5_000).0,
            [(station(), timer("sleep"), None)]
        );
    }

    /// A press starts again the timers that a press starts again, of its station only, and they say so after a
    /// restore (D134).
    #[test]
    fn a_press_moves_a_timer_from_the_last_press() {
        let mut timers = Timers::default();
        let stop = Stopping {
            fade_ms: 5_000,
            again_ms: 600_000,
        };
        timers.start(&station(), &timer("sleep"), 600_000, Some(stop));
        timers.start(
            &station(),
            &timer("plain"),
            600_000,
            Some(Stopping::default()),
        );
        let other: ConfigKey = "attic".parse().unwrap();
        timers.start(&other, &timer("sleep"), 600_000, Some(stop));
        let moved = timers.pressed(&station(), 100_000);
        assert_eq!(moved.len(), 1);
        let (moved, deadline_ms, Write::Put { key, value, .. }) = &moved[0] else {
            unreachable!()
        };
        assert_eq!((moved, *deadline_ms), (&timer("sleep"), 700_000));
        let mut restored = Timers::default();
        let record = Record {
            key: key.clone(),
            value: value.clone(),
        };
        assert_eq!(restored.restore(vec![record]).0, Vec::<String>::new());
        assert_eq!(
            restored.run_out(700_000).0,
            [(station(), timer("sleep"), Some(stop))]
        );
    }

    /// An overrun is kept, read back and forgotten (D132).
    #[test]
    fn an_overrun_survives_a_restore() {
        let mut timers = Timers::default();
        let rule: ConfigKey = "story-time".parse().unwrap();
        let Write::Put { key, value, .. } = timers.start_overrun(&station(), &rule, 9_000) else {
            unreachable!()
        };
        assert_eq!(key, "hall story-time");
        let mut restored = Timers::default();
        let unread = restored.restore_overruns(vec![
            Record { key, value },
            Record {
                key: "hall".into(),
                value: b"1".to_vec(),
            },
        ]);
        assert_eq!(unread, ["hall"]);
        assert_eq!(restored.overrun(&station(), &rule), Some(9_000));
        assert_eq!(restored.overrunning(&station()), vec![rule.clone()]);
        assert!(restored.end_overrun(&station(), &rule).is_some());
        assert!(restored.end_overrun(&station(), &rule).is_none());
    }
}
