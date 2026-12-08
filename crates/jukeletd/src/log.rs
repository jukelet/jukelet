//! The program's log: standard error, one line for each thing the program says, with the time at its head.
//!
//! A line starts with the local time of day to the millisecond, `14:03:07.412`. The first line, the first line of a
//! new day, the first line after the local offset changed (as when summer time ends) and a line whose time is earlier
//! than that of the line before it (the clock was set back) start with the whole time instead,
//! `2026-12-08T14:03:07.412+01:00`, so that the date and the offset of every time below it are known. The time is
//! read while the log is held, so that lines written by several threads stand in the order of their times.
//!
//! A service manager that keeps the time of every line itself, as systemd's journal does, gets the lines without
//! it: the program writes no time where the variable `JOURNAL_STREAM` names its standard error, unless it is told
//! otherwise ([`Times`]).
//!
//! The log has a detailed level besides ([`set_detailed`]): each key going down and up, each position an output
//! reports, each request of the node's media server and what it was sent, each command sent to a Sonos speaker and
//! each change in what asking one returns, and the same for a Spotify Connect device and its account's player
//! (NF-OBS-2).

use jiff::ZonedDateTime as Zoned;
use std::io::Write;
use std::sync::{Mutex, OnceLock, PoisonError};

/// Whether the lines of the log start with their time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Times {
    /// With the time, unless standard error goes to systemd's journal.
    Auto,
    On,
    Off,
}

impl Times {
    /// What `--log-time` says: `on` or `off`.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "on" => Ok(Self::On),
            "off" => Ok(Self::Off),
            other => Err(format!("'{other}' is not on or off")),
        }
    }
}

/// What starts a line with its time; it remembers the time of the line before.
#[derive(Debug, Default)]
pub struct Stamper {
    last: Option<Zoned>,
}

impl Stamper {
    /// The stamp of a line written at `now`: the time of day, or the whole time where the line before was of another
    /// day or offset, or later, or there was none.
    pub fn stamp(&mut self, now: Zoned) -> String {
        let whole = self.last.as_ref().is_none_or(|last| {
            last.date() != now.date()
                || last.offset() != now.offset()
                || now.timestamp() < last.timestamp()
        });
        let time = now.time();
        let mut stamp = String::new();
        if whole {
            stamp.push_str(&format!("{}T", now.date()));
        }
        stamp.push_str(&format!(
            "{:02}:{:02}:{:02}.{:03}",
            time.hour(),
            time.minute(),
            time.second(),
            time.millisecond()
        ));
        if whole {
            let seconds = now.offset().seconds();
            let sign = if seconds < 0 { '-' } else { '+' };
            let minutes = seconds.unsigned_abs() / 60;
            stamp.push_str(&format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60));
        }
        self.last = Some(now);
        stamp
    }
}

/// Whether the lines start with their time, once it is decided: by `--log-time`, or else by where standard error goes.
static STAMPED: OnceLock<bool> = OnceLock::new();

/// Whether the log has the lines of its detailed level.
static DETAILED: OnceLock<bool> = OnceLock::new();

/// Puts the lines of the detailed level into the log. Called before the node starts; a later call changes nothing.
pub fn set_detailed(detailed: bool) {
    let _ = DETAILED.set(detailed);
}

/// Whether the log has the lines of its detailed level; it has not unless told.
pub fn detailed() -> bool {
    DETAILED.get().copied().unwrap_or(false)
}

/// The stamper of the program's lines, held while one is written.
static STAMPER: Mutex<Stamper> = Mutex::new(Stamper { last: None });

/// Decides whether the lines of the log start with their time. Called before the first line; a later call changes
/// nothing.
pub fn set_times(times: Times) {
    let _ = STAMPED.set(match times {
        Times::On => true,
        Times::Off => false,
        Times::Auto => !to_the_journal(),
    });
}

/// Writes a line to the program's log. Whoever started the program may have stopped reading it; the node is what
/// matters, and it must not end over a line that nobody takes. Every address in the line is shown without what
/// grants access to it, also in what a plugin logged itself (NF-OBS-2, F-CFG-6).
pub fn say(line: &str) {
    let line = jukelet_plugin_api::log::text(line);
    let stamped = *STAMPED.get_or_init(|| !to_the_journal());
    let mut stamper = STAMPER.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = std::io::stderr().lock();
    let _ = match stamped {
        true => writeln!(out, "{} jukeletd: {line}", stamper.stamp(Zoned::now())),
        false => writeln!(out, "jukeletd: {line}"),
    };
}

/// Whether standard error is the stream of systemd's journal: `JOURNAL_STREAM` holds its device and inode,
/// `<device>:<inode>`, and a process that inherited the variable but writes elsewhere is not.
#[cfg(unix)]
fn to_the_journal() -> bool {
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;
    let Some(named) = std::env::var_os("JOURNAL_STREAM") else {
        return false;
    };
    let Some((device, inode)) = named.to_str().and_then(|named| named.split_once(':')) else {
        return false;
    };
    let stream = std::io::stderr()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from);
    let Ok(metadata) = stream.and_then(|stream| stream.metadata()) else {
        return false;
    };
    device.parse() == Ok(metadata.dev()) && inode.parse() == Ok(metadata.ino())
}

/// No journal takes standard error away from Unix.
#[cfg(not(unix))]
fn to_the_journal() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Zoned {
        text.parse().unwrap()
    }

    #[test]
    fn a_line_has_the_time_of_day_and_the_first_the_whole_time() {
        let mut stamper = Stamper::default();
        let first = stamper.stamp(at("2026-12-08T14:03:07.412+01:00[+01:00]"));
        let second = stamper.stamp(at("2026-12-08T14:03:11.005+01:00[+01:00]"));
        assert_eq!(first, "2026-12-08T14:03:07.412+01:00");
        assert_eq!(second, "14:03:11.005");
    }

    #[test]
    fn a_new_day_a_new_offset_and_a_clock_set_back_give_the_whole_time() {
        let mut stamper = Stamper::default();
        stamper.stamp(at("2026-12-08T23:59:59.999+01:00[+01:00]"));
        assert_eq!(
            stamper.stamp(at("2026-12-09T00:00:00.000+01:00[+01:00]")),
            "2026-12-09T00:00:00.000+01:00"
        );
        assert_eq!(
            stamper.stamp(at("2026-12-09T00:00:00.500+01:00[+01:00]")),
            "00:00:00.500"
        );
        // The end of summer time: the same day, an hour back, another offset.
        let mut stamper = Stamper::default();
        stamper.stamp(at("2026-10-25T02:59:59.000+02:00[Europe/Warsaw]"));
        assert_eq!(
            stamper.stamp(at("2026-10-25T02:00:00.000+01:00[Europe/Warsaw]")),
            "2026-10-25T02:00:00.000+01:00"
        );
        // The clock set back within the same offset.
        let mut stamper = Stamper::default();
        stamper.stamp(at("2026-12-08T14:03:07.412+01:00[+01:00]"));
        assert_eq!(
            stamper.stamp(at("2026-12-08T14:02:00.000+01:00[+01:00]")),
            "2026-12-08T14:02:00.000+01:00"
        );
        assert_eq!(
            stamper.stamp(at("2026-12-08T14:02:00.001+01:00[+01:00]")),
            "14:02:00.001"
        );
    }

    #[test]
    fn an_offset_west_of_greenwich_has_its_sign() {
        let mut stamper = Stamper::default();
        assert_eq!(
            stamper.stamp(at("2026-12-08T09:30:00.000-03:30[-03:30]")),
            "2026-12-08T09:30:00.000-03:30"
        );
    }
}
