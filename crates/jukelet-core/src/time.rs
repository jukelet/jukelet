//! The time service (ADR 0018, NF-OFF-4, S-27): the only clock of the core, which reports the time with a
//! confidence and keeps the household's date.
//!
//! The core has no clock. The host reads its own and gives the reading as [`Reading`]: the system's time, whether
//! the system says it is synchronised (source 1 of ADR 0018), the offset of the household's time zone at that time,
//! and how long the node has been running by a clock that never jumps. Tests give readings of their own, so that
//! they set the clock.
//!
//! - The time is *trusted* when the system says its clock is synchronised, and *uncertain* otherwise. A time plugin
//!   and a hardware clock, sources 2 and 3, come later (D44 of the plan of 0.3).
//! - The service never reports a time earlier than one it reported before, also across a restart: it keeps the last
//!   known time in the store every [`KEEP_EVERY`] of running time, at shutdown, and whenever the confidence or the
//!   date changes, and on start takes the later of the kept time and the system's (source 4).
//! - While the time is uncertain it moves on by running time alone, whatever the system's clock does; a trusted
//!   time that is behind the reported one holds it until it catches up.
//! - The one exception (ADR 0033): while the service has never had a trusted time, neither since it started nor in
//!   the time it kept, a trusted time that is earlier than the reported one replaces it, and the household date
//!   becomes its date. A clock set far ahead, with nothing better at start, is thus corrected at the first
//!   synchronisation. From then on the time is trusted or moved on from a trusted one, and never goes back.
//! - The **household date** only moves forward, but for that exception. With a trusted time it is the date of that
//!   time in the household's zone. With an uncertain time it is counted from the last trusted or kept time by
//!   running time, so that a restart never opens a new day by itself: a daily limit holds across a power cut, and
//!   when a trusted time returns with a later date, the date moves on once.
//!
//! A restriction tied to a time of day, a schedule and a counter's window read the time and the date from here, as
//! the rule engine of ADR 0009 comes.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use serde::{Deserialize, Serialize};

use crate::storage::{Record, Write};

/// The collection that keeps the last known time, in the one record [`KEY`].
pub const COLLECTION: &str = "time";

/// The key of the record of the last known time.
pub const KEY: &str = "clock";

/// How much running time goes by between two writes of the last known time: after a power cut the node starts at
/// most this much behind the time it had. One small record a minute is far inside the write budget of the state store
/// (`docs/architecture/performance-budgets.md`).
pub const KEEP_EVERY: u64 = 60_000;

const DAY_MS: i64 = 86_400_000;

/// The first and the last day a [`Date`] can be: 0000-01-01 and 9999-12-31, the years ISO 8601 writes with four
/// digits. A day outside them is taken as the nearest of them, so that no arithmetic of the calendar overflows.
pub const FIRST_DAY: i32 = -719_528;
pub const LAST_DAY: i32 = 2_932_896;

/// What the host's clock said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// How long the node has been running, in milliseconds, by a clock that never jumps or goes back.
    pub running_ms: u64,
    /// The system's time, in milliseconds since 1970-01-01 00:00 UTC.
    pub unix_ms: u64,
    /// Whether the system says its clock is synchronised, so that the time is trusted.
    pub synchronised: bool,
    /// How far the household's time zone is ahead of UTC at that time, in seconds.
    pub offset_s: i32,
}

/// How far the time can be relied on (ADR 0018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    /// The time comes from a synchronised clock.
    Trusted,
    /// The time is the last known one moved on by running time, or a clock that is not synchronised.
    Uncertain,
}

/// A day of the household's calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    /// Days since 1970-01-01.
    days: i32,
}

impl Date {
    /// The day that is this many days after 1970-01-01, within [`FIRST_DAY`] and [`LAST_DAY`].
    pub const fn from_days(days: i32) -> Self {
        let days = if days < FIRST_DAY {
            FIRST_DAY
        } else if days > LAST_DAY {
            LAST_DAY
        } else {
            days
        };
        Self { days }
    }

    /// The days since 1970-01-01.
    pub const fn days(self) -> i32 {
        self.days
    }

    /// The day of a calendar date, if it is one of the years 0 to 9999.
    pub fn from_ymd(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(0..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || day == 0
            || day > days_in_month(year, month)
        {
            return None;
        }
        Some(Self {
            days: days_from_civil(year, month, day),
        })
    }

    /// The year, month and day, by the proleptic Gregorian calendar.
    pub fn ymd(self) -> (i32, u8, u8) {
        civil_from_days(self.days)
    }

    /// The day of the time `unix_ms` at `offset_s` from UTC.
    fn of(unix_ms: i64, offset_s: i32) -> Self {
        let local = unix_ms.saturating_add(i64::from(offset_s) * 1000);
        let days = local
            .div_euclid(DAY_MS)
            .clamp(i64::from(FIRST_DAY), i64::from(LAST_DAY));
        Self::from_days(i32::try_from(days).unwrap_or(LAST_DAY))
    }
}

impl fmt::Display for Date {
    /// As ISO 8601 writes it: `2026-12-03`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

impl core::str::FromStr for Date {
    type Err = ();

    /// Reads `2026-12-03`.
    fn from_str(text: &str) -> Result<Self, ()> {
        let mut parts = text.splitn(3, '-');
        let year = parts.next().and_then(|part| part.parse().ok()).ok_or(())?;
        let month = parts.next().and_then(|part| part.parse().ok()).ok_or(())?;
        let day = parts.next().and_then(|part| part.parse().ok()).ok_or(())?;
        Self::from_ymd(year, month, day).ok_or(())
    }
}

/// What the time service says now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// The time, in milliseconds since 1970-01-01 00:00 UTC.
    pub unix_ms: u64,
    pub confidence: Confidence,
    /// How far the household's time zone is ahead of UTC, in seconds.
    pub offset_s: i32,
    /// The household date.
    pub date: Date,
}

/// What changed with a reading or a restore, for the events of the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Changes {
    /// The confidence, if it is new: the first one, or another than before.
    pub(crate) confidence: Option<Confidence>,
    /// How far the time went back, in milliseconds, when a trusted time replaced an uncertain one that was ahead of
    /// it (ADR 0033).
    pub(crate) back_ms: Option<u64>,
    /// Whether the time that went back was counted from a trusted one, so that it went back no further than that time
    /// moved on by running time and the household date stayed; otherwise it was never trusted.
    pub(crate) since_trusted: bool,
    /// The household date, if it changed: it moved on, or went back with the time.
    pub(crate) date: Option<Date>,
}

/// The record of the last known time, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kept {
    /// The time the service reported.
    unix_ms: u64,
    /// The time the household date is counted from: the last trusted time moved on by running time.
    counted_ms: u64,
    /// The household date, as `2026-12-03`.
    date: String,
    /// Whether `counted-ms` is a trusted time moved on by running time, which no later time goes below (ADR 0033). A
    /// record written before this was kept has none, and is taken as trusted: nothing says that its time was never
    /// trusted, and a time taken as trusted only holds a limit, as ADR 0018 wants of a doubt.
    #[serde(default = "trusted_by_default")]
    trusted: bool,
}

fn trusted_by_default() -> bool {
    true
}

/// The last known time, from the store or from the last reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Last {
    /// The reported time.
    unix_ms: u64,
    /// The time the uncertain date is counted from.
    counted_ms: u64,
    /// Whether `counted_ms` is a trusted time moved on by running time, which no later time goes below (ADR 0033).
    trusted: bool,
}

/// The time service.
#[derive(Debug, Clone, Default)]
pub(crate) struct Clock {
    /// What the service knows, from the last reading; nothing before the first.
    known: Option<Known>,
    /// The last known time as the store kept it, until the first reading takes it.
    kept: Option<Last>,
    /// The household date as the store kept it, which a first reading never goes behind.
    date: Option<Date>,
    /// Running time since the last known time was written.
    unwritten: u64,
}

#[derive(Debug, Clone, Copy)]
struct Known {
    /// The reported time, the time the uncertain date is counted from, and whether it was ever trusted.
    last: Last,
    /// The running time of the reading.
    running_ms: u64,
    confidence: Confidence,
    offset_s: i32,
}

/// What a reading comes to.
#[derive(Debug, Clone, Copy)]
struct Times {
    /// The time to report, the time the date is counted from, and whether it was ever trusted.
    last: Last,
    /// The running time since the last reading.
    ran: u64,
    /// How far the time went back, when a trusted time replaced an uncertain one ahead of it.
    back_ms: Option<u64>,
    /// Whether the time the date is counted from was a trusted one before this reading.
    since_trusted: bool,
}

impl Clock {
    /// What the service says now: nothing before the first reading.
    pub(crate) fn now(&self) -> Option<Now> {
        let known = self.known?;
        Some(Now {
            unix_ms: known.last.unix_ms,
            confidence: known.confidence,
            offset_s: known.offset_s,
            date: self.date?,
        })
    }

    /// The last trusted time moved on by running time, in milliseconds since 1970 in UTC, if the service ever had a
    /// trusted time, since it started or in the time it kept: while the time is uncertain, the time it would not go
    /// below when a trusted one comes, and which a reported time ahead of it may be wrong about.
    pub(crate) fn trusted_ms(&self) -> Option<u64> {
        let last = match (self.known, self.kept) {
            (Some(known), _) => known.last,
            (None, kept) => kept?,
        };
        last.trusted.then_some(last.counted_ms)
    }

    /// The time the service would report for this reading, whatever its offset: the host takes the offset of the
    /// household's zone at this time, not at the system's, which may be far from it while the time is uncertain.
    pub(crate) fn time_for(&self, reading: &Reading) -> u64 {
        self.times(reading).last.unix_ms
    }

    /// What a reading comes to: the time to report, the time the date is counted from, the running time since the
    /// last reading, and how far the time went back.
    fn times(&self, reading: &Reading) -> Times {
        let confidence = confidence(reading);
        // The time the service would report without the reading's time (the reported one moved on by running time,
        // or on start the kept one), the time no reading may take it below, the time the date is counted from,
        // whether that one is a trusted time, whether the last reading was trusted, and the running time since it.
        let (moved, floor, counted_ms, trusted, held, ran) = match (self.known, self.kept) {
            (Some(known), _) => {
                // A host whose running time went back (it should not) counts no time rather than a lot.
                let ran = reading.running_ms.saturating_sub(known.running_ms);
                let last = known.last;
                (
                    last.unix_ms.saturating_add(ran),
                    last.unix_ms,
                    last.counted_ms.saturating_add(ran),
                    last.trusted,
                    known.confidence == Confidence::Trusted,
                    ran,
                )
            }
            (None, Some(kept)) => (
                kept.unix_ms,
                kept.unix_ms,
                kept.counted_ms,
                kept.trusted,
                false,
                0,
            ),
            (None, None) => (
                reading.unix_ms,
                reading.unix_ms,
                reading.unix_ms,
                false,
                false,
                0,
            ),
        };
        let (unix_ms, back_ms) = match confidence {
            // After an uncertain time, a trusted time never goes below the last trusted time moved on by running
            // time, if there was one: a clock set back cannot open a new day. Earlier than the reported time, it
            // replaces it (ADR 0033).
            Confidence::Trusted if !held => {
                let to = match trusted {
                    true => reading.unix_ms.max(counted_ms),
                    false => reading.unix_ms,
                };
                match to < floor {
                    true => (to, Some(moved.saturating_sub(to))),
                    false => (to, None),
                }
            }
            // A trusted time behind the trusted one reported before holds it until it catches up.
            Confidence::Trusted => (reading.unix_ms.max(floor), None),
            Confidence::Uncertain if self.known.is_some() => (moved, None),
            // On start the later of the kept time and the system's; the date is counted from the kept time.
            Confidence::Uncertain => (reading.unix_ms.max(floor), None),
        };
        let counted_ms = match confidence {
            Confidence::Trusted => unix_ms,
            Confidence::Uncertain => counted_ms,
        };
        Times {
            last: Last {
                unix_ms,
                counted_ms,
                trusted: trusted || confidence == Confidence::Trusted,
            },
            ran,
            back_ms,
            since_trusted: trusted,
        }
    }

    /// Takes a reading of the host's clock. Returns what changed, and the write that keeps the last known time when
    /// it is due.
    pub(crate) fn read(&mut self, reading: Reading) -> (Changes, Option<Write>) {
        let confidence = confidence(&reading);
        let Times {
            last,
            ran,
            back_ms,
            since_trusted,
        } = self.times(&reading);
        self.kept = None;
        let candidate = Date::of(
            i64::try_from(last.counted_ms).unwrap_or(i64::MAX),
            reading.offset_s,
        );
        // The date goes back only with a time that was never trusted, to the date of the trusted time (ADR 0033);
        // one counted from a trusted time keeps its date.
        let date = match self.date {
            Some(_) if back_ms.is_some() && !since_trusted => candidate,
            Some(date) => date.max(candidate),
            None => candidate,
        };
        let changes = Changes {
            confidence: (self.known.map(|known| known.confidence) != Some(confidence))
                .then_some(confidence),
            back_ms,
            since_trusted: back_ms.is_some() && since_trusted,
            date: (self.date != Some(date)).then_some(date),
        };
        self.known = Some(Known {
            last,
            running_ms: reading.running_ms,
            confidence,
            offset_s: reading.offset_s,
        });
        self.date = Some(date);
        self.unwritten = self.unwritten.saturating_add(ran);
        let due = self.unwritten >= KEEP_EVERY
            || changes.confidence.is_some()
            || changes.back_ms.is_some()
            || changes.date.is_some();
        (changes, due.then(|| self.keep()).flatten())
    }

    /// The write that keeps the last known time now, as at shutdown; nothing before the first reading.
    pub(crate) fn keep(&mut self) -> Option<Write> {
        let known = self.known?;
        let kept = Kept {
            unix_ms: known.last.unix_ms,
            counted_ms: known.last.counted_ms,
            date: self.date?.to_string(),
            trusted: known.last.trusted,
        };
        self.unwritten = 0;
        Some(Write::Put {
            collection: COLLECTION.into(),
            key: KEY.into(),
            value: serde_json::to_vec(&kept).expect("the last known time is written as JSON"),
        })
    }

    /// Takes the record the store kept. A record that cannot be read is passed over and named in the result.
    pub(crate) fn restore(&mut self, records: Vec<Record>) -> Vec<String> {
        let mut unread = Vec::new();
        for record in records {
            let read = (record.key == KEY)
                .then(|| serde_json::from_slice::<Kept>(&record.value).ok())
                .flatten()
                .and_then(|kept| {
                    let date = kept.date.parse::<Date>().ok()?;
                    Some((kept, date))
                });
            match read {
                Some((kept, date)) => {
                    let last = Last {
                        unix_ms: kept.unix_ms,
                        counted_ms: kept.counted_ms,
                        trusted: kept.trusted,
                    };
                    match &mut self.known {
                        // A time that was never trusted gives way to one that was, as it would to a trusted reading
                        // (ADR 0033).
                        Some(known) if known.last.trusted && !last.trusted => continue,
                        // A trusted record after readings that were never trusted: the date is counted from it, and
                        // the household date is its own, as on a start from it; the reported time still never goes
                        // back until a trusted reading comes.
                        Some(known) if last.trusted && !known.last.trusted => {
                            known.last = Last {
                                unix_ms: known.last.unix_ms.max(last.unix_ms),
                                ..last
                            };
                            self.date = Some(date);
                            continue;
                        }
                        // A record that comes after the first reading still keeps the time from going back.
                        Some(known) => {
                            known.last = Last {
                                unix_ms: known.last.unix_ms.max(last.unix_ms),
                                counted_ms: known.last.counted_ms.max(last.counted_ms),
                                trusted: known.last.trusted,
                            };
                        }
                        None => self.kept = Some(last),
                    }
                    self.date = Some(self.date.map_or(date, |known| known.max(date)));
                }
                None => unread.push(record.key),
            }
        }
        unread
    }
}

fn confidence(reading: &Reading) -> Confidence {
    match reading.synchronised {
        true => Confidence::Trusted,
        false => Confidence::Uncertain,
    }
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// The two conversions below are Howard Hinnant's `days_from_civil` and `civil_from_days`
// (https://howardhinnant.github.io/date_algorithms.html), which are in the public domain.

fn days_from_civil(year: i32, month: u8, day: u8) -> i32 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i32::from(month);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i32::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i32) -> (i32, u8, u8) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u8;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u8;
    let year = year_of_era + era * 400 + i32::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const HOUR: u64 = 3_600_000;
    /// 2026-12-03 12:00 UTC.
    const NOON: u64 = 1_796_299_200_000;

    fn reading(running_ms: u64, unix_ms: u64, synchronised: bool) -> Reading {
        Reading {
            running_ms,
            unix_ms,
            synchronised,
            offset_s: 3600,
        }
    }

    #[test]
    fn dates_go_to_and_from_the_calendar() {
        assert_eq!(Date::from_ymd(1970, 1, 1), Some(Date::from_days(0)));
        for (text, days) in [
            ("2000-02-29", 11_016),
            ("2026-12-03", 20_790),
            ("1969-12-31", -1),
        ] {
            let date: Date = text.parse().unwrap();
            assert_eq!(date.days(), days, "{text}");
            assert_eq!(date.to_string(), text);
        }
        assert!("2026-02-29".parse::<Date>().is_err());
        assert_eq!(Date::from_ymd(0, 1, 1), Some(Date::from_days(FIRST_DAY)));
        assert_eq!(
            Date::from_ymd(9999, 12, 31),
            Some(Date::from_days(LAST_DAY))
        );
        assert!("9999999-01-01".parse::<Date>().is_err());
        // A time far outside the calendar is the nearest day of it, and is written without overflowing.
        assert_eq!(Date::of(i64::MAX, i32::MAX).to_string(), "9999-12-31");
        assert_eq!(Date::of(i64::MIN, i32::MIN).to_string(), "0000-01-01");
        assert_eq!(Date::from_days(i32::MAX).to_string(), "9999-12-31");
        assert!("2026-13-01".parse::<Date>().is_err());
        assert_eq!(Date::of(NOON as i64, 0).to_string(), "2026-12-03");
        // 23:30 UTC is already the next day an hour ahead of UTC.
        assert_eq!(
            Date::of((NOON + 11 * HOUR + HOUR / 2) as i64, 3600).to_string(),
            "2026-12-04"
        );
    }

    #[test]
    fn a_synchronised_clock_is_trusted_and_its_date_is_the_household_date() {
        let mut clock = Clock::default();
        let (changes, write) = clock.read(reading(0, NOON, true));
        assert_eq!(changes.confidence, Some(Confidence::Trusted));
        assert_eq!(
            changes.date.map(|date| date.to_string()).as_deref(),
            Some("2026-12-03")
        );
        assert!(write.is_some());
        let now = clock.now().unwrap();
        assert_eq!(
            (now.unix_ms, now.confidence, now.offset_s),
            (NOON, Confidence::Trusted, 3600)
        );
    }

    #[test]
    fn the_time_never_goes_back_and_an_uncertain_time_moves_by_running_time() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON, true));
        // The trusted clock went back a minute: the time holds.
        clock.read(reading(1000, NOON - 60_000, true));
        assert_eq!(clock.now().unwrap().unix_ms, NOON);
        // Not synchronised, and the system's clock jumped a day ahead: the time moves by running time only.
        let (changes, _) = clock.read(reading(11_000, NOON + 24 * HOUR, false));
        assert_eq!(changes.confidence, Some(Confidence::Uncertain));
        assert_eq!(changes.date, None);
        assert_eq!(clock.now().unwrap().unix_ms, NOON + 10_000);
    }

    #[test]
    fn the_last_known_time_is_written_every_minute_of_running_and_when_asked() {
        let mut clock = Clock::default();
        assert_eq!(clock.keep(), None);
        assert!(clock.read(reading(0, NOON, true)).1.is_some());
        assert!(clock.read(reading(30_000, NOON + 30_000, true)).1.is_none());
        assert!(
            clock
                .read(reading(KEEP_EVERY, NOON + KEEP_EVERY, true))
                .1
                .is_some()
        );
        assert!(
            clock
                .read(reading(KEEP_EVERY + 1, NOON + KEEP_EVERY + 1, true))
                .1
                .is_none()
        );
        let Some(Write::Put { value, .. }) = clock.keep() else {
            panic!("the time is known");
        };
        let kept: Kept = serde_json::from_slice(&value).unwrap();
        assert_eq!(kept.date, "2026-12-03");
    }

    /// S-27, its first criterion: a restart without a network and with a clock that is behind reports the time as
    /// uncertain and never earlier than the last recorded time.
    #[test]
    fn a_restart_with_a_clock_behind_is_uncertain_and_starts_at_the_kept_time() {
        let mut before = Clock::default();
        before.read(reading(0, NOON, true));
        let Some(Write::Put { key, value, .. }) = before.keep() else {
            panic!("the time is known");
        };

        let mut after = Clock::default();
        assert_eq!(
            after.restore(vec![Record { key, value }]),
            Vec::<String>::new()
        );
        // The host asks the time for the reading first, for the offset of its zone.
        assert_eq!(after.time_for(&reading(0, NOON - 24 * HOUR, false)), NOON);
        // A Raspberry Pi without a clock module starts at the time it last saved, a day behind.
        let (changes, _) = after.read(reading(0, NOON - 24 * HOUR, false));
        assert_eq!(changes.confidence, Some(Confidence::Uncertain));
        let now = after.now().unwrap();
        assert_eq!((now.unix_ms, now.confidence), (NOON, Confidence::Uncertain));
        assert_eq!(now.date.to_string(), "2026-12-03");
    }

    #[test]
    fn a_restart_never_opens_a_new_day_and_running_past_midnight_does() {
        let mut before = Clock::default();
        // 22:00 in the household, an hour ahead of UTC.
        before.read(reading(0, NOON + 9 * HOUR, true));
        let Some(Write::Put { key, value, .. }) = before.keep() else {
            panic!("the time is known");
        };
        let mut after = Clock::default();
        after.restore(vec![Record { key, value }]);
        // The clock is not synchronised and says it is two days later: the day does not change by a restart.
        after.read(reading(0, NOON + 48 * HOUR, false));
        assert_eq!(after.now().unwrap().date.to_string(), "2026-12-03");
        // Two hours of running take the counted time past midnight: the next day begins, once.
        let (changes, _) = after.read(reading(2 * HOUR, NOON + 50 * HOUR, false));
        assert_eq!(
            changes.date.map(|date| date.to_string()).as_deref(),
            Some("2026-12-04")
        );
        assert_eq!(
            after
                .read(reading(2 * HOUR + 1, NOON + 50 * HOUR, false))
                .0
                .date,
            None
        );
    }

    #[test]
    fn a_trusted_time_that_returns_with_a_later_date_moves_the_date_once() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON, false));
        let (changes, _) = clock.read(reading(1000, NOON + 24 * HOUR, true));
        assert_eq!(changes.confidence, Some(Confidence::Trusted));
        assert_eq!(
            changes.date.map(|date| date.to_string()).as_deref(),
            Some("2026-12-04")
        );
        assert_eq!(
            clock.read(reading(2000, NOON + 24 * HOUR + 1000, true)).0,
            Changes::default()
        );
    }

    #[test]
    fn the_household_date_never_goes_back() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON + 24 * HOUR, true));
        // A trusted clock set a day back: neither the time nor the date follows.
        let (changes, _) = clock.read(reading(1000, NOON, true));
        assert_eq!(changes.date, None);
        assert_eq!(clock.now().unwrap().date.to_string(), "2026-12-04");
    }

    #[test]
    fn a_record_that_cannot_be_read_is_named_and_one_after_a_reading_still_holds_the_time() {
        let mut clock = Clock::default();
        let damaged = Record {
            key: KEY.into(),
            value: b"{".to_vec(),
        };
        let other = Record {
            key: "other".into(),
            value: b"{}".to_vec(),
        };
        assert_eq!(
            clock.restore(vec![damaged, other]),
            vec![String::from(KEY), "other".into()]
        );

        clock.read(reading(0, NOON - HOUR, false));
        let kept = Kept {
            unix_ms: NOON,
            counted_ms: NOON,
            date: "2026-12-03".into(),
            trusted: true,
        };
        let record = Record {
            key: KEY.into(),
            value: serde_json::to_vec(&kept).unwrap(),
        };
        clock.restore(vec![record]);
        clock.read(reading(1000, NOON - HOUR, false));
        assert_eq!(clock.now().unwrap().unix_ms, NOON + 1000);
    }

    const YEAR: u64 = 365 * 24 * HOUR;

    fn date(clock: &Clock) -> String {
        clock.now().unwrap().date.to_string()
    }

    fn record(kept: &Kept) -> Record {
        Record {
            key: KEY.into(),
            value: serde_json::to_vec(kept).unwrap(),
        }
    }

    /// ADR 0033: a clock module set two years ahead, an empty state folder and no network; the first synchronisation
    /// takes the time and the household date back, once.
    #[test]
    fn a_trusted_time_replaces_an_uncertain_one_ahead_of_it_that_was_never_trusted() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON + 2 * YEAR, false));
        assert_eq!(date(&clock), "2028-12-02");

        let (changes, write) = clock.read(reading(1000, NOON, true));
        assert_eq!(changes.back_ms, Some(2 * YEAR + 1000));
        assert!(!changes.since_trusted);
        assert_eq!(
            changes.date.map(|date| date.to_string()).as_deref(),
            Some("2026-12-03")
        );
        assert!(write.is_some(), "the time that went back is kept at once");
        assert_eq!(
            (clock.now().unwrap().unix_ms, date(&clock).as_str()),
            (NOON, "2026-12-03")
        );

        // Once: the time is trusted now, and neither a clock set back nor an uncertain spell takes it back again.
        let (changes, _) = clock.read(reading(2000, NOON - HOUR, true));
        assert_eq!((changes.back_ms, changes.date), (None, None));
        assert_eq!(clock.now().unwrap().unix_ms, NOON);
        clock.read(reading(3000, NOON + YEAR, false));
        let (changes, _) = clock.read(reading(4000, NOON - HOUR, true));
        assert_eq!((changes.back_ms, changes.date), (None, None));
        assert_eq!(clock.now().unwrap().unix_ms, NOON + 2000);
    }

    /// The same across a restart: the kept time was never trusted, and the first reading after it is.
    #[test]
    fn a_kept_time_that_was_never_trusted_gives_way_to_a_trusted_one_on_start() {
        let mut before = Clock::default();
        before.read(reading(0, NOON + 2 * YEAR, false));
        let Some(Write::Put { key, value, .. }) = before.keep() else {
            panic!("the time is known");
        };
        let kept: Kept = serde_json::from_slice(&value).unwrap();
        assert!(!kept.trusted);

        let mut after = Clock::default();
        after.restore(vec![Record { key, value }]);
        assert_eq!(after.time_for(&reading(0, NOON, true)), NOON);
        let (changes, _) = after.read(reading(0, NOON, true));
        assert_eq!(changes.back_ms, Some(2 * YEAR));
        assert_eq!(
            changes.date.map(|date| date.to_string()).as_deref(),
            Some("2026-12-03")
        );
        // A reading that is not trusted leaves the kept time as it was.
        let mut after = Clock::default();
        after.restore(vec![record(&kept)]);
        let (changes, _) = after.read(reading(0, NOON, false));
        assert_eq!(changes.back_ms, None);
        assert_eq!(date(&after), "2028-12-02");
    }

    /// A time kept from a trusted one never goes back, even when the system's clock was ahead of it at start: the
    /// trusted time takes back only what the clock added, and the household date, counted from the kept time, stays.
    #[test]
    fn a_time_kept_from_a_trusted_one_never_goes_back() {
        let mut before = Clock::default();
        before.read(reading(0, NOON, true));
        let Some(Write::Put { value, .. }) = before.keep() else {
            panic!("the time is known");
        };
        let kept: Kept = serde_json::from_slice(&value).unwrap();
        assert!(kept.trusted);

        // The clock module says a year later, and the network comes an hour later with the right time.
        let mut after = Clock::default();
        after.restore(vec![record(&kept)]);
        after.read(reading(0, NOON + YEAR, false));
        assert_eq!(after.now().unwrap().unix_ms, NOON + YEAR);
        assert_eq!(date(&after), "2026-12-03");
        let (changes, _) = after.read(reading(HOUR, NOON + HOUR, true));
        assert_eq!((changes.back_ms, changes.date), (Some(YEAR), None));
        assert_eq!(after.now().unwrap().unix_ms, NOON + HOUR);

        // A time server a day behind: the time goes back no further than the kept time moved on by running time.
        let mut after = Clock::default();
        after.restore(vec![record(&kept)]);
        after.read(reading(0, NOON + YEAR, false));
        let (changes, _) = after.read(reading(HOUR, NOON - 24 * HOUR, true));
        assert_eq!(changes.back_ms, Some(YEAR));
        assert_eq!(after.now().unwrap().unix_ms, NOON + HOUR);
        assert_eq!(date(&after), "2026-12-03");

        // A kept date later than the kept time's own (a record restored after a reading may give one) stays too.
        let mut after = Clock::default();
        after.restore(vec![record(&Kept {
            date: "2026-12-04".into(),
            ..kept.clone()
        })]);
        after.read(reading(0, NOON + YEAR, false));
        let (changes, _) = after.read(reading(HOUR, NOON + HOUR, true));
        assert_eq!((changes.back_ms, changes.date), (Some(YEAR), None));
        assert_eq!(date(&after), "2026-12-04");

        // A time server a day behind when the system's clock was not ahead: nothing goes back.
        let mut after = Clock::default();
        after.restore(vec![record(&kept)]);
        let (changes, _) = after.read(reading(0, NOON - 24 * HOUR, true));
        assert_eq!(changes.back_ms, None);
        assert_eq!(after.now().unwrap().unix_ms, NOON);
    }

    /// A record written before it said whether its time was trusted reads as it did: as a time that never goes
    /// back.
    #[test]
    fn a_record_without_trusted_is_taken_as_trusted() {
        let old = br#"{"unix-ms":1859371200000,"counted-ms":1859371200000,"date":"2028-12-02"}"#;
        let mut clock = Clock::default();
        assert_eq!(
            clock.restore(vec![Record {
                key: KEY.into(),
                value: old.to_vec(),
            }]),
            Vec::<String>::new()
        );
        let (changes, _) = clock.read(reading(0, NOON, true));
        assert_eq!(changes.back_ms, None);
        assert_eq!(date(&clock), "2028-12-02");
    }

    /// A host restores before it reads the clock; a record that comes after a trusted reading and was never trusted
    /// gives way to it, as a trusted reading would make it.
    #[test]
    fn a_record_that_was_never_trusted_restored_after_a_trusted_reading_is_passed_over() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON, true));
        let ahead = Kept {
            unix_ms: NOON + YEAR,
            counted_ms: NOON + YEAR,
            date: "2027-12-03".into(),
            trusted: false,
        };
        assert_eq!(clock.restore(vec![record(&ahead)]), Vec::<String>::new());
        assert_eq!(
            (clock.now().unwrap().unix_ms, date(&clock).as_str()),
            (NOON, "2026-12-03")
        );
    }

    /// A trusted record restored after readings that were never trusted and are ahead of it: the date is counted
    /// from the record, and a trusted reading takes the time back to it.
    #[test]
    fn a_trusted_record_restored_after_a_reading_ahead_that_was_never_trusted_holds_the_date() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON + 2 * YEAR, false));
        let kept = Kept {
            unix_ms: NOON,
            counted_ms: NOON,
            date: "2026-12-03".into(),
            trusted: true,
        };
        clock.restore(vec![record(&kept)]);
        assert_eq!(date(&clock), "2026-12-03");
        assert_eq!(clock.now().unwrap().unix_ms, NOON + 2 * YEAR);
        let (changes, _) = clock.read(reading(1000, NOON - 24 * HOUR, true));
        assert_eq!(changes.back_ms, Some(2 * YEAR));
        assert!(changes.since_trusted);
        assert_eq!(
            (clock.now().unwrap().unix_ms, date(&clock).as_str()),
            (NOON + 1000, "2026-12-03")
        );
    }

    /// After an uncertain spell, a trusted time behind the trusted one moved on by running time takes the time to
    /// that, not back to the time reported before it.
    #[test]
    fn a_trusted_time_after_an_uncertain_spell_never_goes_below_the_trusted_one_moved_on() {
        let mut clock = Clock::default();
        clock.read(reading(0, NOON, true));
        clock.read(reading(1000, NOON, false));
        let (changes, _) = clock.read(reading(61_000, NOON - HOUR, true));
        assert_eq!(changes.back_ms, None);
        assert_eq!(clock.now().unwrap().unix_ms, NOON + 61_000);
    }
}
