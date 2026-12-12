//! What the accounts of one app share: the wait the service asked for, and the count of what was asked of it.
//!
//! The service counts the requests of an app, whichever account they are for, and its quota belongs to the
//! developer account the app was registered with. So a "wait" said to one account holds for all of them: the host
//! gives every client of one app the same [`Limits`].
//!
//! The service publishes neither the size of its rate limit nor that of a quota, only that the rate is counted
//! over a rolling window of 30 seconds. So that the node's own questions never take the requests a listener's
//! press needs, the plugin counts its own requests over such a window and keeps ceilings of its own ([`Budget`]).
//! A request refused here was never sent. With the plugin's own budget, 60 requests in a window of which 40 are
//! exploration's (row D176 of `plan-0.4.md`), and no output `spotify-connect` over the app's accounts, each urgency
//! is asked while the count of all the requests of the window is under its ceiling:
//!
//! | Urgency | Asked while the window holds |
//! |---|---|
//! | [`Playback`](Urgency::Playback) | Fewer than 60 |
//! | [`Exploration`](Urgency::Exploration) | Fewer than 40 |
//! | [`Background`](Urgency::Background) | Fewer than 35 |
//!
//! So playback has 20 beside a full exploration, and exploration 5 beside a full background.
//!
//! While an output `spotify-connect` plays on the devices of the app's accounts ([`Limits::serve_commands`], row D3),
//! a listener's commands and the reads of players are asked too, and three urgencies keep requests of their own in
//! each window, which nothing takes from them but an accepted command:
//!
//! | Urgency | Its own | Besides, asked while | With no room |
//! |---|---|---|---|
//! | [`Command`](Urgency::Command) | 4 | Accepted while the window holds fewer than 60 | Refused `timeout` |
//! | [`Playback`](Urgency::Playback) | 3 | The kept and the counted are under 60 | Held |
//! | [`Watching`](Urgency::Watching) | None | The same, and its own reads under 20 | Held |
//! | [`Exploration`](Urgency::Exploration) | 5 | The same, and all but watching under 40 (33 in use) | Held |
//! | [`Background`](Urgency::Background) | None | The same, and all but watching under 35 (28 in use) | Held |
//!
//! "The kept and the counted" sums, for each urgency, its requests in the window or its own if it has fewer, and the
//! requests for tokens. A request within its urgency's own is asked whatever else the window holds, up to the most
//! a window may hold ([`HIGHEST`]); any other only while the others' own stay free, so that none takes them:
//! background, for one, never takes the 5 that the lists a press opens have of their own, nor the 3 of playback, a
//! lookup to play or a mark, however the window filled; and watching and exploration together never leave playback
//! without its 3. "In use": while a read of a player or a command to one is in the window; exploration then has 33
//! of all but watching, its 40 less what commands and playback keep, which leaves watching its own 20.
//!
//! A command is accepted while commands have fewer than their own 4 in the window, or while the window holds fewer
//! than 60 ([`Limits::accept`]): it may take what playback and exploration keep and have not used, as they are less
//! urgent. An accepted command is promised as many requests as it sends at most, counted as commands from its
//! acceptance until it sent them or is over, so that commands accepted in the same moment do not all pass; its
//! requests are then sent whatever the count, so that a command accepted is carried out whole. So a window holds at
//! most 59 and the requests of the largest command, a play's 9: 68 ([`HIGHEST`]). Over that go only the requests
//! sent whatever the count that no acceptance promised: the pause of a stop, which is always accepted, and of what
//! the service plays on by itself after an item; a renewal of an access token, one an hour for each account; and a
//! request sent again after the service refused it for a token or answered 429. The size of the service's own limit
//! is not known (row D3 of `plan-0.4.md`).
//!
//! What a request that finds no room does: a command is refused at once, as `timeout`, by the output that asks
//! [`Client::accept`](crate::client::Client::accept) before it accepts one; every other request is held back as
//! `timeout` too (`Failure::Held`), never as `rate-limited`, which is the service's wait alone (row D172): the
//! source's question waits in its worker and is asked when the count has room, the most urgent first, and a read of a
//! player is asked when the count has room and is no failure.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError, Weak};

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
    /// A listener's command to a player, and every request an accepted command needs to be carried out: a play, a
    /// pause or a stop, going on, a volume, the list of devices a play reads again, the reads of a request while it
    /// starts, and repeat and shuffle switched off after a start. Whether a command is accepted is asked with
    /// [`Limits::accept`], which promises it the requests it needs; once accepted, its requests are counted and never
    /// refused for the count ([`Limits::admit`]), so that a command accepted is carried out whole.
    Command,
    /// Something else a listener waits for: a mark of a favourite, an item looked up to be played, the question who
    /// signed in, and an account's first list of devices. While an output `spotify-connect` is served, it has
    /// [`KEPT_FOR_PLAYBACK`] of its own in each window.
    Playback,
    /// A read of what a player does, which an output asks again and again while something plays: asked within a
    /// ceiling of its own, the requests that exploration leaves to the others, and never into what the urgencies
    /// that keep requests of their own have not taken.
    Watching,
    /// Lists for screens, as a press opens them, searches, and an item looked up for a press. While an output
    /// `spotify-connect` is served, it has [`LEFT_FOR_PRESSES`] of its own in each window.
    Exploration,
    /// The description of an item, which the host asks for by itself to draw its tiles and to keep them fresh: asked
    /// while the count leaves room for exploration too ([`LEFT_FOR_PRESSES`]).
    Background,
}

impl Urgency {
    const ALL: [Urgency; 5] = [
        Urgency::Command,
        Urgency::Playback,
        Urgency::Watching,
        Urgency::Exploration,
        Urgency::Background,
    ];
}

/// How many requests of a [`WINDOW`] are a listener's commands' own ([`Urgency::Command`]) while an output
/// `spotify-connect` is served: nothing else takes them.
pub const KEPT_FOR_COMMANDS: u32 = 4;

/// How many requests of a [`WINDOW`] are playback's own ([`Urgency::Playback`]) while an output `spotify-connect` is
/// served: a mark and a lookup to play are not held back by the reads of players and the lists of screens, nor by
/// background, however they filled the window.
pub const KEPT_FOR_PLAYBACK: u32 = 3;

/// How many requests of exploration's ceiling in a window background descriptions leave for the lists a press opens:
/// a press is never held back by the node describing its screens (row D176 of `plan-0.4.md`, put to the owner on
/// 2026-12-07). Of a ceiling of exploration no larger than this, background descriptions may use one. While an output
/// `spotify-connect` is served, they are exploration's own in each window, which nothing else takes.
pub const LEFT_FOR_PRESSES: u32 = 5;

/// The most requests an accepted command sends: a play's (`connect::PLAY_COSTS`).
pub const LARGEST_COMMAND: u32 = 9;

/// The most requests a window holds with a ceiling of `all`, counting what accepted commands were promised, but for
/// what is sent whatever the count without a promise (the module's text): a command is accepted while the window
/// holds fewer than `all`, or fewer than the commands' own were sent, and sends at most [`LARGEST_COMMAND`].
pub const fn highest(all: u32) -> u32 {
    all.saturating_sub(1).saturating_add(LARGEST_COMMAND)
}

/// The most requests a window holds with the plugin's own budget ([`highest`]).
pub const HIGHEST: u32 = highest(60);

/// How many requests the plugin sends within one [`WINDOW`]. These are the plugin's own ceilings, not numbers of
/// the service, which publishes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// In all.
    pub all: u32,
    /// Of which for exploration, counted with everything but watching, and less [`KEPT_FOR_COMMANDS`] while a
    /// player is in use, so that watching keeps its share; background has it less [`LEFT_FOR_PRESSES`]. Watching
    /// has the rest as its own ceiling.
    pub exploration: u32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            all: 60,
            exploration: 40,
        }
    }
}

/// A request counted: what it was for, or a renewal of a token, which is sent whatever the count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    For(Urgency),
    Token,
}

/// The requests an accepted command may still send, counted as commands from its acceptance on while the output
/// that accepted it is there.
#[derive(Debug)]
struct Promised {
    id: u64,
    at: u64,
    left: u32,
    output: Weak<()>,
}

#[derive(Debug, Default)]
struct Counted {
    /// Until when nothing is asked, and whether it is the quota that said so.
    until: Option<(u64, bool)>,
    /// When each request of the last window was sent, and what for, the oldest first.
    sent: VecDeque<(u64, Sent)>,
    /// What accepted commands may still send, the oldest first.
    promised: VecDeque<Promised>,
    /// The number of the last promise.
    promises: u64,
    /// The outputs `spotify-connect` that play with the app's accounts: while one is there, commands are served.
    outputs: Vec<Weak<()>>,
    budget: Budget,
}

impl Counted {
    /// Forgets what left the window, what a clock that was set back put in the future, and promises kept.
    fn forget(&mut self, now: u64) {
        let within = |at: u64| at <= now && now - at < WINDOW;
        self.sent.retain(|(sent, _)| within(*sent));
        self.promised.retain(|promised| {
            within(promised.at) && promised.left > 0 && promised.output.strong_count() > 0
        });
        self.outputs.retain(|output| output.strong_count() > 0);
    }

    /// Whether an output `spotify-connect` plays with the app's accounts.
    fn serves_commands(&self) -> bool {
        (self.outputs.iter()).any(|output| output.strong_count() > 0)
    }

    /// What an urgency keeps of its own in each window.
    fn own(&self, urgency: Urgency) -> u32 {
        if !self.serves_commands() {
            return 0;
        }
        match urgency {
            Urgency::Command => KEPT_FOR_COMMANDS,
            Urgency::Playback => KEPT_FOR_PLAYBACK,
            Urgency::Exploration => LEFT_FOR_PRESSES,
            Urgency::Watching | Urgency::Background => 0,
        }
    }

    /// Whether a request of `urgency` would be sent at `now`, or a command accepted, by what was sent and promised
    /// before.
    fn allows(&self, now: u64, urgency: Urgency) -> bool {
        let within = |at: u64| at <= now && now - at < WINDOW;
        let Budget { all, exploration } = self.budget;
        let exploration = exploration.min(all);
        let sent = (self.sent.iter()).filter(|(sent, _)| within(*sent));
        let of = |urgency: Urgency| -> u32 {
            let sent = (sent.clone()).filter(|(_, what)| *what == Sent::For(urgency));
            let sent = u32::try_from(sent.count()).unwrap_or(u32::MAX);
            let promised = match urgency {
                Urgency::Command => (self.promised.iter())
                    .filter(|promised| within(promised.at))
                    .map(|promised| promised.left)
                    .sum(),
                _ => 0,
            };
            sent.saturating_add(promised)
        };
        let tokens = (sent.clone()).filter(|(_, what)| *what == Sent::Token);
        let tokens = u32::try_from(tokens.count()).unwrap_or(u32::MAX);
        let counted = (Urgency::ALL.iter())
            .map(|urgency| of(*urgency))
            .fold(tokens, u32::saturating_add);
        let within_own = of(urgency) < self.own(urgency);
        match urgency {
            // A command is accepted within the commands' own whatever else the window holds, and otherwise while it
            // holds fewer than all: a command may take what the others keep of their own and have not used.
            Urgency::Command => return within_own || counted < all,
            // What an urgency keeps of its own is asked whatever else the window holds, but the most a window may
            // hold, which only commands accepted with the window nearly full take it to.
            _ if within_own => return counted < highest(all),
            _ => {}
        }
        // Each urgency is counted at no less than what it keeps of its own, so that no other takes that.
        let kept_and_counted = (Urgency::ALL.iter())
            .map(|urgency| of(*urgency).max(self.own(*urgency)))
            .fold(tokens, u32::saturating_add);
        if kept_and_counted >= all {
            return false;
        }
        let watching = of(Urgency::Watching);
        // Exploration and background are counted over everything but the reads of players, which have their own
        // ceiling, the requests exploration leaves. While a player is in use, exploration's share is less what
        // commands and playback keep of their own, which leaves watching its whole ceiling beside it.
        let but_watching = counted - watching;
        let in_use = self.serves_commands() && (watching > 0 || of(Urgency::Command) > 0);
        let share = match in_use {
            false => exploration,
            true => exploration.saturating_sub(KEPT_FOR_COMMANDS + KEPT_FOR_PLAYBACK),
        };
        match urgency {
            Urgency::Command | Urgency::Playback => true,
            Urgency::Watching => watching < all - exploration,
            Urgency::Exploration => but_watching < share,
            // Background leaves exploration the lists a press opens.
            Urgency::Background => but_watching < share.saturating_sub(LEFT_FOR_PRESSES).max(1),
        }
    }

    /// Whether a request of `urgency` would be sent at `now`, or a command accepted: the seconds after which it
    /// would be, if not.
    fn room(&self, now: u64, urgency: Urgency) -> Result<(), u32> {
        if self.allows(now, urgency) {
            return Ok(());
        }
        // Requests and promises only leave the window from now on, and each leaves within a window.
        let seconds = (1..WINDOW)
            .find(|seconds| self.allows(now + seconds, urgency))
            .unwrap_or(WINDOW);
        Err(u32::try_from(seconds).unwrap_or(1))
    }

    /// The requests the window holds at `now`, counting what accepted commands may still send.
    fn total(&self, now: u64) -> u32 {
        let promised: u32 = (self.promised.iter()).map(|promised| promised.left).sum();
        let sent = (self.sent.iter()).filter(|(sent, _)| *sent <= now && now - *sent < WINDOW);
        u32::try_from(sent.count())
            .unwrap_or(u32::MAX)
            .saturating_add(promised)
    }
}

/// An accepted command's promise of the requests it needs ([`Limits::accept`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Promise(u64);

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

    /// Counts the app's requests as an output `spotify-connect` needs while `output` is there: a listener's commands
    /// and the urgencies that keep requests of their own (the module's text). Without one, the count is that of a
    /// source alone.
    pub fn serve_commands(&self, output: &Arc<()>) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.outputs.retain(|served| served.strong_count() > 0);
        if !(counted.outputs.iter()).any(|served| served.as_ptr() == Arc::as_ptr(output)) {
            counted.outputs.push(Arc::downgrade(output));
        }
    }

    /// Whether the count has room at `now` for a request of `urgency`, without counting one: the seconds after which
    /// it has room, if it has none. For a command, whether one is accepted. A client looks before it reads its
    /// tokens, which costs a read of the store.
    pub fn room(&self, now: u64, urgency: Urgency) -> Result<(), u32> {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        counted.room(now, urgency)
    }

    /// Accepts a listener's command of `output` that sends at most `requests` at `now`, or refuses it: the seconds
    /// after which a command is accepted. The requests are promised to it: counted as commands until it sent them,
    /// the window passed, it is [`settle`](Self::settle)d, or the output is gone.
    pub fn accept(&self, now: u64, requests: u32, output: &Arc<()>) -> Result<Promise, u32> {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        counted.room(now, Urgency::Command)?;
        counted.promises += 1;
        let id = counted.promises;
        counted.promised.push_back(Promised {
            id,
            at: now,
            left: requests,
            output: Arc::downgrade(output),
        });
        Ok(Promise(id))
    }

    /// Gives up what an accepted command was promised and did not send: it is over.
    pub fn settle(&self, promise: Promise) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.promised.retain(|promised| promised.id != promise.0);
    }

    /// Counts a request that is about to be sent at `now`, or refuses it: the seconds after which the count has
    /// room for one of its urgency again. A refused request is not counted. A request of an accepted command is
    /// counted and never refused; one that was promised is counted with [`spend`](Self::spend).
    pub fn admit(&self, now: u64, urgency: Urgency) -> Result<(), u32> {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        if urgency != Urgency::Command {
            counted.room(now, urgency)?;
        }
        counted.sent.push_back((now, Sent::For(urgency)));
        Ok(())
    }

    /// Counts a request of an accepted command that is about to be sent at `now`, in the place of one it was
    /// promised; one more than it was promised is counted all the same.
    pub fn spend(&self, now: u64, promise: Promise) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        let promised = (counted.promised.iter_mut()).find(|promised| promised.id == promise.0);
        if let Some(promised) = promised {
            promised.left -= 1;
        }
        counted.forget(now);
        counted.sent.push_back((now, Sent::For(Urgency::Command)));
    }

    /// The ceilings the requests are counted under.
    pub fn budget(&self) -> Budget {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).budget
    }

    /// Counts a request that is sent whatever the count is, as one to the token endpoint: it is counted with all,
    /// and takes no urgency's own.
    pub fn count(&self, now: u64) {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        counted.sent.push_back((now, Sent::Token));
    }

    /// The requests the window holds at `now`, counting what accepted commands may still send.
    pub fn total(&self, now: u64) -> u32 {
        let mut counted = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        counted.forget(now);
        counted.total(now)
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

    /// The ceilings the counts of these tests are written for. The plugin's own are larger, and the count works the same
    /// under any.
    const TESTED: Budget = Budget {
        all: 30,
        exploration: 20,
    };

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
    }

    /// The plugin's own ceilings: 60 requests a window, of which 40 for exploration, which leaves playback 20 beside
    /// a full exploration and the lists of presses 5 beside full background descriptions.
    #[test]
    fn the_plugins_own_ceilings() {
        let Budget { all, exploration } = Budget::default();
        assert_eq!((all, exploration), (60, 40));
        assert_eq!(HIGHEST, 68);
        let limits = Limits::default();
        let background = exploration - LEFT_FOR_PRESSES;
        for _ in 0..background {
            assert_eq!(limits.admit(100, Urgency::Background), Ok(()));
        }
        assert!(limits.admit(100, Urgency::Background).is_err());
        for _ in background..exploration {
            assert_eq!(limits.admit(100, Urgency::Exploration), Ok(()));
        }
        assert!(limits.admit(100, Urgency::Exploration).is_err());
        for _ in exploration..all {
            assert_eq!(limits.admit(100, Urgency::Playback), Ok(()));
        }
        assert!(limits.admit(100, Urgency::Playback).is_err());
    }

    /// Without an output `spotify-connect` the count is a source's alone: playback has the whole window, the ten
    /// beside exploration's full 20 too, and requests for tokens count as any.
    #[test]
    fn without_an_output_playback_has_ten_beside_a_full_exploration() {
        let limits = Limits::with(TESTED);
        assert_eq!(take(&limits, 100, Urgency::Exploration, 40), 20);
        assert_eq!(take(&limits, 100, Urgency::Playback, 40), 10);
        assert_eq!(limits.total(100), 30);
        let limits = Limits::with(TESTED);
        limits.count(100);
        assert_eq!(take(&limits, 100, Urgency::Playback, 40), 29);
        // An output that is gone leaves the count as it was before it.
        let limits = Limits::with(TESTED);
        drop(served(&limits));
        assert_eq!(take(&limits, 100, Urgency::Exploration, 40), 20);
        assert_eq!(take(&limits, 100, Urgency::Playback, 40), 10);
    }

    /// The count of an app whose accounts an output `spotify-connect` plays with, for as long as it lives.
    fn served(limits: &Limits) -> Arc<()> {
        let output = Arc::new(());
        limits.serve_commands(&output);
        output
    }

    /// Reads of a player have a ceiling of their own, the requests exploration leaves to the others: they do not
    /// take exploration's share, and exploration does not take theirs, giving up 4 of it while a player is in use.
    /// Neither takes what commands and playback keep of their own.
    #[test]
    fn watching_leaves_exploration_its_share_and_the_others_their_own() {
        let Budget { all, exploration } = TESTED;
        assert_eq!((all, exploration), (30, 20));
        assert_eq!(
            (KEPT_FOR_COMMANDS, KEPT_FOR_PLAYBACK, LEFT_FOR_PRESSES),
            (4, 3, 5)
        );
        // Nothing watched: exploration has its 20.
        let limits = Limits::with(TESTED);
        let _output = served(&limits);
        assert_eq!(take(&limits, 100, Urgency::Exploration, 40), 20);
        assert_eq!(limits.admit(100, Urgency::Exploration), Err(30));
        // Watching takes what is left but what commands and playback keep, and so would playback beyond its own.
        assert_eq!(take(&limits, 101, Urgency::Watching, 40), 3);
        assert_eq!(limits.admit(101, Urgency::Watching), Err(29));
        assert_eq!(take(&limits, 101, Urgency::Playback, 40), 3);
        assert_eq!(take(&limits, 102, Urgency::Command, 40), 4);
        assert_eq!(limits.room(102, Urgency::Command), Err(28));

        // Watched first: watching has its 10, exploration its 20 less what commands and playback keep, and they
        // their own.
        let limits = Limits::with(TESTED);
        let _output = served(&limits);
        assert_eq!(take(&limits, 100, Urgency::Watching, 40), 10);
        assert_eq!(limits.admit(100, Urgency::Watching), Err(30));
        assert_eq!(take(&limits, 101, Urgency::Exploration, 40), 13);
        assert_eq!(limits.admit(101, Urgency::Exploration), Err(29));
        assert_eq!(take(&limits, 102, Urgency::Playback, 40), 3);
        assert_eq!(take(&limits, 102, Urgency::Command, 40), 4);
        assert_eq!(limits.room(102, Urgency::Command), Err(28));
    }

    /// A command accepted is carried out whole: what it was promised is counted from its acceptance, its requests
    /// take the places of those promised and are never refused, also past the ceiling of all, and what it did not
    /// send is given up when it is settled.
    #[test]
    fn the_requests_of_an_accepted_command_pass_the_count() {
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        let play = limits.accept(100, 9, &output).unwrap();
        assert_eq!(limits.total(100), 9);
        for _ in 0..2 {
            limits.spend(100, play);
        }
        assert_eq!(limits.total(100), 9);
        limits.settle(play);
        assert_eq!(limits.total(100), 2);
        // Past the ceiling of all.
        for _ in 0..40 {
            assert_eq!(limits.admit(101, Urgency::Command), Ok(()));
        }
        assert_eq!(limits.total(101), 42);
        assert_eq!(limits.room(101, Urgency::Command), Err(30));
        assert_eq!(limits.accept(101, 1, &output), Err(30));
        // They leave the window as any request does, and so does a promise not kept.
        assert_eq!(limits.room(131, Urgency::Command), Ok(()));
        let pause = limits.accept(200, 1, &output).unwrap();
        assert_eq!(limits.total(229), 1);
        assert_eq!(limits.total(230), 0);
        limits.settle(pause);
        assert_eq!(limits.budget().all, 30);
    }

    /// Commands accepted in the same moment, before any of them sent a request, do not all pass: each is counted
    /// with what it was promised.
    #[test]
    fn commands_accepted_at_once_are_counted_with_what_they_need() {
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        let mut accepted = 0;
        while limits.accept(100, 9, &output).is_ok() {
            accepted += 1;
        }
        // Accepted while the window holds fewer than 30: the fourth with 27.
        assert_eq!(accepted, 4);
        assert_eq!(limits.total(100), 36);
        // They took what playback and exploration keep of their own but for what the window may hold besides.
        assert_eq!(take(&limits, 100, Urgency::Playback, 40), 2);
        for urgency in [Urgency::Exploration, Urgency::Watching, Urgency::Background] {
            assert_eq!(take(&limits, 100, urgency, 40), 0);
        }
        assert_eq!(limits.total(100), highest(TESTED.all));
    }

    /// Requests for tokens are counted with all, but take nothing a command keeps of its own: a command is accepted
    /// with any number of them in the window and no command.
    #[test]
    fn token_requests_take_no_command_its_own() {
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        for _ in 0..20 {
            limits.count(100);
        }
        assert!(limits.accept(100, 9, &output).is_ok());
        assert_eq!(take(&limits, 100, Urgency::Playback, 40), 3);
        assert_eq!(take(&limits, 100, Urgency::Exploration, 40), 5);
        assert_eq!(limits.room(100, Urgency::Command), Err(30));
    }

    /// The highest total of a window, [`HIGHEST`], is reached when a play is accepted with the kept and the counted at
    /// 29 and the others then take their own; nothing else is sent, however many ask.
    #[test]
    fn a_window_holds_at_most_the_highest_total() {
        use Urgency::{Background, Command, Exploration, Playback, Watching};
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        assert_eq!(take(&limits, 100, Background, 40), 15);
        assert_eq!(take(&limits, 100, Command, 4), 4);
        assert_eq!(take(&limits, 100, Watching, 2), 2);
        // 15, 4, 2, and what playback and exploration keep: 29.
        assert!(limits.accept(100, 9, &output).is_ok());
        assert_eq!(limits.accept(100, 1, &output), Err(30));
        assert_eq!(take(&limits, 100, Playback, 40), 3);
        assert_eq!(take(&limits, 100, Exploration, 40), 5);
        for urgency in [Playback, Watching, Exploration, Background] {
            assert_eq!(take(&limits, 100, urgency, 40), 0, "{urgency:?}");
        }
        assert_eq!(limits.total(100), highest(TESTED.all));
        assert_eq!(highest(TESTED.all), 38);

        // Whatever asks, a second at a time, with plays and other commands accepted at once and sending what they
        // were promised over the next seconds, the window never holds more.
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        let mut seed: u64 = 0x2026_1208;
        let mut next = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % most
        };
        let mut running: Vec<(Promise, u32)> = Vec::new();
        let mut highest = 0;
        for second in 1000..4600 {
            for _ in 0..next(4) {
                let requests = [9, 9, 1][usize::try_from(next(3)).unwrap()];
                if let Ok(promise) = limits.accept(second, requests, &output) {
                    running.push((promise, requests));
                }
            }
            for (promise, left) in &mut running {
                let sends = u32::try_from(next(3)).unwrap().min(*left);
                for _ in 0..sends {
                    limits.spend(second, *promise);
                }
                *left -= sends;
                if *left == 0 || next(8) == 0 {
                    limits.settle(*promise);
                    *left = 0;
                }
            }
            running.retain(|(_, left)| *left > 0);
            for urgency in [Playback, Watching, Exploration, Background] {
                take(&limits, second, urgency, next(6).try_into().unwrap());
            }
            highest = highest.max(limits.total(second));
            assert!(
                limits.total(second) <= super::highest(TESTED.all),
                "{} at {second}",
                limits.total(second)
            );
        }
        assert!(highest > 30, "{highest}");
    }

    /// Takes as many requests of `urgency` as the count lets at `now`, at most `most`; a command is taken while one is
    /// accepted.
    fn take(limits: &Limits, now: u64, urgency: Urgency, most: u32) -> u32 {
        let mut taken = 0;
        while taken < most && limits.room(now, urgency).is_ok() {
            assert_eq!(limits.admit(now, urgency), Ok(()));
            taken += 1;
        }
        taken
    }

    /// The table of this module: whatever another urgency but a listener's commands has taken, from none to all it
    /// may, commands, playback and exploration still have what they keep of their own, with nothing watched and while
    /// something is. Accepted commands may take it, up to the most a window holds (the test above).
    #[test]
    fn no_urgency_takes_what_another_keeps_of_its_own_at_any_count() {
        use Urgency::{Background, Command, Exploration, Playback, Watching};
        // What each takes alone in a window, with nothing watched before and while something is (one read of a
        // player counted first, which watching's own figure leaves out).
        for (urgency, alone, watched) in [
            (Command, 30, 29),
            (Playback, 21, 20),
            (Watching, 10, 9),
            (Exploration, 20, 13),
            (Background, 15, 8),
        ] {
            let limits = Limits::with(TESTED);
            let _output = served(&limits);
            assert_eq!(take(&limits, 100, urgency, 40), alone, "{urgency:?}");
            let limits = Limits::with(TESTED);
            let _output = served(&limits);
            assert_eq!(limits.admit(100, Watching), Ok(()));
            let taken = take(&limits, 100, urgency, 40);
            assert_eq!(taken, watched, "{urgency:?} watched");
        }
        for keeper in [Command, Playback, Exploration] {
            let others = [Command, Playback, Watching, Exploration, Background];
            for other in (others.into_iter()).filter(|other| ![keeper, Command].contains(other)) {
                for watched in [false, true] {
                    for taken in 0..=40 {
                        let limits = Limits::with(TESTED);
                        let _output = served(&limits);
                        if watched {
                            assert_eq!(limits.admit(100, Watching), Ok(()));
                        }
                        take(&limits, 100, other, taken);
                        let own = match keeper {
                            Command => KEPT_FOR_COMMANDS,
                            Playback => KEPT_FOR_PLAYBACK,
                            _ => LEFT_FOR_PRESSES,
                        };
                        let has = take(&limits, 100, keeper, 40);
                        assert!(
                            has >= own,
                            "{keeper:?} has {has} after {other:?} took {taken} (watched: {watched}), less than {own}"
                        );
                    }
                }
            }
        }
    }

    /// The state a review reached on 2026-12-08, second by second: the node described its screens while nothing
    /// played, a play was accepted and sent what it needs, and two accounts' players were read. A press 8 seconds
    /// later is not held back: a list, a mark and a lookup to play are each asked at once.
    #[test]
    fn a_press_is_asked_at_once_after_background_and_a_play_filled_the_window() {
        use Urgency::{Background, Exploration, Playback, Watching};
        let limits = Limits::with(TESTED);
        let output = served(&limits);
        // Nothing plays: background takes its 15.
        for second in 100..115 {
            assert_eq!(limits.admit(second, Background), Ok(()));
        }
        assert_eq!(limits.room(115, Background), Err(15));
        // A play: accepted, then its list, the play, five reads a second apart, repeat and shuffle.
        let play = limits.accept(116, 9, &output).unwrap();
        for (second, requests) in [(116, 3), (117, 1), (118, 1), (119, 1), (120, 3)] {
            for _ in 0..requests {
                limits.spend(second, play);
            }
        }
        limits.settle(play);
        // Two accounts' players, read every 5 seconds: held, as the window is full but for what playback and
        // exploration keep, and asked when background's requests leave it; the position is counted on meanwhile.
        assert_eq!(limits.room(121, Watching), Err(11));
        // A press 8 seconds after the play: its list, a mark, and an item looked up to be played.
        assert_eq!(limits.admit(124, Exploration), Ok(()));
        assert_eq!(limits.admit(124, Playback), Ok(()));
        assert_eq!(limits.admit(124, Playback), Ok(()));
        // And four more lists, as many as a window has for presses of its own.
        for _ in 0..4 {
            assert_eq!(limits.admit(125, Exploration), Ok(()));
        }
        assert_eq!(limits.room(126, Watching), Err(6));
        assert_eq!(limits.room(132, Watching), Ok(()));
        assert!(limits.total(125) <= highest(TESTED.all));
    }

    #[test]
    fn background_leaves_room_for_exploration() {
        let limits = Limits::with(TESTED);
        let background = TESTED.exploration - LEFT_FOR_PRESSES;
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
        let limits = Limits::with(TESTED);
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
        let limits = Limits::with(TESTED);
        assert_eq!(
            limits
                .wait(0, Some("Fri, 04 Dec 2026 10:00:00 GMT"), false)
                .seconds,
            WAIT_UNSAID
        );
        assert_eq!(Limits::with(TESTED).wait(0, Some("0"), false).seconds, 1);
        let limits = Limits::with(TESTED);
        assert_eq!(
            limits.wait(0, Some("4294967295"), false).seconds,
            WAIT_LONGEST
        );
        assert_eq!(limits.waiting(u64::from(WAIT_LONGEST)), None);
        let limits = Limits::with(TESTED);
        assert_eq!(
            limits.wait(0, Some("99999999999999999999"), false).seconds,
            WAIT_UNSAID
        );

        // A clock that was set back does not keep the app silent: a wait with more left than the longest one
        // is dropped.
        let limits = Limits::with(TESTED);
        let month = 30 * u64::from(WAIT_LONGEST);
        limits.wait(month, Some("86400"), false);
        assert_eq!(
            limits.waiting(month).map(|wait| wait.seconds),
            Some(WAIT_LONGEST)
        );
        assert_eq!(limits.waiting(1000), None);
        assert_eq!(limits.waiting(month), None, "it is gone, not hidden");

        // A shorter wait does not end a longer one; a longer one replaces a shorter.
        let limits = Limits::with(TESTED);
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
