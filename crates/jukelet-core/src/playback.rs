//! Playback: which output plays what, and how a play request becomes an effect (ADR 0015).
//!
//! The core records only what it started itself (invariant 10). What an output plays of Jukelet's is a **session**
//! (ADR 0014, F-SES-1): one per output, owned by the profile that was active on the station when it started, which
//! stays its owner whoever pauses it or turns the volume, with the surface whose press started it and its state:
//! starting, playing or paused ([`SessionState`]), until it ends and the output has none. Progress, history and
//! limits go to the owner as they are built (milestone 0.2, row D2, and 0.3). A new play replaces the session; a
//! replaced session is not remembered to be resumed, which comes with 0.5, nor is a session of an output group or a
//! session someone else started on the output (ADR 0014's groups and foreign sessions). An announcement interrupts a
//! session and plays it again after ([`crate::announce`]). Every session of 0.2 is started by the node's one station.
//!
//! A request is **starting** from the press until the output reports that it plays (or pauses) it: the busy
//! indicator of its tiles. A start that is not audible within [`STARTING_TIMEOUT`] is given up: the output is told
//! to stop, so that nothing begins to sound later unseen, and the item's tiles say that it did not play
//! (requirements, section 2: "a starting indicator until sound is actually audible, with a timeout";
//! `docs/architecture/flows.md`, flow 1). A start that the output reports stopped before it was ever audible did not
//! play either, and its tiles say so too. A second press on the item while it starts is dropped.
//!
//! Once the output has made a request audible, it is never starting again: a later report that it transitions (a
//! stream that buffers, a speaker between the tracks of its queue) keeps the tiles as they were, playing or paused,
//! starts no timer, and never leads the core to stop the output on its own. ADR 0014, which is proposed, has no way
//! back from playing to starting; what to do with a buffering that never ends is for stage C, with what the
//! outputs report.

mod announce;

use crate::behaviour::{Behaviours, Context, HIDDEN, Value};
use crate::rules::PlaybackEvent;
use crate::{Effect, Event, Foreign, Output, PlayId, Refusal, SessionOrigin, SurfaceId, Transport};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;
use jukelet_domain::id::{ConfigKey, ItemId, Slug};
use jukelet_domain::item::Item;
use jukelet_domain::playback::{Accepts, Form, NotPlayable, Plan, Transformer, resolve};
use jukelet_domain::screen::{Replay, ScreenId};
use jukelet_domain::tile::Live;

/// How long an output may take to make a request audible before the core gives up on it, from the press. A network
/// speaker made a radio stream audible after 2.4 s and a Spotify track after 3.6 s (ADR 0002, check 1); the timeout
/// leaves several times that. One value for every output until outputs say how long they take (`performance-budgets.md`:
/// "a timeout per output").
pub const STARTING_TIMEOUT: Duration = Duration::from_secs(15);

/// How long the mark of a start that did not play stays on its tiles, unless a press takes it away sooner: long
/// enough to be seen, and not so long that it is taken for what plays.
pub const FAILED_SHOWN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub(crate) struct Playback {
    items: BTreeMap<ItemId, Item>,
    /// The entries of containers the sources listed, which a list's keys play; an item of the configuration is
    /// found among `items` first.
    listed: BTreeMap<ItemId, Item>,
    /// The containers each listed entry was listed through, the nearest first: what a rule's item filter selects by
    /// (D95). Forgotten with the entry.
    through: BTreeMap<ItemId, Vec<ItemId>>,
    /// The entries listed through a container that are containers themselves, whose `through` is never forgotten.
    containers: BTreeSet<ItemId>,
    transformers: Vec<Transformer>,
    outputs: BTreeMap<ConfigKey, Attached>,
    /// The number of the next play request.
    next_play: u64,
    /// The item last asked for on each output, and by which placement: what a press on play and pause of the
    /// output's station plays again when nothing of Jukelet's plays or is paused there (D19).
    last: BTreeMap<ConfigKey, Last>,
    /// Where sessions are in their items, for the progress of their owners, since the core last took them.
    notes: Vec<Note>,
    /// What started, ended and stopped being heard on the outputs since the core last took it, for the rules'
    /// triggers (D100).
    lived: Vec<Lived>,
    /// While the core runs the actions of a rule, what led to them; nothing otherwise. A session such an action starts
    /// or stops carries it, so that rules that set one another off through what plays are cut however many steps the
    /// output's reports take (D100), and a chain the clock set off stays one through them (D204).
    pub(crate) cause: Cause,
    /// The next item of a session's queue, when its item came to its end, for the core to play. One is enough: each
    /// input reports about one output, so at most one session ends in a step; an input that ends several at once
    /// would need a list.
    following: Option<Following>,
    /// What the host knows of its connections (ADR 0018): whether the node has a network and whether the internet can
    /// be reached, and the items whose sources could not be reached when they were last asked for. Both count as there
    /// until the host says otherwise.
    network_away: bool,
    internet_away: bool,
    unreached: BTreeSet<ItemId>,
    /// The sources whose services ask for a sign-in, as the host last described them (F-SRC-9); none until it does.
    sign_ins: Vec<SignIns>,
    /// The sources of the items that the node's own state keeps, which the host may not know after a restart.
    kept_at: BTreeMap<ItemId, ConfigKey>,
}

/// A source whose service asks for a sign-in, as the host last described it: its accounts that are not signed in,
/// whether it refuses whatever account is asked for, and the items of it that the host knows.
#[derive(Debug, Clone)]
struct SignIns {
    source: ConfigKey,
    unsigned: BTreeSet<Slug>,
    refuses: bool,
    /// The items the source refused for themselves.
    refused: BTreeSet<ItemId>,
    items: BTreeSet<ItemId>,
}

/// What plays after a session's item, in order (D24: the queue is the core's, which hands the output one item at a
/// time): the playable entries of the container a press started it from, in the order of its list or as `shuffle`
/// drew them, and where the session is among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Queue {
    pub(crate) items: Vec<ItemId>,
    pub(crate) at: usize,
    /// Whether the next plays by itself when an item comes to its end (`core.next` other than `none`).
    pub(crate) goes_on: bool,
    /// Whether what follows is the albums of an artist, which the host lists after the item starts: the item's own
    /// artist (`core.next: artist`), or the one `named`. Until they come, the queue is what the press had.
    pub(crate) artist: bool,
    /// The artist a press entered to play, whose first tracks are the queue until all that were asked for are listed.
    pub(crate) named: Option<Awaited>,
    /// Whether its entries go on where their owner left them (`core.resume`, D234), as the press that made the queue
    /// decided it: next, previous and the queue going on by itself keep to it.
    pub(crate) resumes: bool,
}

/// The artist whose tracks a queue waits for, as the press on the artist named it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Awaited {
    pub(crate) artist: ItemId,
    /// Whether the tracks follow in an order drawn when they come (`core.next: shuffle`).
    pub(crate) shuffled: bool,
}

impl Queue {
    pub(crate) fn moved(&self, by: isize) -> Option<Queue> {
        let at = self
            .at
            .checked_add_signed(by)
            .filter(|at| *at < self.items.len())?;
        Some(Queue { at, ..self.clone() })
    }

    pub(crate) fn item(&self) -> ItemId {
        self.items[self.at]
    }
}

/// The item that follows in a session's queue, to play for its owner.
#[derive(Debug, Clone)]
pub(crate) struct Following {
    /// The output the session played on, which the next item plays on too.
    pub(crate) output: ConfigKey,
    pub(crate) surface: Option<SurfaceId>,
    /// Whose the session is, which the next item's session is too.
    pub(crate) whose: Whose,
    pub(crate) queue: Queue,
    /// Whether what plays it carries the mark of a person's press (ADR 0043): a queue that goes on by itself carries on
    /// that of the item before it, which the press started directly or through the rules it set off, and a press on
    /// next or previous is a press.
    pub(crate) pressed: bool,
}

/// How far into an item `playback.previous` plays it again from its start rather than the item before it, as players
/// do.
pub const PREVIOUS_RESTARTS: u64 = 5_000;

/// Where a session's owner is in its item, for its progress (ADR 0012): sampled while it plays, or where it was left
/// when it paused, ended or was replaced (`left`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) owner: ConfigKey,
    pub(crate) item: ItemId,
    pub(crate) position_ms: u64,
    pub(crate) duration_ms: Option<u64>,
    /// Whether playback ended or was left there, which is when finished is decided.
    pub(crate) left: bool,
    /// Whether the output stopped it by itself, which is how an item that comes to its end ends.
    pub(crate) ended: bool,
    /// Where the session was asked to start in the item.
    pub(crate) from_ms: u64,
}

/// An attached output.
#[derive(Debug, Clone)]
struct Attached {
    accepts: Accepts,
    /// The session of this output: the request Jukelet last gave it, until the output reports that it stopped or the
    /// start times out.
    playing: Option<Session>,
    /// The request whose start timed out or ended before it was audible: its tiles say that it did not play, for
    /// [`FAILED_SHOWN`] or until the next request or press.
    failed: Option<Asked>,
    /// Milliseconds the mark of a start that did not play has been shown; it goes after [`FAILED_SHOWN`].
    failed_for: u64,
    /// The request the core ended before the output said that it stopped: given up at the timeout, or stopped on a
    /// request while it started. It is kept until the output reports that it stopped, another request is made, or
    /// the output leaves, so that a late start of it can be stopped (found by the review of B5).
    ended: Option<Ended>,
    /// How the output makes announcements heard, as it declared.
    strategies: crate::announce::Strategies,
    /// The announcement that plays on it, and those that wait, in the order they play.
    announcing: Option<announce::Active>,
    waiting: Vec<announce::Waiting>,
    /// The request that plays the interrupted session again, while it is not audible yet.
    restoring: Option<announce::Restoring>,
    /// The clip given up as a request that was not heard in time: told to stop again if it starts late.
    given_up: Option<PlayId>,
    /// What the output plays that Jukelet did not start, as it last said (F-SES-8). A request of Jukelet's takes the
    /// output from it, and it is over then: Jukelet never starts it again (D197).
    foreign: Option<Foreign>,
}

/// The item last asked for, which a press on play and pause plays again when nothing plays or is paused.
#[derive(Debug, Clone)]
struct Last {
    item: ItemId,
    origin: Option<Origin>,
    queue: Option<Queue>,
    /// How it ended; nothing while it is current.
    ending: Option<Ending>,
    /// Where it was left, and for whom, if it was paused when it ended, as when the output lets go of what it held
    /// paused: played again, it goes on from there for that owner, as a press on play and pause goes on with what is
    /// paused, whoever owns the session (D234).
    left: Option<LeftPaused>,
}

/// Where an item the output let go of while it was paused was left, whose session it was, and what led to it.
#[derive(Debug, Clone)]
struct LeftPaused {
    whose: Whose,
    position_ms: u64,
    cause: Cause,
}

impl LeftPaused {
    /// Where `session` was left, if it was paused short of its end: one paused at its end, as an output may report
    /// an item that came to its end, came to its end (found by the review of D234).
    fn of(session: &Session) -> Option<LeftPaused> {
        (session.audible == Some(Transport::Paused) && !session.at_end()).then(|| LeftPaused {
            whose: session.whose.clone(),
            position_ms: session.position_ms.unwrap_or(session.from_ms),
            cause: session.cause,
        })
    }
}

/// What led to something the core does: how many rules in a row (D100); whether the first of them was set off by
/// the clock, a time of day or a timer that ran out, so that nothing in the chain plays an item that may not play by
/// itself at a set time (`no-alarm`, D204); and whether a person's press on a key of a station led to it, directly or
/// through the rules it set off, so that what a rule it sets off plays where the rule names no profile belongs to the
/// station's active profile (ADR 0043).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Cause {
    pub(crate) depth: u8,
    pub(crate) clock: bool,
    pub(crate) pressed: bool,
}

impl Cause {
    /// What sets off a chain by the clock.
    pub(crate) const CLOCK: Cause = Cause {
        depth: 0,
        clock: true,
        pressed: false,
    };

    /// One rule further down the chain.
    pub(crate) fn next(self) -> Cause {
        Cause {
            depth: self.depth + 1,
            ..self
        }
    }
}

/// An item became audible on an output, came to its end there, or stopped before it (D100).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lived {
    pub(crate) output: ConfigKey,
    pub(crate) item: ItemId,
    pub(crate) event: PlaybackEvent,
    /// What led to it: how many rules in a row, none for what a press, the API or the output itself did, whether the
    /// clock set them off, and whether a person's press led to it.
    pub(crate) cause: Cause,
}

/// How a request ended, which decides whether a press on play and pause plays it again ([`Replay`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// It did not play.
    Failed,
    /// Jukelet stopped it.
    Stopped,
    /// The output stopped it by itself: it came to its end, or someone played something else on the output.
    Ended,
}

/// Whether a press on play and pause plays again an item that ended so.
fn replays(replay: Replay, ending: Option<Ending>) -> bool {
    match replay {
        Replay::Always => true,
        Replay::AfterStop => matches!(ending, Some(Ending::Failed | Ending::Stopped)),
        Replay::Never => false,
    }
}

/// How often a request that the core ended is told to stop again when the output reports that it plays it: a few
/// times, so that an output which answers a stop by playing does not make a loop of the two.
pub const STOPS_AFTER_END: u8 = 3;

/// A request the core ended, by its number.
#[derive(Debug, Clone, Copy)]
struct Ended {
    play: PlayId,
    item: ItemId,
    /// How often it was told to stop again since it ended; one more than [`STOPS_AFTER_END`] once the core has said
    /// that it stops answering, after which a report of it is passed over without a word.
    stops: u8,
}

/// What a press asked for, as tiles show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) item: ItemId,
    /// The item's title when it was asked for, kept while it plays also if a change of the configuration takes the
    /// item away.
    pub(crate) title: String,
    /// The placement whose press asked for it, if a placement did.
    pub(crate) origin: Option<Origin>,
}

/// A placement, by its screen and its key. A widget that shows what plays finds the placement's icon by it, as the
/// configuration has it now, so that it shows no icon the configuration no longer names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) screen: ScreenId,
    pub(crate) placement: Slug,
}

/// What an output plays of Jukelet's (ADR 0014).
#[derive(Debug, Clone)]
pub(crate) struct Session {
    play: PlayId,
    asked: Asked,
    /// Whose it is, who or what started it and the accounts it streams with. Pausing, going on and the volume do not
    /// change it (F-SES-1).
    pub(crate) whose: Whose,
    /// The surface of the station whose press asked for what it plays, as "next" does, which a queue that goes on by
    /// itself keeps; none when a rule's action asked for it (D101). Who or what started the session is in `whose`.
    pub(crate) surface: Option<SurfaceId>,
    /// Whether it plays a live stream, which has no progress.
    live: bool,
    /// Where the output last said it is, and how long the item is, if it said.
    position_ms: Option<u64>,
    duration_ms: Option<u64>,
    /// The position last noted for progress: where it started, until it is noted again.
    noted_ms: u64,
    /// Where it was asked to start in the item: how long it has played is measured from there.
    from_ms: u64,
    /// The queue it plays from, if a press started it from a container.
    queue: Option<Queue>,
    /// The last transport the output reported for the request; nothing before its first report.
    transport: Option<Transport>,
    /// The last of playing and paused that the output reported for the request: nothing while it has never been
    /// audible.
    audible: Option<Transport>,
    /// Milliseconds the request has been starting, since it was made.
    waited: u64,
    /// Whether Jukelet asked the output to stop it and the output has not said since that it plays, so that its end
    /// is Jukelet's and not the output's own.
    stopping: bool,
    /// Whether where it is goes to its owner's progress: not for a session that "oops" undid (D72).
    tracked: bool,
    /// Whether an announcement plays over it, or it waits to be played again after one (ADR 0021).
    interrupted: bool,
    /// Whether the output no longer holds its request, which an announcement's clip replaced: reports about it are
    /// passed over, and a paused one that is going on plays again from where it is.
    detached: bool,
    /// What led to it, or to its stop: what its start and its end set off carry it (D100, D204).
    cause: Cause,
    /// The number of the request that started it, which names the session: it stays when the session is played again
    /// after an announcement.
    pub(crate) started: u64,
    /// Whether it started by itself, as a queue that goes on, rather than at a press.
    pub(crate) by_itself: bool,
    /// What the output last said it plays within the request, as the song a radio station names (F-ACT-8).
    pub(crate) told: Told,
    /// The account of a source's service that it streams with: what its request was made with, noted at the end of
    /// the step that made it.
    pub(crate) held: Holds,
}

/// Whose a session is (ADR 0014, F-SES-1, F-SES-9): its owner, who or what started it, and the account of each source
/// it streams with. It is fixed when the session starts, and every later request of the session carries it on: its
/// queue going on, "next", "previous", "oops", and going on with what was paused or what the output let go of while it
/// was paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Whose {
    /// The profile that owns what the session plays: its progress and listener state go there.
    pub(crate) owner: ConfigKey,
    pub(crate) origin: SessionOrigin,
    /// The account of each source, by the source, that the session's requests name for the source's items: the one the
    /// owner heard the first of them with when the session played it ([`Playback::take_account`]). A mode that starts
    /// or ends, or a profile's values that change, do not change it while the session goes on.
    pub(crate) accounts: BTreeMap<ConfigKey, Slug>,
}

impl Whose {
    /// A session that starts now for `owner`, from `origin`, which has taken no account yet.
    pub(crate) fn new(owner: ConfigKey, origin: SessionOrigin) -> Self {
        Self {
            owner,
            origin,
            accounts: BTreeMap::new(),
        }
    }

    /// Forgets the account of each source that `kept` does not keep, so that the session's next request for an item
    /// of the source takes the account anew.
    pub(crate) fn keep_accounts(&mut self, kept: &impl Fn(&ConfigKey, &Slug) -> bool) {
        self.accounts
            .retain(|source, account| kept(source, account));
    }
}

/// What play and pause is asked to do: what a press on its key does, pause or go on as the output is, or only one of
/// the two, as a call of the API asks (`playback.pause`, `playback.resume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Toggle {
    Either,
    Pause,
    Resume,
}

/// What account a session streams with, as its request was made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Holds {
    /// Not noted yet: the session was asked for in the step under way.
    #[default]
    Unnoted,
    /// None: it fetches a stream, reads a file, or plays an item of a source without accounts.
    Nothing,
    /// The account it streams with from the service of an item's source.
    Account(Held),
}

/// An account of a source that a session streams with from the source's service. One account of a service streams
/// in one place at a time (F-OUT-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) source: ConfigKey,
    pub(crate) account: Slug,
}

/// What an output says it plays within a request: a title and an artist, each if it says one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) title: Option<String>,
    pub(crate) artist: Option<String>,
}

/// What a session was when a press came, for "oops" to play again (D70, D72).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    pub(crate) item: ItemId,
    pub(crate) origin: Option<Origin>,
    pub(crate) whose: Whose,
    pub(crate) queue: Option<Queue>,
    pub(crate) position_ms: u64,
}

/// The state of a session as ADR 0014 names it. Suspended is not built; an ended session is no session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Asked for, and not yet audible.
    Starting,
    Playing,
    Paused,
    /// An announcement plays over it, or it waits to be played again after one (ADR 0021, F-PRG-9): not a takeover,
    /// and its tiles show it as playing.
    Interrupted,
}

impl Session {
    /// Whether it plays a live stream, as a radio station.
    pub(crate) fn live(&self) -> bool {
        self.live
    }

    /// The item it plays.
    pub(crate) fn item(&self) -> ItemId {
        self.asked.item
    }

    /// The title of the item it plays, as it was when the item was asked for.
    pub(crate) fn title(&self) -> &str {
        &self.asked.title
    }

    /// Whether it was last seen within [`END_SEEN`](crate::progress::END_SEEN) of its end: what an item that the
    /// output stopped by itself came to. An item stopped further from its end was stopped by someone else, on the
    /// speaker or in its app. Of an item whose length is unknown the core cannot tell an end from a takeover (contract
    /// 0.4 does not tell them apart), so it is taken for a takeover, and the speaker is not taken back from whoever took
    /// it (found by the review of D3).
    fn at_end(&self) -> bool {
        let position = self.position_ms.unwrap_or(0);
        (self.duration_ms)
            .is_some_and(|duration| position.saturating_add(crate::progress::END_SEEN) >= duration)
    }

    /// The entries of its queue after the one it plays, nothing without a queue.
    pub(crate) fn following(&self) -> &[ItemId] {
        (self.queue.as_ref()).map_or(&[], |queue| queue.items.get(queue.at + 1..).unwrap_or(&[]))
    }

    /// Whether `item` is an entry of the queue it plays from.
    pub(crate) fn queued(&self, item: ItemId) -> bool {
        (self.queue.as_ref()).is_some_and(|queue| queue.items.contains(&item))
    }

    /// What it is now, for "oops" to play it again, if it plays or is starting: a paused one is not played again.
    pub(crate) fn left(&self) -> Option<Left> {
        (self.state() != SessionState::Paused).then(|| Left {
            item: self.asked.item,
            origin: self.asked.origin.clone(),
            whose: self.whose.clone(),
            queue: self.queue.clone(),
            position_ms: self.position_ms.unwrap_or(self.from_ms),
        })
    }

    /// Where its owner is in the item, if the output has said, it is no live stream, and "oops" did not undo it.
    fn note(&self, left: bool) -> Option<Note> {
        let position_ms = self.position_ms.filter(|_| !self.live && self.tracked)?;
        Some(Note {
            owner: self.whose.owner.clone(),
            item: self.asked.item,
            position_ms,
            duration_ms: self.duration_ms,
            left,
            ended: false,
            from_ms: self.from_ms,
        })
    }

    /// Whether the output has never made the request audible: before its first report, and while it transitions.
    fn starting(&self) -> bool {
        self.audible.is_none() && matches!(self.transport, None | Some(Transport::Transitioning))
    }

    /// Its state. An output that transitions after it made the item audible keeps the state it had (found by the
    /// review of B5); one that reports it stopped has ended the session, which is gone by then.
    pub(crate) fn state(&self) -> SessionState {
        if self.interrupted {
            return SessionState::Interrupted;
        }
        match (self.transport, self.audible) {
            (Some(Transport::Playing), _) => SessionState::Playing,
            (Some(Transport::Paused), _) => SessionState::Paused,
            (_, Some(Transport::Paused)) => SessionState::Paused,
            (_, Some(_)) => SessionState::Playing,
            (_, None) => SessionState::Starting,
        }
    }
}

/// What an output plays of Jukelet's, or the start that timed out on it, as tiles show it.
pub(crate) struct Now<'a> {
    pub(crate) asked: &'a Asked,
    pub(crate) live: Live,
}

impl Playback {
    pub(crate) fn new(items: Vec<Item>, transformers: Vec<Transformer>) -> Self {
        Self {
            items: items.into_iter().map(|item| (item.id, item)).collect(),
            listed: BTreeMap::new(),
            through: BTreeMap::new(),
            containers: BTreeSet::new(),
            transformers,
            outputs: BTreeMap::new(),
            next_play: 1,
            last: BTreeMap::new(),
            notes: Vec::new(),
            lived: Vec::new(),
            cause: Cause::default(),
            following: None,
            network_away: false,
            internet_away: false,
            unreached: BTreeSet::new(),
            sign_ins: Vec::new(),
            kept_at: BTreeMap::new(),
        }
    }

    /// What the host knows of the sign-ins of its sources now, in place of what it said before.
    pub(crate) fn sign(&mut self, sources: Vec<crate::SourceSignIns>) {
        self.sign_ins = (sources.into_iter())
            .map(|said| SignIns {
                source: said.source,
                unsigned: said.unsigned.into_iter().collect(),
                refuses: said.refuses,
                refused: said.refused.into_iter().collect(),
                items: said.items.into_iter().collect(),
            })
            .collect();
    }

    /// The sources of the items that the node's own state keeps, in place of those it had: the entries of the lists
    /// of series and the favourites, which play after a restart before any source lists them again.
    pub(crate) fn keep_at(&mut self, kept: BTreeMap<ItemId, ConfigKey>) {
        self.kept_at = kept;
    }

    /// The source of an item, among the sources whose services ask for a sign-in: as the host names it, or else as
    /// the node's state keeps it.
    pub(crate) fn source_of(&self, item: ItemId) -> Option<&ConfigKey> {
        (self.sign_ins.iter())
            .find(|said| said.items.contains(&item))
            .map(|said| &said.source)
            .or_else(|| self.kept_at.get(&item))
    }

    /// The source of `item` and the account `profile` hears it with there, if that account is not signed in
    /// (F-SRC-9); the source without an account, if its service refuses the item, or every item, while the listener's
    /// account is signed in or the source has none. The account is
    /// the one the behaviour `core.account.<source>` names for the profile and the item (F-SRC-10), in the station's
    /// active `mode`; a source the configuration gives no accounts has no such behaviour. The type of an item that
    /// its source has not described is not known, so a value set for its type does not count until it is.
    pub(crate) fn unauthorised(
        &self,
        item: ItemId,
        behaviours: &Behaviours,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
    ) -> Option<(ConfigKey, Option<Slug>)> {
        self.unauthorised_with(item, |source| {
            self.listener_account(source, item, behaviours, profile, mode)
        })
    }

    /// [`Playback::unauthorised`] for the account that `account` gives of the item's source, as a session that took
    /// one for the source names it.
    pub(crate) fn unauthorised_with(
        &self,
        item: ItemId,
        account: impl FnOnce(&ConfigKey) -> Option<Slug>,
    ) -> Option<(ConfigKey, Option<Slug>)> {
        let source = self.source_of(item)?;
        let said = (self.sign_ins.iter()).find(|said| said.source == *source)?;
        let unsigned = account(source).filter(|account| said.unsigned.contains(account));
        match unsigned {
            Some(account) => Some((source.clone(), Some(account))),
            // Otherwise the source refuses the item itself, or everything, whatever the account.
            None if said.refuses || said.refused.contains(&item) => Some((source.clone(), None)),
            None => None,
        }
    }

    /// The account of `source` that `profile` hears `item` with (`core.account.<source>`, F-SRC-10), in the station's
    /// active `mode`, signed in or not; none for a source the configuration gives no accounts.
    pub(crate) fn listener_account(
        &self,
        source: &ConfigKey,
        item: ItemId,
        behaviours: &Behaviours,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
    ) -> Option<Slug> {
        let context = Context {
            profile: Some(profile),
            mode,
            item_type: self.item(item).and_then(|known| known.item_type),
            item: Some(item),
            ..Context::default()
        };
        let key = crate::behaviour::account_key(source.name());
        match behaviours.value(&key, &context) {
            Some(Value::Text(account)) => account.parse().ok(),
            _ => None,
        }
    }

    /// What the host knows of its connections now, in place of what it said before.
    pub(crate) fn connect(&mut self, network: bool, internet: bool, unreached: BTreeSet<ItemId>) {
        self.network_away = !network;
        self.internet_away = !internet;
        self.unreached = unreached;
    }

    /// The forms that need no connection that is away: the internet, or any network at all (ADR 0018).
    fn near(&self, forms: &[Form]) -> Vec<Form> {
        let away = |form: &Form| {
            (self.network_away && form.needs_network())
                || (self.internet_away && form.needs_internet())
        };
        (forms.iter()).filter(|form| !away(form)).cloned().collect()
    }

    /// Whether the item cannot play on `output` for a connection that is away (NF-OFF-2): its source said it could not
    /// reach it, whether or not the node knows the item from before, as from a cache; or the output would play it, but
    /// not from the forms that need no connection that is away; or, without a network, only through a transformer,
    /// which the output fetches from over the network. An output that is not attached is judged by the forms alone.
    /// An item whose source reaches it and that the output cannot play anyway is not offline: its tile says why not,
    /// as it did before. An item whose source cannot reach it is offline whatever its forms, as the source is what
    /// knows whether they still play: a folder on a drive that is not mounted names files that are not there.
    pub(crate) fn offline(&self, output: &ConfigKey, item: ItemId) -> bool {
        if self.unreached.contains(&item) {
            return true;
        }
        let Some(known) = self.item(item) else {
            return false;
        };
        if known.forms.is_empty() {
            return false;
        }
        let near = self.near(&known.forms);
        let Some(attached) = self.outputs.get(output) else {
            return near.is_empty();
        };
        if resolve(&known.forms, &attached.accepts, &self.transformers).is_err() {
            return false;
        }
        match resolve(&near, &attached.accepts, &self.transformers) {
            Err(_) => true,
            Ok(plan) => self.network_away && plan.via.is_some(),
        }
    }

    /// How `output` plays `item`, of what the two declare alone (ADR 0015): the first of the item's forms that the
    /// output takes, directly or through a transformer, or why it takes none. Connections are left out, so that the
    /// answer changes only when a declaration does: a press is refused first while what the item needs is away, and
    /// prefers a form that needs no connection that is away ([`Playback::play`]). Nothing for an item the core does
    /// not know and for an output that is not attached, of which nothing is declared.
    pub(crate) fn plan(
        &self,
        output: &ConfigKey,
        item: ItemId,
    ) -> Option<Result<Plan, NotPlayable>> {
        let known = self.item(item)?;
        let attached = self.outputs.get(output)?;
        Some(resolve(&known.forms, &attached.accepts, &self.transformers))
    }

    /// What an attached output declared that it plays.
    pub(crate) fn accepts(&self, output: &ConfigKey) -> Option<&Accepts> {
        self.outputs.get(output).map(|attached| &attached.accepts)
    }

    /// Whether a press on the item on `output` can only be refused because the output, which is attached, takes none
    /// of the forms the item is offered in (F-OUT-5): its tile says so before the press. An item without forms is not
    /// judged, and neither is one with entries, whatever forms it has itself: a press on a container that the output
    /// does not play whole plays or lists its entries (D74), which are judged when they are shown.
    pub(crate) fn unplayable(&self, output: &ConfigKey, item: ItemId) -> bool {
        self.item(item).is_some_and(|known| {
            !known.forms.is_empty()
                && !known.has_children
                && self.attached(output)
                && !self.playable(output, known)
        })
    }

    /// The items, the outputs of the stations, and the transformers changed. The outputs stay attached and go on
    /// playing what they play.
    pub(crate) fn set(
        &mut self,
        items: Vec<Item>,
        stations: &[ConfigKey],
        transformers: Vec<Transformer>,
    ) {
        self.items = items.into_iter().map(|item| (item.id, item)).collect();
        // What was asked for on an output that no station presses play on any more is not played again. The placement
        // that asked is kept: the widget takes its look only while it still stands for the item.
        self.last.retain(|output, _| stations.contains(output));
        self.transformers = transformers;
    }

    /// The next item of the queue of every session that plays from one: what plays when its item comes to its end.
    pub(crate) fn next_items(&self) -> impl Iterator<Item = ItemId> + '_ {
        (self.outputs.values())
            .filter_map(|attached| attached.playing.as_ref()?.queue.as_ref())
            .filter_map(|queue| queue.items.get(queue.at + 1).copied())
    }

    /// Puts what sources say now of `items` in place of what was known of them, and forgets those `gone`: the other
    /// items stay as they were.
    /// An entry still to come in a queue, taken in before it was described, that turns out to be a container, not to
    /// play on the queue's output or not to be had of its source (`gone`) is passed over, as it would have been had it
    /// been known when the queue was made.
    pub(crate) fn describe(&mut self, items: Vec<Item>, gone: &[ItemId]) {
        for id in gone {
            self.items.remove(id);
        }
        let described: Vec<ItemId> = items.iter().map(|item| item.id).collect();
        self.items
            .extend(items.into_iter().map(|item| (item.id, item)));
        let outputs: Vec<ConfigKey> = self.outputs.keys().cloned().collect();
        for output in outputs {
            // An entry its source said it does not have is passed over too, as it would not have been queued.
            let unusable: Vec<ItemId> = (described.iter())
                .filter(|id| {
                    (self.items.get(id))
                        .is_some_and(|item| item.has_children || !self.playable(&output, item))
                })
                .chain(gone)
                .copied()
                .collect();
            if unusable.is_empty() {
                continue;
            }
            let queue = (self.outputs.get_mut(&output))
                .and_then(|attached| attached.playing.as_mut())
                .and_then(|session| session.queue.as_mut());
            if let Some(queue) = queue {
                let at = queue.at;
                let mut index = 0;
                queue.items.retain(|entry| {
                    let keep = index <= at || !unusable.contains(entry);
                    index += 1;
                    keep
                });
            }
        }
    }

    /// Whether these are the items the core knows, as they are described.
    pub(crate) fn has_items(&self, items: &[Item]) -> bool {
        items.len() == self.items.len()
            && (items.iter()).all(|item| self.items.get(&item.id) == Some(item))
    }

    /// What `output`, a station's, plays, as the station's tiles show it.
    pub(crate) fn on<'a>(&'a self, output: &'a ConfigKey) -> OnOutput<'a> {
        OnOutput {
            playback: self,
            output,
        }
    }

    /// Whether `output` is attached and takes one of the item's forms, directly or through a transformer.
    pub(crate) fn playable(&self, output: &ConfigKey, item: &Item) -> bool {
        (self.outputs.get(output)).is_some_and(|attached| {
            resolve(&item.forms, &attached.accepts, &self.transformers).is_ok()
        })
    }

    /// Whether `output` is attached: it takes what Jukelet plays.
    pub(crate) fn attached(&self, output: &ConfigKey) -> bool {
        self.outputs.contains_key(output)
    }

    /// An output that attaches again starts with nothing playing: what it did meanwhile was not Jukelet's.
    pub(crate) fn attach(&mut self, output: ConfigKey, accepts: Accepts) -> Vec<Output> {
        self.outputs.insert(
            output.clone(),
            Attached {
                accepts,
                playing: None,
                failed: None,
                failed_for: 0,
                ended: None,
                strategies: Default::default(),
                announcing: None,
                waiting: Vec::new(),
                restoring: None,
                given_up: None,
                foreign: None,
            },
        );
        vec![Output::Event(Event::OutputAttached { output })]
    }

    /// An attached output accepts other forms; nothing else of it changes.
    pub(crate) fn declare(&mut self, output: &ConfigKey, accepts: Accepts) -> Vec<Output> {
        if let Some(attached) = self.outputs.get_mut(output) {
            attached.accepts = accepts;
        }
        Vec::new()
    }

    /// An output that leaves ends what it played as by itself: it is played again as an end is ([`Replay`]), and its
    /// owner's progress is where it was last seen.
    pub(crate) fn detach(&mut self, output: &ConfigKey) -> Vec<Output> {
        if let Some(session) =
            (self.outputs.get(output)).and_then(|attached| attached.playing.as_ref())
        {
            self.notes.extend(session.note(true));
            if session.audible.is_some() {
                self.lived.push(Lived {
                    output: output.clone(),
                    item: session.asked.item,
                    event: PlaybackEvent::Stopped,
                    cause: Cause::default(),
                });
            }
            Self::ended(
                &mut self.last,
                output,
                Ending::Ended,
                LeftPaused::of(session),
            );
        }
        match self.outputs.remove(output) {
            Some(attached) => {
                let mut outputs = vec![Output::Event(Event::OutputDetached {
                    output: output.clone(),
                })];
                // What was to be said there is not.
                let surfaces = (attached.announcing.iter().map(|active| active.surface()))
                    .chain(attached.waiting.iter().map(|waiting| waiting.surface()));
                outputs.extend(surfaces.map(|surface| {
                    Output::Event(Event::NotSpoken {
                        output: output.clone(),
                        surface,
                        reason: crate::announce::Unspoken::OutputUnavailable,
                    })
                }));
                outputs
            }
            None => Vec::new(),
        }
    }

    /// A press on `surface` asked for `item`, from the placement `origin` if a placement showed it, for the session
    /// `whose`: a new one, or one that goes on. Either the output is told to play it in a session of `whose`, which
    /// replaces the one it had, from `start_ms` unless it is a live stream, or the press is refused with the reason,
    /// or, when the output is still starting that item, the press is dropped and nothing is returned (flow 1: "a
    /// second press on a tile whose play command is still starting is dropped"). The progress of a replaced session
    /// is noted where it was left.
    /// `queue` is what plays after it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn play(
        &mut self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        item: ItemId,
        origin: Option<Origin>,
        whose: Whose,
        start_ms: u64,
        queue: Option<Queue>,
    ) -> Vec<Output> {
        let refuse = |reason| {
            vec![Output::Event(Event::PlayRefused {
                surface,
                item,
                reason,
            })]
        };
        // A press on what needs a connection that is away is refused at once, not after the start times out.
        if self.offline(output, item) {
            return refuse(Refusal::Offline);
        }
        let Some(known) = self.items.get(&item).or_else(|| self.listed.get(&item)) else {
            return refuse(Refusal::UnknownItem);
        };
        // A form that needs a connection that is away is not chosen while another will do.
        let near = self.near(&known.forms);
        let output = output.clone();
        let Some(attached) = self.outputs.get_mut(&output) else {
            return refuse(Refusal::OutputUnavailable { output });
        };
        if (attached.playing.as_ref())
            .is_some_and(|current| current.asked.item == item && current.starting())
        {
            return Vec::new();
        }
        let plan = (resolve(&near, &attached.accepts, &self.transformers))
            .or_else(|_| resolve(&known.forms, &attached.accepts, &self.transformers));
        let plan = match plan {
            Ok(plan) => plan,
            Err(reason) => return refuse(Refusal::NotPlayable(reason)),
        };
        let play = PlayId(self.next_play);
        self.next_play += 1;
        attached.failed = None;
        // What someone else played there is over: the request takes the output from it (D197).
        attached.foreign = None;
        self.last.insert(
            output.clone(),
            Last {
                item,
                origin: origin.clone(),
                queue: queue.clone(),
                ending: None,
                left: None,
            },
        );
        // The output plays this request in the place of whatever it had: an ended one is over.
        attached.ended = None;
        let live = matches!(plan.form, Form::HttpStream { live: true, .. });
        let start_ms = if live { 0 } else { start_ms };
        if let Some(replaced) = &attached.playing {
            self.notes.extend(replaced.note(true));
            if replaced.audible.is_some() {
                self.lived.push(Lived {
                    output: output.clone(),
                    item: replaced.asked.item,
                    event: PlaybackEvent::Stopped,
                    cause: self.cause,
                });
            }
        }
        // What an announcement interrupted is replaced, and not played again after it; a clip that the output plays
        // as a request is replaced with it.
        attached.forget_restore();
        let clip = attached.replace_clip(&output);
        attached.playing = Some(Session {
            play,
            started: play.0,
            by_itself: false,
            asked: Asked {
                item,
                title: known.title.clone(),
                origin,
            },
            whose,
            surface,
            live,
            position_ms: None,
            duration_ms: None,
            noted_ms: start_ms,
            from_ms: start_ms,
            queue,
            transport: None,
            audible: None,
            waited: 0,
            stopping: false,
            tracked: true,
            interrupted: false,
            detached: false,
            cause: self.cause,
            told: Told::default(),
            held: Holds::Unnoted,
        });
        let mut outputs: Vec<Output> = clip.into_iter().collect();
        outputs.extend([
            Output::Event(Event::PlayRequested {
                surface,
                output: output.clone(),
                item,
            }),
            Output::Effect(Effect::Play {
                output,
                play,
                item,
                plan,
                start_ms,
                account: None,
            }),
        ]);
        outputs
    }

    /// Asks the output to stop. Of an item the output has made audible nothing is recorded as stopped here: the
    /// output says when it has stopped, as it does when an item ends by itself. A start that is not audible yet is
    /// over at once, without a mark, because a person asked for it to end (found by the review of B5, where the
    /// timeout then said that it did not play). An output that plays nothing of Jukelet's is left alone.
    pub(crate) fn stop(&mut self, output: ConfigKey) -> Vec<Output> {
        let Some(attached) = self.outputs.get_mut(&output) else {
            return Vec::new();
        };
        // A session whose request a clip replaced on the output, or that is being played again after one, is not
        // played again: it ends now, as one that was stopped, and the output is told to stop the clip or the restore.
        // A session that an overlay interrupts is still the output's request, and is stopped as any.
        let restoring = attached.restoring.map(|restoring| restoring.play());
        if restoring.is_some()
            || (attached.playing.as_ref()).is_some_and(|current| current.detached)
        {
            let mut outputs = self.end_replaced(&output, restoring);
            outputs.push(Output::Effect(Effect::Stop { output }));
            return outputs;
        }
        match attached.playing.take() {
            Some(current) if current.starting() => {
                Self::ended(&mut self.last, &output, Ending::Stopped, None);
                attached.ended = Some(Ended {
                    play: current.play,
                    item: current.asked.item,
                    stops: 0,
                });
                vec![
                    Output::Event(Event::StartCancelled {
                        output: output.clone(),
                        item: current.asked.item,
                    }),
                    Output::Effect(Effect::Stop { output }),
                ]
            }
            Some(mut current) => {
                current.stopping = true;
                // Its end is what the stop did, and carries what led to the stop.
                current.cause = self.cause;
                attached.playing = Some(current);
                vec![Output::Effect(Effect::Stop { output })]
            }
            // A request the core ended may have started late: a stop a person asks for reaches the output while it stays
            // attached. One that leaves and comes back starts with nothing of Jukelet's, and is not stopped: what it
            // plays then may not be Jukelet's. What someone else plays is paused and turned down from a station, not
            // stopped (ADR 0014).
            // An announcement's clip is stopped as well: the output reports it over, and the next one may play.
            None if attached.ended.is_some() || attached.announcing.is_some() => {
                vec![Output::Effect(Effect::Stop { output })]
            }
            None => Vec::new(),
        }
    }

    /// The output reports the transport of a play request. A report about the output's current request is recorded.
    /// One about a request the core ended is answered: playing or paused with a stop again, a few times at most, and
    /// stopped by forgetting it. One about a request that was replaced, or from an output that plays nothing of
    /// Jukelet's, is not recorded.
    pub(crate) fn transport_changed(
        &mut self,
        output: ConfigKey,
        play: PlayId,
        state: Transport,
    ) -> Vec<Output> {
        if let Some(outputs) = self.announcement_reported(&output, play, state) {
            return outputs;
        }
        let mut outputs = self.session_reported(output.clone(), play, state);
        outputs.extend(self.next_announcement(&output));
        outputs
    }

    fn session_reported(
        &mut self,
        output: ConfigKey,
        play: PlayId,
        state: Transport,
    ) -> Vec<Output> {
        let Some(attached) = self.outputs.get_mut(&output) else {
            return Vec::new();
        };
        if let Some(ended) = &mut attached.ended
            && ended.play == play
        {
            return match state {
                Transport::Stopped => {
                    attached.ended = None;
                    Vec::new()
                }
                Transport::Transitioning => Vec::new(),
                // It started after all: told to stop again, a few times at most, and said.
                // Said once more when the core stops answering, and then not again, so that an output that keeps
                // reporting does not fill the log (found by the second round of the review of B5).
                Transport::Playing | Transport::Paused if ended.stops > STOPS_AFTER_END => {
                    Vec::new()
                }
                Transport::Playing | Transport::Paused => {
                    let again = ended.stops < STOPS_AFTER_END;
                    ended.stops += 1;
                    let event = Output::Event(Event::PlaysAfterEnd {
                        output: output.clone(),
                        item: ended.item,
                        stopped: again,
                    });
                    match again {
                        true => vec![event, Output::Effect(Effect::Stop { output })],
                        false => vec![event],
                    }
                }
            };
        }
        let Some(current) = &mut attached.playing else {
            return Vec::new();
        };
        // A session whose request an announcement replaced on the output has not ended by that.
        if play != current.play || current.detached {
            return Vec::new();
        }
        let item = current.asked.item;
        let changed = current.transport != Some(state);
        current.transport = Some(state);
        // A pause leaves the item where it is, for its progress.
        if state == Transport::Paused && changed {
            self.notes.extend(current.note(false));
        }
        if matches!(state, Transport::Playing | Transport::Paused) {
            if current.audible.is_none() {
                self.lived.push(Lived {
                    output: output.clone(),
                    item,
                    event: PlaybackEvent::Started,
                    cause: current.cause,
                });
            }
            current.audible = Some(state);
            // It plays on after all: an end that comes later is the output's own. A report that says again what the
            // output said before, as one sent before the stop arrived, does not say so.
            if changed {
                current.stopping = false;
            }
        }
        let mut outputs = vec![Output::Event(Event::PlaybackChanged {
            output: output.clone(),
            item,
            state,
        })];
        if state == Transport::Stopped {
            // A start that ends before it was ever audible, and that nobody asked to stop (that ends it at once), did
            // not play: its tiles say so, as after the timeout (found by the review of B5).
            let Some(current) = attached.playing.take() else {
                return outputs;
            };
            let ending = match (current.audible, current.stopping) {
                (None, _) => Ending::Failed,
                (Some(_), true) => Ending::Stopped,
                (Some(_), false) => Ending::Ended,
            };
            // Ended by itself, stopped, or taken over by someone else: its progress is where it was last seen
            // (F-PRG-6), and one that ended by itself may have come to its end.
            let ended = ending == Ending::Ended;
            (self.notes).extend(current.note(true).map(|note| Note { ended, ..note }));
            // Taken over midway is stopped as far as the rules go: only an end is an end.
            if current.audible.is_some() {
                let event = match ended && current.at_end() {
                    true => PlaybackEvent::Ended,
                    false => PlaybackEvent::Stopped,
                };
                self.lived.push(Lived {
                    output: output.clone(),
                    item,
                    event,
                    cause: current.cause,
                });
            }
            // An item that came to its end is followed by the next of its queue, for the session's owner.
            // One stopped midway was taken over or stopped on the speaker, and is not followed (found by the review of
            // D3).
            if ended
                && current.at_end()
                && let Some(queue) = (current.queue.as_ref())
                    .filter(|queue| queue.goes_on)
                    .and_then(|queue| queue.moved(1))
            {
                self.following = Some(Following {
                    output: output.clone(),
                    surface: current.surface,
                    whose: current.whose.clone(),
                    queue,
                    pressed: current.cause.pressed,
                });
            }
            // What the output let go of by itself while it held it paused was left there, also when someone else took
            // the output then; what Jukelet stopped was not.
            let left = LeftPaused::of(&current).filter(|_| ending == Ending::Ended);
            Self::ended(&mut self.last, &output, ending, left);
            if current.audible.is_none() {
                attached.failed = Some(current.asked);
                attached.failed_for = 0;
                outputs.push(Output::Event(Event::StartFailed { output, item }));
            }
        }
        outputs
    }

    /// The output says how far a request has played. A report about the output's current request is kept; each time
    /// the position has moved [`WRITE_EVERY`](crate::progress::WRITE_EVERY) since it was last noted, it is noted for the
    /// owner's progress. One about a request that was replaced is passed over.
    pub(crate) fn position_changed(
        &mut self,
        output: &ConfigKey,
        play: PlayId,
        elapsed_ms: u64,
        duration_ms: Option<u64>,
    ) {
        let Some(session) = (self.outputs.get_mut(output))
            .and_then(|attached| attached.playing.as_mut())
            .filter(|session| session.play == play)
        else {
            return;
        };
        session.position_ms = Some(elapsed_ms);
        session.duration_ms = duration_ms.or(session.duration_ms);
        if elapsed_ms.abs_diff(session.noted_ms) >= crate::progress::WRITE_EVERY {
            session.noted_ms = elapsed_ms;
            self.notes.extend(session.note(false));
        }
    }

    /// The output says what it plays within a request, as the song a radio station names (F-ACT-8): a title or an
    /// artist of spaces is none. One about a request that was replaced is passed over.
    pub(crate) fn metadata_changed(&mut self, output: &ConfigKey, play: PlayId, told: Told) {
        let said = |text: Option<String>| {
            text.map(|text| String::from(text.trim()))
                .filter(|text| !text.is_empty())
        };
        if let Some(session) = (self.outputs.get_mut(output))
            .and_then(|attached| attached.playing.as_mut())
            .filter(|session| session.play == play)
        {
            session.told = Told {
                title: said(told.title),
                artist: said(told.artist),
            };
        }
    }

    /// The output says what it plays that Jukelet did not start, or that it is over (F-SES-8): kept, with a title or
    /// an artist of spaces as none, and a state of stopped as its end. Returns what is kept, or none for a report
    /// that is passed over. Nothing of it is recorded, as it is no item.
    ///
    /// An output says nothing of someone else while a request of Jukelet's starts, plays or is paused on it, and
    /// reports that request stopped first when someone else takes it. A report that comes meanwhile was sent before
    /// the request and is passed over: kept, it would show the other's playback again once the request ends.
    pub(crate) fn foreign_changed(
        &mut self,
        output: &ConfigKey,
        playing: Option<Foreign>,
    ) -> Option<Option<Foreign>> {
        let attached = self.outputs.get_mut(output)?;
        if attached.playing.is_some() {
            return None;
        }
        let said = |text: Option<String>| {
            text.map(|text| String::from(text.trim()))
                .filter(|text| !text.is_empty())
        };
        attached.foreign =
            (playing.filter(|foreign| foreign.state != Transport::Stopped)).map(|foreign| {
                Foreign {
                    state: foreign.state,
                    title: said(foreign.title),
                    artist: said(foreign.artist),
                }
            });
        Some(attached.foreign.clone())
    }

    /// What `output` plays that Jukelet did not start, while it has no session of Jukelet's: that one comes first,
    /// should the output report both.
    pub(crate) fn foreign(&self, output: &ConfigKey) -> Option<&Foreign> {
        let attached = self.outputs.get(output)?;
        match attached.playing {
            Some(_) => None,
            None => attached.foreign.as_ref(),
        }
    }

    /// Notes where every session is, as the node shuts down.
    pub(crate) fn shut_down(&mut self) {
        let sessions = self
            .outputs
            .values()
            .filter_map(|attached| attached.playing.as_ref());
        let notes: Vec<Note> = sessions.filter_map(|session| session.note(false)).collect();
        self.notes.extend(notes);
    }

    /// Where `owner`'s session on `output`, a station's, is in `item`, if it plays that item: what is stored of it
    /// may be up to half a minute old (found by the review of D2).
    pub(crate) fn here(&self, output: &ConfigKey, item: ItemId, owner: &ConfigKey) -> Option<u64> {
        let session = self.session(output)?;
        (session.asked.item == item && session.whose.owner == *owner)
            .then_some(session.position_ms)
            .flatten()
    }

    /// Puts back the entry a queue goes on to, for the core to play at the end of the step as after an item that came
    /// to its end: once the node knows what it is.
    pub(crate) fn follow_again(&mut self, following: Following) {
        self.following = Some(following);
    }

    /// The item that follows one that came to its end, once, for the core to play.
    pub(crate) fn take_following(&mut self) -> Option<Following> {
        self.following.take()
    }

    /// Where the station's session is in its queue, moved by `by` items, with how long it has played since it
    /// started, which may have been later on in the item: for the keys of next and previous. Nothing without a session
    /// or a queue, or past either end of the queue. `pressed` says whether a person's press asks for it, whose mark
    /// what it plays then carries (ADR 0043).
    pub(crate) fn step_queue(
        &self,
        output: &ConfigKey,
        by: isize,
        pressed: bool,
    ) -> Option<(Following, Option<u64>)> {
        let session = self.session(output)?;
        let queue = session.queue.as_ref()?.moved(by)?;
        let following = Following {
            output: output.clone(),
            surface: session.surface,
            whose: session.whose.clone(),
            queue,
            pressed,
        };
        let played = (session.position_ms).map(|at| at.saturating_sub(session.from_ms));
        Some((following, played))
    }

    /// The artist that `output`'s session waits for with a queue that holds `item`, if a press named one, or else the
    /// one the item last asked for there waits for: an answer that comes after the session ended is that queue's.
    pub(crate) fn awaited(&self, output: &ConfigKey, item: ItemId) -> Option<Awaited> {
        let of = |queue: &Option<Queue>| {
            (queue.as_ref())
                .filter(|queue| queue.artist && queue.items.contains(&item))
                .and_then(|queue| queue.named)
        };
        (self.session(output))
            .and_then(|session| of(&session.queue))
            .or_else(|| of(&self.last.get(output)?.queue))
    }

    /// Puts `items` after the item of `output`'s session as its queue, where the session's queue waits for an artist's
    /// tracks and holds `item`, which they were listed for, and for the item last asked for there too. What the queue
    /// held up to the item that plays stays before them, and none of those is put after it again.
    pub(crate) fn follow_with(&mut self, output: &ConfigKey, item: ItemId, items: &[ItemId]) {
        let followed = |queue: &Option<Queue>| {
            let queue =
                (queue.as_ref()).filter(|queue| queue.artist && queue.items.contains(&item))?;
            let mut played = queue.items[..=queue.at].to_vec();
            let after: Vec<ItemId> = (items.iter().copied())
                .filter(|entry| !played.contains(entry))
                .collect();
            played.extend(after);
            Some(Queue {
                items: played,
                at: queue.at,
                goes_on: queue.goes_on,
                artist: false,
                named: None,
                resumes: queue.resumes,
            })
        };
        if let Some(session) =
            (self.outputs.get_mut(output)).and_then(|attached| attached.playing.as_mut())
            && let Some(queue) = followed(&session.queue)
        {
            session.queue = Some(queue);
        }
        if let Some(last) = self.last.get_mut(output)
            && let Some(queue) = followed(&last.queue)
        {
            last.queue = Some(queue);
        }
    }

    /// Where sessions are in their items since this was last asked.
    pub(crate) fn take_notes(&mut self) -> Vec<Note> {
        core::mem::take(&mut self.notes)
    }

    /// What started, ended and stopped being heard since this was last asked.
    pub(crate) fn take_lived(&mut self) -> Vec<Lived> {
        core::mem::take(&mut self.lived)
    }

    /// Whether the output plays something of Jukelet's that is heard: started, and not paused.
    pub(crate) fn sounding(&self, output: &ConfigKey) -> bool {
        (self.session(output)).is_some_and(|session| session.audible == Some(Transport::Playing))
    }

    /// The title of an item the node knows.
    pub(crate) fn title(&self, item: ItemId) -> Option<&str> {
        self.item(item).map(|item| item.title.as_str())
    }

    /// An item the node knows: of the configuration, or an entry a source listed.
    pub(crate) fn item(&self, item: ItemId) -> Option<&Item> {
        self.items.get(&item).or_else(|| self.listed.get(&item))
    }

    /// The containers `item` is inside by its source (D99), the nearest first: those that any description of it the
    /// node has names, the configuration's and a listing's, since one read from a cache written before may name none;
    /// and after each of them what the node listed that container through, so that a rule on a collection that lists
    /// a folder selects a file of the folder reached from a key of its own. Each is named once.
    pub(crate) fn ancestors(&self, item: ItemId) -> Vec<ItemId> {
        let described = [self.items.get(&item), self.listed.get(&item)];
        let mut seen = BTreeSet::new();
        let mut ancestors = Vec::new();
        for container in described
            .into_iter()
            .flatten()
            .flat_map(|item| &item.ancestors)
        {
            for container in core::iter::once(container).chain(self.through(*container)) {
                if *container != item && seen.insert(*container) {
                    ancestors.push(*container);
                }
            }
        }
        ancestors
    }

    /// The entries a source listed for a container, as it describes them now, in place of what it said of them before.
    pub(crate) fn learn(&mut self, entries: &[Item]) {
        for entry in entries {
            self.listed.insert(entry.id, entry.clone());
        }
    }

    /// [`Playback::learn`] for the entries of `container`: each was listed through it, and through what it was listed
    /// through. An entry listed through several containers, such as the entries of a container that a collection takes,
    /// keeps them all, the latest first, so that a rule that names any of them selects it.
    pub(crate) fn learn_in(&mut self, entries: &[Item], container: ItemId) {
        self.learn_through(entries, &[container]);
    }

    /// [`Playback::learn_in`] for entries listed through `containers`, the nearest first, as the episodes of a season
    /// are through the season and the series' container.
    pub(crate) fn learn_through(&mut self, entries: &[Item], containers: &[ItemId]) {
        self.learn(entries);
        let mut path = Vec::new();
        for container in containers {
            path.push(*container);
            path.extend(self.through(*container).iter().copied());
        }
        for entry in entries {
            let mut through = path.clone();
            through.extend(self.through(entry.id).iter().copied());
            let mut seen = BTreeSet::new();
            // A container listed as its own entry, or through itself, adds nothing.
            through.retain(|container| *container != entry.id && seen.insert(*container));
            if entry.has_children {
                self.containers.insert(entry.id);
            }
            self.through.insert(entry.id, through);
        }
    }

    /// The item last asked for on `output`, the placement that asked for it and the queue it played from.
    pub(crate) fn last_asked(
        &self,
        output: &ConfigKey,
    ) -> Option<(ItemId, Option<&Origin>, Option<&Queue>)> {
        let last = self.last.get(output)?;
        Some((last.item, last.origin.as_ref(), last.queue.as_ref()))
    }

    /// Where `owner` left `item` on `output` when the output let go of it while it was paused, if nothing was asked
    /// for there since (D234).
    pub(crate) fn left(&self, output: &ConfigKey, item: ItemId, owner: &ConfigKey) -> Option<u64> {
        let last = self.last.get(output).filter(|last| last.item == item)?;
        let left = last
            .left
            .as_ref()
            .filter(|left| left.whose.owner == *owner)?;
        Some(left.position_ms)
    }

    /// The containers `item` was listed through, the nearest first; none for an item of the configuration or one the
    /// node no longer knows how it found.
    pub(crate) fn through(&self, item: ItemId) -> &[ItemId] {
        self.through.get(&item).map_or(&[], Vec::as_slice)
    }

    /// The item a press on play and pause with `replay` would play on `output`: the item paused there, which it
    /// resumes, or the item it plays again (D19) when nothing of Jukelet's plays, is paused or starts there.
    /// Over what someone else plays there, a press plays nothing: it pauses that or goes on with it (D197).
    pub(crate) fn would_play(&self, output: &ConfigKey, replay: Replay) -> Option<ItemId> {
        match self.now(output) {
            Some(now) if now.live == Live::Paused => return Some(now.asked.item),
            Some(now) if now.live != Live::Failed => return None,
            _ => {}
        }
        if self.foreign(output).is_some() {
            return None;
        }
        (self.last.get(output))
            .filter(|last| last.left.is_some() || replays(replay, last.ending))
            .map(|last| last.item)
    }

    /// The owner of the session whose item the output let go of while it held it paused, if nothing was asked for
    /// there since: a going on plays it again for that owner (D234).
    pub(crate) fn left_owner(&self, output: &ConfigKey) -> Option<&ConfigKey> {
        let left = self.last.get(output)?.left.as_ref()?;
        Some(&left.whose.owner)
    }

    /// Whose session played `item` on `output` if the output let go of it while it held it paused, so that it goes on
    /// in that session (F-PRG-10).
    pub(crate) fn left_whose(&self, output: &ConfigKey, item: ItemId) -> Option<&Whose> {
        let last = self.last.get(output).filter(|last| last.item == item)?;
        last.left.as_ref().map(|left| &left.whose)
    }

    /// Forgets the entries that sources listed except those `kept` and those an output plays, did not play or was
    /// last asked for, so that what the station shows and plays again stays known while lists come and go.
    pub(crate) fn forget_listed(&mut self, kept: impl Fn(ItemId) -> bool) {
        let mut used: Vec<ItemId> = (self.last.values()).map(|last| last.item).collect();
        // What a queue plays next must stay known, also when the list it came from is gone.
        let queues = (self.last.values().filter_map(|last| last.queue.as_ref()))
            .chain(self.outputs.values().filter_map(|attached| {
                attached
                    .playing
                    .as_ref()
                    .and_then(|session| session.queue.as_ref())
            }))
            .chain(self.following.iter().map(|following| &following.queue));
        for queue in queues {
            used.extend(queue.items.iter().copied());
        }
        for attached in self.outputs.values() {
            used.extend(attached.playing.iter().map(|current| current.asked.item));
            used.extend(attached.failed.iter().map(|failed| failed.item));
        }
        // What a container was listed through is kept after the container is forgotten, for as long as the node
        // runs, so that what is listed through it again, entered from a placement or a list kept on screen, is still
        // selected by a rule that names a container above it (D95). Containers are few beside their entries.
        self.listed
            .retain(|item, _| kept(*item) || used.contains(item));
        let (listed, containers) = (&self.listed, &self.containers);
        self.through
            .retain(|item, _| listed.contains_key(item) || containers.contains(item));
    }

    /// What `output` plays of Jukelet's and how, or the start that timed out on it; nothing if neither.
    pub(crate) fn now(&self, output: &ConfigKey) -> Option<Now<'_>> {
        let attached = self.outputs.get(output)?;
        if let Some(current) = &attached.playing {
            let live = match current.state() {
                SessionState::Starting => Live::Starting,
                SessionState::Playing | SessionState::Interrupted => Live::Playing,
                SessionState::Paused => Live::Paused,
            };
            return Some(Now {
                asked: &current.asked,
                live,
            });
        }
        (attached.failed.as_ref()).map(|asked| Now {
            asked,
            live: Live::Failed,
        })
    }

    /// Whether where the session of `output` is goes to its owner's progress from now on: not once "oops" undid it
    /// (D72).
    pub(crate) fn track(&mut self, output: &ConfigKey, tracked: bool) {
        let session = (self.outputs.get_mut(output)).and_then(|attached| attached.playing.as_mut());
        if let Some(session) = session {
            session.tracked = tracked;
        }
    }

    /// The outputs' sessions.
    pub(crate) fn sessions(&self) -> impl Iterator<Item = (&ConfigKey, &Session)> {
        (self.outputs.iter())
            .filter_map(|(output, attached)| Some((output, attached.playing.as_ref()?)))
    }

    /// The session just started on `output` started by itself, as a queue that goes on.
    pub(crate) fn started_by_itself(&mut self, output: &ConfigKey) {
        if let Some(session) =
            (self.outputs.get_mut(output)).and_then(|attached| attached.playing.as_mut())
        {
            session.by_itself = true;
        }
    }

    /// The session of an output, if it has one.
    pub(crate) fn session(&self, output: &ConfigKey) -> Option<&Session> {
        self.outputs.get(output)?.playing.as_ref()
    }

    /// Forgets the accounts that `kept` does not keep in every session and in all that goes on as one: the queue that
    /// waits to go on, and what an output let go of while it was paused.
    pub(crate) fn keep_accounts(&mut self, kept: &impl Fn(&ConfigKey, &Slug) -> bool) {
        let sessions = (self.outputs.values_mut()).filter_map(|attached| attached.playing.as_mut());
        for session in sessions {
            session.whose.keep_accounts(kept);
        }
        if let Some(following) = self.following.as_mut() {
            following.whose.keep_accounts(kept);
        }
        for left in self.last.values_mut().filter_map(|last| last.left.as_mut()) {
            left.whose.keep_accounts(kept);
        }
    }

    /// Notes that the session of `output` streams the items of `source` with `account`, if it took none for the source
    /// yet: its first request for an item of the source was made with it, and every later one names it (ADR 0014).
    pub(crate) fn take_account(&mut self, output: &ConfigKey, source: &ConfigKey, account: Slug) {
        if let Some(session) =
            (self.outputs.get_mut(output)).and_then(|attached| attached.playing.as_mut())
        {
            (session.whose.accounts.entry(source.clone())).or_insert(account);
        }
    }

    /// Notes the account the session of `output` streams with, as its request was made: none, if `held` is none.
    pub(crate) fn hold(&mut self, output: &ConfigKey, held: Option<Held>) {
        if let Some(session) =
            (self.outputs.get_mut(output)).and_then(|attached| attached.playing.as_mut())
        {
            session.held = match held {
                Some(held) => Holds::Account(held),
                None => Holds::Nothing,
            };
        }
    }

    /// The sessions of the outputs other than `except` that hold the account they stream with: those that are
    /// starting, play, or wait for an announcement to end (ADR 0021), and that Jukelet did not ask to stop. A paused
    /// session does not hold it: the service lets another stream take the account from a paused one, and going on with
    /// it is a start like any other.
    pub(crate) fn holding<'a>(
        &'a self,
        except: &'a ConfigKey,
    ) -> impl Iterator<Item = (&'a ConfigKey, &'a Session)> + 'a {
        (self.outputs.iter())
            .filter(move |(output, _)| *output != except)
            .filter_map(|(output, attached)| Some((output, attached.playing.as_ref()?)))
            .filter(|(_, session)| !session.stopping && session.state() != SessionState::Paused)
    }

    /// The service whose client `output` would play `item` with, as [`Playback::play`] resolves its plan: none when
    /// the output would fetch a stream or read a file, when it cannot play the item, and when either is not known.
    pub(crate) fn service_of(&self, output: &ConfigKey, item: ItemId) -> Option<Slug> {
        let known = self.items.get(&item).or_else(|| self.listed.get(&item))?;
        let accepts = &self.outputs.get(output)?.accepts;
        let near = self.near(&known.forms);
        let plan = (resolve(&near, accepts, &self.transformers))
            .or_else(|_| resolve(&known.forms, accepts, &self.transformers))
            .ok()?;
        match plan.form {
            Form::ServiceUri { service, .. } => Some(service),
            _ => None,
        }
    }

    /// The request of Jukelet's `output` plays or has paused, if any.
    pub(crate) fn current_play(&self, output: &ConfigKey) -> Option<PlayId> {
        let attached = self.outputs.get(output)?;
        attached.playing.as_ref().map(|current| current.play)
    }

    /// A press on play and pause: the station's output is told to pause what it plays of Jukelet's, or to go on with
    /// what it paused, whoever owns the session; with neither, to pause what someone else plays there or to go on with
    /// it (D197); with nothing at all, the item last asked for plays again (D19), in the new session `whose`, of the
    /// active profile, from where `start_of` says for the item. What the output let go of while it was paused goes on
    /// instead from where it was left, in the session it was left in (D234). While a request is still starting, or
    /// nothing was asked for yet, the press changes nothing and says so (F-RULE-5).
    ///
    /// A call of the API that only pauses or only goes on (`toggle`) asks the same of the output where the press would
    /// ask that, and changes nothing where the output is already where the call wants it; where the press would ask
    /// the other, or nothing plays or is paused, a pause is refused as the press is. `surface` is none for a call.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn play_pause(
        &mut self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        replay: Replay,
        toggle: Toggle,
        whose: Whose,
        start_of: impl FnOnce(ItemId) -> u64,
    ) -> Vec<Output> {
        let output = output.clone();
        let pause = |output: ConfigKey| match toggle {
            Toggle::Resume => Vec::new(),
            _ => vec![
                Output::Event(Event::PauseAsked {
                    output: output.clone(),
                }),
                Output::Effect(Effect::Pause { output }),
            ],
        };
        let resume = |output: ConfigKey| match toggle {
            Toggle::Pause => Vec::new(),
            _ => vec![
                Output::Event(Event::ResumeAsked {
                    output: output.clone(),
                }),
                Output::Effect(Effect::Resume { output }),
            ],
        };
        match self
            .session(&output)
            .map(|session| (session.state(), session.detached))
        {
            // While an announcement plays over it, or it waits to be played again, there is nothing to pause or play.
            Some((SessionState::Interrupted, _)) => {
                return vec![Output::Event(Event::PlayPauseRefused { surface, output })];
            }
            // Paused already, for a call that pauses.
            Some((SessionState::Paused, true)) if toggle == Toggle::Pause => return Vec::new(),
            // A paused session that the output no longer holds plays again from where it is.
            Some((SessionState::Paused, true)) => {
                let mut outputs = self.play_again(&output, surface);
                if (outputs.iter())
                    .any(|output| matches!(output, Output::Effect(Effect::Play { .. })))
                {
                    outputs.insert(
                        0,
                        Output::Event(Event::ResumeAsked {
                            output: output.clone(),
                        }),
                    );
                }
                return outputs;
            }
            _ => {}
        }
        match self.now(&output).map(|now| now.live) {
            Some(Live::Playing) => pause(output),
            Some(Live::Paused) => resume(output),
            // What starts will play: a call that goes on has nothing to ask.
            Some(Live::Starting) if toggle == Toggle::Resume => Vec::new(),
            // While a request starts there is nothing to pause yet, nor to play again.
            Some(Live::Starting) => {
                vec![Output::Event(Event::PlayPauseRefused { surface, output })]
            }
            // Someone else plays there, or paused: the press pauses it or goes on with it through the output, and never
            // takes the output from it (D197). While it starts there is nothing to pause yet.
            _ if let Some(foreign) = self.foreign(&output) => match foreign.state {
                Transport::Playing => pause(output),
                Transport::Paused => resume(output),
                _ => vec![Output::Event(Event::PlayPauseRefused { surface, output })],
            },
            // Nothing plays or is paused, and a call that pauses has nothing to pause.
            _ if toggle == Toggle::Pause => {
                vec![Output::Event(Event::PlayPauseRefused { surface, output })]
            }
            // Nothing of Jukelet's or of anyone else plays or is paused: the item last asked for plays again, as the
            // key's `replay` says (D19). An output that cannot tell what others play on it does not say so: with
            // `always`, a press may take it from them, which the owner accepted; `after-stop` does not play again what
            // the output stopped by itself. What the output let go of while it was paused goes on as what is paused
            // does, whatever `replay` says (D234).
            _ => match self.last.get(&output).cloned() {
                Some(last) if last.left.is_some() || replays(replay, last.ending) => {
                    let (whose, start_ms, cause) = match &last.left {
                        Some(left) => (left.whose.clone(), left.position_ms, left.cause),
                        None => (whose, start_of(last.item), self.cause),
                    };
                    let Last {
                        item,
                        origin,
                        queue,
                        ..
                    } = last;
                    // What was left paused goes on with what led to it, as a session the output still holds does when
                    // it is resumed: a press on play and pause changes neither whose it is nor what set it off (ADR
                    // 0014, ADR 0043). Played again as it ended, it is the press's.
                    let pressed = core::mem::replace(&mut self.cause, cause);
                    let outputs = self.play(&output, surface, item, origin, whose, start_ms, queue);
                    self.cause = pressed;
                    outputs
                }
                _ => vec![Output::Event(Event::PlayPauseRefused { surface, output })],
            },
        }
    }

    /// Whether a request is starting on some output, or a start that did not play is shown, so that time going by
    /// matters.
    pub(crate) fn waits(&self) -> bool {
        (self.outputs.values()).any(|attached| {
            attached.playing.as_ref().is_some_and(Session::starting)
                || attached.failed.is_some()
                || attached.announces()
        })
    }

    /// Time went by. A request that has been starting for [`STARTING_TIMEOUT`] is given up: the output is told to
    /// stop, which it reports as for any other request, and the item's tiles say that it did not play, for
    /// [`FAILED_SHOWN`] or until the next request or press; a mark shown that long goes.
    pub(crate) fn pass(&mut self, millis: u32) -> Vec<Output> {
        let timeout = STARTING_TIMEOUT.as_millis() as u64;
        let mut outputs = Vec::new();
        for attached in self.outputs.values_mut() {
            if attached.failed.is_some() {
                attached.failed_for = attached.failed_for.saturating_add(u64::from(millis));
                if attached.failed_for >= FAILED_SHOWN.as_millis() as u64 {
                    attached.failed = None;
                }
            }
        }
        for (output, attached) in &mut self.outputs {
            let Some(current) = attached
                .playing
                .as_mut()
                .filter(|current| current.starting())
            else {
                continue;
            };
            current.waited = current.waited.saturating_add(u64::from(millis));
            if current.waited < timeout {
                continue;
            }
            let Some(current) = attached.playing.take() else {
                continue;
            };
            outputs.push(Output::Event(Event::StartTimedOut {
                output: output.clone(),
                item: current.asked.item,
            }));
            outputs.push(Output::Effect(Effect::Stop {
                output: output.clone(),
            }));
            attached.ended = Some(Ended {
                play: current.play,
                item: current.asked.item,
                stops: 0,
            });
            attached.failed = Some(current.asked);
            attached.failed_for = 0;
            Self::ended(&mut self.last, output, Ending::Failed, None);
        }
        outputs.extend(self.pass_announcements(millis));
        outputs
    }

    fn ended(
        last: &mut BTreeMap<ConfigKey, Last>,
        output: &ConfigKey,
        ending: Ending,
        left: Option<LeftPaused>,
    ) {
        if let Some(last) = last.get_mut(output) {
            last.ending = Some(ending);
            last.left = left;
        }
    }

    /// A press on the station of `output`: the mark of a start that timed out there has said what it had to.
    pub(crate) fn forget_failure(&mut self, output: &ConfigKey) {
        if let Some(attached) = self.outputs.get_mut(output) {
            attached.failed = None;
        }
    }
}

/// What one station's output plays, as the station's tiles show it.
#[derive(Clone, Copy)]
pub(crate) struct OnOutput<'a> {
    playback: &'a Playback,
    output: &'a ConfigKey,
}

impl<'a> OnOutput<'a> {
    /// The title of an item, as the sources describe it.
    pub(crate) fn title(&self, item: ItemId) -> Option<&'a str> {
        self.playback.title(item)
    }

    /// Whether the item's source has a picture of it.
    pub(crate) fn artwork(&self, item: ItemId) -> bool {
        self.playback.item(item).is_some_and(|item| item.artwork)
    }

    /// Whether the picture of the item is to be shown as its source gave it (the policy `artwork-as-given`).
    pub(crate) fn artwork_as_given(&self, item: ItemId) -> bool {
        (self.playback.item(item)).is_some_and(|item| item.policy.artwork_as_given)
    }

    /// Whether what plays of the item is to be named where it is shown (the policy `metadata-required`).
    pub(crate) fn metadata_required(&self, item: ItemId) -> bool {
        (self.playback.item(item)).is_some_and(|item| item.policy.metadata_required)
    }

    /// The rule of `denials` that refuses to play `item`, as the node knows the item: with the containers its source
    /// keeps it in (D99) and those it was listed through (D95), as the command gate checks it.
    pub(crate) fn denial(
        &self,
        item: ItemId,
        denials: &crate::rules::PlayDenials,
    ) -> Option<crate::rules::Denial> {
        if denials.is_empty() {
            return None;
        }
        let ancestors = self.playback.ancestors(item);
        denials.denial(&crate::rules::Played {
            item,
            item_type: self.playback.item(item).and_then(|known| known.item_type),
            ancestors: &ancestors,
            through: self.playback.through(item),
        })
    }

    /// Whether the item needs a connection that is away (ADR 0018).
    pub(crate) fn offline(&self, item: ItemId) -> bool {
        self.playback.offline(self.output, item)
    }

    /// Whether the account `profile` hears the item with at its source is not signed in (F-SRC-9).
    pub(crate) fn unauthorised(
        &self,
        item: ItemId,
        behaviours: &Behaviours,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
    ) -> bool {
        (self.playback.unauthorised(item, behaviours, profile, mode)).is_some()
    }

    /// Whether the output plays none of the forms the item is offered in (F-OUT-5).
    pub(crate) fn unplayable(&self, item: ItemId) -> bool {
        self.playback.unplayable(self.output, item)
    }

    /// What the output plays of Jukelet's and how, or the start that timed out on it.
    pub(crate) fn now(&self) -> Option<Now<'a>> {
        self.playback.now(self.output)
    }

    /// The output's session, if it has one.
    pub(crate) fn session(&self) -> Option<&'a Session> {
        self.playback.session(self.output)
    }

    /// How a tile that shows `item` should look, given what the output plays.
    pub(crate) fn live(&self, item: ItemId) -> Live {
        match self.now() {
            Some(now) if now.asked.item == item => now.live,
            _ => Live::Idle,
        }
    }

    /// Whether an entry of a series plays here for `profile`: the core knows it, it is no container, the output plays
    /// it, and `core.hidden` does not hide it from the profile (F-SRC-6). "Continue series" chooses among these
    /// entries, queues them and counts them on its key, so that its count is full when it has nothing left to play.
    /// `mode` is the station's active mode, whose values are above the others (rung 10).
    pub(crate) fn usable(
        &self,
        entry: ItemId,
        behaviours: &Behaviours,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
    ) -> bool {
        (self.playback.item(entry)).is_some_and(|known| {
            let context = Context {
                profile: Some(profile),
                mode,
                item_type: known.item_type,
                item: Some(entry),
                ..Context::default()
            };
            !known.has_children
                && self.playback.playable(self.output, known)
                && behaviours.value(HIDDEN, &context) != Some(&Value::Boolean(true))
        })
    }

    /// What the output plays that Jukelet did not start, while it has no session of Jukelet's.
    pub(crate) fn foreign(&self) -> Option<&'a Foreign> {
        self.playback.foreign(self.output)
    }

    /// Whether the output plays a request of Jukelet's, or what someone else started, which a press on play and pause
    /// would pause.
    pub(crate) fn plays(&self) -> bool {
        self.now().is_some_and(|now| now.live == Live::Playing)
            || self
                .foreign()
                .is_some_and(|foreign| foreign.state == Transport::Playing)
    }
}
