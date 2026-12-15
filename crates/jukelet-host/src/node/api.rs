//! The application API on a node (ADR 0007): the operations of `jukelet-api`, without a transport.
//!
//! The HTTP and WebSocket server in front of these is a thin layer; everything a client can ask or do is here
//! and is tested here.
//!
//! Every operation is asked by a [`Caller`], and decides here, from the caller's grants, whether the caller may do
//! what it asks (ADR 0023), so that every way of asking passes the same check. Most of what the operations built so
//! far do, anyone who reaches the API may do; `audit.log` is read only by a caller that may administer the node. An
//! operation that does what an administrator would want traced writes it to the audit trail with its caller.

use super::contain::NOT_SHOWN;
use super::sign_ins;
use super::{Author, Configuration, Node, TakeBack};
use crate::audit;
use crate::caller::{Caller, ProfileScope};
use crate::config::schema;
use crate::history::read::{self as history_read, NotAPeriod, Period};
use crate::history::trim as history_trim;
use jukelet_api::Operation;
use jukelet_api::account::{
    BeginSignIn, BringBack, CompleteSignIn, FinishSignIn, Notice, NoticeKind, Noticed, SignInBegun,
    SignInCompleted, SignInFinished, SignInState, SignOut,
};
use jukelet_api::audit::{Audited, Entry as Audit, Log as AuditLog, Trail};
use jukelet_api::behaviour::{Explain, Explained, Found};
use jukelet_api::config::{
    Change, Current, Get as ConfigGet, History as ConfigHistory,
    HistoryDelete as ConfigHistoryDelete, Overridden, Restore, Revert, Schema as ConfigSchema,
    StepKind, Steps, Undo,
};
use jukelet_api::error::{Error, ErrorKind};
use jukelet_api::favourite::{Favourite, FavouriteList, Favourites, SetFavourite};
use jukelet_api::history::{
    Blocked as StatisticsBlocked, BlockedCounts, Count as StatisticsCount, CounterCounted,
    Counting, DayBlocked, DayLimits, DayListened, Delete as HistoryDelete, Deleted, KeepsFrom,
    Kept, LimitDays, Limits as StatisticsLimits, List as HistoryList, Listened, Listening,
    ListeningDays, RankBy, Ranked, RankedItem, RankedItems, RankedOneSeries, RankedSeries,
    Recording, Retention, RuleBlocked, Status as HistoryStatus, Switches,
    Switching as BlockedSwitching, Top, Unused as StatisticsUnused, UnusedPlacement,
    UnusedPlacements,
};
use jukelet_api::node::{
    AccountDetails, Cell, ClearStateReplaced, Compatible, Described, NotPlayableBecause,
    OutputAccepts, Plays, PurgeOwed, SnapshotFailed, SourceDetails, SourceOffers, SourceRequests,
    StateReplaced, StationDetails, Unplayable,
};
use jukelet_api::playback::{
    Next, Now, NowPlaying, Pause, Play, Playing, Previous, Resume, SetVolume, SkipAsked, State,
    Stop, VolumeSet,
};
use jukelet_api::rules::{self, LogEntry, Logged, RuleDid, RunScene};
use jukelet_api::screen::{Used, Users};
use jukelet_api::search::{FoundItem, SEARCH_LIMIT, SEARCH_PAGE, Search, SearchPage, SearchState};
use jukelet_api::series::{
    Entries, Entry as SeriesEntry, Finish, Progress as SeriesProgress, Refresh, Restart, Series,
    StepBack,
};
use jukelet_api::station::{
    ActiveMode, Blocked, Interaction, Interactions, Mode, Modes, Named, Profile, Profiles,
    StartMode, StopMode, SwitchProfile,
};
use jukelet_api::stream;
use jukelet_api::surface::{Gesture, Key, KeyRefusal, Live, Press, Screen, Shown};
use jukelet_core::behaviour::{BehaviourKey, Context};
use jukelet_core::rules::{Limit, Reach};
use jukelet_core::storage::StoreError;
use jukelet_core::time::Date;
use jukelet_core::{Event, Input, NotForAKey, SurfaceId, Transport};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::ItemType;
use jukelet_domain::playback::{Form, NotPlayable, Scheme, Transformer};
use jukelet_domain::tile::{BadgeKind, Icon, Live as TileLive, Tile, Widget};
use jukelet_plugin_api::surface::{Image, KeyGrid};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A damaged state database that the node replaced, as an integration is told of it: that it did, whether from a
/// snapshot, and whether that undid something, without what SQLite found, the names of files or what was undone.
fn replaced_for_integrations(replaced: &StateReplaced) -> StateReplaced {
    // Every field is named, so that one the API adds is told or withheld here by a decision, not by default.
    let StateReplaced {
        damage: _,
        kept_as: _,
        snapshot,
        undone,
    } = replaced;
    StateReplaced {
        damage: NOT_SHOWN.into(),
        kept_as: NOT_SHOWN.into(),
        snapshot: snapshot.as_ref().map(|_| NOT_SHOWN.into()),
        undone: undone.as_ref().map(|_| NOT_SHOWN.into()),
    }
}

/// A snapshot that could not be taken, as an integration is told of it: its kind and since when, without why.
fn snapshot_failed_for_integrations(failed: &SnapshotFailed) -> SnapshotFailed {
    let SnapshotFailed {
        kind,
        reason: _,
        since,
    } = failed;
    SnapshotFailed {
        kind: *kind,
        reason: NOT_SHOWN.into(),
        since: since.clone(),
    }
}

/// A purge of deleted history that is owed, as an integration is told of it: that one is, without what it waits for,
/// which may hold what the store said when a purge failed.
fn purge_owed_for_integrations(owed: &PurgeOwed) -> PurgeOwed {
    let PurgeOwed { waiting: _ } = owed;
    PurgeOwed {
        waiting: NOT_SHOWN.into(),
    }
}

/// What the API says in place of a private profile to a caller that may not be told of it, and what an integration is
/// told: the neutral value of C-04, which the station's devices show too.
pub(super) const PRIVATE: &str = "private";

/// Who acts in a command of playback that `caller` asks the core for (ADR 0013): a user of the remote, by the name the
/// node knows it by and the profile it acts as, which owns what it plays; whoever uses the API on this machine acts as
/// the household's profile. Every such command takes who acts from here, so that how a caller becomes a user of the
/// remote is decided in one place. A press on a surface is not such a command: the station acts, whoever presses.
fn acting(caller: &Caller) -> jukelet_core::User {
    jukelet_core::User {
        name: caller.user_name().map(Into::into),
        profile: caller.acting_profile().cloned(),
    }
}

/// The core's gesture of a press the API was asked for.
fn gesture(gesture: Gesture) -> jukelet_core::Gesture {
    match gesture {
        Gesture::Press => jukelet_core::Gesture::Press,
        Gesture::LongPress => jukelet_core::Gesture::LongPress,
        Gesture::DoublePress => jukelet_core::Gesture::DoublePress,
    }
}

impl Node {
    /// What the command `operation` with `arguments` would do now, as `caller` calls it, where it hangs on what can
    /// change while the call waits for a person: kept with a call that waits, which is made later only while it would
    /// do the same ([`Node::unchanged`]), so that the person confirmed what it does. None for a command whose effect its
    /// arguments say whole, and where the arguments name nothing the node has.
    ///
    /// A press: what its key reaches ([`jukelet_core::Core::press_target`]). A scene: its steps, what they and the
    /// scenes they run reach, and the household's requests among it as they are written. A start of a mode: the mode and
    /// the rules, which say what a mode does; an end of one: the mode active on the station, and the rules. An undo: the
    /// step it takes back. A command that changes the configuration one thing at a time: its edits and what they change
    /// as written now (`node/edits.rs`).
    pub fn target(
        &mut self,
        caller: &Caller,
        operation: &str,
        arguments: &serde_json::Value,
    ) -> Option<String> {
        fn read<T: serde::de::DeserializeOwned>(arguments: &serde_json::Value) -> Option<T> {
            serde_json::from_value(arguments.clone()).ok()
        }
        match operation {
            Press::NAME => {
                let press: Press = read(arguments)?;
                let (surface, keys) = self.surface(&press.surface).ok()?;
                if press.key >= u32::from(keys.rows) * u32::from(keys.columns) {
                    return None;
                }
                self.core
                    .press_target(surface, press.key as usize, gesture(press.gesture))
            }
            RunScene::NAME => {
                let run: RunScene = read(arguments)?;
                let steps = self.core.scene(&run.scene)?;
                let reach = Reach::of(steps);
                let requests: Vec<_> = (reach.requests.iter())
                    .map(|key| (key, self.config.requests.get(key)))
                    .collect();
                Some(format!("{steps:?} {reach:?} {requests:?}"))
            }
            StartMode::NAME => {
                let start: StartMode = read(arguments)?;
                let mode = (self.config.modes.iter()).find(|mode| mode.key == start.mode)?;
                Some(format!("{mode:?} {:?}", self.config.rules))
            }
            StopMode::NAME => {
                let stop: StopMode = read(arguments)?;
                let active = self
                    .core
                    .mode(&stop.station)
                    .map(|(mode, _)| mode.key.clone());
                Some(format!("{active:?} {:?}", self.config.rules))
            }
            Undo::NAME => {
                let undo: Undo = read(arguments)?;
                let who = audit::who(caller);
                let step = self.with_configuration(|configuration, _| {
                    configuration.last_step(&who, undo.session.as_deref())
                });
                step.ok().map(|(step, paths)| format!("{step} {paths:?}"))
            }
            // A command that changes the configuration one thing at a time: its edits against what is written now.
            name => self.edit_target(name, arguments),
        }
    }

    /// Whether a call of `operation` with `arguments` that a person confirmed would do what it would have done when it
    /// was kept for the person ([`Node::target`]): a call that was not confirmed passes; one that would do something
    /// else by now, after a change of the configuration, of a page or of the active mode, is refused (`changed`), for
    /// the person confirmed what it did then. Its other checks are skipped for a confirmed call, which they would only
    /// have wait for the person again.
    fn unchanged(
        &mut self,
        caller: &Caller,
        operation: &str,
        arguments: impl serde::Serialize,
    ) -> Result<(), Error> {
        if !caller.confirmed() {
            return Ok(());
        }
        let arguments = serde_json::to_value(arguments).unwrap_or_default();
        let now = self.target(caller, operation, &arguments);
        match now.as_deref() == caller.confirmed_target() {
            true => Ok(()),
            false => Err(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "'{operation}' would no longer do what it did when it was kept for a person, as the configuration, \
                     the page a surface shows or the active mode changed since, so it was not made"
                ),
                reason: Some("changed".into()),
            }),
        }
    }

    /// `surface.press`: a key of a surface was pressed by a client that sees its screen, with a gesture. What it leads
    /// to shows on the surface and in [`take_changes`](Self::take_changes). A dimmed surface wakes and the key acts at
    /// once: a client says which gesture it means, so no key waits for a second press.
    pub fn press(&mut self, caller: &Caller, press: &Press) -> Result<(), Error> {
        crate::permissions::check::<Press>(caller, None)?;
        let (surface, keys) = self.surface(&press.surface)?;
        let count = u32::from(keys.rows) * u32::from(keys.columns);
        if press.key >= count {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!(
                    "the surface '{}' has {count} keys; there is no key {}",
                    press.surface, press.key
                ),
                reason: Some("no-such-key".into()),
            });
        }
        // What a press plays goes into the history of the profile active on the surface's station.
        let station = self.core.station_of_surface(surface).cloned();
        if let Some(station) = station {
            let active = (self.core.active_profile(&station)).map(|profile| profile.key.clone());
            if active.is_some_and(|active| !crate::permissions::may_play_as(caller, &active)) {
                return Err(crate::permissions::token_cannot_press(&station));
            }
        }
        let gesture = gesture(press.gesture);
        // A token's press that a person confirmed skips the checks below, which would only have it wait for the
        // person again: it is made only while the key reaches what it reached when it was kept for the person. A key
        // that shows something else by now, after a turn of the page or a change of the configuration, is not pressed.
        self.unchanged(caller, Press::NAME, press)?;
        // Nor does a token's press start or stop a mode, or make active a profile it may not act as, by its key or by
        // the rules a press on it sets off: refused before any of it runs.
        let reach = self
            .core
            .press_reaches(surface, press.key as usize, gesture);
        crate::permissions::may_reach(caller, &reach, self.household_of_its_own())?;
        // A client of the API sees the surface's screen, also while the device is dimmed: what it asks for
        // happens, and the device wakes.
        self.step(Input::KeyChosen {
            surface,
            key: press.key as usize,
            gesture,
        });
        self.pump();
        Ok(())
    }

    /// `surface.screen`: what a surface shows now.
    pub fn screen(&self, caller: &Caller, query: &Screen) -> Result<Shown, Error> {
        crate::permissions::check::<Screen>(caller, None)?;
        let (surface, _) = self.surface(&query.surface)?;
        self.screens.get(&surface).cloned().ok_or_else(|| Error {
            kind: ErrorKind::Unavailable,
            message: format!("the surface '{}' shows nothing yet", query.surface),
            reason: None,
        })
    }

    /// `playback.now-playing`: what Jukelet plays on an output.
    pub fn now_playing(&self, caller: &Caller, query: &NowPlaying) -> Result<Playing, Error> {
        crate::permissions::check::<NowPlaying>(caller, None)?;
        match self.playing.get(&query.output) {
            Some(now) => {
                let mut now = now.clone();
                // The owner of a private profile's session reads `private` for a caller that may not see it, as the
                // badge of the station's devices says "another profile" (C-04). The title stays, as the devices show
                // it and the room hears it (threat model 4.8).
                if let Some(now) = &mut now
                    && (now.owner.as_ref()).is_some_and(|owner| self.hidden_from(caller, owner))
                {
                    now.owner = Some(PRIVATE.parse().expect("`private` is a valid key"));
                }
                // So does the owner of what the output let go of while it held it paused, which a going on plays
                // again for it.
                let left_owner = (self.core.left_owner(&query.output))
                    .filter(|_| now.is_none())
                    .map(|owner| match self.hidden_from(caller, owner) {
                        true => PRIVATE.parse().expect("`private` is a valid key"),
                        false => owner.clone(),
                    });
                Ok(Playing {
                    output: query.output.clone(),
                    volume: self.core.volume(&query.output),
                    now,
                    left_owner,
                })
            }
            None => Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no output '{}'", query.output),
                reason: Some("no-such-output".into()),
            }),
        }
    }

    /// `playback.stop`: stop what Jukelet plays on an output. Of an item the output made audible, the output
    /// reports when it has stopped, and that report is what changes the tiles and the stream; an item that is still
    /// starting is over at once, without a mark. Stopping a silent output succeeds and changes nothing.
    pub fn stop(&mut self, caller: &Caller, stop: &Stop) -> Result<(), Error> {
        crate::permissions::check::<Stop>(caller, None)?;
        if !self.playing.contains_key(&stop.output) {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no output '{}'", stop.output),
                reason: Some("no-such-output".into()),
            });
        }
        self.step(Input::StopRequested {
            output: stop.output.clone(),
            user: acting(caller),
        });
        self.pump();
        Ok(())
    }

    /// `playback.set-volume`: sets an output's volume as a `volume.set` key of the station on the output does, within
    /// the ceiling of the station's active profile and of the rules that bind it (ADR 0009). The answer is the volume the
    /// output was asked for, the ceiling where one held it back; what the output reports it took shows in
    /// `playback.now-playing` and the stream.
    pub fn set_output_volume(
        &mut self,
        caller: &Caller,
        set: &SetVolume,
    ) -> Result<VolumeSet, Error> {
        crate::permissions::check::<SetVolume>(caller, None)?;
        if set.percent > 100 {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("a volume is from 0 to 100 per cent; found {}", set.percent),
                reason: Some("malformed".into()),
            });
        }
        if !self.playing.contains_key(&set.output) {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no output '{}'", set.output),
                reason: Some("no-such-output".into()),
            });
        }
        // The ceiling is a station's: an output on which none plays has none to set it within.
        if self.core.station_of_output(&set.output).is_none() {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("no station plays on the output '{}'", set.output),
                reason: Some("no-station".into()),
            });
        }
        let before = self.events.len();
        self.step(Input::SetVolume {
            output: set.output.clone(),
            percent: set.percent,
        });
        self.pump();
        let events = &self.events[before.min(self.events.len())..];
        let refused = (events.iter())
            .filter(|event| matches!(event, Event::VolumeRefused { output, .. } if *output == set.output))
            .find_map(step_refusal);
        if let Some((kind, why)) = refused {
            return Err(Error {
                kind,
                message: format!("the volume of '{}' was not set: {why}", set.output),
                reason: None,
            });
        }
        // A ceiling that held the volume back says so; otherwise the output was asked for the volume asked.
        let percent = (events.iter())
            .rev()
            .find_map(|event| match event {
                Event::VolumeCapped {
                    output,
                    asked,
                    ceiling,
                    ..
                } if *output == set.output && *asked == set.percent => Some(*ceiling),
                _ => None,
            })
            .unwrap_or(set.percent);
        Ok(VolumeSet { percent })
    }

    /// `scene.run`: runs a scene on a station as a key of the station that runs it does (F-ACT-5): for the station's
    /// active profile, each step checked as that key's is, and none run if one would be refused. A token's scene is held
    /// as its press is, before any step runs: refused while a profile the token may not act as is active on the station,
    /// and where a step would make such a profile active or send a request that no key sends (ADR 0023). What it leads
    /// to shows on the surfaces and in [`take_changes`](Self::take_changes).
    pub fn run_scene(&mut self, caller: &Caller, run: &RunScene) -> Result<(), Error> {
        crate::permissions::check::<RunScene>(caller, None)?;
        self.station(&run.station)?;
        // A scene a person confirmed runs only while it does what it did when it was kept for the person: its checks
        // of modes and requests are skipped for it.
        self.unchanged(caller, RunScene::NAME, run)?;
        let Some(steps) = self.core.scene(&run.scene) else {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("there is no scene '{}'", run.scene),
                reason: Some("no-such-scene".into()),
            });
        };
        if let Some((step, why)) = self.core.not_for_a_key(&run.station, steps) {
            let why = match why {
                NotForAKey::Mode => "starts or stops a mode, which a key does not",
                NotForAKey::SwitchBeforeLast => {
                    "switches the profile before the last step, and every step of a key acts for one profile"
                }
                NotForAKey::Pin => "switches to a profile that asks for its PIN on a device",
                NotForAKey::PlaysFor => {
                    "plays for a profile it names, and a key plays for the station's active profile"
                }
                NotForAKey::Held => {
                    "switches the profile, and the station's active profile keeps its devices from switching"
                }
            };
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("the scene '{}' at its step {} {why}", run.scene, step + 1),
                reason: Some("not-for-a-key".into()),
            });
        }
        // A token's scene plays into the history of the station's active profile, as its press does, and reaches no
        // more than its press may: no profile it may not act as and no mode, nor a request a person put on no key.
        let reach = Reach::of(steps);
        let active = (self.core.active_profile(&run.station)).map(|profile| profile.key.clone());
        if active.is_some_and(|active| !crate::permissions::may_play_as(caller, &active)) {
            return Err(crate::permissions::token_cannot_press(&run.station));
        }
        crate::permissions::may_reach(caller, &reach, self.household_of_its_own())?;
        crate::permissions::may_send(caller, &reach.requests, || self.config.requests_on_keys())?;
        let before = self.events.len();
        self.step(Input::RunScene {
            station: run.station.clone(),
            scene: run.scene.clone(),
            user: caller.user_name().map(str::to_owned),
        });
        self.pump();
        let events = &self.events[before.min(self.events.len())..];
        let refused = (events.iter()).find_map(|event| match event {
            Event::SceneRefused {
                station,
                scene,
                step,
            } if *station == run.station && *scene == run.scene => Some(*step),
            _ => None,
        });
        match refused {
            Some(step) => {
                let (kind, why) = (events.iter())
                    .find_map(step_refusal)
                    .unwrap_or((ErrorKind::Conflict, "it would be refused".to_owned()));
                Err(Error {
                    kind,
                    message: format!(
                        "the scene '{}' was refused at its step {}, and none of its steps ran: {why}",
                        run.scene,
                        step + 1
                    ),
                    reason: Some("step-refused".into()),
                })
            }
            None => Ok(()),
        }
    }

    /// The station that plays on `output`, for a call of playback that acts there as a key of that station would: an
    /// output that is not attached is refused with `no-such-output`, one on which no station plays with `no-station`,
    /// and a token that may not act as the station's active profile with `token-cannot-act`, as its press there is
    /// (ADR 0023). A call that acts on the session the output plays (`on_session`: pause, going on, next and previous)
    /// acts for its owner, who may no longer be the station's active profile, so a token that may not act as the owner
    /// is refused it as well. What someone else plays on the output has no owner to act for.
    fn station_called(
        &self,
        caller: &Caller,
        output: &ConfigKey,
        on_session: bool,
    ) -> Result<ConfigKey, Error> {
        if !self.playing.contains_key(output) {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no output '{output}'"),
                reason: Some("no-such-output".into()),
            });
        }
        let called = self.core.station_called_on(output).map_err(|_| Error {
            kind: ErrorKind::Conflict,
            message: format!(
                "several stations play on the output '{output}', and none of them started what plays there: the call \
                 would not say for whose profile it acts"
            ),
            reason: Some("several-stations".into()),
        })?;
        let Some(station) = called.cloned() else {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("no station plays on the output '{output}'"),
                reason: Some("no-station".into()),
            });
        };
        let active = (self.core.active_profile(&station)).map(|profile| profile.key.clone());
        if active.is_some_and(|active| !crate::permissions::may_play_as(caller, &active)) {
            return Err(crate::permissions::token_cannot_press(&station));
        }
        // What the output let go of while it held it paused is played again for its owner by a going on.
        let owner = match self.core.session(output) {
            Some(session) => Some(session.owner),
            None => self.core.left_owner(output).cloned(),
        }
        .filter(|_| on_session);
        if owner.is_some_and(|owner| !crate::permissions::may_play_as(caller, &owner)) {
            // Not named: it may be a profile the token may not know of.
            return Err(Error {
                kind: ErrorKind::Permission,
                message: format!(
                    "the token may not act as the profile whose session plays on the output '{output}', for which \
                     the call would act"
                ),
                reason: Some("token-cannot-act".into()),
            });
        }
        Ok(station)
    }

    /// Hands the core `input`, a call of playback on `output`, and answers with its refusal where the core refused it
    /// ([`Event::CallRefused`]), which comes first among the step's events: a refused play in the API's words, a rule
    /// that keeps what someone else paused from going on, and `refused` for play and pause or next and previous that
    /// had nothing to act on. Otherwise whether the call waits for the entry it goes on to ([`Event::CallWaits`]) and
    /// still does at the end of its step. Only what the call's own step led to counts: what comes of the node's going
    /// on after it, as another call's wait that ends, is not this call's.
    fn call_playback(
        &mut self,
        output: &ConfigKey,
        input: Input,
        refused: impl Fn(&ConfigKey) -> Error,
    ) -> Result<bool, Error> {
        let before = self.events.len();
        self.step(input);
        let answer = self.answer_of_call(
            &self.events[before.min(self.events.len())..],
            output,
            refused,
        );
        self.pump();
        answer
    }

    /// What a call of playback on `output` is answered, from the events of its step: see [`Self::call_playback`].
    fn answer_of_call(
        &self,
        events: &[Event],
        output: &ConfigKey,
        refused: impl Fn(&ConfigKey) -> Error,
    ) -> Result<bool, Error> {
        let called =
            |event: &Event| matches!(event, Event::CallRefused { output: on } if on == output);
        if !events.iter().any(called) {
            // An entry described within the step went on to play, or the call waits for it still.
            let waits = (events.iter().rev()).find_map(|event| match event {
                Event::CallWaits { output: on } if on == output => Some(true),
                Event::PlayRequested { output: on, .. } if on == output => Some(false),
                _ => None,
            });
            return Ok(waits.unwrap_or(false));
        }
        let refusal = (events.iter()).find_map(|event| match event {
            Event::PlayRefused { reason, .. } => {
                let (kind, message) = step_refusal(event)?;
                let because = serde_json::to_value(key_refusal(reason).because)
                    .ok()
                    .and_then(|because| because.as_str().map(str::to_owned));
                Some(Error {
                    kind,
                    message,
                    reason: because,
                })
            }
            Event::ResumeRefused { rule, .. } => Some(Error {
                kind: ErrorKind::Restriction,
                message: format!(
                    "what someone else paused on '{output}' was not resumed: the rule '{rule}' denies everything now"
                ),
                reason: Some("restricted".into()),
            }),
            // While the output owes the answer to a pause or a going on, which a refused call leaves as it was, that
            // is why.
            Event::PlayPauseRefused { .. } if self.core.answer_owed(output) => Some(Error {
                kind: ErrorKind::Conflict,
                message: format!(
                    "the output '{output}' has not said yet what came of the last pause or going on: ask again once \
                     it has"
                ),
                reason: Some("waiting-for-output".into()),
            }),
            Event::PlayPauseRefused { .. } | Event::SkipRefused { .. } => Some(refused(output)),
            _ => None,
        });
        Err(refusal.unwrap_or_else(|| refused(output)))
    }

    /// `playback.play`: plays an item on an output as a key of the station on the output that stands for it does
    /// (F-MCP-2): for the station's active profile, checked as that key's press is (ADR 0009), and only an item such a
    /// key stands for. A user of the remote is named in the session the play starts.
    pub fn play_item(&mut self, caller: &Caller, play: &Play) -> Result<(), Error> {
        crate::permissions::check::<Play>(caller, None)?;
        self.station_called(caller, &play.output, false)?;
        let input = Input::Play {
            output: play.output.clone(),
            item: play.item,
            user: caller.user_name().map(str::to_owned),
        };
        self.call_playback(&play.output, input, |output| Error {
            kind: ErrorKind::Conflict,
            message: format!("the item was not played on '{output}'"),
            reason: None,
        })
        .map(drop)
    }

    /// `playback.pause`: pauses what plays on an output as the key of play and pause of the station on it does.
    pub fn pause_playback(&mut self, caller: &Caller, pause: &Pause) -> Result<(), Error> {
        crate::permissions::check::<Pause>(caller, None)?;
        self.station_called(caller, &pause.output, true)?;
        let input = Input::Pause {
            output: pause.output.clone(),
        };
        self.call_playback(&pause.output, input, |output| Error {
            kind: ErrorKind::Conflict,
            message: format!(
                "nothing plays on '{output}' that can be paused now: nothing plays, what was asked for still starts, \
                 or an announcement plays over it"
            ),
            reason: Some("nothing-to-pause".into()),
        })
        .map(drop)
    }

    /// `playback.resume`: goes on with what is paused on an output as the key of play and pause of the station on it
    /// does, checked as that key's press is.
    pub fn resume_playback(&mut self, caller: &Caller, resume: &Resume) -> Result<(), Error> {
        crate::permissions::check::<Resume>(caller, None)?;
        self.station_called(caller, &resume.output, true)?;
        let input = Input::Resume {
            output: resume.output.clone(),
            user: caller.user_name().map(str::to_owned),
        };
        self.call_playback(&resume.output, input, |output| Error {
            kind: ErrorKind::Conflict,
            message: format!(
                "nothing is paused on '{output}' that can go on now: nothing is paused, or an announcement plays \
                 over it"
            ),
            reason: Some("nothing-to-resume".into()),
        })
        .map(drop)
    }

    /// `playback.next`: the next entry of the list what plays on an output came from, as the station's key does.
    pub fn next_entry(&mut self, caller: &Caller, next: &Next) -> Result<SkipAsked, Error> {
        crate::permissions::check::<Next>(caller, None)?;
        self.skip_entry(caller, &next.output, true)
    }

    /// `playback.previous`: the entry before in the list what plays on an output came from, as the station's key does.
    pub fn previous_entry(
        &mut self,
        caller: &Caller,
        previous: &Previous,
    ) -> Result<SkipAsked, Error> {
        crate::permissions::check::<Previous>(caller, None)?;
        self.skip_entry(caller, &previous.output, false)
    }

    /// Next (`forward`) or previous on `output`, as the key of the station on it does.
    fn skip_entry(
        &mut self,
        caller: &Caller,
        output: &ConfigKey,
        forward: bool,
    ) -> Result<SkipAsked, Error> {
        self.station_called(caller, output, true)?;
        let input = Input::Skip {
            output: output.clone(),
            forward,
        };
        let which = if forward { "next" } else { "previous" };
        // An entry whose source has not answered yet is asked again as time goes by: the call does not hold the node
        // for it, and says so. Only this call's wait counts, not the queue's going on by itself to an entry.
        let waiting = self.call_playback(output, input, |output| Error {
            kind: ErrorKind::Conflict,
            message: format!(
                "there is no {which} entry for what plays on '{output}': it came from no list, or is at that end of it"
            ),
            reason: Some("nothing-to-skip".into()),
        })?;
        Ok(SkipAsked { waiting })
    }

    /// The household's profile where the household has one of its own, named by `household.profile` or keyed
    /// `household`, which keeps a history and where to go on as any profile does; none where the node makes it, as it
    /// does for a household without one.
    fn household_of_its_own(&self) -> Option<&ConfigKey> {
        let household = &self.core.household_profile().key;
        self.config
            .profiles
            .contains_key(household)
            .then_some(household)
    }

    /// `series.entries`: a series' list, and how far a profile got in each entry.
    pub fn series_entries(&self, caller: &Caller, query: &Entries) -> Result<Series, Error> {
        crate::permissions::check::<Entries>(caller, None)?;
        // The list of a series is what any screen shows; how far a profile got is that profile's history.
        let series = self
            .core
            .series(&query.series)
            .ok_or_else(|| no_series(&query.series))?;
        if let Some(profile) = &query.profile {
            self.seen_profile(profile, crate::permissions::may_view(caller, profile))?;
        }
        let progress = |item| {
            let profile = query.profile.as_ref()?;
            let progress = self.core.progress(profile, item)?;
            Some(SeriesProgress {
                position_ms: progress.position_ms,
                finished: progress.finished,
            })
        };
        Ok(Series {
            series: series.key,
            name: series.name,
            refreshed: series.refreshed,
            seasons: series
                .seasons
                .into_iter()
                .map(|season| season.title)
                .collect(),
            entries: (series.entries.into_iter())
                .map(|entry| SeriesEntry {
                    item: entry.item,
                    title: entry.title,
                    season: entry.season,
                    lost: entry.lost,
                    progress: progress(entry.item),
                })
                .collect(),
        })
    }

    /// `progress.finish`: marks an item finished for a profile (F-PRG-5).
    pub fn finish_progress(&mut self, caller: &Caller, finish: &Finish) -> Result<(), Error> {
        crate::permissions::check::<Finish>(caller, None)?;
        self.seen_profile(&finish.profile, !self.hidden_from(caller, &finish.profile))?;
        if !self.core.knows(finish.item) && !self.core.in_series(finish.item) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("the node does not know the item '{}'", finish.item),
                reason: Some("unknown-item".into()),
            });
        }
        self.step(Input::FinishProgress {
            profile: finish.profile.clone(),
            item: finish.item,
        });
        self.pump();
        Ok(())
    }

    /// `profile.favourites`: the favourites of a profile, the one it marked last first (F-ACT-14). They are read by
    /// whoever may mark them, as their permission says: a caller that may control playback and act as the profile, as
    /// one that may view its history, or the owner of a private profile, who may activate it.
    pub fn favourites(&self, caller: &Caller, query: &Favourites) -> Result<FavouriteList, Error> {
        crate::permissions::check::<Favourites>(caller, None)?;
        let seen = crate::permissions::may_act_as(caller, &query.profile);
        self.seen_profile(&query.profile, seen)?;
        Ok(FavouriteList {
            profile: query.profile.clone(),
            favourites: (self.core.favourites(&query.profile).into_iter())
                .map(|item| Favourite {
                    item,
                    title: self.core.title(item).map(str::to_owned),
                })
                .collect(),
        })
    }

    /// `favourite.set`: marks an item as a favourite of a profile, or takes the mark away (D68). Only an item the node
    /// knows or an entry of a series is marked, as `progress.finish` takes them, so that a user can mark an episode no
    /// key shows; a mark is taken away also from one it no longer knows.
    pub fn set_favourite(&mut self, caller: &Caller, set: &SetFavourite) -> Result<(), Error> {
        crate::permissions::check::<SetFavourite>(caller, None)?;
        let seen = crate::permissions::may_act_as(caller, &set.profile);
        self.seen_profile(&set.profile, seen)?;
        if set.favourite && !self.core.knows(set.item) && !self.core.in_series(set.item) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("the node does not know the item '{}'", set.item),
                reason: Some("unknown-item".into()),
            });
        }
        self.step(Input::SetFavourite {
            profile: set.profile.clone(),
            item: set.item,
            favourite: set.favourite,
        });
        self.pump();
        Ok(())
    }

    /// `series.step-back`: unfinishes the last entry of a series that a profile finished (D65).
    pub fn step_back_series(&mut self, caller: &Caller, step: &StepBack) -> Result<(), Error> {
        crate::permissions::check::<StepBack>(caller, None)?;
        self.known_series(&step.series)?;
        self.seen_profile(&step.profile, !self.hidden_from(caller, &step.profile))?;
        self.step(Input::StepBackSeries {
            series: step.series.clone(),
            profile: step.profile.clone(),
        });
        self.pump();
        Ok(())
    }

    /// `series.restart`: starts a series again for a profile (D65).
    pub fn restart_series(&mut self, caller: &Caller, restart: &Restart) -> Result<(), Error> {
        crate::permissions::check::<Restart>(caller, None)?;
        self.known_series(&restart.series)?;
        self.seen_profile(
            &restart.profile,
            !self.hidden_from(caller, &restart.profile),
        )?;
        self.step(Input::RestartSeries {
            series: restart.series.clone(),
            profile: restart.profile.clone(),
        });
        self.pump();
        Ok(())
    }

    /// `series.refresh`: has a series listed from its source now (D63).
    pub fn refresh_series(&mut self, caller: &Caller, refresh: &Refresh) -> Result<(), Error> {
        crate::permissions::check::<Refresh>(caller, None)?;
        self.known_series(&refresh.series)?;
        self.step(Input::RefreshSeries {
            series: refresh.series.clone(),
        });
        self.pump();
        Ok(())
    }

    fn known_series(&self, series: &ConfigKey) -> Result<(), Error> {
        match self.core.series_setup(series) {
            Some(_) => Ok(()),
            None => Err(no_series(series)),
        }
    }

    /// That the node knows `profile`, and that the caller may see it (`seen`). A profile the caller may not see is
    /// answered as one the node does not know, in the same words, so that no caller learns that a key it may not see
    /// is a profile (threat model 4.8).
    fn seen_profile(&self, profile: &ConfigKey, seen: bool) -> Result<(), Error> {
        match seen && self.core.knows_profile(profile) {
            true => Ok(()),
            false => Err(Error {
                kind: ErrorKind::Validation,
                message: format!("there is no profile '{profile}' on any station"),
                reason: Some("no-such-profile".into()),
            }),
        }
    }

    /// `rules.explain`: what the rules say now on a station for a profile (ADR 0009, D96): the restrictions that apply,
    /// the ceiling of the volume keys and its rule, and for an item whether a rule denies it.
    pub fn explain_rules(
        &self,
        caller: &Caller,
        query: &rules::Explain,
    ) -> Result<rules::Explained, Error> {
        crate::permissions::check::<rules::Explain>(caller, None)?;
        let invalid = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        let station = (query.station.as_ref()).unwrap_or(&self.config.stations[0].key);
        self.station(station)?;
        let active = (self.core.active_profile(station))
            .map(|active| &active.key)
            .expect("the core has an active profile for each station it runs");
        let profile = query.profile.as_ref().unwrap_or(active);
        // The explanation holds the profile's counters, which are its statistics. A profile the call names that the
        // caller may not view is answered below as one the station does not offer; the station's active one, which
        // the call did not name, is refused without naming it.
        let seen = crate::permissions::may_view(caller, profile);
        if !seen && query.profile.is_none() {
            return Err(crate::permissions::active_profile_not_viewable(station));
        }
        if let Some(item) = query.item
            && !self.core.knows(item)
        {
            return Err(invalid(
                "no-such-item",
                format!("the node knows no item '{item}'"),
            ));
        }
        let explained = (seen.then(|| self.core.explain_rules(station, profile, query.item)))
            .flatten()
            .ok_or_else(|| {
                invalid(
                    "no-such-profile",
                    format!("the profile '{profile}' cannot be chosen on the station '{station}'"),
                )
            })?;
        let restrictions = (explained.applying.iter())
            .map(|(rule, restriction)| rules::Restriction {
                rule: rule.clone(),
                key: restriction.limit.key().into(),
                value: match &restriction.limit {
                    Limit::PlayDeny(_) | Limit::ExploreDeny(_) => "deny".into(),
                    Limit::VolumeMax(percent) => (*percent).into(),
                    Limit::Unlock(series) => (series.iter())
                        .map(ToString::to_string)
                        .collect::<Vec<String>>()
                        .into(),
                },
                badge: restriction.feedback.badge.as_str().into(),
            })
            .collect();
        Ok(rules::Explained {
            station: station.clone(),
            profile: profile.clone(),
            time_of_day: (explained.minute)
                .map(|minute| format!("{:02}:{:02}", minute / 60, minute % 60)),
            restrictions,
            volume_ceiling: explained.ceiling,
            volume_ceiling_rule: explained.ceiling_rule,
            item: query.item.map(|item| rules::ItemVerdict {
                item,
                denied_by: (explained.denial.as_ref()).map(|denial| denial.rule.clone()),
                badge: (explained.denial.as_ref())
                    .map(|denial| denial.feedback.badge.as_str().into()),
            }),
            counters: (self.core.counts(profile).into_iter())
                .map(|count| rules::CounterCount {
                    counter: count.counter.to_string(),
                    rule: count.rule,
                    count: count.count,
                    at_least: count.at_least,
                    minutes: count.minutes,
                })
                .collect(),
        })
    }

    /// `node.clear-state-replaced`: clears what `node.overview` says of the damaged state database that the program
    /// replaced, with the program's record of it and nothing else. The audit trail records it first, and nothing is
    /// cleared when it cannot; a record that then cannot be cleared is followed by an entry that says so. A node that
    /// says no replacement changes nothing.
    pub fn clear_state_replaced(&mut self, caller: &Caller) -> Result<(), Error> {
        crate::permissions::check::<ClearStateReplaced>(caller, None)?;
        if self.state_replaced.is_none() {
            return Ok(());
        }
        let Some(entry) = self.audit(caller, Audited::StateReplacedCleared) else {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: "nothing was cleared: the audit trail could not record it; the node's log says why"
                    .into(),
                reason: Some("not-audited".into()),
            });
        };
        let cleared = match self.state_replaced.as_mut() {
            Some((_, clear)) => clear(),
            None => Ok(()),
        };
        match cleared {
            Ok(()) => {
                self.state_replaced = None;
                (self.log).push(
                    "What the node said of the damaged state database it replaced is cleared, as asked through the \
                     API"
                        .into(),
                );
                Ok(())
            }
            Err(error) => {
                // Should the trail not take this either, the log says so; the answer is the failure.
                let _ = self.audit(caller, Audited::StateReplacedNotCleared { entry });
                let message = format!(
                    "what the node said of the damaged state database it replaced cannot be cleared: {error}"
                );
                self.log.push(message.clone());
                Err(Error {
                    kind: ErrorKind::Unavailable,
                    message,
                    reason: Some("not-cleared".into()),
                })
            }
        }
    }

    /// `counters.reset`: sets a profile's count of a counter to 0 for today (D108).
    pub fn reset_counter(&mut self, caller: &Caller, reset: &rules::Reset) -> Result<(), Error> {
        crate::permissions::check::<rules::Reset>(caller, None)?;
        self.seen_profile(&reset.profile, !self.hidden_from(caller, &reset.profile))?;
        let counter = (reset.counter.parse().ok())
            .filter(|counter| self.core.has_counter(counter))
            .ok_or_else(|| Error {
                kind: ErrorKind::Validation,
                message: format!("the household has no counter '{}'", reset.counter),
                reason: Some("no-such-counter".into()),
            })?;
        self.step(Input::ResetCounter {
            profile: reset.profile.clone(),
            counter,
        });
        self.pump();
        Ok(())
    }

    /// `behaviour.explain`: the value of a behaviour in a context, and every place of the cascade that sets one
    /// there (ADR 0010, F-BEH-1). Without a profile, the context is the active profile of the station the query names,
    /// or of the node's first station.
    pub fn explain(&self, caller: &Caller, query: &Explain) -> Result<Explained, Error> {
        crate::permissions::check::<Explain>(caller, None)?;
        let invalid = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        let behaviours = &self.config.behaviours;
        let key = (query.behaviour.parse::<BehaviourKey>().ok())
            .filter(|key| behaviours.definitions().get(key.as_str()).is_some())
            .ok_or_else(|| {
                let message = format!("there is no behaviour '{}'", query.behaviour);
                invalid("no-such-behaviour", message)
            })?;
        let station = (query.station.as_ref()).unwrap_or(&self.config.stations[0].key);
        self.station(station)?;
        if query.profile.is_none() {
            self.unhidden_active(caller, station)?;
        }
        let active = (self.core.active_profile(station))
            .map(|active| &active.key)
            .expect("the core has an active profile for each station it runs");
        let profile = query.profile.as_ref().unwrap_or(active);
        // A private profile the call names that the caller may not see is answered as one there is not.
        let seen = query.profile.is_none() || !self.hidden_from(caller, profile);
        if !seen || !behaviours.has_profile(profile) {
            return Err(invalid(
                "no-such-profile",
                format!("there is no profile '{profile}'"),
            ));
        }
        let screen =
            match &query.screen {
                Some(key) => Some(self.config.screens.get(key).ok_or_else(|| {
                    invalid("no-such-screen", format!("there is no screen '{key}'"))
                })?),
                None => None,
            };
        let placement = match (&query.placement, screen) {
            (None, _) => None,
            (Some(key), None) => {
                let message = format!("the placement '{key}' is on a screen; name the screen");
                return Err(invalid("no-screen", message));
            }
            (Some(key), Some(screen)) => {
                let found = (screen.placements().iter()).find(|placement| &placement.key == key);
                Some(found.ok_or_else(|| {
                    let message = format!("the screen '{}' has no placement '{key}'", screen.key());
                    invalid("no-such-placement", message)
                })?)
            }
        };
        let item_type = match &query.item_type {
            Some(written) => Some(written.parse::<ItemType>().map_err(|()| {
                invalid(
                    "no-such-item-type",
                    format!("there is no item type '{written}'"),
                )
            })?),
            None => None,
        };
        let context = Context {
            profile: Some(profile),
            item_type,
            screen: query.screen.as_ref(),
            placement: query.placement.as_ref(),
            item: query
                .item
                .or_else(|| placement.and_then(|placement| placement.item())),
            // The station's active mode is above every other place (rung 10, D157).
            mode: self.core.mode(station).map(|(mode, _)| &mode.key),
        };
        let found = behaviours.explain(&key, &context).unwrap_or_default();
        let found: Vec<Found> = (found.into_iter())
            .map(|resolved| Found {
                rung: resolved.place.rung(),
                value: resolved.value.to_json(),
                path: resolved.place.path(&key),
            })
            .collect();
        Ok(Explained {
            behaviour: key.to_string(),
            profile: Some(profile.clone()),
            value: found
                .first()
                .map(|found| found.value.clone())
                .unwrap_or_default(),
            found,
        })
    }

    /// `config.change`: edits the household's documents and applies what results, as a whole or not at all, as one
    /// step of the history. A change is written to the audit trail by the paths it edits, without the values, once it
    /// is found valid and before the node runs it (see [`audit::Tracing`]): one the trail cannot record is not made,
    /// and one that is then not made after all gets a second entry that says so.
    pub fn change_configuration(&mut self, caller: &Caller, change: &Change) -> Result<(), Error> {
        crate::permissions::check::<Change>(caller, None)?;
        crate::permissions::may_edit(caller, &change.edits, self.private_for(caller))?;
        let author = Author {
            who: Some(audit::who(caller)),
            how: StepKind::Change,
            session: change.session.clone(),
            description: change.description.clone(),
            references: Vec::new(),
        };
        // A change of no edits changes nothing.
        if change.edits.is_empty() {
            return self.change_household_documents(change, author);
        }
        self.config_traced(caller, audit::changed(change), |node| {
            node.change_household_documents(change, author)
        })
    }

    /// Runs `make`, a change of the configuration, with its entry of the audit trail written when the node is first
    /// asked to apply what it makes (see [`audit::Tracing`]).
    pub(super) fn config_traced(
        &mut self,
        caller: &Caller,
        what: Audited,
        make: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.tracing = Some(audit::Tracing {
            caller: caller.clone(),
            what: what.clone(),
            written: None,
            refused: None,
        });
        let changed = make(self);
        let tracing = self.tracing.take();
        if let Some(refused) = (tracing.as_ref()).and_then(|tracing| tracing.refused.clone()) {
            return Err(refused);
        }
        let written = tracing.and_then(|tracing| tracing.written);
        match (changed, written) {
            (Ok(()), Some(Some(_))) => Ok(()),
            // Refused before the node was asked to run it, as a change that is not valid: nothing to trace.
            (Err(refused), None) => Err(refused),
            (Err(_), Some(None)) => Err(Error {
                kind: ErrorKind::Unavailable,
                message: "the change was not made: the audit trail could not record it; the node's log says why"
                    .into(),
                reason: Some("not-audited".into()),
            }),
            (Err(refused), Some(Some(entry))) => {
                // Should the trail not take this either, the log says so; the answer is the refusal.
                let _ = self.audit(caller, Audited::ConfigNotChanged { entry });
                Err(refused)
            }
            // What made the change without asking the node to run it: written now.
            (Ok(()), None | Some(None)) => match self.audit(caller, what) {
                Some(_) => Ok(()),
                None => Err(audit::not_audited("the change was made".into())),
            },
        }
    }

    /// Edits the household's documents and applies what results, as a whole or not at all: for `config.change`, and
    /// for what the node changes there itself, as an item a device pins to a screen, which no caller asks for.
    pub(super) fn change_household_documents(
        &mut self,
        change: &Change,
        author: Author,
    ) -> Result<(), Error> {
        self.with_configuration(|configuration, node| configuration.change(node, change, author))
            .map(|_| ())
    }

    /// Lends the node to what changes its configuration, so that for the time of the change it is not the node's.
    pub(super) fn with_configuration<T>(
        &mut self,
        work: impl FnOnce(&mut Box<dyn Configuration>, &mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let Some(mut configuration) = self.configuration.take() else {
            return Err(no_configuration_files());
        };
        let done = work(&mut configuration, self);
        self.configuration = Some(configuration);
        self.pump();
        done
    }

    /// `config.history`: the steps of the history of the configuration.
    pub fn config_history(
        &mut self,
        caller: &Caller,
        query: &ConfigHistory,
    ) -> Result<Steps, Error> {
        crate::permissions::check::<ConfigHistory>(caller, None)?;
        let Some(mut configuration) = self.configuration.take() else {
            return Err(no_configuration_files());
        };
        let steps = configuration.history(self, query.after.as_deref());
        self.configuration = Some(configuration);
        steps
    }

    /// `config.undo`: takes back the caller's last step, as far as the caller may edit what it changed. Answers the
    /// step it took back.
    pub fn config_undo(&mut self, caller: &Caller, undo: &Undo) -> Result<String, Error> {
        crate::permissions::check::<Undo>(caller, None)?;
        self.unchanged(caller, Undo::NAME, undo)?;
        let who = audit::who(caller);
        let (step, paths) = self.with_configuration(|configuration, _| {
            configuration.last_step(&who, undo.session.as_deref())
        })?;
        let edits: Vec<jukelet_api::config::Edit> = (paths.into_iter())
            .map(|path| jukelet_api::config::Edit::Drop { path })
            .collect();
        crate::permissions::may_edit(caller, &edits, self.private_for(caller))?;
        let author = Author {
            who: Some(who),
            how: StepKind::Undo,
            session: undo.session.clone(),
            description: None,
            references: Vec::new(),
        };
        let taken = TakeBack::One(step.clone());
        self.config_traced(
            caller,
            Audited::ConfigUndone { step: step.clone() },
            |node| {
                node.with_configuration(|configuration, node| {
                    configuration.take_back(node, taken, author)
                })
            },
        )?;
        Ok(step)
    }

    /// `config.revert`: takes back one step of the history.
    pub fn config_revert(&mut self, caller: &Caller, revert: &Revert) -> Result<(), Error> {
        crate::permissions::check::<Revert>(caller, None)?;
        let author = Author {
            who: Some(audit::who(caller)),
            how: StepKind::Revert,
            session: None,
            description: None,
            references: Vec::new(),
        };
        let taken = TakeBack::One(revert.step.clone());
        self.config_traced(
            caller,
            Audited::ConfigReverted {
                step: revert.step.clone(),
            },
            |node| {
                node.with_configuration(|configuration, node| {
                    configuration.take_back(node, taken, author)
                })
            },
        )
    }

    /// `config.restore`: brings the documents back to what they were before a step.
    pub fn config_restore(&mut self, caller: &Caller, restore: &Restore) -> Result<(), Error> {
        crate::permissions::check::<Restore>(caller, None)?;
        let author = Author {
            who: Some(audit::who(caller)),
            how: StepKind::Restore,
            session: None,
            description: None,
            references: Vec::new(),
        };
        let taken = TakeBack::Since(restore.before.clone());
        self.config_traced(
            caller,
            Audited::ConfigRestored {
                before: restore.before.clone(),
            },
            |node| {
                node.with_configuration(|configuration, node| {
                    configuration.take_back(node, taken, author)
                })
            },
        )
    }

    /// `config.history-delete`: deletes the history of the configuration, once the audit trail has recorded that.
    pub fn config_history_delete(
        &mut self,
        caller: &Caller,
        delete: &ConfigHistoryDelete,
    ) -> Result<(), Error> {
        crate::permissions::check::<ConfigHistoryDelete>(caller, None)?;
        let ConfigHistoryDelete {} = delete;
        if self.configuration.is_none() {
            return Err(no_configuration_files());
        }
        if self.audit(caller, Audited::ConfigHistoryDeleted).is_none() {
            return Err(Error {
                kind: ErrorKind::Unavailable,
                message: "the history was not deleted: the audit trail could not record it; the node's log says why"
                    .into(),
                reason: Some("not-audited".into()),
            });
        }
        let Some(mut configuration) = self.configuration.take() else {
            return Err(no_configuration_files());
        };
        let deleted = configuration.delete_history(self);
        self.configuration = Some(configuration);
        deleted
    }

    /// `config.overrides`: what the household's documents override of the packs and the defaults, as far as the caller
    /// may edit it,
    /// section by section as `config.change` lets it: an override of a section it may not edit, or of a profile it may
    /// not be told of, is left out with its values and where they are written. An administrator, and this machine, are
    /// shown every one.
    pub fn overrides(&mut self, caller: &Caller) -> Result<Overridden, Error> {
        crate::permissions::check::<jukelet_api::config::Overrides>(caller, None)?;
        let Some(mut configuration) = self.configuration.take() else {
            return Err(no_configuration_files());
        };
        let overridden = configuration.overrides(self);
        self.configuration = Some(configuration);
        let mut overridden = overridden?;
        let private = self.private_for(caller);
        overridden.overrides.retain(|each| {
            let hidden = match each.path.as_slice() {
                [section, profile, ..] if section == "profiles" => {
                    (profile.parse().ok()).is_none_or(|profile| self.hidden_from(caller, &profile))
                }
                _ => false,
            };
            !hidden && crate::permissions::may_edit_at(caller, &each.path, &private)
        });
        Ok(overridden)
    }

    /// `config.get`: the configuration as the documents say it now, as far as the caller may edit it, section by
    /// section as `config.overrides` shows it, and without what can grant access or names a profile the caller may not
    /// be told of ([`crate::config::withheld`]). An administrator, and this machine, are shown every section.
    pub fn config_get(&mut self, caller: &Caller, query: &ConfigGet) -> Result<Current, Error> {
        self.config_get_as(caller, query, false)
    }

    /// `config.get` as [`config_get`](Self::config_get) answers it, and, for an assistant (`assistant`), as an
    /// assistant is told of profiles: a profile that no station offers is not told of either, as one the caller may
    /// not be, so such a profile is left out, a value that names it reads `private` and a document named after it is
    /// not named, and the answer says so in `judged-for-assistant`. The node judges this, as it knows every profile and
    /// every station whatever the caller may see; a token's caller is shown the screens alone.
    pub fn config_get_as(
        &mut self,
        caller: &Caller,
        query: &ConfigGet,
        assistant: bool,
    ) -> Result<Current, Error> {
        crate::permissions::check::<ConfigGet>(caller, None)?;
        let shown = |section: &str, private: &dyn Fn(&str) -> bool| match section {
            // Each profile is asked about by itself below: the section is shown to a caller that may edit a public one.
            "profiles" => {
                let public = ["profiles".to_owned(), String::new()];
                crate::permissions::may_edit_at(caller, &public, |_| false)
            }
            _ => crate::permissions::may_edit_at(caller, &[section.to_owned()], private),
        };
        if let Some(section) = &query.section {
            let private = self.private_for(caller);
            if !schema::sections().contains(&section.as_str()) {
                return Err(Error {
                    kind: ErrorKind::Validation,
                    message: schema::NoSuchSection {
                        asked: section.clone(),
                    }
                    .to_string(),
                    reason: Some("no-such-section".into()),
                });
            }
            if !shown(section, &private) {
                let edit = jukelet_api::config::Edit::Drop {
                    path: vec![section.clone()],
                };
                crate::permissions::may_edit(caller, core::slice::from_ref(&edit), &private)?;
            }
        }
        let Some(mut configuration) = self.configuration.take() else {
            return Err(no_configuration_files());
        };
        let current = configuration.current(self);
        self.configuration = Some(configuration);
        let mut current = current?;
        // The one function the editor asks too (`Node::withholding`), for the same caller and the same flag, so that a
        // stand-in key is numbered from the same hidden profiles in both.
        let (written_private, _, hidden) =
            self.hidden_as(caller, &current.configuration, assistant);
        let running_private = self.private_for(caller);
        let private = |profile: &str| running_private(profile) || written_private.contains(profile);
        let profile_shown = |key: &str| {
            !hidden.contains(key)
                && crate::permissions::may_edit_at(
                    caller,
                    &["profiles".to_owned(), key.to_owned()],
                    private,
                )
        };
        current.configuration.retain(|section, _| {
            query.section.as_ref().is_none_or(|asked| asked == section) && shown(section, &private)
        });
        if let Some(serde_json::Value::Object(profiles)) = current.configuration.get_mut("profiles")
        {
            profiles.retain(|key, _| profile_shown(key));
        }
        current
            .origins
            .retain(|origin| match origin.path.as_slice() {
                [section, ..] if !current.configuration.contains_key(section) => false,
                [section, profile, ..] if section == "profiles" => profile_shown(profile),
                _ => true,
            });
        // The layers merged as written, as the editor judges a step for the caller against them
        // (`Withholding::unmasked`): an entry's stand-in key is numbered by the one function in both.
        let withholding = crate::config::withheld::Withholding {
            hidden: hidden.clone(),
        };
        let renamed = withholding.show(&mut current.configuration, &mut current.withheld);
        // Where a value within an entry keyed by such a profile is written is said by the path the caller is shown.
        crate::config::withheld::rename_origins(&mut current.origins, &renamed);
        let gone = |path: &[String]| matches!(path, [section, profile, ..] if section == "profiles" && hidden.contains(profile));
        // The document of a value withheld is said, as a person edits it there.
        let folder = self
            .configuration
            .as_ref()
            .and_then(|configuration| configuration.folder());
        crate::config::withheld::withhold_documents(
            &mut current.origins,
            &gone,
            &hidden,
            &[],
            folder.as_deref(),
        );
        current.judged_for_assistant = assistant;
        Ok(current)
    }

    /// The profiles no station offers among those `profiles` names, as `config.get` hides them from an assistant.
    pub(super) fn unoffered(&self, profiles: &BTreeSet<String>) -> BTreeSet<String> {
        let offered: BTreeSet<String> = (self.config.stations.iter())
            .flat_map(|station| station.profiles.selectable())
            .map(|profile| profile.key.to_string())
            .collect();
        (profiles.iter())
            .filter(|key| !offered.contains(*key))
            .cloned()
            .collect()
    }

    /// [`Self::hidden_in`] for the operation being made: for an assistant ([`Node::operate_as`]), every profile no
    /// station offers is hidden too, as `config.get` hides it from one.
    pub(super) fn hidden_for(
        &self,
        caller: &Caller,
        configuration: &serde_json::Map<String, serde_json::Value>,
    ) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        self.hidden_as(caller, configuration, self.for_assistant)
    }

    /// [`Self::hidden_in`], and for an assistant every profile no station offers hidden too: what `config.get` hides
    /// from `caller` and what a step for it keeps, from this one function.
    pub(super) fn hidden_as(
        &self,
        caller: &Caller,
        configuration: &serde_json::Map<String, serde_json::Value>,
        assistant: bool,
    ) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        let (private, profiles, mut hidden) = self.hidden_in(caller, configuration);
        if assistant {
            hidden.extend(self.unoffered(&profiles));
        }
        (private, profiles, hidden)
    }

    /// The profiles `configuration`, the household's documents as they are now, has or the node runs, and of them those
    /// `caller` may not be told of, with those the documents make private: a profile is private where the node runs it
    /// so or the documents now make it so, as an edit not applied yet; and one a file no longer has may still be named
    /// by a rule there. Answers (made private by the documents, every profile, hidden ones).
    pub(super) fn hidden_in(
        &self,
        caller: &Caller,
        configuration: &serde_json::Map<String, serde_json::Value>,
    ) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
        let written_private: BTreeSet<String> = (configuration.get("profiles"))
            .and_then(serde_json::Value::as_object)
            .map(|profiles| {
                (profiles.iter())
                    .filter(|(_, profile)| profile["visibility"] == "private")
                    .map(|(key, _)| key.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut profiles: BTreeSet<String> = (configuration.get("profiles"))
            .and_then(serde_json::Value::as_object)
            .map(|profiles| profiles.keys().cloned().collect())
            .unwrap_or_default();
        profiles.extend(self.config().profiles.keys().map(ToString::to_string));
        let hidden: BTreeSet<String> = (profiles.iter())
            // A key that is no profile's key, as in documents not valid yet, is told only to a caller that sees every
            // profile.
            .filter(|key| match key.parse() {
                Ok(profile) => {
                    let grants = caller.grants();
                    self.hidden_from(caller, &profile)
                        || (written_private.contains(key.as_str())
                            && !grants.see_profiles.allows(&profile)
                            && !grants.activate_private.allows(&profile))
                }
                Err(_) => caller.grants().see_profiles != crate::caller::Access::Every,
            })
            .cloned()
            .collect();
        (written_private, profiles, hidden)
    }

    /// Whether the caller of the step being made is told of every profile, whatever the documents say, so that
    /// [`Self::withholding`] has nothing for it: one that may see every profile.
    #[cfg(feature = "native")]
    pub(crate) fn withholds_nothing(&self) -> bool {
        !self.for_assistant
            && (self.tracing.as_ref()).is_none_or(|tracing| {
                tracing.caller.grants().see_profiles == crate::caller::Access::Every
            })
    }

    /// Whether the step being made is a caller's, which [`Self::withholding`] is asked about.
    #[cfg(feature = "native")]
    pub(crate) fn steps_for_a_caller(&self) -> bool {
        self.tracing.is_some()
    }

    /// What of `configuration`, the household's documents as they are, the step being made for a caller must keep as
    /// it is, as it is withheld from that caller ([`crate::config::withheld::Withholding`]): nothing for a step the
    /// node makes itself, or for a caller told of every profile. The editor asks this of every step before it writes
    /// it, so that each operation that edits the documents for a caller (`config.change`, `config.undo`,
    /// `config.revert`, `config.restore`, and every command that edits them, traced as these are) is held to it.
    #[cfg(feature = "native")]
    pub(crate) fn withholding(
        &self,
        configuration: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<crate::config::withheld::Withholding> {
        let caller = &self.tracing.as_ref()?.caller;
        let (_, _, hidden) = self.hidden_for(caller, configuration);
        (!hidden.is_empty()).then_some(crate::config::withheld::Withholding { hidden })
    }

    /// Which profiles count as private for what `caller` may edit: those the configuration makes private, as the core
    /// and every other operation take them, and those that are one user's own; a member manages the others only. When
    /// the users cannot be read, every profile counts as private, so that a member is refused rather than let through.
    pub(super) fn private_for(&self, caller: &Caller) -> impl Fn(&str) -> bool + '_ {
        let owned: Option<BTreeSet<String>> = match caller.grants().manage_profiles {
            ProfileScope::Public => (self.users.list().ok()).map(|users| {
                (users.into_iter())
                    .flat_map(|user| user.own_profiles)
                    .map(|profile| profile.to_string())
                    .collect()
            }),
            ProfileScope::None | ProfileScope::Every => Some(BTreeSet::new()),
        };
        move |profile| {
            // A key that cannot be a profile's counts as private, so that a member is refused rather than let
            // through.
            let configured = match profile.parse::<ConfigKey>() {
                Ok(profile) => (self.core.profile(&profile)).is_some_and(|profile| profile.private),
                Err(_) => true,
            };
            configured || owned.as_ref().is_none_or(|owned| owned.contains(profile))
        }
    }

    /// `config.schema`: the JSON Schema of the configuration as this program reads it, whole or one section, with the
    /// program's version and the settings of its plugins typed. It is the program's, the same whatever the household's
    /// configuration says, and also without files of the configuration.
    pub fn config_schema(
        &self,
        caller: &Caller,
        query: &ConfigSchema,
    ) -> Result<serde_json::Value, Error> {
        crate::permissions::check::<ConfigSchema>(caller, None)?;
        schema::answer_of(&self.schema, query.section.as_deref()).map_err(|refused| Error {
            kind: ErrorKind::Validation,
            message: refused.to_string(),
            reason: Some("no-such-section".into()),
        })
    }

    /// `station.profile`: the active profile of a station, and those that can be chosen there.
    pub fn station_profile(&self, caller: &Caller, query: &Profile) -> Result<Profiles, Error> {
        crate::permissions::check::<Profile>(caller, None)?;
        self.station(&query.station)?;
        let mut profiles = self.profiles(&query.station);
        // A private profile active on the station reads `private` for a caller that may not be told of it, as the
        // station's devices show it (C-04). No station offers it, so it is never among the selectable ones.
        if self.hidden_from(caller, &profiles.active.key) {
            profiles.active = Named {
                key: PRIVATE.parse().expect("`private` is a valid key"),
                name: PRIVATE.into(),
            };
        }
        Ok(profiles)
    }

    /// `station.mode`: the mode active on the station, and the modes it can start (D157).
    pub fn station_mode(&self, caller: &Caller, query: &Mode) -> Result<Modes, Error> {
        crate::permissions::check::<Mode>(caller, None)?;
        self.station(&query.station)?;
        Ok(self.modes(&query.station))
    }

    /// A station's modes as the core has them now: `station.mode`'s answer and the stream's `mode-changed`.
    pub(super) fn modes(&self, station: &ConfigKey) -> Modes {
        let active = (self.core.mode(station)).map(|(mode, until_ms)| ActiveMode {
            key: mode.key.clone(),
            name: mode.name.clone(),
            until: until_ms.map(utc),
        });
        let modes = (self.core.modes())
            .map(|mode| Named {
                key: mode.key.clone(),
                name: mode.name.clone(),
            })
            .collect();
        Modes {
            station: station.clone(),
            active,
            modes,
        }
    }

    /// `station.start-mode`: makes a mode the station's active one (D158). What it leads to shows on the surfaces and in
    /// [`take_changes`](Self::take_changes).
    pub fn start_mode(&mut self, caller: &Caller, start: &StartMode) -> Result<(), Error> {
        crate::permissions::check::<StartMode>(caller, None)?;
        self.station(&start.station)?;
        self.unchanged(caller, StartMode::NAME, start)?;
        let invalid = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        if !self.core.modes().any(|mode| mode.key == start.mode) {
            let message = format!("there is no mode '{}'", start.mode);
            return Err(invalid("no-such-mode", message));
        }
        let end = jukelet_core::config::mode_end(start.until.as_deref(), start.lasting.as_deref())
            .map_err(|(_, message)| invalid("malformed", message))?;
        // A mode with an end runs in the time service's time, which the node has once it read a clock.
        if end != jukelet_core::rules::ModeEnd::Never && self.core.now().is_none() {
            let message =
                "a mode with an end needs the time, and the node has not read a clock yet";
            return Err(invalid("no-clock", message.into()));
        }
        self.step(Input::StartMode {
            station: start.station.clone(),
            mode: start.mode.clone(),
            end,
        });
        self.pump();
        Ok(())
    }

    /// `station.stop-mode`: ends the station's active mode, if it has one (D158).
    pub fn stop_mode(&mut self, caller: &Caller, stop: &StopMode) -> Result<(), Error> {
        crate::permissions::check::<StopMode>(caller, None)?;
        self.station(&stop.station)?;
        self.unchanged(caller, StopMode::NAME, stop)?;
        self.step(Input::StopMode {
            station: stop.station.clone(),
        });
        self.pump();
        Ok(())
    }

    /// `station.blocked`: the interactions the station blocked, as the node journaled them, oldest first, at most
    /// [`BLOCKED_AT_ONCE`] of them; the journal, which those of other stations share, is read until there are that many
    /// or it ends. An entry the node cannot read is passed over and said in the log.
    pub fn station_blocked(
        &mut self,
        caller: &Caller,
        query: &Blocked,
    ) -> Result<Interactions, Error> {
        crate::permissions::check::<Blocked>(caller, None)?;
        self.station(&query.station)?;
        let mut from = query.after.map_or(1, |after| after.saturating_add(1));
        let mut blocked = Vec::new();
        // Entries of other stations are passed over, and the journal is read on until the answer is full or the
        // journal ends: an answer that is not full has all there is (found by the review of A5).
        while blocked.len() < BLOCKED_AT_ONCE {
            let entries =
                (self.store.read(super::BLOCKED, from, BLOCKED_AT_ONCE)).map_err(|error| {
                    Error {
                        kind: ErrorKind::Unavailable,
                        message: format!(
                            "the journal of blocked interactions cannot be read: {error}"
                        ),
                        reason: None,
                    }
                })?;
            let Some(last) = entries.last().map(|entry| entry.position) else {
                break;
            };
            for entry in entries {
                match serde_json::from_slice::<super::Journaled>(&entry.entry) {
                    // Of another station of the node (found by the review of A3).
                    Ok(journaled) if journaled.station != query.station => {}
                    Ok(_) if blocked.len() == BLOCKED_AT_ONCE => break,
                    Ok(journaled) => blocked.push(Interaction {
                        position: entry.position,
                        at: utc(journaled.at),
                        confidence: journaled.confidence.map(confidence),
                        what: journaled.what,
                    }),
                    Err(error) => self.log.push(format!(
                        "the entry {} of the journal of blocked interactions cannot be read: {error}",
                        entry.position
                    )),
                }
            }
            from = last.saturating_add(1);
        }
        Ok(Interactions {
            station: query.station.clone(),
            blocked,
        })
    }

    /// `rules.log`: what the rules did, as the core journaled it (D104), oldest first, at most [`LOGGED_AT_ONCE`]
    /// entries of the station and the rule asked for; the journal is read until there are that many, it ends, or
    /// [`SCANNED_AT_ONCE`] entries were read, so that an answer takes the node's thread only so long. An entry the
    /// node cannot read is passed over and said in the log.
    pub fn rules_log(&mut self, caller: &Caller, query: &rules::Log) -> Result<Logged, Error> {
        crate::permissions::check::<rules::Log>(caller, None)?;
        // The station is a filter only: the log keeps the entries of a station the configuration no longer has.
        let mut from = query.after.map_or(1, |after| after.saturating_add(1));
        let mut entries: Vec<LogEntry> = Vec::new();
        let mut scanned = 0;
        let mut more_after = None;
        'read: while entries.len() < LOGGED_AT_ONCE {
            if scanned >= SCANNED_AT_ONCE {
                more_after = Some(from - 1);
                break;
            }
            let read = (self
                .store
                .read(jukelet_core::rule_log::JOURNAL, from, LOGGED_AT_ONCE))
            .map_err(|error| Error {
                kind: ErrorKind::Unavailable,
                message: format!("the rule log cannot be read: {error}"),
                reason: None,
            })?;
            let Some(last) = read.last().map(|entry| entry.position) else {
                break;
            };
            scanned += read.len();
            for entry in read {
                match logged(entry.position, &entry.entry) {
                    Ok(logged) if !wanted(query, &logged.what) => {}
                    Ok(_) if entries.len() == LOGGED_AT_ONCE => {
                        more_after = entries.last().map(|last| last.position);
                        break 'read;
                    }
                    Ok(logged) => entries.push(logged),
                    Err(error) => self.log.push(format!(
                        "the entry {} of the rule log cannot be read: {error}",
                        entry.position
                    )),
                }
            }
            from = last.saturating_add(1);
        }
        // An answer that is full may have more after it.
        if entries.len() == LOGGED_AT_ONCE && more_after.is_none() {
            more_after = entries.last().map(|last| last.position);
        }
        Ok(Logged {
            entries,
            more_after,
        })
    }

    /// `audit.log`: the audit trail, oldest first, at most [`AUDITED_AT_ONCE`] entries after the position asked for.
    /// Only a caller that may administer the node reads it, as the trail says who did what (ADR 0013's administrator,
    /// and with a token its administration scope). An entry the node cannot read is passed over and said in the log.
    pub fn audit_log(&mut self, caller: &Caller, query: &AuditLog) -> Result<Trail, Error> {
        crate::permissions::check::<AuditLog>(caller, None)?;
        // The calls made with tokens are counted until they are written: whoever reads the trail reads them too.
        self.write_token_uses(true);
        let from = query.after.map_or(1, |after| after.saturating_add(1));
        let read =
            (self.store.read(audit::JOURNAL, from, AUDITED_AT_ONCE)).map_err(|error| Error {
                kind: ErrorKind::Unavailable,
                message: format!("the audit trail cannot be read: {error}"),
                reason: None,
            })?;
        // An answer that read as many entries as one reads may have more after it, readable or not.
        let more_after = match read.len() == AUDITED_AT_ONCE {
            true => read.last().map(|entry| entry.position),
            false => None,
        };
        let mut entries = Vec::new();
        for entry in read {
            match serde_json::from_slice::<audit::Journaled>(&entry.entry) {
                Ok(journaled) => entries.push(Audit {
                    position: entry.position,
                    at: utc(journaled.at),
                    confidence: journaled.confidence.map(confidence),
                    who: journaled.who,
                    what: journaled.what,
                }),
                Err(error) => self.log.push(format!(
                    "the entry {} of the audit trail cannot be read: {error}",
                    entry.position
                )),
            }
        }
        Ok(Trail {
            entries,
            more_after,
        })
    }

    /// `history.list`: what a profile listened to, oldest first, at most a hundred plays after the position asked for,
    /// in the period asked for (F-STAT-4), of a bounded part of the history, so that a press does not wait long for it.
    /// A profile the caller may not view is refused as one the household does not have, so that the answer does not
    /// tell whether it exists (F-STAT-7). One whose history is not kept answers `not-recorded`, with what was recorded
    /// before. An entry the node cannot read is passed over and said in the log, once.
    pub fn history_list(
        &mut self,
        caller: &Caller,
        query: &HistoryList,
    ) -> Result<Listened, Error> {
        crate::permissions::check::<HistoryList>(caller, None)?;
        let profile = &query.profile;
        let recorded = self.viewed(caller, profile)?.history;
        let period = period_of(query.from.as_deref(), query.to.as_deref())?;
        let read = history_read::plays(&*self.store, profile, period, query.after, utc).map_err(
            |error| Error {
                kind: ErrorKind::Unavailable,
                message: format!("the history of '{profile}' cannot be read: {error}"),
                reason: None,
            },
        )?;
        for (position, error) in read.unreadable {
            if self.unreadable_history.insert((profile.clone(), position)) {
                self.log.push(format!(
                    "the entry {position} of the history of {profile} cannot be read: {error}"
                ));
            }
        }
        let state = recording(recorded);
        Ok(Listened {
            state,
            plays: read.plays,
            more_after: read.more_after,
            undated: (read.undated > 0).then_some(read.undated),
        })
    }

    /// The profile a query of history or statistics names, where the caller may view its history; one it may not view
    /// is refused as one the household does not have, so that the answer does not tell whether it exists (F-STAT-7).
    fn viewed(
        &self,
        caller: &Caller,
        profile: &ConfigKey,
    ) -> Result<&jukelet_core::profile::Profile, Error> {
        (self.core.profile(profile))
            .filter(|_| caller.grants().see_profiles.allows(profile))
            .ok_or_else(|| Error {
                kind: ErrorKind::Validation,
                message: format!("the household has no profile '{profile}'"),
                reason: Some("no-such-profile".into()),
            })
    }

    /// The dates of a period of statistics that the household keeps the totals of and that are not after the present
    /// date, with the first date it keeps where the period begins before it; a period of more than `most` dates is
    /// refused.
    fn statistics_period(
        &self,
        from: &str,
        to: &str,
        most: i32,
    ) -> Result<(Date, Date, Option<Date>), Error> {
        let period = period_of(Some(from), Some(to))?;
        let (Some(first), Some(last)) = (period.from, period.to) else {
            unreachable!("a period of two dates has both");
        };
        if last.days() - first.days() >= most {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("the period from {from} to {to} has more than {most} dates"),
                reason: Some("period-too-long".into()),
            });
        }
        let today = self.date_trimmed_by();
        let kept = today.map(|today| self.config.history.totals.first_kept(today));
        let trimmed = kept.filter(|kept| first < *kept);
        Ok((
            trimmed.unwrap_or(first),
            today.map_or(last, |today| last.min(today)),
            trimmed,
        ))
    }

    /// `statistics.listening`: how long a profile listened on each date of a period, from the totals of its history
    /// (F-STAT-3, ADR 0017), for whoever may view its history.
    pub fn statistics_listening(
        &mut self,
        caller: &Caller,
        query: &Listening,
    ) -> Result<ListeningDays, Error> {
        crate::permissions::check::<Listening>(caller, None)?;
        let profile = &query.profile;
        let state = recording(self.viewed(caller, profile)?.history);
        let (first, mut last, kept_from) =
            self.statistics_period(&query.from, &query.to, history_read::DAYS_AT_ONCE)?;
        let (found, unreadable, more_from) = match first <= last {
            true => {
                let read = history_read::totals::<history_read::Listened>(
                    &*self.store,
                    profile,
                    first,
                    last,
                    history_read::LISTENING_BYTES_AT_ONCE,
                )
                .map_err(|error| statistics_unavailable(profile, &error))?;
                let more_from = read.stopped_at.map(|stopped| {
                    last = stopped;
                    Date::from_days(stopped.days() + 1)
                });
                (read.found, read.unreadable, more_from)
            }
            false => (Vec::new(), Vec::new(), None),
        };
        let mut found = found.into_iter().peekable();
        let mut days = Vec::new();
        let mut all = StatisticsCount::default();
        for day in first.days()..=last.days() {
            let date = Date::from_days(day);
            if unreadable.contains(&date) {
                days.push(DayListened {
                    date: date.to_string(),
                    plays: None,
                    heard_ms: None,
                    unreadable: true,
                });
                continue;
            }
            let mut count = jukelet_core::history::Count::default();
            while let Some((on, kept)) = found.next_if(|(on, _)| *on <= date) {
                if on == date {
                    count = kept.all();
                }
            }
            all.plays = all.plays.saturating_add(count.plays);
            all.heard_ms = all.heard_ms.saturating_add(count.heard_ms);
            days.push(DayListened {
                date: date.to_string(),
                plays: Some(count.plays),
                heard_ms: Some(count.heard_ms),
                unreadable: false,
            });
        }
        let unreadable = unreadable.len() as u64;
        Ok(ListeningDays {
            profile: profile.clone(),
            state,
            kept_from: kept_from.map(|date| date.to_string()),
            days,
            all,
            unreadable: (unreadable > 0).then_some(unreadable),
            more_from: more_from.map(|date| date.to_string()),
        })
    }

    /// `statistics.top`: the items, artists and series a profile played most in a period, from the totals of its
    /// history (F-STAT-3, ADR 0017), for whoever may view its history.
    pub fn statistics_top(&mut self, caller: &Caller, query: &Top) -> Result<Ranked, Error> {
        crate::permissions::check::<Top>(caller, None)?;
        let profile = &query.profile;
        let state = recording(self.viewed(caller, profile)?.history);
        let limit = query.limit.unwrap_or(10);
        if !(1..=100).contains(&limit) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("'limit' is from 1 to 100, not {limit}"),
                reason: Some("malformed".into()),
            });
        }
        let limit = limit as usize;
        let by = query.by.unwrap_or(RankBy::Plays);
        let (first, last, kept_from) =
            self.statistics_period(&query.from, &query.to, history_read::TOP_DAYS_AT_ONCE)?;
        let (found, unreadable) = match first <= last {
            // The period bounds what is read: the answer needs every day of it.
            true => {
                let read = history_read::totals::<jukelet_core::history::Day>(
                    &*self.store,
                    profile,
                    first,
                    last,
                    usize::MAX,
                )
                .map_err(|error| statistics_unavailable(profile, &error))?;
                (read.found, read.unreadable)
            }
            false => (Vec::new(), Vec::new()),
        };
        let unreadable = unreadable.len() as u64;
        let summed = history_read::Summed::of(found.iter().map(|(_, day)| day));
        let count = |count: jukelet_core::history::Count| StatisticsCount {
            plays: count.plays,
            heard_ms: count.heard_ms,
        };
        let titled = |ranked: Vec<(jukelet_domain::id::ItemId, jukelet_core::history::Count)>| {
            (ranked.into_iter())
                .map(|(item, counted)| RankedItem {
                    item,
                    title: self.core.title(item).map(str::to_owned),
                    plays: counted.plays,
                    heard_ms: counted.heard_ms,
                })
                .collect()
        };
        let (items, items_rest) = history_read::rank(summed.items, limit, by);
        let (artists, artists_rest) = history_read::rank(summed.artists, limit, by);
        let (series, series_rest) = history_read::rank(summed.series, limit, by);
        Ok(Ranked {
            profile: profile.clone(),
            state,
            kept_from: kept_from.map(|date| date.to_string()),
            all: count(summed.all),
            items: RankedItems {
                rows: titled(items),
                rest: count(items_rest),
                other: count(summed.other_items),
            },
            artists: RankedItems {
                rows: titled(artists),
                rest: count(artists_rest),
                other: count(summed.other_artists),
            },
            series: RankedSeries {
                rows: (series.into_iter())
                    .map(|(series, counted)| RankedOneSeries {
                        name: (self.core.series_setup(&series)).map(|setup| setup.name.clone()),
                        series,
                        plays: counted.plays,
                        heard_ms: counted.heard_ms,
                    })
                    .collect(),
                rest: count(series_rest),
                other: count(summed.other_series),
            },
            unreadable: (unreadable > 0).then_some(unreadable),
        })
    }

    /// The totals of `profile` from `first` to `last` read as `T`, at most a megabyte of them, for a query of statistics
    /// that gives the dates it read and where to go on: the records found, the dates that could not be read, the last
    /// date given and the date to go on from where the reading stopped before `last`. None read where the period
    /// holds no date.
    fn statistics_days<T: serde::de::DeserializeOwned + history_read::Versioned>(
        &self,
        profile: &ConfigKey,
        first: Date,
        last: Date,
    ) -> Result<StatisticsDays<T>, Error> {
        if last < first {
            return Ok(StatisticsDays {
                found: Vec::new(),
                unreadable: Vec::new(),
                last,
                more_from: None,
            });
        }
        let read = history_read::totals::<T>(
            &*self.store,
            profile,
            first,
            last,
            history_read::LISTENING_BYTES_AT_ONCE,
        )
        .map_err(|error| statistics_unavailable(profile, &error))?;
        Ok(StatisticsDays {
            found: read.found,
            unreadable: read.unreadable,
            last: read.stopped_at.unwrap_or(last),
            more_from: (read.stopped_at).map(|stopped| Date::from_days(stopped.days() + 1)),
        })
    }

    /// `statistics.blocked`: the presses rules refused a profile in a period and the switching locked while it was
    /// active, from the totals of its interaction records (F-STAT-3, ADR 0017), for whoever may view its history.
    pub fn statistics_blocked(
        &mut self,
        caller: &Caller,
        query: &StatisticsBlocked,
    ) -> Result<BlockedCounts, Error> {
        crate::permissions::check::<StatisticsBlocked>(caller, None)?;
        let profile = &query.profile;
        let statistics = counting(self.viewed(caller, profile)?.statistics);
        let (first, last, kept_from) =
            self.statistics_period(&query.from, &query.to, history_read::DAYS_AT_ONCE)?;
        let read = self.statistics_days::<history_read::BlockedDay>(profile, first, last)?;
        let mut found = read.found.into_iter().peekable();
        let mut days = Vec::new();
        let mut rules: BTreeMap<ConfigKey, u64> = BTreeMap::new();
        let mut other = 0_u64;
        let mut switching = BlockedSwitching::default();
        for day in first.days()..=read.last.days() {
            let date = Date::from_days(day);
            if read.unreadable.contains(&date) {
                days.push(DayBlocked {
                    date: date.to_string(),
                    blocked: None,
                    unreadable: true,
                });
                continue;
            }
            let mut blocked = 0_u64;
            while let Some((on, kept)) = found.next_if(|(on, _)| *on <= date) {
                if on != date {
                    continue;
                }
                for (rule, presses) in kept.blocked {
                    blocked = blocked.saturating_add(presses);
                    let count = rules.entry(rule).or_default();
                    *count = count.saturating_add(presses);
                }
                blocked = blocked.saturating_add(kept.other.blocked);
                other = other.saturating_add(kept.other.blocked);
                switching.locked = switching.locked.saturating_add(kept.switching.locked);
                switching.refused = switching.refused.saturating_add(kept.switching.refused);
            }
            days.push(DayBlocked {
                date: date.to_string(),
                blocked: Some(blocked),
                unreadable: false,
            });
        }
        let mut rules: Vec<RuleBlocked> = (rules.into_iter())
            .map(|(rule, presses)| RuleBlocked { rule, presses })
            .collect();
        // A stable sort keeps the order of the keys among rules that tie.
        rules.sort_by_key(|rule| std::cmp::Reverse(rule.presses));
        let unreadable = read.unreadable.len() as u64;
        Ok(BlockedCounts {
            profile: profile.clone(),
            statistics,
            kept_from: kept_from.map(|date| date.to_string()),
            days,
            rules,
            other,
            switching,
            unreadable: (unreadable > 0).then_some(unreadable),
            more_from: read.more_from.map(|date| date.to_string()),
        })
    }

    /// `statistics.limits`: how far a profile's counters of limits got on each date of a period, with their limits,
    /// from the totals of its interaction records (F-STAT-3, ADR 0017), for whoever may view its history.
    pub fn statistics_limits(
        &mut self,
        caller: &Caller,
        query: &StatisticsLimits,
    ) -> Result<LimitDays, Error> {
        crate::permissions::check::<StatisticsLimits>(caller, None)?;
        let profile = &query.profile;
        let statistics = counting(self.viewed(caller, profile)?.statistics);
        let (first, last, kept_from) =
            self.statistics_period(&query.from, &query.to, history_read::DAYS_AT_ONCE)?;
        let read = self.statistics_days::<history_read::LimitsDay>(profile, first, last)?;
        let mut found = read.found.into_iter().peekable();
        let mut days = Vec::new();
        for day in first.days()..=read.last.days() {
            let date = Date::from_days(day);
            if read.unreadable.contains(&date) {
                days.push(DayLimits {
                    date: date.to_string(),
                    counters: Vec::new(),
                    unreadable: true,
                });
                continue;
            }
            let mut counters = Vec::new();
            while let Some((on, kept)) = found.next_if(|(on, _)| *on <= date) {
                if on == date {
                    counters = (kept.limits.into_iter())
                        .map(|(counter, kept)| CounterCounted {
                            counter: counter.to_string(),
                            count: kept.count,
                            minutes: kept.minutes,
                            limit: kept.limit,
                        })
                        .collect();
                }
            }
            days.push(DayLimits {
                date: date.to_string(),
                counters,
                unreadable: false,
            });
        }
        let unreadable = read.unreadable.len() as u64;
        Ok(LimitDays {
            profile: profile.clone(),
            statistics,
            kept_from: kept_from.map(|date| date.to_string()),
            days,
            unreadable: (unreadable > 0).then_some(unreadable),
            more_from: read.more_from.map(|date| date.to_string()),
        })
    }

    /// `statistics.unused`: the placements of the configuration the node runs that no profile counted pressed in a
    /// period, from the totals of their interaction records (F-STAT-3, S-10). It counts the profile asked about, or
    /// every profile the caller may view, of those whose statistics the node counts now, so that a private profile
    /// the caller may not view neither counts nor is named; and of the placements, those that a profile counted sees.
    pub fn statistics_unused(
        &mut self,
        caller: &Caller,
        query: &StatisticsUnused,
    ) -> Result<UnusedPlacements, Error> {
        crate::permissions::check::<StatisticsUnused>(caller, None)?;
        let asked: Vec<ConfigKey> = match &query.profile {
            Some(profile) => vec![self.viewed(caller, profile)?.key.clone()],
            None => (self.config.profiles.keys())
                .filter(|profile| caller.grants().see_profiles.allows(profile))
                .filter(|profile| self.core.profile(profile).is_some())
                .cloned()
                .collect(),
        };
        let (first, last, kept_from) =
            self.statistics_period(&query.from, &query.to, history_read::UNUSED_DAYS_AT_ONCE)?;
        let (counted, not_counted): (Vec<ConfigKey>, Vec<ConfigKey>) = (asked.into_iter())
            .partition(|profile| {
                self.core
                    .profile(profile)
                    .is_some_and(|known| known.statistics)
            });
        // Each placement a profile counted sees, by screen, with those profiles.
        let mut seen: BTreeMap<String, BTreeMap<String, Vec<ConfigKey>>> = BTreeMap::new();
        for profile in &counted {
            for (screen, placements) in self.core.placements_seen(profile) {
                let screen = seen.entry(screen.to_string()).or_default();
                for placement in placements {
                    (screen.entry(placement.to_string()).or_default()).push(profile.clone());
                }
            }
        }
        // A placement a profile not counted sees may be pressed by it every day, which nothing records: it is left out
        // and counted, so that the list holds only placements that every profile seeing it is counted for.
        let mut seen_not_counted = 0_u64;
        for profile in &not_counted {
            for (screen, placements) in self.core.placements_seen(profile) {
                let Some(seen) = seen.get_mut(&screen.to_string()) else {
                    continue;
                };
                for placement in placements {
                    if seen.remove(placement.as_str()).is_some() {
                        seen_not_counted += 1;
                    }
                }
            }
        }
        let mut unreadable = 0_u64;
        let mut past_named = 0_u64;
        if first <= last {
            for profile in &counted {
                let read = history_read::pressed(
                    &*self.store,
                    profile,
                    first,
                    last,
                    |screen, placement| {
                        if let Some(placements) = seen.get_mut(screen) {
                            placements.remove(placement);
                        }
                    },
                )
                .map_err(|error| statistics_unavailable(profile, &error))?;
                unreadable = unreadable.saturating_add(read.unreadable);
                past_named = past_named.saturating_add(read.past_named);
            }
        } else {
            // A period with no date given says nothing of what was pressed.
            seen.clear();
        }
        let label = |screen: &ConfigKey, placement: &str| {
            let placement = (self.config.screens.get(screen))?
                .placements()
                .iter()
                .find(|each| each.key.as_str() == placement)?;
            match placement.label.is_empty() {
                false => Some(placement.label.clone()),
                true => placement
                    .item()
                    .and_then(|item| self.core.title(item))
                    .map(str::to_owned),
            }
        };
        let mut placements = Vec::new();
        for (screen, unpressed) in seen {
            let Ok(screen) = screen.parse::<ConfigKey>() else {
                continue;
            };
            for (placement, profiles) in unpressed {
                placements.push(UnusedPlacement {
                    label: label(&screen, &placement),
                    placement,
                    screen: screen.clone(),
                    profiles,
                });
            }
        }
        let given = first <= last;
        Ok(UnusedPlacements {
            profile: query.profile.clone(),
            profiles: counted,
            not_counted,
            kept_from: kept_from.map(|date| date.to_string()),
            first: given.then(|| first.to_string()),
            last: given.then(|| last.to_string()),
            placements,
            unreadable: (unreadable > 0).then_some(unreadable),
            past_named: (past_named > 0).then_some(past_named),
            seen_not_counted: (seen_not_counted > 0).then_some(seen_not_counted),
        })
    }

    /// `history.status`: what the node keeps of a profile's history and statistics, for whoever may view its history
    /// (F-STAT-1, F-STAT-5, F-STAT-6).
    pub fn history_status(
        &mut self,
        caller: &Caller,
        query: &HistoryStatus,
    ) -> Result<Kept, Error> {
        crate::permissions::check::<HistoryStatus>(caller, None)?;
        let profile = &query.profile;
        let known = self.viewed(caller, profile)?;
        let (history, statistics) = (known.history, known.statistics);
        let unavailable = |error: StoreError| statistics_unavailable(profile, &error);
        let oldest_play = history_read::oldest_play(&*self.store, profile).map_err(unavailable)?;
        let oldest_totals =
            history_read::oldest_totals(&*self.store, profile).map_err(unavailable)?;
        let settings = &self.config.history;
        let period = |period: jukelet_core::config::Period| match period {
            jukelet_core::config::Period::Days(days) => format!("{days}d"),
            jukelet_core::config::Period::Years(years) => format!("{years}y"),
        };
        let keeps_from = self.date_trimmed_by().map(|today| KeepsFrom {
            today: today.to_string(),
            detail: (settings.detail)
                .map_or(today, |detail| detail.first_kept(today))
                .to_string(),
            totals: settings.totals.first_kept(today).to_string(),
        });
        Ok(Kept {
            profile: profile.clone(),
            history: recording(history),
            statistics: counting(statistics),
            household: Switches {
                history: settings.history,
                statistics: settings.statistics,
            },
            retention: Retention {
                detail: settings.detail.map_or_else(|| "none".to_owned(), period),
                totals: period(settings.totals),
            },
            oldest_play: oldest_play.map(|date| date.to_string()),
            oldest_totals: oldest_totals.map(|date| date.to_string()),
            keeps_from,
        })
    }

    /// `history.delete`: deletes a part of a profile's history, of a period or whole, with the totals of its days
    /// (F-STAT-5, NF-PRIV-1, ADR 0017), in one batch with what the deletion owes: its entry in the audit trail, so that
    /// a deletion the trail does not take is not made, a purge, also for a part that erased only totals, and the
    /// replacement of the automatic snapshots taken before. The core is told, so that a play of the profile that plays
    /// now is recorded no further.
    ///
    /// Every part has an entry in the trail but one that goes on from the deletion the node made last, in this run:
    /// asked by the same caller, of the same profile and period, after the very position the node answered to an
    /// audited part. Only the node hands out that position, and it keeps it in memory alone, so a part that asks after
    /// any other position, or after a restart, is audited anew.
    ///
    /// Whoever may correct a profile's progress and counters deletes its history, as the table of permissions says
    /// ([`Permission::EditRules`](jukelet_api::Permission::EditRules)), and of those only one that confirms as a person:
    /// a caller narrowed as for a token is refused, as a deletion cannot be undone. Both are refused before the profile
    /// is looked at, so that the answer says nothing of which profiles have a history. A profile the caller may not act
    /// as, neither one whose history it may view nor a private one of its own, is refused as one the household does
    /// not have, as `history.list` refuses it.
    pub fn history_delete(
        &mut self,
        caller: &Caller,
        delete: &HistoryDelete,
    ) -> Result<Deleted, Error> {
        crate::permissions::check::<HistoryDelete>(caller, None)?;
        let profile = &delete.profile;
        let unavailable = |error: jukelet_core::storage::StoreError| Error {
            kind: ErrorKind::Unavailable,
            message: format!("the history of '{profile}' was not deleted: {error}"),
            reason: None,
        };
        if !caller.confirms() {
            return Err(Error {
                kind: ErrorKind::Permission,
                message: "a deletion of history cannot be undone, and a person confirms it: a signed-in user, or one \
                          on the node's machine"
                    .into(),
                reason: Some("confirmation-needed".into()),
            });
        }
        // A profile the configuration no longer has keeps its history until it runs out, and it may be deleted: a
        // journal that ever had entries says that it was recorded, also one recorded before profiles were named.
        let known = self.core.profile(profile).is_some()
            || (self.store.last(&jukelet_core::history::journal(profile))).map_err(unavailable)?
                > 0
            || (self
                .store
                .last(&jukelet_core::history::interactions(profile)))
            .map_err(unavailable)?
                > 0;
        if !known || !crate::permissions::may_act_as(caller, profile) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("the household has no profile '{profile}'"),
                reason: Some("no-such-profile".into()),
            });
        }
        let period = period_of(delete.from.as_deref(), delete.to.as_deref())?;
        // The interaction records that wait in memory are kept first, so that the deletion takes those of its period
        // too rather than leave them to be written after it.
        self.keep_soon();
        let part = history_trim::delete(&*self.store, profile, period, delete.after)
            .map_err(unavailable)?;
        let mut batch = Vec::new();
        let mut audited = None;
        let goes_on = (delete.after).is_some_and(|after| {
            self.keeping.deleting.as_ref().is_some_and(|last| {
                last.caller == *caller
                    && last.profile == *profile
                    && last.from == delete.from
                    && last.to == delete.to
                    && last.after == after
                    && self.running.saturating_sub(last.answered) <= history_trim::GOES_ON_WITHIN
            })
        });
        if !goes_on {
            let what = Audited::HistoryDeleted {
                profile: profile.clone(),
                from: delete.from.clone(),
                to: delete.to.clone(),
            };
            let (entry, at) = self.audit_entry(caller, what);
            batch.push(entry);
            audited = Some(at);
        }
        let erased = part.erased();
        batch.extend(part.writes);
        if erased {
            // Under a key of its own, so that a replacement already under way takes no record of a later part away.
            let (id, reserved) = self.core.record_id(jukelet_domain::id::RecordKind::Event);
            batch.extend(reserved);
            batch.extend(crate::history::owed(id.to_string()));
        }
        match self.store.apply(batch.clone()) {
            Ok(positions) => {
                // The trail's entry is the batch's one append.
                if let (Some(at), Some(&position)) = (audited, positions.first()) {
                    self.trim(audit::JOURNAL, position, at);
                }
            }
            Err(error) => {
                self.keeping.deleting = None;
                self.log
                    .push(format!("a deletion of history was not made: {error}"));
                self.step(Input::StoreFailed {
                    reason: error.to_string(),
                    writes: batch,
                });
                return Err(unavailable(error));
            }
        }
        self.step(Input::HistoryErased {
            profile: profile.clone(),
            from: period.from,
            to: period.to,
            gone: part.gone,
        });
        if erased {
            self.owe_purge();
        }
        self.keeping.deleting = (part.more_after).map(|after| history_trim::Deleting {
            caller: caller.clone(),
            profile: profile.clone(),
            from: delete.from.clone(),
            to: delete.to.clone(),
            after,
            answered: self.running,
        });
        Ok(Deleted {
            entries: part.entries,
            days: (part.days > 0).then_some(part.days),
            more_after: part.more_after,
        })
    }

    /// `screen.users`: the profiles that use a screen of the library: those selectable on a station of the node that
    /// have it (F-SCR-1, D31).
    pub fn screen_users(&self, caller: &Caller, query: &Users) -> Result<Used, Error> {
        crate::permissions::check::<Users>(caller, None)?;
        let screen = &query.screen;
        if !self.config.screens.contains_key(screen) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!("there is no screen '{screen}'"),
                reason: Some("no-such-screen".into()),
            });
        }
        let profiles: BTreeSet<ConfigKey> = (self.config.stations.iter())
            .flat_map(|station| station.profiles.selectable())
            .filter(|profile| profile.screens.sees(screen))
            .map(|profile| profile.key.clone())
            .collect();
        Ok(Used {
            screen: screen.clone(),
            profiles: profiles.into_iter().collect(),
        })
    }

    /// `station.switch-profile`: makes a profile the station's active one: one the station offers, or a private profile
    /// the caller may activate, which no station offers (F-PRF-3). What it leads to shows on the surfaces and in
    /// [`take_changes`](Self::take_changes).
    pub fn switch_profile(&mut self, caller: &Caller, switch: &SwitchProfile) -> Result<(), Error> {
        crate::permissions::check::<SwitchProfile>(caller, None)?;
        self.station(&switch.station)?;
        let offered = (self.core.profiles(&switch.station))
            .and_then(|profiles| profiles.get(&switch.profile))
            .is_some();
        let private = (self.core.profile(&switch.profile)).is_some_and(|profile| profile.private);
        let grants = caller.grants();
        let activates = private && grants.activate_private.allows(&switch.profile);
        // A caller that may view the private profile's history knows of it, and is told why it may not activate it.
        // To any other caller it is as a key that is no profile, answered below in the same words, so that the call
        // does not tell which keys are private profiles (threat model 4.8).
        if private && !activates && grants.see_profiles.allows(&switch.profile) {
            return Err(Error {
                kind: ErrorKind::Permission,
                message: format!(
                    "the caller may not make the private profile '{}' active",
                    switch.profile
                ),
                reason: Some("not-permitted".into()),
            });
        }
        if !offered && !activates {
            return Err(not_selectable(switch));
        }
        if !crate::permissions::may_play_as(caller, &switch.profile) {
            return Err(crate::permissions::token_cannot_switch(&switch.profile));
        }
        self.step(Input::SwitchProfile {
            station: switch.station.clone(),
            profile: switch.profile.clone(),
        });
        self.pump();
        Ok(())
    }

    /// `node.compatibility`: the matrix of sources and outputs (F-OUT-5), made by asking the core how each attached
    /// output plays each item the node knows of a source (ADR 0015: "the same function, run without playing"). An
    /// output's column is what it declared. A source's row is a sample: the forms of the items the node knows of it
    /// now, which are those the configuration names and those listed for a screen that is still kept.
    pub fn compatibility(&self, caller: &Caller) -> Result<Compatible, Error> {
        crate::permissions::check::<jukelet_api::node::Compatibility>(caller, None)?;
        // An output that is not attached has declared nothing: it has neither a column nor cells.
        let outputs: Vec<ConfigKey> = (self.playing.keys())
            .filter(|output| self.core.accepts(output).is_some())
            .cloned()
            .collect();
        let words = |slugs: &[jukelet_domain::id::Slug]| -> Vec<String> {
            slugs.iter().map(ToString::to_string).collect()
        };
        let transformer = |transformer: Transformer| match transformer {
            Transformer::FileServer => "file-server".to_owned(),
            Transformer::StreamProxy => "stream-proxy".to_owned(),
        };
        let mut sources = Vec::new();
        let mut cells = Vec::new();
        for source in self.config.sources.keys() {
            // The items of the source that the node knows forms of, each once.
            let named = (self.config.items.iter())
                .filter(|item| item.source == *source)
                .map(|item| item.id);
            let listed = (self.entries_at.iter())
                .filter(|(_, (at, _))| at == source)
                .map(|(item, _)| *item);
            let undescribed = (named.clone())
                .filter(|item| self.core.forms(*item).is_none())
                .count();
            let items: BTreeSet<_> = named
                .chain(listed)
                .filter(|item| {
                    self.core
                        .forms(*item)
                        .is_some_and(|forms| !forms.is_empty())
                })
                .collect();
            let kinds: BTreeSet<String> = (items.iter())
                .filter_map(|item| self.core.forms(*item))
                .flatten()
                .map(|form| match form {
                    Form::ServiceUri { service, .. } => format!("service-uri/{service}"),
                    Form::HttpStream {
                        scheme: Scheme::Http,
                        ..
                    } => "http-stream/http".to_owned(),
                    Form::HttpStream {
                        scheme: Scheme::Https,
                        ..
                    } => "http-stream/https".to_owned(),
                    Form::LocalFile { .. } => "local-file".to_owned(),
                })
                .collect();
            sources.push(SourceOffers {
                source: source.clone(),
                items: items.len() as u32,
                undescribed: undescribed as u32,
                forms: kinds.into_iter().collect(),
            });
            for output in &outputs {
                let (mut playable, mut opened) = (0, 0);
                let mut through = BTreeSet::new();
                let mut unplayable: Vec<Unplayable> = Vec::new();
                for item in &items {
                    match self.core.plan(output, *item) {
                        Some(Ok(plan)) => {
                            playable += 1;
                            through.extend(plan.via.map(transformer));
                        }
                        // A press on a container that the output does not play whole plays or lists its entries
                        // (D74): it is not refused, and its own forms say nothing of them.
                        Some(Err(_)) if self.core.opens(*item) => opened += 1,
                        Some(Err(reason)) => {
                            let because = match reason {
                                NotPlayable::ServiceNotSupported { .. } => {
                                    NotPlayableBecause::ServiceNotSupported
                                }
                                NotPlayable::EncodingNotSupported { .. } => {
                                    NotPlayableBecause::EncodingNotSupported
                                }
                                NotPlayable::NoAcceptedForm => NotPlayableBecause::NoAcceptedForm,
                                // Only items with forms are asked about.
                                NotPlayable::NoForms => continue,
                            };
                            let reason = reason.to_string();
                            match unplayable.iter_mut().find(|known| known.reason == reason) {
                                Some(known) => known.items += 1,
                                None => unplayable.push(Unplayable {
                                    because,
                                    reason,
                                    items: 1,
                                }),
                            }
                        }
                        None => {}
                    }
                }
                unplayable.sort_by(|one, other| one.reason.cmp(&other.reason));
                cells.push(Cell {
                    source: source.clone(),
                    output: output.clone(),
                    plays: match (playable, unplayable.is_empty()) {
                        (0, true) => Plays::Unknown,
                        (0, false) => Plays::None,
                        (_, true) => Plays::All,
                        (_, false) => Plays::Some,
                    },
                    playable,
                    opened,
                    through: through.into_iter().collect(),
                    unplayable,
                });
            }
        }
        let outputs = (outputs.iter())
            .filter_map(|output| {
                let accepts = self.core.accepts(output)?;
                Some(OutputAccepts {
                    output: output.clone(),
                    services: words(&accepts.services),
                    schemes: (accepts.schemes.iter())
                        .map(|scheme| match scheme {
                            Scheme::Http => "http".to_owned(),
                            Scheme::Https => "https".to_owned(),
                        })
                        .collect(),
                    local_files: accepts.local_files,
                    containers: words(&accepts.containers),
                    codecs: words(&accepts.codecs),
                })
            })
            .collect();
        Ok(Compatible {
            sources,
            outputs,
            transformers: (self.transformers.iter().copied())
                .map(transformer)
                .collect(),
            cells,
        })
    }

    /// `node.overview`: the surfaces and outputs of the node. An integration is told no text of the host's, as what
    /// happened to an instance that failed, what SQLite found wrong, the names of files in the state folder or why a
    /// snapshot failed: whoever reaches its service has no use for them, and reads what it is told.
    pub fn overview(&self, caller: &Caller) -> Result<Described, Error> {
        crate::permissions::check::<jukelet_api::node::Overview>(caller, None)?;
        let told = caller.integration_key().is_none();
        let surfaces = self
            .surfaces
            .values()
            .flat_map(|instance| instance.devices.keys());
        let mut surfaces: Vec<ConfigKey> =
            surfaces.filter_map(|device| device.parse().ok()).collect();
        surfaces.sort();
        // Devices of two instances that report the same name are named once, as the API reaches one of them.
        surfaces.dedup();
        let station_details = (self.config.stations.iter())
            .map(|station| {
                // A name that the API resolves to another station's surface is not this station's to give.
                let mut surfaces: Vec<ConfigKey> = (self.surfaces.values())
                    .filter(|instance| instance.station == station.key)
                    .flat_map(|instance| instance.devices.iter())
                    .filter(|(name, (id, _))| {
                        let reached = (self.surfaces.values())
                            .find_map(|instance| instance.devices.get(*name).map(|(id, _)| *id));
                        reached == Some(*id)
                    })
                    .filter_map(|(name, _)| name.parse().ok())
                    .collect();
                surfaces.sort();
                surfaces.dedup();
                StationDetails {
                    station: station.key.clone(),
                    output: super::station_output(&self.config, &station.key)
                        .expect("the node runs only a configuration whose outputs are named"),
                    surfaces,
                }
            })
            .collect();
        Ok(Described {
            surfaces,
            stations: (self.config.stations.iter())
                .map(|station| station.key.clone())
                .collect(),
            outputs: self.playing.keys().cloned().collect(),
            default_output: super::station_output(&self.config, &self.config.stations[0].key)
                .expect("the node runs only a configuration whose outputs are named"),
            station_details,
            keeps_changes: self.configuration.is_some(),
            failed: self.failed_instances(caller),
            state_replaced: (self.state_replaced.as_ref()).map(|(replaced, _)| match told {
                true => replaced.clone(),
                false => replaced_for_integrations(replaced),
            }),
            snapshots_failed: (self.snapshots_failed.as_ref())
                .map(|failed| {
                    let failed = (failed.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
                    match told {
                        true => failed.clone(),
                        false => failed
                            .iter()
                            .map(snapshot_failed_for_integrations)
                            .collect(),
                    }
                })
                .unwrap_or_default(),
            purge_owed: (self.purge_owed()).map(|owed| match told {
                true => owed,
                false => purge_owed_for_integrations(&owed),
            }),
            requests: (self.sources.iter())
                .map(|(key, source)| SourceRequests {
                    source: key.clone(),
                    requests: source.requests.made(),
                    wait_s: source.plugin.wait_left(),
                })
                .collect(),
            sources: (self.config.sources.iter())
                .filter(|(key, source)| !source.accounts.is_empty() || self.refusing.contains(*key))
                .map(|(key, source)| SourceDetails {
                    source: key.clone(),
                    plugin: source.plugin.to_string(),
                    redirect: self.redirects.get(key).cloned(),
                    refuses: self.refusing.contains(key),
                    accounts: (source.accounts.iter())
                        .map(|(account, written)| AccountDetails {
                            account: account.to_string(),
                            label: (written.label.clone()).unwrap_or_else(|| account.to_string()),
                            default: source.default_account() == Some(account),
                            signed_in: (self.accounts.get(key))
                                .and_then(|accounts| accounts.get(account))
                                .copied()
                                .unwrap_or(true),
                            known: !(self.accounts_unknown.get(key))
                                .is_some_and(|unknown| unknown.contains(account)),
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    /// The station a query of the API acts on, the node's first without one, and the profile that acts there: the one
    /// named, which the station offers or which is the private profile active there, or else the station's active
    /// profile. A profile the caller may not be told of is answered as one the station does not offer, and without a
    /// profile named, an active one the caller may not be told of is refused.
    pub(super) fn acting(
        &self,
        caller: &Caller,
        station: Option<&ConfigKey>,
        profile: Option<&ConfigKey>,
    ) -> Result<(ConfigKey, ConfigKey), Error> {
        let station = (station.cloned()).unwrap_or_else(|| self.config.stations[0].key.clone());
        self.station(&station)?;
        if profile.is_none() {
            self.unhidden_active(caller, &station)?;
        }
        let active = (self.core.active_profile(&station))
            .map(|active| active.key.clone())
            .expect("the core has an active profile for each station it runs");
        let profile = (profile.cloned()).unwrap_or_else(|| active.clone());
        let offered =
            (self.core.profiles(&station)).is_some_and(|profiles| profiles.get(&profile).is_some());
        if !(offered || profile == active) || self.hidden_from(caller, &profile) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: format!(
                    "the profile '{profile}' cannot be chosen on the station '{station}'"
                ),
                reason: Some("no-such-profile".into()),
            });
        }
        Ok((station, profile))
    }

    /// `source.search`: what a source's catalogue has for words a person typed, for a profile as it acts on a station,
    /// with the account it hears the source with and within the rules that bind it there. The source is asked within
    /// its requests a second, as for a page of its tree; what it found is not kept, and is not known to the node until
    /// a surface shows it.
    pub fn search(&mut self, caller: &Caller, query: &Search) -> Result<SearchPage, Error> {
        crate::permissions::check::<Search>(caller, None)?;
        use jukelet_plugin_api::source::Source as _;
        use jukelet_plugin_api::types::Error as PluginError;
        let invalid = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        let unavailable = |reason: &str, message: String| Error {
            kind: ErrorKind::Unavailable,
            message,
            reason: Some(reason.into()),
        };
        let (station, profile) =
            self.acting(caller, query.station.as_ref(), query.profile.as_ref())?;
        let source = &query.source;
        if !self.config.sources.contains_key(source) {
            return Err(invalid(
                "unknown-source",
                format!("there is no source '{source}'"),
            ));
        }
        let kinds = match &query.types {
            None => Vec::new(),
            Some(types) => {
                let mut kinds = Vec::new();
                for word in types
                    .split(',')
                    .map(str::trim)
                    .filter(|word| !word.is_empty())
                {
                    let kind = (word.parse::<ItemType>().ok())
                        .and_then(kind_of)
                        .ok_or_else(|| {
                            invalid(
                                "malformed",
                                format!("'{word}' is no type of item that a source finds"),
                            )
                        })?;
                    if !kinds.contains(&kind) {
                        kinds.push(kind);
                    }
                }
                kinds
            }
        };
        let limit = query.limit.unwrap_or(SEARCH_PAGE);
        if !(1..=SEARCH_LIMIT).contains(&limit) {
            return Err(invalid(
                "malformed",
                format!("a page holds from 1 to {SEARCH_LIMIT} items, not {limit}"),
            ));
        }
        if let Some(denial) = self.core.search_denial(&station, &profile, source) {
            return Err(Error {
                kind: ErrorKind::Restriction,
                message: format!(
                    "the rule '{}' does not let the profile '{profile}' explore the source '{source}' on the \
                     station '{station}', so it may not search it",
                    denial.rule
                ),
                reason: Some("explore-denied".into()),
            });
        }
        let account = self.core.account_on(source, &station, &profile);
        let whom = |account: &Option<jukelet_domain::id::Slug>| match account {
            Some(account) => format!("the account '{account}' of the source '{source}'"),
            None => format!("the source '{source}'"),
        };
        let signed_out = (account.as_ref())
            .and_then(|account| self.accounts.get(source)?.get(account))
            .is_some_and(|signed_in| !signed_in);
        if signed_out {
            return Err(unavailable(
                "sign-in-needed",
                format!("{} is not signed in", whom(&account)),
            ));
        }
        let pending = || SearchPage {
            state: SearchState::Pending,
            source: source.clone(),
            station: station.clone(),
            profile: profile.clone(),
            account: account.as_ref().map(ToString::to_string),
            items: Vec::new(),
            next: None,
        };
        // Words that are only spaces find nothing: the source is not asked.
        if query.query.trim().is_empty() {
            return Ok(SearchPage {
                state: SearchState::Found,
                ..pending()
            });
        }
        let Some(instance) = self.sources.get_mut(source) else {
            return Err(unavailable(
                "unavailable",
                format!("the source '{source}' is not running"),
            ));
        };
        // While its service asked to be left alone, that is the answer, and nothing is spent of the budget.
        if let Err(error) = instance.plugin.waiting() {
            return Err(unavailable(
                "rate-limited",
                format!(
                    "the source '{source}' cannot search now: {}",
                    said_of(&error)
                ),
            ));
        }
        // A page of a search is a request of exploration, as a page of a tree is: nothing is asked while none is
        // left, and one that is asked costs one, whatever it answers.
        if !instance.budget.open() {
            return Ok(pending());
        }
        instance.budget.spend();
        let kind = instance.instance.plugin.clone();
        let asked = instance.plugin.search(
            query.query.clone(),
            kinds.clone(),
            jukelet_plugin_api::types::Page {
                cursor: query.cursor.clone(),
                limit,
            },
            account.as_ref().map(ToString::to_string),
        );
        let found = match asked {
            Ok(found) => found,
            Err(PluginError::Timeout) => return Ok(pending()),
            Err(PluginError::NotSupported) => {
                return Err(unavailable(
                    "not-supported",
                    format!("the source '{source}' does not search its catalogue"),
                ));
            }
            Err(PluginError::AuthorisationNeeded) => {
                // The source said so before the node learnt it: it asks for the accounts at its next step.
                self.accounts_now = true;
                return Err(unavailable(
                    "sign-in-needed",
                    format!("{} needs a sign-in", whom(&account)),
                ));
            }
            Err(error @ PluginError::Unreachable(_)) => {
                return Err(unavailable(
                    "unreachable",
                    format!("the source '{source}' cannot search: {}", said_of(&error)),
                ));
            }
            Err(error @ PluginError::RateLimited(_)) => {
                return Err(unavailable(
                    "rate-limited",
                    format!(
                        "the source '{source}' cannot search now: {}",
                        said_of(&error)
                    ),
                ));
            }
            Err(error) => {
                return Err(unavailable(
                    "failed",
                    format!("the source '{source}' cannot search: {}", said_of(&error)),
                ));
            }
        };
        // What a source gives beyond what was asked, of another type or past the size of the page, is left out.
        let mut items = found.items;
        if !kinds.is_empty() {
            items.retain(|item| item.kind.is_some_and(|kind| kinds.contains(&kind)));
        }
        items.truncate(limit as usize);
        let items = (items.into_iter())
            .map(|item| {
                let id = ItemId::derive(&kind, &item.external);
                let item_type = item.kind.map(super::item_type);
                let ancestors: Vec<ItemId> = (item.ancestors.iter())
                    .map(|ancestor| ItemId::derive(&kind, ancestor))
                    .collect();
                let denial =
                    (self.core).found_denial(&station, &profile, id, item_type, &ancestors);
                FoundItem {
                    item: id,
                    source: source.clone(),
                    path: item.external,
                    title: item.title,
                    subtitle: item.subtitle,
                    item_type: item_type.map(|kind| kind.as_str().to_owned()),
                    opens: item.has_children,
                    playable: item.playable,
                    picture: match item.artwork {
                        Some(jukelet_plugin_api::types::Artwork::Url(url)) => Some(url),
                        _ => None,
                    },
                    badge: (denial.as_ref()).map(|denial| denial.feedback.badge.as_str().into()),
                    denied_by: denial.map(|denial| denial.rule),
                }
            })
            .collect();
        Ok(SearchPage {
            state: SearchState::Found,
            items,
            next: found.next,
            ..pending()
        })
    }

    /// The plugin of a source's account that the API names, or why there is none.
    fn account_of(
        &mut self,
        source: &ConfigKey,
        account: &str,
    ) -> Result<&mut dyn jukelet_plugin_api::source::Source, Error> {
        let refused = |reason: &str, message: String| Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        };
        let Some(written) = self.config.sources.get(source) else {
            return Err(refused(
                "unknown-source",
                format!("there is no source '{source}'"),
            ));
        };
        if !(written.accounts.keys()).any(|key| key.as_str() == account) {
            return Err(refused(
                "unknown-account",
                format!("the source '{source}' has no account '{account}' in the configuration"),
            ));
        }
        match self.sources.get_mut(source) {
            Some(instance) => Ok(&mut instance.plugin),
            None => Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!("the source '{source}' is not running"),
                reason: Some("unavailable".into()),
            }),
        }
    }

    /// `account.sign-in.begin`: begins the sign-in of an account at its source, with a new state of the node's that
    /// the answer is to carry, for a program that does not ask from a page: an `origin` is refused.
    pub fn begin_sign_in(
        &mut self,
        caller: &Caller,
        begin: &BeginSignIn,
    ) -> Result<SignInBegun, Error> {
        self.begin_sign_in_from(caller, begin, None)
    }

    /// `account.sign-in.begin` asked from a page whose origin is `page`, as the request's `Origin` says: the begin's
    /// `origin` is taken when it is that page's, on a local network, and the state then names it, for the project's
    /// relay page to send the browser back to `<origin>/accounts/finish`. The node keeps the state for ten minutes.
    pub fn begin_sign_in_from(
        &mut self,
        caller: &Caller,
        begin: &BeginSignIn,
        page: Option<&str>,
    ) -> Result<SignInBegun, Error> {
        crate::permissions::check::<BeginSignIn>(caller, None)?;
        let (source, account) = (&begin.source, &begin.account);
        self.account_of(source, account)?;
        let origin = begin.origin.as_deref();
        if let Some(why) = origin.and_then(|origin| sign_ins::refuse_origin(origin, page)) {
            return Err(Error {
                kind: ErrorKind::Validation,
                message: match why {
                    "origin-not-the-page" => {
                        "a sign-in comes back only to the page that begins it, which `origin` names as the browser \
                         writes it"
                    }
                    _ => {
                        "the service's answer comes back to a page only on a local network: open the WebUI at the \
                         node's address there, or at its name there, as one ending in `.local`"
                    }
                }
                .into(),
                reason: Some(why.into()),
            });
        }
        let check = sign_ins::check().map_err(|reason| Error {
            kind: ErrorKind::Unavailable,
            message: format!("the sign-in was not begun: {reason}"),
            reason: Some("unavailable".into()),
        })?;
        let state = sign_ins::state(&check, origin);
        let begun = (self.account_of(source, account)?)
            .begin_auth(account.clone(), state.clone())
            .map_err(|error| unavailable_for(source, "begin a sign-in", &error))?;
        let now = self.running;
        self.sign_ins.begun((source, account), state, now);
        (self.log).push(format!(
            "a sign-in of the account '{account}' of the source '{source}' was begun"
        ));
        Ok(SignInBegun {
            open: begun.open,
            bring_back: match begun.bring_back {
                jukelet_plugin_api::source::BringBack::RedirectedAddress => {
                    BringBack::RedirectedAddress
                }
            },
        })
    }

    /// `account.sign-in.finish`: hands what the person brought back to the source. What was brought is a secret
    /// while the sign-in lasts and is not written to the log. Whatever the sign-in came to, the node asks its
    /// sources at its next step: the tiles recover at once, and an account that an earlier try signed in, whose
    /// answer was lost, is found signed in.
    ///
    /// What was brought is the address the service sent the browser back to, or its query: the node takes the
    /// state and the answer out of it as `account.sign-in.complete` is given them, so that the first answer taken
    /// for a sign-in is the one handed on, whichever way it came. One without a state is no answer.
    pub fn finish_sign_in(
        &mut self,
        caller: &Caller,
        finish: &FinishSignIn,
    ) -> Result<SignInFinished, Error> {
        crate::permissions::check::<FinishSignIn>(caller, None)?;
        let (source, account) = (&finish.source, &finish.account);
        self.account_of(source, account)?;
        let now = self.running;
        if self.sign_ins.of_account((source, account), now).is_none() {
            return Err(not_begun(format!(
                "no sign-in of the account '{account}' of the source '{source}' waits for an answer: begin one"
            )));
        }
        let not_the_answer = |why: &str| Error {
            kind: ErrorKind::Validation,
            message: format!("that is not what the sign-in waits for: {why}"),
            reason: Some("not-the-answer".into()),
        };
        let (state, answer) = answer_in(&finish.answer).map_err(not_the_answer)?;
        match (self.sign_ins).answered(&state, &answer, now, Some((source, account))) {
            Ok(_) => {}
            Err(sign_ins::NotTaken::NotBegun) => {
                return Err(not_the_answer(
                    "its state is not that of the sign-in begun last for the account",
                ));
            }
            Err(sign_ins::NotTaken::Answered) => return Err(answered()),
        }
        self.continue_sign_in(caller, (source, account), finish.answer.clone())
    }

    /// `account.sign-in.complete`: hands the service's answer, as the node's page was sent it, to the source of the
    /// sign-in its state names. The answer is a secret while the sign-in lasts and is not written to the log.
    pub fn complete_sign_in(
        &mut self,
        caller: &Caller,
        complete: &CompleteSignIn,
    ) -> Result<SignInCompleted, Error> {
        crate::permissions::check::<CompleteSignIn>(caller, None)?;
        let malformed = |message: &str| Error {
            kind: ErrorKind::Validation,
            message: message.into(),
            reason: Some("malformed".into()),
        };
        let (field, value) = match (&complete.code, &complete.error) {
            (Some(code), None) => ("code", code),
            (None, Some(error)) => ("error", error),
            _ => {
                return Err(malformed(
                    "the answer has a code or the service's refusal, one of them",
                ));
            }
        };
        if value.is_empty() || value.len() > ANSWER_MOST || complete.state.len() > ANSWER_MOST {
            return Err(malformed("the answer is not one a service gives"));
        }
        let answer = format!("{field}={}", form_value(value));
        let now = self.running;
        let waiting = match self.sign_ins.answered(&complete.state, &answer, now, None) {
            Ok(waiting) => waiting,
            Err(sign_ins::NotTaken::NotBegun) => {
                return Err(not_begun(
                    "no sign-in of this node waits for this answer: it was begun again, or it is over, or it was \
                     begun more than ten minutes ago. Begin it again"
                        .into(),
                ));
            }
            Err(sign_ins::NotTaken::Answered) => return Err(answered()),
        };
        let (source, account) = (waiting.source.clone(), waiting.account.clone());
        // The source takes the answer's fields alone, as a query, with the state it was begun with.
        let input = format!("?{answer}&state={}", form_value(&complete.state));
        let finished = self.continue_sign_in(caller, (&source, &account), input)?;
        Ok(SignInCompleted {
            source,
            account,
            state: finished.state,
            who: finished.who,
        })
    }

    /// Hands what was brought back for a sign-in that waits to its source, and says what became of it. The sign-in
    /// ends with a refusal; it waits on while the source asks its service, and when what was brought is not the
    /// answer.
    fn continue_sign_in(
        &mut self,
        caller: &Caller,
        (source, account): (&ConfigKey, &String),
        input: String,
    ) -> Result<SignInFinished, Error> {
        use jukelet_plugin_api::source::AuthError;
        use jukelet_plugin_api::types::Error as PluginError;
        let now = self.running;
        let again = (self.sign_ins.of_account((source, account), now))
            .is_some_and(|waiting| waiting.signed_in);
        let finished = (self.account_of(source, account)?).continue_auth(account.clone(), input);
        let refused = |kind, reason: &str, message: String| Error {
            kind,
            message,
            reason: Some(reason.into()),
        };
        if !matches!(finished, Err(AuthError::Failed(PluginError::Timeout))) {
            self.accounts_now = true;
        }
        match &finished {
            Err(AuthError::NotBegun | AuthError::Refused(_)) => {
                self.sign_ins.end((source, account));
            }
            outcome => {
                if let Some(waiting) = self.sign_ins.of_account((source, account), now) {
                    match outcome {
                        Ok(_) => {
                            waiting.signed_in = true;
                            waiting.asking = false;
                        }
                        Err(AuthError::Failed(PluginError::Timeout)) => waiting.asking = true,
                        // Not the answer, or the source could not ask its service about it: the same may be
                        // brought again, or another.
                        Err(_) => waiting.take_another(),
                    }
                }
            }
        }
        match finished {
            // An answer brought again for a sign-in that signed the account in, as by a client whose first reply
            // was lost: it is told so, and nothing is forgotten, logged or traced again.
            Ok(signed_in) if again => Ok(SignInFinished {
                state: SignInState::SignedIn,
                who: signed_in.who,
            }),
            Ok(signed_in) => {
                // Who signed in may be another person at the service than before: what the account's tree listed
                // is not theirs.
                self.forget_listings_of(source, account);
                self.forget_marks(
                    source,
                    account,
                    ": the account was signed in anew, maybe by someone else",
                );
                (self.log).push(format!(
                    "the account '{account}' of the source '{source}' was signed in"
                ));
                // Who the service knows the account as is the person's, and stays out of the trail. The entry
                // follows the sign-in: an entry for every try would write one for each answer a pending sign-in is
                // asked for, and for each answer that is wrong.
                let signed = Audited::SignedIn {
                    source: source.clone(),
                    account: account.clone(),
                };
                if self.audit(caller, signed).is_none() {
                    return Err(audit::not_audited(format!(
                        "the account '{account}' of the source '{source}' was signed in"
                    )));
                }
                Ok(SignInFinished {
                    state: SignInState::SignedIn,
                    who: signed_in.who,
                })
            }
            Err(AuthError::Failed(PluginError::Timeout)) => Ok(SignInFinished {
                state: SignInState::Pending,
                who: None,
            }),
            Err(AuthError::NotBegun) => Err(not_begun(format!(
                "no sign-in of the account '{account}' of the source '{source}' waits for an answer: begin one"
            ))),
            Err(AuthError::NotTheAnswer(why)) => Err(refused(
                ErrorKind::Validation,
                "not-the-answer",
                format!("that is not what the sign-in waits for: {why}"),
            )),
            Err(AuthError::Refused(why)) => {
                // A refusal may leave the account signed in or not: the source says which.
                (self.log).push(format!(
                    "the sign-in of the account '{account}' of the source '{source}' was refused: {why}"
                ));
                Err(refused(
                    ErrorKind::Permission,
                    "refused-by-service",
                    format!("the sign-in was refused: {why}"),
                ))
            }
            Err(AuthError::Failed(error)) => {
                Err(unavailable_for(source, "finish the sign-in", &error))
            }
        }
    }

    /// `account.sign-out`: has the source forget the sign-in of an account. The account is signed out even when
    /// the source could not take away what it kept, which is then the refusal; the node asks its sources at its
    /// next step either way.
    pub fn sign_out(&mut self, caller: &Caller, out: &SignOut) -> Result<(), Error> {
        crate::permissions::check::<SignOut>(caller, None)?;
        use jukelet_plugin_api::types::Error as PluginError;
        let (source, account) = (&out.source, &out.account);
        // A sign-in of an account, or of a whole source, that the configuration no longer names: no plugin runs
        // for it, so what is kept of it is taken away by the node itself (D181).
        let named = (self.config.sources.get(source))
            .is_some_and(|written| written.accounts.keys().any(|key| key.as_str() == account));
        if !named && let Some(kept) = &self.kept_sign_ins {
            match kept.forget(&source.to_string(), account) {
                Ok(true) => {
                    (self.log).push(format!(
                        "what was kept of the sign-in of the account '{account}' of the source '{source}', \
                         which the configuration does not name, was removed"
                    ));
                    return match self.audit(caller, signed_out(source, account)) {
                        Some(_) => Ok(()),
                        None => Err(audit::not_audited(format!(
                            "what was kept of the sign-in of the account '{account}' of the source '{source}' \
                             was removed"
                        ))),
                    };
                }
                // Nothing is kept under these keys: the refusal says what the configuration lacks.
                Ok(false) => {}
                // Why is the node's log's: the store's words may name where on the node it keeps things, and
                // the refusal is shown to whoever asked.
                Err(reason) => {
                    let what = format!(
                        "what is kept of the sign-in of the account '{account}' of the source '{source}' could \
                         not be removed"
                    );
                    self.log.push(format!("{what}: {reason}"));
                    return Err(Error {
                        kind: ErrorKind::Unavailable,
                        message: format!("{what}; the node's log says why"),
                        reason: Some("not-forgotten".into()),
                    });
                }
            }
        }
        let ended = self.account_of(source, account)?.end_auth(account.clone());
        self.sign_ins.end((source, account));
        self.forget_marks(source, account, ": the account was signed out");
        if let Err(error @ (PluginError::NotSupported | PluginError::NotFound)) = &ended {
            return Err(unavailable_for(source, "sign an account out", error));
        }
        self.accounts_now = true;
        self.forget_listings_of(source, account);
        (self.log).push(format!(
            "the account '{account}' of the source '{source}' was signed out"
        ));
        // Signed out even when the source could not take away what it kept.
        let written = self.audit(caller, signed_out(source, account));
        let out = format!("the account '{account}' of the source '{source}' is signed out");
        match (ended, written) {
            (Ok(()), Some(_)) => Ok(()),
            (Ok(()), None) => Err(audit::not_audited(out)),
            (Err(error), written) => Err(Error {
                kind: ErrorKind::Unavailable,
                message: format!(
                    "{out}, and what was kept of its sign-in could not be taken away yet: {}{}",
                    said_of(&error),
                    match written {
                        Some(_) => "",
                        None => "; the audit trail could not record the sign-out either",
                    }
                ),
                reason: Some("not-forgotten".into()),
            }),
        }
    }

    /// `account.notices`: the accounts that are not signed in, those whose sign-in runs out within three weeks, as
    /// far as their source knows and a synchronised clock says, and those whose sign-in the source could not keep.
    pub fn account_notices(&self, caller: &Caller) -> Result<Noticed, Error> {
        crate::permissions::check::<jukelet_api::account::Notices>(caller, None)?;
        // A clock that is not synchronised says nothing of how long a sign-in has left.
        let now = (self.clock.as_ref())
            .map(|clock| clock.read())
            .filter(|wall| wall.synchronised)
            .map(|wall| wall.unix_ms / 1000);
        let mut notices = Vec::new();
        for (source, written) in &self.config.sources {
            for (account, document) in &written.accounts {
                let label = (document.label.clone()).unwrap_or_else(|| account.to_string());
                let mut notice = |kind, days, message: String| {
                    notices.push(Notice {
                        kind,
                        source: source.clone(),
                        account: account.to_string(),
                        label: label.clone(),
                        days,
                        message,
                    });
                };
                let signed_in = (self.accounts.get(source))
                    .and_then(|accounts| accounts.get(account))
                    .copied();
                let unknown = (self.accounts_unknown.get(source))
                    .is_some_and(|unknown| unknown.contains(account));
                if signed_in == Some(false) && !unknown {
                    notice(
                        NoticeKind::AuthorisationNeeded,
                        None,
                        format!(
                            "the account '{account}' of the source '{source}' is not signed in: its tiles play \
                             nothing until someone signs in again"
                        ),
                    );
                    continue;
                }
                let said = (self.accounts_said.get(source)).and_then(|said| said.get(account));
                let Some((ends, not_kept, ends_unknown)) = said else {
                    continue;
                };
                // A source that cannot say the day is not taken to have said one: no day is given, and nobody is
                // told "within a day" of a sign-in whose day nobody knows.
                if let Some(why) = ends_unknown {
                    notice(
                        NoticeKind::SignInEndUnknown,
                        None,
                        format!(
                            "the sign-in of the account '{account}' of the source '{source}' runs out on a day \
                             that is not known, and no notice can be given before it: {why}"
                        ),
                    );
                }
                if let (Some(ends), Some(now), None) = (*ends, now, ends_unknown) {
                    let left = ends.saturating_sub(now);
                    if left <= super::SIGN_IN_ENDS_SOON.as_secs() {
                        let days = u32::try_from(left / (24 * 60 * 60)).unwrap_or(u32::MAX);
                        let when = match days {
                            0 => "within a day".to_owned(),
                            1 => "in 1 day".to_owned(),
                            days => format!("in {days} days"),
                        };
                        notice(
                            NoticeKind::SignInEndsSoon,
                            Some(days),
                            format!(
                                "the sign-in of the account '{account}' of the source '{source}' runs out \
                                 {when}: signing in again before then keeps its tiles playing"
                            ),
                        );
                    }
                }
                if let Some(why) = not_kept {
                    notice(
                        NoticeKind::SignInNotKept,
                        None,
                        format!(
                            "the sign-in of the account '{account}' of the source '{source}' is not kept and \
                             ends when the node stops: {why}"
                        ),
                    );
                }
            }
        }
        // What is kept of sign-ins that nothing uses (D181). Nothing removes it by itself; each is listed until
        // someone signs it out. What cannot be read now is not listed; the node's log says so when it next asks
        // its sources about their accounts.
        let kept = (self.kept_sign_ins.as_ref())
            .and_then(|kept| kept.kept().ok())
            .unwrap_or_default();
        for kept in kept {
            let Ok(source) = kept.source.parse::<ConfigKey>() else {
                continue;
            };
            let written = self.config.sources.get(&source);
            let named = written.and_then(|written| {
                (written.accounts.iter()).find(|(key, _)| key.as_str() == kept.account)
            });
            let account = &kept.account;
            let why = match (written, named) {
                (None, _) => format!("the configuration has no source '{source}'"),
                (Some(_), None) => {
                    format!("the source '{source}' has no account '{account}' in the configuration")
                }
                (Some(_), Some(_)) if kept.of_another_app => format!(
                    "it is of another app at the service than the source '{source}' runs with now, and the \
                     account is not signed in with it"
                ),
                (Some(_), Some(_)) => continue,
            };
            // A sign-in of an account the configuration names replaces what is kept under its keys.
            let until = match named {
                Some(_) => "the account is signed in again or it is removed",
                None => "it is removed",
            };
            let label = named
                .and_then(|(_, document)| document.label.clone())
                .unwrap_or_else(|| account.clone());
            notices.push(Notice {
                kind: NoticeKind::SignInKeptUnused,
                source: source.clone(),
                account: account.clone(),
                label,
                days: None,
                message: format!(
                    "the node keeps a sign-in of the account '{account}' of the source '{source}' that nothing \
                     uses: {why}. It stays until {until}: jukelet accounts sign-out {source} {account}"
                ),
            });
        }
        Ok(Noticed { notices })
    }

    /// The image of a tile as a PNG file, by the hash a screen names it with. An image never changes, so a
    /// client may keep it for ever; the node serves it while it shows it or keeps it drawn, and forgets it when its
    /// picture changes or its configuration is gone.
    pub fn tile(&self, _caller: &Caller, hash: &str) -> Option<Vec<u8>> {
        let image = self.images.get(hash)?;
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, image.width.into(), image.height.into());
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&image.rgb).ok()?;
        writer.finish().ok()?;
        Some(file)
    }

    /// The local file or the stream that is served under a name, if the node handed that name to an output.
    pub fn media(&self, name: &str) -> Option<&Media> {
        self.media.get(name)
    }

    /// What changed since the last call, for the event stream: each change carries the new state in full.
    pub fn take_changes(&mut self) -> Vec<stream::Event> {
        self.keep_unhanded();
        std::mem::take(&mut self.changes)
    }

    /// The surface a client names. A surface is named by the identifier its plugin reports.
    fn surface(&self, name: &ConfigKey) -> Result<(SurfaceId, KeyGrid), Error> {
        let name = name.to_string();
        self.surfaces
            .values()
            .find_map(|instance| instance.devices.get(&name).copied())
            .ok_or_else(|| Error {
                kind: ErrorKind::Unavailable,
                message: format!("there is no surface '{name}'"),
                reason: Some("no-such-surface".into()),
            })
    }

    /// The node's station, by its key, or the error that it has none of that name.
    pub(super) fn station(&self, name: &ConfigKey) -> Result<(), Error> {
        match self.core.profiles(name).is_some() {
            true => Ok(()),
            false => Err(Error {
                kind: ErrorKind::Validation,
                message: format!("there is no station '{name}'"),
                reason: Some("no-such-station".into()),
            }),
        }
    }

    /// A station's profiles as the core has them now; the node runs every station of its configuration.
    pub(super) fn profiles(&self, station: &ConfigKey) -> Profiles {
        let named = |profile: &jukelet_core::profile::Profile| Named {
            key: profile.key.clone(),
            name: profile.name.clone(),
        };
        let profiles =
            (self.core.profiles(station)).expect("the core runs the station it was set up with");
        let active = (self.core.active_profile(station))
            .expect("the core runs the station it was set up with");
        Profiles {
            station: station.clone(),
            active: named(active),
            default: profiles.default_profile().key.clone(),
            selectable: profiles.selectable().iter().map(named).collect(),
        }
    }

    /// Whether `profile` is a private profile that `caller` may not be told of: one whose history it may not view and
    /// that it may not activate (F-PRF-3, threat model 4.8). A key the household no longer has counts as private
    /// ([`Self::may_be_private`]).
    fn hidden_from(&self, caller: &Caller, profile: &ConfigKey) -> bool {
        let grants = caller.grants();
        self.may_be_private(profile)
            && !grants.see_profiles.allows(profile)
            && !grants.activate_private.allows(profile)
    }

    /// Whether the profile `key` may be a private one: the household's profile of that key is private, or the
    /// household has none of it. A session plays on after its profile left the configuration, and its owner is then a
    /// key that nothing says was not private, so it is kept as a private one is (F-PRF-3). The household's own profile
    /// is one the household has, also where the core makes it (F-SES-9).
    pub(super) fn may_be_private(&self, key: &ConfigKey) -> bool {
        self.core.profile(key).is_none_or(|profile| profile.private)
    }

    /// That a call which names no profile, and so is about the station's active one, may be answered: not when the
    /// active profile is a private one the caller may not be told of. The refusal says that the profile is private, as
    /// the station's devices do (C-04), and not which it is.
    fn unhidden_active(&self, caller: &Caller, station: &ConfigKey) -> Result<(), Error> {
        let active = (self.core.active_profile(station))
            .expect("the core has an active profile for each station it runs");
        match self.hidden_from(caller, &active.key) {
            false => Ok(()),
            true => Err(Error {
                kind: ErrorKind::Permission,
                message: format!(
                    "the profile active on the station '{station}' is private, and the caller may not see it: name a \
                     profile"
                ),
                reason: Some("private-profile".into()),
            }),
        }
    }

    /// Keeps what the API says about playback in step with the core's events.
    pub(super) fn follow(&mut self, event: &Event) {
        let (output, now) = match event {
            Event::OutputAttached { output } => (output, Some(None)),
            // The request is over; what the output reports of it later is not recorded.
            Event::StartTimedOut { output, .. } | Event::StartCancelled { output, .. } => {
                (output, Some(None))
            }
            Event::OutputDetached { output } => (output, None),
            Event::PlayRequested { output, item, .. } => {
                // The output is about to be handed something new; the address of the last stream is over.
                self.streams.remove(output);
                (output, Some(self.now(output, *item, State::Starting)))
            }
            Event::PlaybackChanged {
                output,
                item,
                state,
            } => {
                // An output that transitions after it made the item audible is as it was, as the core's tiles are.
                let was = self.playing.get(output).cloned().flatten();
                let now = match state {
                    Transport::Transitioning => match was {
                        Some(was) if was.item == *item && was.state != State::Starting => Some(was),
                        _ => self.now(output, *item, State::Starting),
                    },
                    Transport::Playing => self.now(output, *item, State::Playing),
                    Transport::Paused => self.now(output, *item, State::Paused),
                    Transport::Stopped => None,
                };
                (output, Some(now))
            }
            _ => return,
        };
        match now {
            Some(now) => drop(self.playing.insert(output.clone(), now)),
            None => drop(self.playing.remove(output)),
        }
    }

    /// Tells the clients of the stream what changed in playback since they were last told. It runs at the end
    /// of a step, when the events and the effects of the step have both been dealt with, so that one press is
    /// one change: the item, its state and the address the output was handed.
    pub(super) fn publish(&mut self) {
        // Each output once, whether it is in one list or in both.
        let outputs: BTreeSet<ConfigKey> = self
            .playing
            .keys()
            .chain(self.published.keys())
            .cloned()
            .collect();
        for output in outputs {
            // An output that is silent and one that is gone both play nothing, and one that is gone has no volume.
            let now = self.playing.get(&output).cloned().flatten();
            let volume = (self.playing.contains_key(&output))
                .then(|| self.core.volume(&output))
                .flatten();
            let before = self.published.get(&output).cloned().flatten();
            let volume_before = self.published_volumes.get(&output).copied().flatten();
            if now != before || volume != volume_before {
                // What the output let go of is told in `playback.now-playing` alone.
                let playing = Playing {
                    output,
                    volume,
                    now,
                    left_owner: None,
                };
                self.changes
                    .push(stream::Event::PlaybackChanged { playing });
            }
        }
        self.published = self.playing.clone();
        self.published_volumes = (self.playing.keys())
            .map(|output| (output.clone(), self.core.volume(output)))
            .collect();
        // Each station's profiles: another one active, or another list of those that can be chosen.
        let stations: Vec<ConfigKey> = (self.config.stations.iter())
            .map(|station| station.key.clone())
            .collect();
        // A station that left is forgotten, so that one that comes back is told again. With it, which profiles the
        // household offers may have changed, though no other station's did: each is told again, so that whoever names a
        // session's owner only where a station offers that profile, as an assistant is told, reads again.
        let before = self.published_profiles.len();
        (self.published_profiles).retain(|station, _| stations.contains(station));
        if self.published_profiles.len() != before {
            self.published_profiles.clear();
        }
        (self.published_modes).retain(|station, _| stations.contains(station));
        for station in stations {
            let profiles = self.profiles(&station);
            if self.published_profiles.get(&station) != Some(&profiles) {
                self.published_profiles
                    .insert(station.clone(), profiles.clone());
                self.changes
                    .push(stream::Event::ProfileChanged { profiles });
            }
            // Each station's modes: another one active, the active one ended or took another end, or another list.
            let modes = self.modes(&station);
            if self.published_modes.get(&station) != Some(&modes) {
                self.published_modes.insert(station, modes.clone());
                self.changes.push(stream::Event::ModeChanged { modes });
            }
        }
    }

    fn now(
        &self,
        output: &ConfigKey,
        item: jukelet_domain::id::ItemId,
        state: State,
    ) -> Option<Now> {
        let title = self.titles.get(&item).cloned().unwrap_or_default();
        let stream = self.streams.get(output).cloned();
        let owner = self.core.session(output).map(|session| session.owner);
        Some(Now {
            item,
            title,
            state,
            stream,
            owner,
        })
    }

    /// Records what an output was handed for the request it just took: the address of a stream, or nothing
    /// for a form the output plays without one. Clients that play the output's stream themselves learn the
    /// address here.
    pub(super) fn handed(&mut self, output: &ConfigKey, stream: Option<String>) {
        let Some(stream) = stream else { return };
        self.streams.insert(output.clone(), stream.clone());
        if let Some(Some(now)) = self.playing.get_mut(output) {
            now.stream = Some(stream);
        }
    }
}

/// The refusal of a switch to a profile that the station does not offer, or that the household does not have.
pub(super) fn not_selectable(switch: &SwitchProfile) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: format!(
            "the profile '{}' cannot be chosen on the station '{}'",
            switch.profile, switch.station
        ),
        reason: Some("not-selectable".into()),
    }
}

/// A node whose configuration is not read from files keeps no change of it.
pub(super) fn no_configuration_files() -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: "this node has no files to keep changes of its configuration in; it was started without them".into(),
        reason: Some("no-configuration-files".into()),
    }
}

/// What the node serves under a name of `/media`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    /// A local file, through the file server.
    File(PathBuf),
    /// An HTTPS stream, by its URL, through the stream proxy.
    Stream(String),
}

/// The name a local file is served under: a hash of the node's secret and the file's path, so that the address says
/// nothing about the node's folders and cannot be guessed by someone who knows them (D1 of `plan-0.1.md`), with the
/// file's extension, which some players go by.
pub(super) fn media_name(secret: &[u8; 16], path: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret);
    hasher.update(path.as_bytes());
    let hash: String = hasher.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str());
    match extension {
        Some(extension) if extension.chars().all(|c| c.is_ascii_alphanumeric()) => {
            format!("{hash}.{}", extension.to_lowercase())
        }
        _ => hash,
    }
}

/// The name a stream is served under through the proxy: as a file's, from its whole URL, with the extension of the
/// URL's path only if it names a kind of audio, so that a host name or a script (`.com`, `.php`) is not taken for one.
pub(super) fn stream_name(secret: &[u8; 16], url: &str) -> String {
    let named = media_name(secret, url);
    let hash = named.split('.').next().unwrap_or(&named).to_owned();
    let path = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let extension = (path.split_once('/'))
        .and_then(|(_, path)| Path::new(path).extension())
        .and_then(|extension| extension.to_str())
        .map(str::to_lowercase);
    match extension.as_deref() {
        Some(extension @ ("aac" | "flac" | "m4a" | "mp3" | "ogg" | "opus" | "wav")) => {
            format!("{hash}.{extension}")
        }
        _ => hash,
    }
}

/// The name of an image: the first half of the SHA-256 of its size and pixels, in hexadecimal.
pub(super) fn hash(image: &Image) -> String {
    let mut hash = Sha256::new();
    hash.update(image.width.to_be_bytes());
    hash.update(image.height.to_be_bytes());
    hash.update(&image.rgb);
    hash.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why a step of a scene was refused, as the API's answer to `scene.run` says it: the kind of the error and the words
/// of its message; none for an event that refuses nothing.
fn step_refusal(event: &Event) -> Option<(ErrorKind, String)> {
    use jukelet_core::Refusal;
    use jukelet_core::VolumeRefusal;
    Some(match event {
        Event::PlayRefused { reason, .. } => {
            let kind = match reason {
                Refusal::Restricted { .. } | Refusal::NoAlarm { .. } | Refusal::OwnerNotActive => {
                    ErrorKind::Restriction
                }
                Refusal::UnknownItem | Refusal::NotPlayable(_) => ErrorKind::NotPlayable,
                Refusal::OutputUnavailable { .. }
                | Refusal::Offline
                | Refusal::AuthorisationNeeded { .. }
                | Refusal::AccountBusy { .. } => ErrorKind::Unavailable,
            };
            let said = key_refusal(reason);
            let because = serde_json::to_value(said.because)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default();
            let rule = (said.rule)
                .map(|rule| format!(" by the rule '{rule}'"))
                .unwrap_or_default();
            (kind, format!("an item was not played: {because}{rule}"))
        }
        Event::VolumeRefused { reason, output, .. } => match reason {
            VolumeRefusal::OutputUnavailable => (
                ErrorKind::Unavailable,
                format!("the output '{output}' is not attached"),
            ),
            VolumeRefusal::Unknown => (
                ErrorKind::Unavailable,
                format!("the output '{output}' has not reported its volume"),
            ),
            VolumeRefusal::Ceiling | VolumeRefusal::Silent => return None,
        },
        Event::ProfileSwitchRefused { profile, .. } => (
            ErrorKind::Validation,
            format!("the station does not offer the profile '{profile}' now"),
        ),
        Event::TimerNotStarted { .. } => (
            ErrorKind::Unavailable,
            "a timer needs the time, and the node has not read a clock yet".to_owned(),
        ),
        _ => return None,
    })
}

/// Why a press on a key did not play, as the API says it (F-OUT-5).
pub(super) fn key_refusal(refusal: &jukelet_core::Refusal) -> KeyRefusal {
    use jukelet_core::Refusal;
    let mut said = KeyRefusal {
        because: rules::RefusedBecause::NotPlayable,
        source: None,
        account: None,
        rule: None,
        output: None,
    };
    said.because = match refusal {
        Refusal::UnknownItem => rules::RefusedBecause::UnknownItem,
        Refusal::OutputUnavailable { output } => {
            said.output = Some(output.clone());
            rules::RefusedBecause::OutputUnavailable
        }
        Refusal::NotPlayable(_) => rules::RefusedBecause::NotPlayable,
        Refusal::Offline => rules::RefusedBecause::Offline,
        Refusal::AuthorisationNeeded { source, account } => {
            (said.source, said.account) = (Some(source.clone()), account.clone());
            rules::RefusedBecause::AuthorisationNeeded
        }
        Refusal::Restricted { rule, .. } => {
            said.rule = Some(rule.clone());
            rules::RefusedBecause::Restricted
        }
        Refusal::NoAlarm { rule } => {
            said.rule = Some(rule.clone());
            rules::RefusedBecause::NoAlarm
        }
        Refusal::AccountBusy {
            source,
            account,
            output,
        } => {
            said.source = Some(source.clone());
            said.account = Some(account.clone());
            said.output = Some(output.clone());
            rules::RefusedBecause::AccountBusy
        }
        Refusal::OwnerNotActive => rules::RefusedBecause::OwnerNotActive,
    };
    said
}

/// A key of a screen as the API describes it; `given` when its image has a picture that is shown as given, and
/// `refused` why its last press did not play, said while the tile shows the refusal.
pub(super) fn key(tile: &Tile, hash: String, given: bool, refused: Option<KeyRefusal>) -> Key {
    let live = Live::from(tile.live);
    // The tile in words. A tile with an icon only has no words yet; the emoji stands in until tiles carry a
    // name for assistive technology, also the one a picture gives to stand in for it. A picture alone has none.
    let name = match (&tile.label, &tile.icon) {
        (label, _) if !label.is_empty() => label.clone(),
        (_, Some(Icon::Emoji(emoji))) => emoji.clone(),
        (_, Some(Icon::Character(character))) => character.to_string(),
        (_, Some(Icon::Picture { instead, .. })) => instead.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let state = match tile.live {
        TileLive::Idle => "",
        TileLive::Starting => "starting",
        TileLive::Playing => "playing",
        TileLive::Paused => "paused",
        TileLive::Refused => "cannot be played",
        TileLive::Failed => "did not play",
        TileLive::Pressed => "pressed",
    };
    // An owner badge says whose session it is: "now playing, Fireman Sam, playing, for Mia" (F-SES-6).
    let badges: Vec<String> = (tile.badges.iter())
        .map(|badge| match &badge.kind {
            BadgeKind::Unavailable => "unavailable".to_owned(),
            BadgeKind::Offline => "offline".to_owned(),
            BadgeKind::AuthorisationNeeded => "authorisation needed".to_owned(),
            BadgeKind::Owner { name, .. } => format!("for {name}"),
            BadgeKind::Finished => "finished".to_owned(),
            BadgeKind::InProgress => "in progress".to_owned(),
            BadgeKind::Count { done, total } => format!("{done} of {total} finished"),
            BadgeKind::Favourite => "favourite".to_owned(),
            BadgeKind::Max => "at the ceiling".to_owned(),
            BadgeKind::Lock => "locked".to_owned(),
            BadgeKind::Limit => "limit reached".to_owned(),
        })
        .collect();
    // A widget says what it is, and what it shows: "now playing, Fireman Sam, playing". While it shows nothing it
    // says so, after the label and icon its placement shows then, which are not what plays: "Cisza, now playing,
    // nothing" (changed after the review of B5, where that read "now playing, Cisza"). The active profile says whose
    // station it is: "profile, Mia".
    let idle = tile.live == TileLive::Idle;
    let words: Vec<&str> = match tile.widget {
        Some(Widget::NowPlaying) if idle => vec![name.as_str(), "now playing", "nothing"],
        Some(Widget::NowPlaying) => vec!["now playing", name.as_str(), state],
        Some(Widget::ActiveProfile) => vec!["profile", name.as_str()],
        None => vec![name.as_str(), state],
    };
    let words: Vec<&str> = (words.into_iter().chain(badges.iter().map(String::as_str)))
        .filter(|word| !word.is_empty())
        .collect();
    let text = words.join(", ");
    Key {
        tile: hash,
        label: tile.label.clone(),
        live,
        text,
        double_press: tile.double_press,
        artwork_as_given: given,
        refused: refused.filter(|_| tile.live == TileLive::Refused),
    }
}

/// A secret the node draws from the system when it starts, for the names of the files it serves; the system waits,
/// if it must, until its generator is seeded.
pub(super) fn media_secret() -> [u8; 16] {
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).expect("the system gives random bytes");
    secret
}

/// How many entries one answer of `rules.log` gives at most.
const LOGGED_AT_ONCE: usize = 100;
/// How many entries of the rule log one answer of `rules.log` reads at most.
const SCANNED_AT_ONCE: usize = 1000;

/// An entry of the rule log as the API gives it: the core's entry, whose `what` has the API's shape but for the moment
/// of a schedule, with its times in UTC as RFC 3339 writes them.
fn logged(position: u64, entry: &[u8]) -> Result<LogEntry, serde_json::Error> {
    let entry: jukelet_core::rule_log::Entry = serde_json::from_slice(entry)?;
    let mut what = serde_json::to_value(&entry.what)?;
    if let Some(moment) = what.get_mut("moment") {
        *moment = moment.as_u64().map(utc).into();
    }
    let what = serde_json::from_value(what)?;
    Ok(LogEntry {
        position,
        at: entry.at.map(utc),
        confidence: entry.confidence.map(confidence),
        what,
    })
}

/// The API's name of a confidence of the time service.
fn confidence(confidence: jukelet_core::time::Confidence) -> jukelet_api::rules::Confidence {
    match confidence {
        jukelet_core::time::Confidence::Trusted => jukelet_api::rules::Confidence::Trusted,
        jukelet_core::time::Confidence::Uncertain => jukelet_api::rules::Confidence::Uncertain,
    }
}

/// The sign-out of an account of a source, as the audit trail says it.
fn signed_out(source: &ConfigKey, account: &str) -> Audited {
    Audited::SignedOut {
        source: source.clone(),
        account: account.into(),
    }
}

/// Whether a query of the rule log asks for an entry: of its station and its rule, when it names them.
fn wanted(query: &rules::Log, what: &RuleDid) -> bool {
    {
        let (rule, station) = match what {
            RuleDid::Fired { rule, station }
            | RuleDid::Acted { rule, station, .. }
            | RuleDid::ChainCut { rule, station }
            | RuleDid::OverrunOver { rule, station }
            | RuleDid::QueueRefused { rule, station, .. }
            | RuleDid::Restricted { rule, station, .. }
            | RuleDid::RequestDone { rule, station, .. } => (Some(rule), Some(station)),
            RuleDid::ScheduleSkipped { rule, .. } => (Some(rule), None),
            RuleDid::TimerRanOut { station, .. } => (None, Some(station)),
        };
        // The rule asked for is the rule that acted, or one that held or refused an action or a step of its scene.
        let held_by = |outcome: &rules::Outcome| match outcome {
            rules::Outcome::Held { rule, .. } | rules::Outcome::Refused { rule, .. } => {
                rule.clone()
            }
            rules::Outcome::Done => None,
        };
        let by: Vec<ConfigKey> = match what {
            RuleDid::Acted { outcome, steps, .. } => (core::iter::once(outcome))
                .chain(steps.iter().map(|step| &step.outcome))
                .filter_map(held_by)
                .collect(),
            _ => Vec::new(),
        };
        let fits = |asked: &Option<ConfigKey>, has: Option<&ConfigKey>| {
            asked.as_ref().is_none_or(|asked| has == Some(asked))
        };
        let of_rule = fits(&query.rule, rule) || by.iter().any(|by| fits(&query.rule, Some(by)));
        of_rule && fits(&query.station, station)
    }
}

/// How many blocked interactions one answer of `station.blocked` gives at most.
const BLOCKED_AT_ONCE: usize = 100;

/// How many entries of the audit trail one answer of `audit.log` reads at most.
const AUDITED_AT_ONCE: usize = 100;

/// A moment, in milliseconds since 1970 in UTC, as RFC 3339 writes it in UTC, to the second.
pub(crate) fn utc(millis: u64) -> String {
    let seconds = millis / 1000;
    let (days, of_day) = ((seconds / 86_400) as i64, seconds % 86_400);
    // The civil date of a count of days since 1970-01-01, after Howard Hinnant's `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60
    )
}

#[cfg(test)]
mod names {
    use super::stream_name;

    /// A stream's name keeps an extension of audio from the URL's path, and nothing from its host or its query.
    #[test]
    fn a_stream_is_named_with_an_extension_of_audio_only() {
        let secret = [7; 16];
        let ending = |url: &str| {
            let name = stream_name(&secret, url);
            name.split_once('.')
                .map(|(_, extension)| extension.to_owned())
        };
        assert_eq!(ending("https://radio.example.com"), None);
        assert_eq!(ending("https://radio.example.com/listen.php"), None);
        assert_eq!(
            ending("https://radio.example.com/live.MP3?sid=1"),
            Some("mp3".into())
        );
        assert_eq!(
            ending("https://radio.example.com/a/b.aac#x"),
            Some("aac".into())
        );
        assert_ne!(
            stream_name(&secret, "https://a.example/x.mp3"),
            stream_name(&secret, "https://a.example/x.mp3?b")
        );
    }
}

#[cfg(test)]
mod moments {
    use super::utc;

    #[test]
    fn a_moment_is_written_as_rfc_3339_in_utc() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(utc(1_796_150_045_999), "2026-12-01T18:34:05Z");
        assert_eq!(utc(4_107_542_399_000), "2100-02-28T23:59:59Z");
    }
}

/// What a plugin's error says, in words for a person.
pub(super) fn said_of(error: &jukelet_plugin_api::types::Error) -> String {
    use jukelet_plugin_api::types::Error as PluginError;
    match error {
        PluginError::Unreachable(said) => format!("its service cannot be reached: {said}"),
        PluginError::AuthorisationNeeded => "its account is not signed in".into(),
        PluginError::RateLimited(seconds) => format!("its service asks to wait {seconds} s"),
        PluginError::NotFound => "it does not have that".into(),
        PluginError::NotSupported => "it cannot do that".into(),
        PluginError::NotPlayable(said)
        | PluginError::InvalidConfiguration(said)
        | PluginError::Other(said) => said.clone(),
        PluginError::DeviceGone => "its device is gone".into(),
        PluginError::Timeout => "it did not answer in time".into(),
    }
}

/// The longest code, refusal or state of a service's answer the node takes: far longer than any service's.
const ANSWER_MOST: usize = 2048;

/// The refusal of an answer for which no sign-in waits.
fn not_begun(message: String) -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message,
        reason: Some("not-begun".into()),
    }
}

/// The refusal of an answer for a sign-in that took another first.
fn answered() -> Error {
    Error {
        kind: ErrorKind::Conflict,
        message: "this sign-in was answered already, with another answer: that one counts".into(),
        reason: Some("answered".into()),
    }
}

/// The state and the answer in what a person brought back for a sign-in: the address a service sent the browser
/// back to, or its query from the `?` on. The answer is the code or the service's refusal, written as `code=<value>`
/// or `error=<value>` as [`form_value`] writes it, the form in which `account.sign-in.complete` takes it. Why it is
/// not an answer, when it is not: it has no state, or names a field of these twice, or has a code and a refusal or
/// neither.
fn answer_in(brought: &str) -> Result<(String, String), &'static str> {
    const NO_STATE: &str = "it has no state of a sign-in. Copy the whole address the browser ended at: a code \
                            alone is not the answer";
    let Some((_, query)) = brought.trim().split_once('?') else {
        return Err(NO_STATE);
    };
    let query = query.split('#').next().unwrap_or_default();
    let (mut state, mut code, mut error) = (Vec::new(), Vec::new(), Vec::new());
    for field in query.split('&').filter(|field| !field.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        match name {
            "state" => state.push(value),
            "code" => code.push(value),
            "error" => error.push(value),
            _ => {}
        }
    }
    if state.len() > 1 || code.len() > 1 || error.len() > 1 {
        return Err("it names its state, its code or the service's refusal more than once");
    }
    let decoded = |value: &str| {
        form_decoded(value).filter(|value| !value.is_empty() && value.len() <= ANSWER_MOST)
    };
    let not_an_answer = "it is not an answer a service gives";
    let state = match state.first() {
        Some(state) => decoded(state).ok_or(not_an_answer)?,
        None => return Err(NO_STATE),
    };
    let (field, value) = match (code.first(), error.first()) {
        (Some(code), None) => ("code", code),
        (None, Some(error)) => ("error", error),
        _ => return Err("it has a code and the service's refusal, or neither"),
    };
    let value = decoded(value).ok_or(not_an_answer)?;
    Ok((state, format!("{field}={}", form_value(&value))))
}

/// A field's value of a query as it was before it was written into the query: `%XX` as its byte and `+` as a space;
/// none when that is not text.
fn form_decoded(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
                let high = digit(rest.next())?;
                let low = digit(rest.next())?;
                u8::try_from(high * 16 + low).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

/// A value as a field of a query has it: every byte but the letters, the digits, `-`, `.`, `_` and `~` as `%XX`.
fn form_value(value: &str) -> String {
    let mut written = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                written.push(char::from(byte));
            }
            other => written.push_str(&format!("%{other:02X}")),
        }
    }
    written
}

/// Why a source could not do what the API asked of it for an account, by what its plugin answered. An account
/// the plugin does not have is a mistake of the request, as one the configuration does not have is; the rest is
/// the source being unable now.
fn unavailable_for(
    source: &ConfigKey,
    what: &str,
    error: &jukelet_plugin_api::types::Error,
) -> Error {
    use jukelet_plugin_api::types::Error as PluginError;
    let (kind, reason, why) = match error {
        PluginError::NotSupported => (
            ErrorKind::Unavailable,
            "not-supported",
            "its plugin has no sign-in".to_owned(),
        ),
        PluginError::NotFound => (
            ErrorKind::Validation,
            "unknown-account",
            "its plugin does not have the account".to_owned(),
        ),
        PluginError::Unreachable(_) => (ErrorKind::Unavailable, "unreachable", said_of(error)),
        PluginError::RateLimited(_) => (ErrorKind::Unavailable, "rate-limited", said_of(error)),
        other => (ErrorKind::Unavailable, "failed", said_of(other)),
    };
    Error {
        kind,
        message: format!("the source '{source}' cannot {what}: {why}"),
        reason: Some(reason.into()),
    }
}

/// The kind of item a source finds for a type of the configuration; none for a type that only the configuration
/// makes, as a collection or a series.
fn kind_of(item_type: ItemType) -> Option<jukelet_plugin_api::types::ItemKind> {
    use jukelet_plugin_api::types::ItemKind;
    Some(match item_type {
        ItemType::Artist => ItemKind::Artist,
        ItemType::Album => ItemKind::Album,
        ItemType::Track => ItemKind::Track,
        ItemType::Playlist => ItemKind::Playlist,
        ItemType::Podcast => ItemKind::Podcast,
        ItemType::Episode => ItemKind::Episode,
        ItemType::Station => ItemKind::Station,
        ItemType::File => ItemKind::File,
        ItemType::Folder => ItemKind::Folder,
        ItemType::Collection | ItemType::Series => return None,
    })
}

/// The error of a series the configuration does not have.
fn no_series(series: &ConfigKey) -> Error {
    Error {
        kind: ErrorKind::Validation,
        message: format!("there is no series '{series}'"),
        reason: Some("no-such-series".into()),
    }
}

/// Whether a profile's history is recorded, as a query of history says it.
fn recording(recorded: bool) -> Recording {
    match recorded {
        true => Recording::Recorded,
        false => Recording::NotRecorded,
    }
}

/// Whether a profile's statistics are counted, as a query of statistics says it.
fn counting(counted: bool) -> Counting {
    match counted {
        true => Counting::Counted,
        false => Counting::NotCounted,
    }
}

/// What a query of statistics that gives the dates it read found of them.
struct StatisticsDays<T> {
    /// The records of the dates that have them, oldest first.
    found: Vec<(Date, T)>,
    /// The dates whose records could not be read.
    unreadable: Vec<Date>,
    /// The last date given.
    last: Date,
    /// The date to go on from, where the answer stopped before the period's last date.
    more_from: Option<Date>,
}

/// The answer to a query of statistics whose totals the store could not read.
fn statistics_unavailable(profile: &ConfigKey, error: &StoreError) -> Error {
    Error {
        kind: ErrorKind::Unavailable,
        message: format!("the history of '{profile}' cannot be read: {error}"),
        reason: None,
    }
}

/// The period of two household dates as a query of history writes them, or why they are none.
fn period_of(from: Option<&str>, to: Option<&str>) -> Result<Period, Error> {
    Period::of(from, to).map_err(|not| {
        let (message, reason) = match not {
            NotAPeriod::NotADate(name, written) => (
                format!("'{name}' is a date as in 2026-12-03, not '{written}'"),
                "not-a-date",
            ),
            NotAPeriod::Reversed { from, to } => (
                format!("the period from {from} to {to} ends before it begins"),
                "not-a-period",
            ),
        };
        Error {
            kind: ErrorKind::Validation,
            message,
            reason: Some(reason.into()),
        }
    })
}
