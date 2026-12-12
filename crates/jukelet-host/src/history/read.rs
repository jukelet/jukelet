//! Reading a profile's history through the storage port: the plays of its journal, each start paired with its end by
//! their session, so that every host reads it alike, the browser's demo from memory too.
//!
//! A start's end comes later in the journal, after the starts of other sessions of the profile on other speakers. A
//! start without its end, as after a power cut, has lost it once the journal has a later start on the same speaker,
//! where one session plays at a time; the reading looks no further for it then.

use jukelet_api::history::{End, Origin, Play};
use jukelet_core::history::{self as recorded, Entry, What};
use jukelet_core::storage::{Store, StoreError};
use jukelet_core::time::Date;
use jukelet_domain::id::{ConfigKey, RecordId};
use std::collections::BTreeMap;

/// How many plays one answer gives at most.
pub(crate) const PLAYS_AT_ONCE: usize = 100;

/// How many entries of the journal are read from the store at once.
const READ_AT_ONCE: usize = 200;

/// The household dates a play must have started on, both ends in the period; none for any date.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Period {
    pub(crate) from: Option<Date>,
    pub(crate) to: Option<Date>,
}

impl Period {
    /// The period between two household dates as a query writes them (`2026-12-03`), either left out; the name of the
    /// first that is not a date otherwise, with what it says.
    pub(crate) fn of<'a>(
        from: Option<&'a str>,
        to: Option<&'a str>,
    ) -> Result<Self, (&'static str, &'a str)> {
        let date = |name, written: Option<&'a str>| match written {
            None => Ok(None),
            Some(written) => written.parse().map(Some).map_err(|()| (name, written)),
        };
        Ok(Self {
            from: date("from", from)?,
            to: date("to", to)?,
        })
    }

    /// Whether a play that started on `date` is in the period. One from before the node read a clock has no date and
    /// is only in the period of every date.
    fn holds(&self, date: Option<&str>) -> bool {
        if self.from.is_none() && self.to.is_none() {
            return true;
        }
        let Some(date) = date.and_then(|date| date.parse::<Date>().ok()) else {
            return false;
        };
        self.from.is_none_or(|from| from <= date) && self.to.is_none_or(|to| date <= to)
    }
}

/// What a reading found.
#[derive(Debug, Default)]
pub(crate) struct Plays {
    pub(crate) plays: Vec<Play>,
    /// The position of the last start given, where the history may have more.
    pub(crate) more_after: Option<u64>,
    /// What could not be read, for the node's log.
    pub(crate) unreadable: Vec<String>,
}

/// The plays of `profile` in `period` whose start comes after the position `after`, oldest first, at most
/// [`PLAYS_AT_ONCE`]. `utc` writes a time of the time service as the API writes it.
pub(crate) fn plays(
    store: &dyn Store,
    profile: &ConfigKey,
    period: Period,
    after: Option<u64>,
    utc: impl Fn(u64) -> String,
) -> Result<Plays, StoreError> {
    let journal = recorded::journal(profile);
    let mut found = Plays::default();
    // The plays given whose end has not been read yet, by their session.
    let mut open: BTreeMap<RecordId, usize> = BTreeMap::new();
    let mut from = after.map_or(1, |after| after.saturating_add(1));
    'reading: loop {
        let read = store.read(&journal, from, READ_AT_ONCE)?;
        for stored in &read {
            from = stored.position.saturating_add(1);
            let entry: Entry = match serde_json::from_slice(&stored.entry) {
                Ok(entry) => entry,
                Err(error) => {
                    found.unreadable.push(format!(
                        "the entry {} of the history of {profile} cannot be read: {error}",
                        stored.position
                    ));
                    continue;
                }
            };
            match entry.what {
                What::Started {
                    item,
                    title,
                    output,
                    station,
                    origin,
                    date,
                    ..
                } => {
                    // One session plays on a speaker at a time: one still open there has lost its end.
                    open.retain(|_, index| found.plays[*index].output != output);
                    if found.more_after.is_some() || !period.holds(date.as_deref()) {
                        continue;
                    }
                    open.insert(entry.session, found.plays.len());
                    found.plays.push(Play {
                        position: stored.position,
                        session: entry.session.to_string(),
                        item,
                        title,
                        output,
                        station,
                        origin: match origin {
                            recorded::Origin::Device => Origin::Device,
                            recorded::Origin::Remote => Origin::Remote,
                            recorded::Origin::Rule(rule) => Origin::Rule { rule },
                            recorded::Origin::Queue => Origin::Queue,
                        },
                        started: entry.at.map(&utc),
                        confidence: entry.confidence.map(confidence),
                        date,
                        end: None,
                    });
                    if found.plays.len() == PLAYS_AT_ONCE {
                        found.more_after = Some(stored.position);
                    }
                }
                What::Ended { heard_ms, finished } => {
                    if let Some(index) = open.remove(&entry.session) {
                        found.plays[index].end = Some(End {
                            at: entry.at.map(&utc),
                            heard_ms,
                            finished,
                        });
                    }
                }
            }
            // A full answer reads on only for the ends of its plays.
            if found.more_after.is_some() && open.is_empty() {
                break 'reading;
            }
        }
        if read.len() < READ_AT_ONCE {
            break;
        }
    }
    Ok(found)
}

fn confidence(confidence: jukelet_core::time::Confidence) -> jukelet_api::rules::Confidence {
    match confidence {
        jukelet_core::time::Confidence::Trusted => jukelet_api::rules::Confidence::Trusted,
        jukelet_core::time::Confidence::Uncertain => jukelet_api::rules::Confidence::Uncertain,
    }
}
