//! What the accounts of one app share: the wait the service asked for, and the count of what was asked of it.
//!
//! The service counts the requests of an app, whichever account they are for, and its quota belongs to the
//! developer account the app was registered with. So a "wait" said to one account holds for all of them: the host
//! gives every client of one app the same [`Limits`].
//!
//! The service publishes neither the size of its rate limit nor that of a quota, only that the rate is counted
//! over a rolling window of 30 seconds. So that a household's browsing never takes the requests its playback
//! needs, the plugin counts its own requests over such a window and keeps a ceiling of its own ([`Budget`]):
//! exploration is refused at a lower count than playback is, and a request refused here was never sent.

use std::collections::VecDeque;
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

/// The window the requests are counted over, in seconds, as the service's rate limit is.
pub const WINDOW: u64 = 30;

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    /// Someone pressed a key to hear something, or what plays is watched: asked before anything else.
    Playback,
    /// Lists for screens, as a press opens them, and searches: asked while the count leaves room for playback.
    Exploration,
    /// The description of an item, which the host asks for by itself to draw its tiles and to keep them fresh: asked
    /// while the count leaves room for exploration too ([`LEFT_FOR_PRESSES`]).
    Background,
}

/// How many requests of exploration's ceiling in a window background descriptions leave for the lists a press opens:
/// a press is never held back by the node describing its screens (row D176 of `plan-0.4.md`, put to the owner on
/// 2026-12-07). Of a ceiling of exploration no larger than this, background descriptions may use one.
pub const LEFT_FOR_PRESSES: u32 = 5;

/// How many requests the plugin sends within one [`WINDOW`]. These are the plugin's own ceilings, not numbers of
/// the service, which publishes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// In all.
    pub all: u32,
    /// Of which for exploration: the rest is kept for playback.
    pub exploration: u32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            all: 30,
            exploration: 20,
        }
    }
}

#[derive(Debug, Default)]
struct Counted {
    /// Until when nothing is asked, and whether it is the quota that said so.
    until: Option<(u64, bool)>,
    /// When each request of the last window was sent, the oldest first.
    sent: VecDeque<u64>,
    budget: Budget,
}

/// The limits of one app, shared by the clients of its accounts.
#[derive(Debug, Clone, Default)]
pub struct Limits(Arc<Mutex<Counted>>);

impl Limits {
    /// Limits with ceilings other than the plugin's own.
    pub fn with(budget: Budget) -> Self {
        Self(Arc::new(Mutex::new(Counted {
            budget,
            ..Counted::default()
        })))
    }

    /// Whether the count has room at `now` for a request of `urgency`, without counting one: the seconds after which
    /// it has room, if it has none. A client looks before it reads its tokens, which costs a read of the store.
    pub fn room(&self, now: u64, urgency: Urgency) -> Result<(), u32> {
        self.decide(now, urgency, false)
    }

    /// Counts a request that is about to be sent at `now`, or refuses it: the seconds after which the count has
    /// room for one of its urgency again. A refused request is not counted.
    pub fn admit(&self, now: u64, urgency: Urgency) -> Result<(), u32> {
        self.decide(now, urgency, true)
    }

    fn decide(&self, now: u64, urgency: Urgency, count: bool) -> Result<(), u32> {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // What left the window is forgotten, and so is what a clock that was set back put in the future.
        counted
            .sent
            .retain(|sent| *sent <= now && now - *sent < WINDOW);
        let ceiling = match urgency {
            Urgency::Playback => counted.budget.all,
            Urgency::Exploration => counted.budget.exploration.min(counted.budget.all),
            Urgency::Background => (counted.budget.exploration.min(counted.budget.all))
                .saturating_sub(LEFT_FOR_PRESSES)
                .max(1),
        };
        let sent = counted.sent.len();
        let ceiling = usize::try_from(ceiling).unwrap_or(usize::MAX);
        if sent < ceiling {
            if count {
                counted.sent.push_back(now);
            }
            return Ok(());
        }
        // Room comes when as many have left the window as are over the ceiling, and one more.
        let leaves = counted.sent.get(sent - ceiling).copied().unwrap_or(now);
        let seconds = (leaves + WINDOW).saturating_sub(now).clamp(1, WINDOW);
        Err(u32::try_from(seconds).unwrap_or(1))
    }

    /// Counts a request that is sent whatever the count is, as one to the token endpoint.
    pub fn count(&self, now: u64) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted
            .sent
            .retain(|sent| *sent <= now && now - *sent < WINDOW);
        counted.sent.push_back(now);
    }

    /// The wait that holds at `now`, in seconds since 1970, if any.
    pub fn waiting(&self, now: u64) -> Option<Wait> {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let until = &mut counted.until;
        let (end, quota) = (*until)?;
        match end.checked_sub(now) {
            // More than the longest wait is left only when the clock was set back since the wait was taken.
            // Nothing is asked within a wait, so no answer would ever replace it: it is dropped, and the
            // service says again if it must.
            Some(left) if left > 0 && left <= u64::from(WAIT_LONGEST) => Some(Wait {
                seconds: u32::try_from(left).unwrap_or(WAIT_LONGEST),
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
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let until = &mut counted.until;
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
    fn playback_is_asked_when_exploration_no_longer_is() {
        let limits = Limits::with(Budget {
            all: 5,
            exploration: 3,
        });
        let other = limits.clone();
        for second in 0..3 {
            assert_eq!(limits.admit(100 + second, Urgency::Exploration), Ok(()));
        }
        // The count is the app's: another account's exploration waits until the first request leaves the window.
        assert_eq!(other.admit(103, Urgency::Exploration), Err(27));
        assert_eq!(other.admit(103, Urgency::Playback), Ok(()));
        assert_eq!(other.admit(104, Urgency::Playback), Ok(()));
        // With the ceiling of all reached playback waits too, and exploration for more to leave.
        assert_eq!(limits.admit(105, Urgency::Playback), Err(25));
        assert_eq!(limits.admit(105, Urgency::Exploration), Err(27));
        // A refused request is not counted: at second 130 the first has left, which makes room for playback.
        assert_eq!(limits.admit(129, Urgency::Playback), Err(1));
        assert_eq!(limits.admit(130, Urgency::Playback), Ok(()));
        assert_eq!(limits.admit(130, Urgency::Exploration), Err(3));
        assert_eq!(limits.admit(200, Urgency::Exploration), Ok(()));
        // A clock set back forgets what it put in the future and does not make the wait longer than a window.
        assert_eq!(limits.admit(10, Urgency::Exploration), Ok(()));
        assert_eq!(Budget::default().all, 30);
        assert!(Budget::default().exploration < Budget::default().all);
    }

    #[test]
    fn background_leaves_room_for_exploration() {
        let limits = Limits::default();
        let background = Budget::default().exploration - LEFT_FOR_PRESSES;
        for _ in 0..background {
            assert_eq!(limits.admit(100, Urgency::Background), Ok(()));
        }
        assert_eq!(limits.admit(100, Urgency::Background), Err(30));
        for _ in 0..LEFT_FOR_PRESSES {
            assert_eq!(limits.admit(100, Urgency::Exploration), Ok(()));
        }
        assert_eq!(limits.admit(100, Urgency::Exploration), Err(30));
        assert_eq!(limits.admit(100, Urgency::Playback), Ok(()));
        // A ceiling of exploration no larger than the share leaves background one request.
        let small = Limits::with(Budget {
            all: 5,
            exploration: 3,
        });
        assert_eq!(small.admit(100, Urgency::Background), Ok(()));
        assert_eq!(small.admit(100, Urgency::Background), Err(30));
    }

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

        // A clock that was set back does not keep the app silent: a wait with more left than the longest one
        // is dropped.
        let limits = Limits::default();
        let month = 30 * u64::from(WAIT_LONGEST);
        limits.wait(month, Some("86400"), false);
        assert_eq!(
            limits.waiting(month).map(|wait| wait.seconds),
            Some(WAIT_LONGEST)
        );
        assert_eq!(limits.waiting(1000), None);
        assert_eq!(limits.waiting(month), None, "it is gone, not hidden");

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
