//! Keeping history only as long as the household says, and purging what a person deleted of it (ADR 0017, ADR 0040,
//! F-STAT-5, NF-PRIV-1).
//!
//! At the start the node names, among the profiles with a history, each of the household's whose journal holds
//! entries that the store does not name yet, as one recorded before profiles were named; then, while a purge is owed,
//! it purges before it takes presses. Once it knows the household date, and every [`TRIM_EVERY`] it runs after that,
//! it trims each named history to what `household.retention.detail` keeps, in bounded steps, one at each tick. A
//! history of a profile the configuration no longer has is trimmed too, and its name goes once it is empty.
//!
//! A deletion that a person asked for owes a purge. The node purges on its own connection, which holds its thread for
//! a time that grows with the database, so it waits until nothing sounds and no key moved for [`QUIET_BEFORE_PURGE`];
//! a database larger than [`PURGE_WHILE_RUNNING`] waits for the next start. A purge that another program held, as a
//! backup being taken, or that failed, as for want of room on the disk, is tried again after [`PURGE_AGAIN`], and the
//! log says each once. Retention does not purge, since a purge writes the whole database again.
//!
//! A purge that stopped before it ended, as when the system stopped the node for want of memory, would stop the next
//! start the same way, and the node would never run: it is not tried at that start, but once the node has run for
//! [`PURGE_AGAIN`] and is idle, and the start after that tries again. `node.overview` says what a purge owed waits for.

use super::Node;
use crate::history::trim::{
    self, Owed, PURGE_AGAIN, PURGE_KEY, PURGE_OWED, PURGE_UNFINISHED, PURGE_WHILE_RUNNING,
    QUIET_BEFORE_PURGE, TRIM_EVERY,
};
use jukelet_core::Input;
use jukelet_core::SessionState;
use jukelet_core::history as recorded;
use jukelet_core::storage::{Purge, Write};
use jukelet_domain::id::ConfigKey;
use std::collections::BTreeSet;

impl Node {
    /// Names each of the household's profiles whose journal of history holds entries and that the store does not name,
    /// before the core reads the names: a history recorded before the recorder named profiles.
    pub(super) fn name_histories(&mut self) {
        let named: BTreeSet<ConfigKey> = match trim::profiles(&*self.store) {
            Ok(named) => named.into_iter().collect(),
            Err(error) => {
                self.log.push(format!(
                    "the profiles with a history cannot be read: {error}; a history recorded before profiles were \
                     named is trimmed only once it is named"
                ));
                return;
            }
        };
        let household = self.core.household_profile().key.clone();
        let profiles = (self.config.profiles.keys().cloned()).chain([household]);
        let mut writes = Vec::new();
        for profile in profiles.filter(|profile| !named.contains(profile)) {
            match self.store.last(&recorded::journal(&profile)) {
                Ok(0) => {}
                Ok(_) => writes.push(Write::Put {
                    collection: recorded::PROFILES.into(),
                    key: profile.to_string(),
                    value: Vec::new(),
                }),
                Err(error) => self.log.push(format!(
                    "whether a profile has a history cannot be read: {error}"
                )),
            }
        }
        if !writes.is_empty()
            && let Err(error) = self.store.apply(writes)
        {
            self.log.push(format!(
                "the profiles with a history cannot be named: {error}; a history recorded before profiles were \
                 named is trimmed only once it is named"
            ));
        }
    }

    /// Purges at the start, before the node takes presses, while a purge is owed, unless the last one stopped before
    /// it ended.
    pub(super) fn purge_at_start(&mut self) {
        match self.store.get(PURGE_OWED, PURGE_KEY) {
            Ok(Some(_)) => {
                self.keeping.owed = Some(Owed::default());
                if let Ok(Some(_)) = self.store.get(PURGE_OWED, PURGE_UNFINISHED) {
                    // The start after this one tries again before it takes presses.
                    let _ = self.store.apply(vec![Write::Delete {
                        collection: PURGE_OWED.into(),
                        key: PURGE_UNFINISHED.into(),
                    }]);
                    let waiting = "an hour of running, as a purge stopped before it ended, as when the system \
                                   stopped the node for want of memory";
                    if let Some(owed) = &mut self.keeping.owed {
                        owed.not_before = self.running + PURGE_AGAIN;
                        owed.delayed = Some(waiting.into());
                    }
                    self.log.push(format!(
                        "the last purge of deleted history stopped before it ended; the node takes presses first and \
                         purges after {waiting}"
                    ));
                    return;
                }
                self.purge_now();
            }
            Ok(None) => {}
            Err(error) => {
                self.log.push(format!(
                    "whether a purge of deleted history is owed cannot be read: {error}; the node purges once it is \
                     idle"
                ));
                self.keeping.owed = Some(Owed::default());
            }
        }
    }

    /// What keeping history does at a tick: a step of the trim under way or due, and the purge owed once the node is
    /// idle.
    pub(super) fn keep_history(&mut self) {
        self.trim_history();
        self.purge_when_idle();
    }

    /// A key moved now: the node is not idle.
    pub(super) fn key_moved(&mut self) {
        self.keeping.key_moved_at = self.running;
    }

    /// A deletion a person asked for was kept: a purge is owed, which the node makes once it is idle.
    pub(super) fn owe_purge(&mut self) {
        self.keeping.owed.get_or_insert_with(Owed::default);
    }

    /// What a purge owed waits for, for `node.overview`.
    pub(super) fn purge_owed(&self) -> Option<jukelet_api::node::PurgeOwed> {
        (self.keeping.owed.as_ref()).map(|owed| jukelet_api::node::PurgeOwed {
            waiting: owed.waiting(self.running),
        })
    }

    /// One step of trimming: the trim begins at the first tick at which the node knows the household date, and again
    /// every [`TRIM_EVERY`] after it began, and goes through the named histories a step a tick.
    fn trim_history(&mut self) {
        if self.keeping.trimming.is_none() {
            let due = (self.keeping.trimmed_at).is_none_or(|at| self.running >= at + TRIM_EVERY);
            let Some(today) = self.core.now().map(|now| now.date).filter(|_| due) else {
                return;
            };
            self.keeping.trimmed_at = Some(self.running);
            // Without a period, detail is kept only until totals are made of it; until the node makes totals, that
            // is the present date's.
            let first_kept =
                (self.config.history.detail).map_or(today, |period| period.first_kept(today));
            match trim::profiles(&*self.store) {
                Ok(profiles) => {
                    self.keeping.trimming = Some((first_kept, profiles));
                    self.keeping.trimmed = 0;
                }
                Err(error) => {
                    self.log.push(format!(
                        "the histories cannot be trimmed now: {error}; the node tries again in a day"
                    ));
                    return;
                }
            }
        }
        let Some((first_kept, profiles)) = &self.keeping.trimming else {
            return;
        };
        let first_kept = *first_kept;
        let Some(profile) = profiles.last().cloned() else {
            let trimmed = self.keeping.trimmed;
            self.keeping.trimming = None;
            if trimmed > 0 {
                self.log.push(format!(
                    "history that started before {first_kept} was erased, as the household keeps it: {trimmed} entries"
                ));
            }
            return;
        };
        let configured = self.core.profile(&profile).is_some();
        let trimmed = trim::trim(&*self.store, &profile, first_kept, configured)
            .and_then(|step| self.store.apply(step.writes.clone()).map(|_| step));
        match trimmed {
            Ok(step) => {
                self.keeping.trimmed += step.entries;
                if step.gone {
                    self.step(Input::HistoryErased {
                        profile,
                        from: None,
                        to: None,
                        gone: true,
                    });
                }
                if step.done
                    && let Some((_, profiles)) = &mut self.keeping.trimming
                {
                    profiles.pop();
                }
            }
            Err(error) => {
                self.keeping.trimming = None;
                self.log.push(format!(
                    "a history cannot be trimmed now: {error}; the node tries again in a day"
                ));
            }
        }
    }

    /// Purges when a purge is owed and due, and the node is idle: nothing sounds and no key moved for
    /// [`QUIET_BEFORE_PURGE`], and the database is no larger than [`PURGE_WHILE_RUNNING`].
    fn purge_when_idle(&mut self) {
        let Some(owed) = &self.keeping.owed else {
            return;
        };
        let quiet = self.running.saturating_sub(self.keeping.key_moved_at) >= QUIET_BEFORE_PURGE;
        if self.running < owed.not_before || !quiet || self.sounds() {
            return;
        }
        match self.store.size() {
            Ok(Some(size)) if size > PURGE_WHILE_RUNNING => {
                if let Some(owed) = &mut self.keeping.owed
                    && owed.large.is_none()
                {
                    owed.large = Some(size / (1024 * 1024));
                    self.log.push(format!(
                        "the state database is {} MiB, too large to purge while the node runs: what was deleted of \
                         the history is purged at the next start",
                        size / (1024 * 1024)
                    ));
                }
                return;
            }
            // A store that cannot say its size, as one in memory, has no file to write again.
            Ok(_) | Err(_) => {}
        }
        self.purge_now();
    }

    /// Purges the store, and takes the record of the purge owed away once it is done; one that is held or fails is
    /// tried again after [`PURGE_AGAIN`].
    fn purge_now(&mut self) {
        let unfinished = || Write::Delete {
            collection: PURGE_OWED.into(),
            key: PURGE_UNFINISHED.into(),
        };
        // Written before the purge begins: a purge that the system stops leaves it for the next start.
        let begun = self.store.apply(vec![Write::Put {
            collection: PURGE_OWED.into(),
            key: PURGE_UNFINISHED.into(),
            value: Vec::new(),
        }]);
        let purged = begun
            .and_then(|_| self.store.purge())
            .and_then(|purged| match purged {
                Purge::Done => (self.store)
                    .apply(vec![
                        Write::Delete {
                            collection: PURGE_OWED.into(),
                            key: PURGE_KEY.into(),
                        },
                        unfinished(),
                    ])
                    .map(|_| Purge::Done),
                Purge::Held => Ok(Purge::Held),
            });
        if !matches!(purged, Ok(Purge::Done)) {
            // The purge returned: it did not stop the node. A record that cannot be taken away now delays the purge
            // by one start.
            let _ = self.store.apply(vec![unfinished()]);
        }
        let again = self.running + PURGE_AGAIN;
        let Some(owed) = &mut self.keeping.owed else {
            return;
        };
        let said = match purged {
            Ok(Purge::Done) => {
                self.keeping.owed = None;
                Some("what was deleted of the history is purged from the state database".to_owned())
            }
            Ok(Purge::Held) => {
                owed.not_before = again;
                owed.delayed = Some(
                    "an hour, as another program held it: a backup or an export being taken".into(),
                );
                (!std::mem::replace(&mut owed.held_said, true)).then(|| {
                    "the purge of deleted history was held by another program reading the state database, as a \
                     backup being taken; the node tries again in an hour"
                        .to_owned()
                })
            }
            Err(error) => {
                owed.not_before = again;
                let why = match &error {
                    jukelet_core::storage::StoreError::Failed(why) => why.clone(),
                    other => other.to_string(),
                };
                owed.delayed = Some(format!("an hour, as it failed: {why}"));
                (!std::mem::replace(&mut owed.failed_said, true)).then(|| {
                    format!(
                        "the purge of deleted history failed: {error}; the node tries again in an hour"
                    )
                })
            }
        };
        if let Some(said) = said {
            self.log.push(said);
        }
    }

    /// Whether an output plays something of Jukelet's now, or is about to: a session that is not paused.
    fn sounds(&self) -> bool {
        (self.playing.keys()).any(|output| {
            (self.core.session(output)).is_some_and(|session| session.state != SessionState::Paused)
        })
    }
}
