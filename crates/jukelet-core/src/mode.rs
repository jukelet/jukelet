//! Modes (F-PRF-13, ADR 0013, row B5 of 0.3): named overlays on a station, which say what applies there for a while
//! without changing who listens.
//!
//! A mode has the screens its station shows while it is active, behaviour values at rung 10 of the cascade (ADR 0010)
//! and rules of its own, which bind only where it is active (D157). A station has at most one active mode: a rule's
//! `mode.start` or the API starts one in place of the one before, and `mode.stop`, the API or its end stops it (D158).
//! The active profile, its counters and its progress stay as they are: a mode starts and ends no session and resets no
//! count.
//!
//! The active mode of every station is kept in the store under the station's key with its end, so that it survives a
//! restart: a mode whose end has passed meanwhile ends when the time service reports the time again.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use jukelet_domain::id::ConfigKey;
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps the active modes, under the key of their station.
pub const COLLECTION: &str = "modes";

/// A mode, as the configuration sets it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    pub key: ConfigKey,
    /// Its name as people read it.
    pub name: String,
    /// The screens a station shows while the mode is active there, the first of them its home; none for the screens
    /// of the station's active profile (D157).
    pub screens: Vec<ConfigKey>,
}

/// The mode active on a station, and when it ends by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) struct Active {
    pub(crate) mode: ConfigKey,
    /// When it ends, in milliseconds since 1970 in UTC, as the time service reports the time; nothing for when it is
    /// stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) until_ms: Option<u64>,
}

/// The modes active on the stations, by the station's key.
#[derive(Debug, Clone, Default)]
pub(crate) struct Modes {
    active: BTreeMap<ConfigKey, Active>,
}

impl Modes {
    /// The mode active on the station, if one is.
    pub(crate) fn active(&self, station: &ConfigKey) -> Option<&ConfigKey> {
        self.active.get(station).map(|active| &active.mode)
    }

    /// The mode active on the station with its end, if one is.
    pub(crate) fn of(&self, station: &ConfigKey) -> Option<&Active> {
        self.active.get(station)
    }

    /// The mode becomes the station's active one until `until_ms`, in place of the one before, which is returned.
    /// Returns also the write that keeps it.
    pub(crate) fn start(
        &mut self,
        station: &ConfigKey,
        mode: ConfigKey,
        until_ms: Option<u64>,
    ) -> (Option<ConfigKey>, Write) {
        let active = Active { mode, until_ms };
        let write = put(station, &active);
        let before = self.active.insert(station.clone(), active);
        (before.map(|before| before.mode), write)
    }

    /// The station's active mode ends: returns it, and the write that forgets it; nothing if none is active.
    pub(crate) fn stop(&mut self, station: &ConfigKey) -> Option<(ConfigKey, Write)> {
        let active = self.active.remove(station)?;
        let write = Write::Delete {
            collection: COLLECTION.into(),
            key: station.to_string(),
        };
        Some((active.mode, write))
    }

    /// The stations whose active modes end by `now_ms`, in the order of their ends.
    pub(crate) fn ending(&self, now_ms: u64) -> Vec<ConfigKey> {
        let mut ending: Vec<(u64, &ConfigKey)> = (self.active.iter())
            .filter_map(|(station, active)| Some((active.until_ms?, station)))
            .filter(|(until_ms, _)| *until_ms <= now_ms)
            .collect();
        ending.sort();
        ending
            .into_iter()
            .map(|(_, station)| station.clone())
            .collect()
    }

    /// The stations with an active mode.
    pub(crate) fn stations(&self) -> Vec<ConfigKey> {
        self.active.keys().cloned().collect()
    }

    /// The active modes as the store has them; returns the keys of the records it could not read, which are passed
    /// over.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let station = record.key.parse::<ConfigKey>().ok();
            let active = serde_json::from_slice::<Active>(&record.value).ok();
            match station.zip(active) {
                Some((station, active)) => {
                    self.active.insert(station, active);
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn put(station: &ConfigKey, active: &Active) -> Write {
    Write::Put {
        collection: COLLECTION.into(),
        key: station.to_string(),
        value: serde_json::to_vec(active).expect("a mode is written as JSON"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn key(text: &str) -> ConfigKey {
        text.parse().unwrap()
    }

    fn records(writes: Vec<Write>) -> Vec<Record> {
        (writes.into_iter())
            .filter_map(|write| match write {
                Write::Put { key, value, .. } => Some(Record { key, value }),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_mode_started_again_replaces_the_one_before_and_survives_a_restore() {
        let mut modes = Modes::default();
        let (before, _) = modes.start(&key("mia"), key("evening"), None);
        assert_eq!(before, None);
        let (before, write) = modes.start(&key("mia"), key("night"), Some(5_000));
        assert_eq!(before, Some(key("evening")));
        let mut restored = Modes::default();
        assert!(restored.restore(records(vec![write])).is_empty());
        assert_eq!(restored.active(&key("mia")), Some(&key("night")));
        assert_eq!(restored.ending(4_999), Vec::<ConfigKey>::new());
        assert_eq!(restored.ending(5_000), vec![key("mia")]);
    }

    #[test]
    fn a_stopped_mode_is_forgotten_and_a_record_not_read_is_named() {
        let mut modes = Modes::default();
        modes.start(&key("mia"), key("evening"), None);
        let (mode, write) = modes.stop(&key("mia")).unwrap();
        assert_eq!(mode, key("evening"));
        assert!(matches!(write, Write::Delete { .. }));
        assert_eq!(modes.stop(&key("mia")), None);
        let unread = modes.restore(vec![Record {
            key: "mia".into(),
            value: b"{}".to_vec(),
        }]);
        assert_eq!(unread, vec![String::from("mia")]);
        assert_eq!(modes.active(&key("mia")), None);
    }
}
