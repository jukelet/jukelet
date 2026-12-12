//! Keeping history only as long as the household says (ADR 0017, F-STAT-5).
//!
//! At the start the node names, among the profiles with a history, each of the household's whose journal holds
//! entries that the store does not name yet, as one recorded before profiles were named. Once it knows the household
//! date, and every [`TRIM_EVERY`] it runs after that,
//! it trims each named history to what `household.retention.detail` keeps, in bounded steps, one at each tick. A
//! history of a profile the configuration no longer has is trimmed too, and its name goes once it is empty.

use super::Node;
use crate::history::trim::{self, TRIM_EVERY};
use jukelet_core::Input;
use jukelet_core::history as recorded;
use jukelet_core::storage::Write;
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

    /// What keeping history does at a tick: a step of the trim under way or due.
    pub(super) fn keep_history(&mut self) {
        self.trim_history();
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
}
