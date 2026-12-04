//! What the accounts of one app share: the wait the service asked for.
//!
//! The service counts the requests of an app, whichever account they are for, and its quota belongs to the
//! developer account the app was registered with. So a "wait" said to one account holds for all of them: the host
//! gives every client of one app the same [`Limits`].

use std::sync::{Arc, Mutex, PoisonError};

/// How long the client waits after a 429 that names no time, or names it in a way the client does not read (the
/// header may hold a date): the service publishes neither the size of a quota nor when it fills again.
pub const WAIT_UNSAID: u32 = 60;

/// The longest wait the client takes from an answer, so that one answer with a number out of all measure cannot
/// silence an app until the node restarts. After it the service is asked once, and says again if it must.
pub const WAIT_LONGEST: u32 = 24 * 60 * 60;

/// A wait the service asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wait {
    /// How many seconds of it are left.
    pub seconds: u32,
    /// Whether it is the quota of the developer account that is used up, and not the rate limit of the app.
    pub quota: bool,
}

/// The limits of one app, shared by the clients of its accounts.
#[derive(Debug, Clone, Default)]
pub struct Limits(Arc<Mutex<Option<(u64, bool)>>>);

impl Limits {
    /// The wait that holds at `now`, in seconds since 1970, if any.
    pub fn waiting(&self, now: u64) -> Option<Wait> {
        let mut until = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (end, quota) = (*until)?;
        match end.checked_sub(now) {
            Some(left) if left > 0 => Some(Wait {
                // A clock that was set back does not lengthen a wait beyond the longest one.
                seconds: u32::try_from(left).unwrap_or(u32::MAX).min(WAIT_LONGEST),
                quota,
            }),
            _ => {
                *until = None;
                None
            }
        }
    }

    /// Takes the wait of a 429 from what its `Retry-After` header says, and gives it as it is kept: between one
    /// second and [`WAIT_LONGEST`], and [`WAIT_UNSAID`] when the header is absent or is not a number of seconds.
    /// A wait that already holds for longer stays, and is the one given.
    pub fn wait(&self, now: u64, retry_after: Option<&str>, quota: bool) -> Wait {
        let seconds = retry_after
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map_or(WAIT_UNSAID, |seconds| {
                u32::try_from(seconds).unwrap_or(u32::MAX)
            })
            .clamp(1, WAIT_LONGEST);
        let end = now.saturating_add(u64::from(seconds));
        let mut until = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match *until {
            Some((held, quota)) if held > end && held - now <= u64::from(WAIT_LONGEST) => Wait {
                seconds: u32::try_from(held - now).unwrap_or(WAIT_LONGEST),
                quota,
            },
            _ => {
                *until = Some((end, quota));
                Wait { seconds, quota }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_is_bounded_and_shared() {
        let limits = Limits::default();
        assert_eq!(limits.waiting(1000), None);
        let wait = limits.wait(1000, Some(" 7 "), false);
        assert_eq!(
            wait,
            Wait {
                seconds: 7,
                quota: false
            }
        );
        // Another client of the same app sees it.
        let other = limits.clone();
        assert_eq!(
            other.waiting(1004),
            Some(Wait {
                seconds: 3,
                quota: false
            })
        );
        assert_eq!(other.waiting(1007), None);

        // No time, a date, nothing, or a number without measure.
        assert_eq!(limits.wait(2000, None, true).seconds, WAIT_UNSAID);
        assert_eq!(
            limits.waiting(2001),
            Some(Wait {
                seconds: WAIT_UNSAID - 1,
                quota: true
            })
        );
        let limits = Limits::default();
        assert_eq!(
            limits
                .wait(0, Some("Fri, 04 Dec 2026 10:00:00 GMT"), false)
                .seconds,
            WAIT_UNSAID
        );
        assert_eq!(Limits::default().wait(0, Some("0"), false).seconds, 1);
        let limits = Limits::default();
        assert_eq!(
            limits.wait(0, Some("4294967295"), false).seconds,
            WAIT_LONGEST
        );
        assert_eq!(limits.waiting(u64::from(WAIT_LONGEST)), None);
        let limits = Limits::default();
        assert_eq!(
            limits.wait(0, Some("99999999999999999999"), false).seconds,
            WAIT_UNSAID
        );

        // A shorter wait does not end a longer one; a longer one replaces a shorter.
        let limits = Limits::default();
        limits.wait(0, Some("100"), true);
        assert_eq!(
            limits.wait(10, Some("5"), false),
            Wait {
                seconds: 90,
                quota: true
            }
        );
        assert_eq!(
            limits.waiting(20),
            Some(Wait {
                seconds: 80,
                quota: true
            })
        );
        limits.wait(20, Some("500"), false);
        assert_eq!(
            limits.waiting(20),
            Some(Wait {
                seconds: 500,
                quota: false
            })
        );
    }
}
