//! The host's clock, which the node reads for the time service of the core (ADR 0018), and the household's time zone.
//!
//! Whether the system's clock is synchronised is source 1 of ADR 0018, as D44 of the plan of 0.3 settles it:
//!
//! - On Linux the kernel says it: the clock is synchronised while the flag `STA_UNSYNC` of `adjtimex` is clear. The
//!   programs that keep the clock in time, such as systemd-timesyncd and chrony, clear it when they have set the
//!   clock and the kernel sets it again when nobody has for a while; a board without a clock module starts with it
//!   set. A call that fails counts as not synchronised.
//! - Elsewhere, on the platforms the project develops on, the clock is taken for synchronised.
//!
//! A program can say that the clock is never to be trusted ([`SystemClock::untrusted`]), to see what a node does
//! without a time it can rely on.

use web_time::{SystemTime, UNIX_EPOCH};

/// What the system's clock says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallClock {
    /// Milliseconds since 1970-01-01 00:00 UTC; 0 for a clock set before then.
    pub unix_ms: u64,
    /// Whether the system says its clock is synchronised.
    pub synchronised: bool,
}

/// A clock the node reads. Tests give the node one of their own ([`crate::Node::use_clock`]).
pub trait Clock: Send {
    fn read(&self) -> WallClock;
}

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock {
    untrusted: bool,
}

impl SystemClock {
    /// The system's clock, trusted when the system says it is synchronised.
    pub fn new() -> Self {
        Self { untrusted: false }
    }

    /// The system's clock, never trusted.
    pub fn untrusted() -> Self {
        Self { untrusted: true }
    }
}

impl Clock for SystemClock {
    fn read(&self) -> WallClock {
        let unix_ms = (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
        WallClock {
            unix_ms,
            synchronised: !self.untrusted && synchronised(),
        }
    }
}

/// Whether the kernel says that the clock is synchronised.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn synchronised() -> bool {
    // SAFETY: `timex` is a plain C structure, for which all zeros is a valid value. With `modes` zero, `adjtimex`
    // changes nothing and only fills the structure, which lives until the call returns.
    let mut timex: libc::timex = unsafe { std::mem::zeroed() };
    let state = unsafe { libc::adjtimex(&mut timex) };
    state != -1 && timex.status & libc::STA_UNSYNC == 0
}

/// Whether the system says that the clock is synchronised: taken for so where the project does not ask the system.
#[cfg(not(target_os = "linux"))]
fn synchronised() -> bool {
    true
}

/// The household's time zone.
#[derive(Debug, Clone)]
pub struct Zone(jiff::tz::TimeZone);

impl Zone {
    /// The zone with this name in the time zone database, `Europe/Warsaw`, or the system's zone without one. A name the
    /// database does not have is an error that says so.
    pub fn named(name: Option<&str>) -> Result<Self, String> {
        match name {
            None => Ok(Self(jiff::tz::TimeZone::system())),
            Some(name) => jiff::tz::TimeZone::get(name)
                .map(Self)
                .map_err(|_| format!("the time zone database has no zone '{name}'")),
        }
    }

    /// A moment, in seconds since 1970 in UTC, as the household's clocks show it: `2026-12-08 14:05`. A moment the
    /// zone cannot place is shown as its seconds since 1970.
    pub fn local_text(&self, unix_s: i64) -> String {
        let Ok(timestamp) = jiff::Timestamp::from_second(unix_s) else {
            return format!("{unix_s} s since 1970");
        };
        let local = timestamp.to_zoned_datetime(self.0.clone());
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.year(),
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        )
    }

    /// How far the zone is ahead of UTC at the time `unix_ms`, in seconds.
    pub fn offset_s(&self, unix_ms: u64) -> i32 {
        let millis = i64::try_from(unix_ms).unwrap_or(i64::MAX);
        match jiff::Timestamp::from_millisecond(millis) {
            Ok(timestamp) => self.0.to_offset(timestamp).seconds(),
            Err(_) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_shown_as_the_household_clocks_show_it() {
        let warsaw = Zone::named(Some("Europe/Warsaw")).unwrap();
        // 2026-12-08 at 13:05 UTC, and 2026-07-15 at 12:00 UTC.
        assert_eq!(warsaw.local_text(1_796_735_100), "2026-12-08 14:05");
        assert_eq!(warsaw.local_text(1_784_116_800), "2026-07-15 14:00");
    }

    #[test]
    fn a_zone_is_found_by_its_name_and_gives_its_offset_with_summer_time() {
        let warsaw = Zone::named(Some("Europe/Warsaw")).unwrap();
        // 2026-01-15 and 2026-07-15 at 12:00 UTC.
        assert_eq!(warsaw.offset_s(1_768_478_400_000), 3600);
        assert_eq!(warsaw.offset_s(1_784_116_800_000), 7200);
        assert!(Zone::named(None).is_ok());
        let unknown = Zone::named(Some("Europe/Atlantis")).unwrap_err();
        assert!(unknown.contains("Europe/Atlantis"), "{unknown}");
    }

    #[test]
    fn the_system_clock_reads_a_time_and_an_untrusted_one_is_never_synchronised() {
        let read = SystemClock::new().read();
        assert!(read.unix_ms > 1_700_000_000_000);
        assert!(!SystemClock::untrusted().read().synchronised);
    }
}
