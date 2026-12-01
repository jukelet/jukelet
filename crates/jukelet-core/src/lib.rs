//! Jukelet application core.
//!
//! The core is a state machine without I/O (ADR 0003). [`Core::step`] takes one [`Input`], a command or an
//! event, and returns [`Output`]s: domain events for the bus and effects for the host to execute. The host
//! feeds the results of effects back as further inputs, so the loop never waits for a device or a service.
//!
//! The core holds no clock and starts nothing by itself: what it does follows from its inputs alone, and the
//! same inputs always give the same outputs. Tests, simulators and replay rely on that.
//!
//! This crate is portable: `no_std` with `alloc`, and no I/O (ADR 0003). CI checks that it builds for
//! `riscv32imafc-unknown-none-elf` and `xtensa-esp32s3-none-elf`.

#![no_std]

extern crate alloc;

pub mod behaviour;
pub mod config;
pub mod light;
mod navigation;
mod playback;
pub mod profile;
pub mod progress;
pub mod storage;
mod volume;

pub use navigation::{HISTORY, REMEMBERED};
pub use playback::{FAILED_SHOWN, STARTING_TIMEOUT, STOPS_AFTER_END, SessionState};
pub use volume::{LOUDEST, VOLUME_ANSWER, VolumeRefusal};

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use behaviour::{
    BY_TITLE, Behaviours, Context, HIDDEN, LABEL, NEXT, NONE, ON_ENTER, PLAY, SHUFFLE, SORT, Value,
};
use jukelet_domain::id::{ConfigKey, ItemId};
use jukelet_domain::item::Item;
use jukelet_domain::layout::Grid;
use jukelet_domain::playback::{Accepts, NotPlayable, Plan, Transformer};
use jukelet_domain::screen::{Action, Placement, Screen, ScreenId, Slot, SlotContent, Target};
use jukelet_domain::tile::Tile;
use light::{Light, Lights};
use navigation::{Navigation, Pressed};
use playback::{Origin, PREVIOUS_RESTARTS, Playback, Queue};
use profile::{Profile, Profiles};
use volume::Volumes;

/// What a node is set up with. The configuration is read into this by the host. A core is created from one,
/// and is given another when the configuration changes ([`Input::SetupChanged`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// The library screens, by key. Every screen that a placement opens is among them, and so is `home`; the
    /// configuration's validation sees to it. A reference to a screen that is not there leads nowhere.
    pub screens: BTreeMap<ConfigKey, Screen>,
    /// The profiles of the station (ADR 0013). The active one names the screen every surface starts on and goes to
    /// with "home", and the ceiling of the volume keys. Every screen a profile names as its home is among `screens`;
    /// the configuration's validation sees to it.
    pub profiles: Profiles,
    /// The items that placements may refer to.
    pub items: Vec<Item>,
    /// The output that presses play on: the station's. Several stations, each with its own, are not built yet.
    pub default_output: ConfigKey,
    /// The transformers this node runs, in its order of preference (ADR 0015).
    pub transformers: Vec<Transformer>,
    /// How bright the surfaces are and whether they dim (F-CS-6). Nothing leaves them as they are.
    pub light: Option<Light>,
    /// The behaviours and the values the configuration sets (ADR 0010). The active profile sees the items with the
    /// names and icons they give, and does not see the items hidden for it: their placements are left out of their
    /// screens (F-SRC-6).
    pub behaviours: Behaviours,
    /// The slots of the household's layout template, which the screens the core makes have: the list of a container's
    /// entries. Without them, such a list has "back" as its first key.
    pub household_slots: Vec<Slot>,
    /// When an item counts as finished (F-PRG-4).
    pub finished_rule: progress::FinishedRule,
}

/// A control surface attached to the node. The host gives each attached surface a handle and uses it in every
/// input about that surface; the core treats it as opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceId(pub u32);

/// What an output plays of Jukelet's, as [`Core::session`] tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// The profile that was active on the station when the session started (F-SES-1).
    pub owner: ConfigKey,
    pub item: ItemId,
    pub state: SessionState,
    /// The surface whose press started it.
    pub surface: SurfaceId,
}

/// What the core is told: a command to carry out or an event that happened outside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A surface with this key grid is ready to show tiles. `name` is what the host calls the surface, such as
    /// its plugin instance and its serial number, and stays the same when it is unplugged and plugged in again,
    /// whereas the handle need not. A surface that attaches under the name of one that left comes back to the
    /// screen, page and history that one left with (S-26); the last [`REMEMBERED`] surfaces that left are
    /// remembered. Another starts on the first page of the home screen.
    SurfaceAttached {
        surface: SurfaceId,
        grid: Grid,
        name: String,
    },
    /// The surface is gone, for example unplugged. Where it was is remembered under its name.
    SurfaceDetached { surface: SurfaceId },
    /// A key was pressed and released on the device. Keys are counted along the rows from the top left, as in
    /// [`Grid::position`]. On a dimmed surface the press only wakes it.
    KeyPressed { surface: SurfaceId, key: usize },
    /// A key was chosen by someone who sees the surface's screen somewhere else, as a client of the API does.
    /// It does what the key says, also on a dimmed surface, which it wakes.
    KeyChosen { surface: SurfaceId, key: usize },
    /// The surface did not take the brightness it was told, or has none to set. It is not dimmed again, so
    /// that no press is spent on waking a surface that never went dark.
    BrightnessNotSet { surface: SurfaceId },
    /// The output with this configuration key is ready and accepts these forms.
    OutputAttached { output: ConfigKey, accepts: Accepts },
    /// The output is gone.
    OutputDetached { output: ConfigKey },
    /// The output, still attached, accepts these forms from now on. What it plays goes on and is still Jukelet's,
    /// so that it can still be stopped; a new press is resolved against what it accepts now.
    OutputDeclared { output: ConfigKey, accepts: Accepts },
    /// Someone asked for the output to stop what it plays. Stopping always works (invariant 4).
    StopRequested { output: ConfigKey },
    /// The output reports its volume, in per cent: the one it was asked for, or one set elsewhere.
    VolumeChanged { output: ConfigKey, percent: u8 },
    /// The output did not take the volume it was asked for with [`Effect::SetVolume`], or is not there to.
    VolumeNotSet { output: ConfigKey },
    /// The output did not pause or go on as [`Effect::Pause`] or [`Effect::Resume`] asked, or is not there to: the
    /// key whose press asked is marked as refused.
    PlayPauseNotDone { output: ConfigKey },
    /// The output reports the state of its transport for a play request it was given.
    TransportChanged {
        output: ConfigKey,
        play: PlayId,
        state: Transport,
    },
    /// The output says how far a request has played, and how long its item is if it knows. The first report of a
    /// request says where it really began.
    PositionChanged {
        output: ConfigKey,
        play: PlayId,
        elapsed_ms: u64,
        duration_ms: Option<u64>,
    },
    /// The node is about to stop: where every session is in its item is kept, as a pause would keep it (ADR 0012).
    ShuttingDown,
    /// The configuration changed, and this is what the node is set up with from now on (ADR 0005). It takes
    /// the place of the old setup as a whole, in this one step. Surfaces and outputs stay attached, and what
    /// plays goes on playing, also an item that no screen shows any more. A screen that is gone leaves the
    /// history of every surface, also of surfaces that left. A surface whose screen is gone goes to the newest
    /// screen of its history that is left, or else to the first page of the home screen. A surface stays on its
    /// page if the screen still has it and is otherwise turned to the last page there is, and is laid out by the
    /// screen's layout and template as they are now: by the variant for its grid, or automatically, around the
    /// slots of the template, which may change how many pages the screen has. It loses the mark of a
    /// refused press, and is sent tiles only if they, their screen, their page or the number of pages changed.
    /// If the brightness changed, every surface is awake again and is told the new one.
    SetupChanged { setup: Box<Setup> },
    /// Someone asked for this profile to be the station's active profile (F-PRF-2). If it is one of the station's
    /// selectable profiles and not the active one, it becomes active and every surface goes to its home
    /// ([`Event::ProfileSwitched`]); if it is not selectable, nothing changes ([`Event::ProfileSwitchRefused`]). Asking
    /// for the active profile changes nothing and says nothing.
    SwitchProfile { profile: ConfigKey },
    /// This much time went by since the last such input, or since the core was created. The core has no
    /// clock of its own; whatever it does after a while, it does when it is told that the while is over: a surface
    /// dims, and a start that is not audible within [`STARTING_TIMEOUT`] is given up.
    TimePassed { millis: u32 },
    /// The records of one of the collections the core keeps across a restart ([`RESTORED`]), as the store has them,
    /// in key order. The host gives each such collection once, when the core is created and before any surface
    /// attaches; a collection the core does not keep is passed over.
    Restored {
        collection: String,
        records: Vec<storage::Record>,
    },
    /// The store did not take the writes of an [`Effect::Store`]: none of them was kept ([`Event::StateNotKept`]).
    StoreFailed { reason: String },
    /// What came of the [`Effect::CheckPin`] with the number `check`.
    PinChecked {
        profile: ConfigKey,
        outcome: PinOutcome,
        check: u32,
    },
    /// The source listed the entries of a container that a press on `surface` entered, as [`Effect::ListEntries`]
    /// asked: they are shown on a list of their own (`core.on-enter`, F-BEH-2), in the order `core.sort` says and
    /// without those hidden for the active profile (`core.hidden`). A surface that went elsewhere since the press is
    /// left where it is, and so is one that pressed something else since.
    EntriesListed {
        surface: SurfaceId,
        item: ItemId,
        entries: Vec<Item>,
    },
    /// The source did not list the entries: the key that was pressed is marked as refused, if the surface still shows
    /// it.
    EntriesNotListed { surface: SurfaceId, item: ItemId },
}

/// One request to an output to play something. The core numbers its requests, and the output names the request
/// in every report about it, so that the end of a replaced item is not taken for the end of its replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayId(pub u64);

/// The state of an output's transport, as the output reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// Preparing: connecting, buffering.
    Transitioning,
    /// Sound is coming out.
    Playing,
    Paused,
    Stopped,
}

/// What the core answers with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// Something happened; published on the event bus (A-2).
    Event(Event),
    /// A request to the host.
    Effect(Effect),
}

/// A fact about the node, in the past tense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SurfaceAttached {
        surface: SurfaceId,
    },
    SurfaceDetached {
        surface: SurfaceId,
    },
    /// Nobody pressed the surface for as long as the node allows, and it was dimmed.
    SurfaceDimmed {
        surface: SurfaceId,
    },
    /// A press woke a dimmed surface. The press did nothing else.
    SurfaceWoke {
        surface: SurfaceId,
    },
    /// The surface now shows this page of its screen, counting from 0.
    PageTurned {
        surface: SurfaceId,
        page: usize,
    },
    /// The surface now shows another screen, or the home screen from its first page, at this page: a
    /// placement opened it, "back" or "home" was pressed, or the screen the surface showed is gone.
    ScreenShown {
        surface: SurfaceId,
        screen: ScreenId,
        page: usize,
    },
    OutputAttached {
        output: ConfigKey,
    },
    OutputDetached {
        output: ConfigKey,
    },
    /// A press asked for the item and the output was told to play it.
    PlayRequested {
        surface: SurfaceId,
        output: ConfigKey,
        item: ItemId,
    },
    /// A press asked for the item and it was not played.
    PlayRefused {
        surface: SurfaceId,
        item: ItemId,
        reason: Refusal,
    },
    /// The item that Jukelet started on the output is now in this state. `Stopped` ends it.
    PlaybackChanged {
        output: ConfigKey,
        item: ItemId,
        state: Transport,
    },
    /// The output did not make the item audible within [`STARTING_TIMEOUT`] of the request. The request is over: the
    /// output is told to stop, a report about the request is not recorded as playing any more (see
    /// [`Event::PlaysAfterEnd`]), and the item's tiles say that it did not play for a while (D18).
    StartTimedOut {
        output: ConfigKey,
        item: ItemId,
    },
    /// The output reported that it stopped the item before it was ever audible, and nobody had asked it to stop: the
    /// speaker refused what it was handed, or could not reach it. The item's tiles say that it did not play for a
    /// while, as after [`Event::StartTimedOut`] (D18).
    StartFailed {
        output: ConfigKey,
        item: ItemId,
    },
    /// The output reported that it plays, or holds paused, a request the core had ended: given up at the timeout, or
    /// stopped on a request while it started. Nothing is recorded as playing: the request stays ended, and the output
    /// is told to stop again, `stopped`, at most [`STOPS_AFTER_END`] times a request. The report after those is the
    /// last one said, with `stopped` false; later ones are passed over without an event.
    PlaysAfterEnd {
        output: ConfigKey,
        item: ItemId,
        stopped: bool,
    },
    /// A stop was asked for while the output had not made the item audible yet. The start is over, without a mark:
    /// the output is told to stop, and a report about the request is not recorded as playing any more (see
    /// [`Event::PlaysAfterEnd`]).
    StartCancelled {
        output: ConfigKey,
        item: ItemId,
    },
    /// The station's active profile is now `profile`, in place of `from`, for the reason `why`. Every surface shows
    /// the first page of the new profile's home.
    ProfileSwitched {
        profile: ConfigKey,
        from: ConfigKey,
        why: Switch,
    },
    /// Someone asked for a profile that cannot be chosen on the station, or one with a PIN while wrong PINs lock the
    /// switching to it, and the active profile stayed: on `surface`, or through the API when there is none.
    ProfileSwitchRefused {
        profile: ConfigKey,
        why: SwitchRefusal,
        surface: Option<SurfaceId>,
    },
    /// A press on a key of a profile with a PIN opened the screen of its digits on the surface (F-PRF-10).
    PinAsked {
        surface: SurfaceId,
        profile: ConfigKey,
    },
    /// The digits entered on `surface` were not the profile's PIN; this many wrong ones came in a row.
    PinRefused {
        surface: SurfaceId,
        profile: ConfigKey,
        failures: u32,
    },
    /// The node keeps no PIN for the profile, so the digits were left; a PIN must be set for it first.
    PinNotSet {
        profile: ConfigKey,
    },
    /// Wrong PINs locked the station's switching to profiles with a PIN for this many seconds.
    SwitchingLocked {
        seconds: u32,
    },
    /// The lock that wrong PINs set is over.
    SwitchingUnlocked,
    /// The output was asked for this volume, for one press on a volume key or for several summed.
    VolumeAsked {
        output: ConfigKey,
        percent: u8,
    },
    /// A press on play and pause asked the output to pause what it plays of Jukelet's.
    PauseAsked {
        output: ConfigKey,
    },
    /// A press on play and pause asked the output to go on with what it paused.
    ResumeAsked {
        output: ConfigKey,
    },
    /// The output did not say within [`TOGGLE_ANSWER`] what came of a press on play and pause; the press is taken
    /// for refused.
    PlayPauseUnanswered {
        output: ConfigKey,
    },
    /// A press on play and pause changed nothing: the output still starts what it was asked for, nothing was asked
    /// for yet to play again, the output refused or did not answer, or it had not said what came of the last press.
    /// The key is marked as refused.
    PlayPauseRefused {
        surface: SurfaceId,
        output: ConfigKey,
    },
    /// A press on next or previous changed nothing: the station's output plays nothing of Jukelet's that a press
    /// started from a container, or it is at that end of the container. The key is marked as refused.
    SkipRefused {
        surface: SurfaceId,
        output: ConfigKey,
    },
    /// The store did not take what the core asked it to keep, for this reason; that state is lost if the node stops
    /// before it is written again.
    StateNotKept {
        reason: String,
    },
    /// A record the store kept could not be read, and was passed over: the state it held is lost.
    StateNotRead {
        collection: String,
        key: String,
    },
    /// A press entered a container whose source did not list its entries.
    EntriesNotListed {
        surface: SurfaceId,
        item: ItemId,
    },
    /// A press on a volume key changed nothing, for this reason; the key is marked as refused.
    VolumeRefused {
        surface: SurfaceId,
        output: ConfigKey,
        reason: VolumeRefusal,
    },
}

/// What came of checking a PIN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PinOutcome {
    /// It is the profile's PIN.
    Right,
    /// It is not.
    Wrong,
    /// The node keeps no PIN for the profile: none was set, or the node runs without a state folder. Nobody can
    /// enter the right one, so it is not counted as a wrong one.
    NotSet,
}

/// Why a switch of the station's active profile was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SwitchRefusal {
    /// The profile is not one of the station's selectable profiles.
    Unselectable,
    /// The profile asks for a PIN when it is chosen on a device (F-PRF-4), and wrong PINs locked that for a while
    /// (F-PRF-10).
    Locked,
}

/// Why the station's active profile changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    /// Someone asked for it: a key of the profile, or a client of the API.
    Asked,
    /// Nobody touched a surface of the station for as long as the profile allows, and the station went back to its
    /// default profile (F-PRF-8, F-PRF-12).
    Returned,
    /// A change of the configuration left the active profile no longer selectable, and the station went back to its
    /// default profile.
    Unselectable,
}

/// Why a press did not play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The placement refers to an item the node does not know.
    UnknownItem,
    /// The output that would play is not attached.
    OutputUnavailable { output: ConfigKey },
    /// The item cannot reach the output (ADR 0015).
    NotPlayable(NotPlayable),
}

/// A side effect for the host to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Render these tiles and send them to the surface: one per key, along the rows from the top left. Sent
    /// when a surface attaches and whenever what it shows changes.
    ShowTiles {
        surface: SurfaceId,
        /// The screen the tiles are of.
        screen: ScreenId,
        /// The page of the screen the tiles are, counting from 0, and how many pages it has on this surface.
        page: usize,
        pages: usize,
        tiles: Vec<Tile>,
    },
    /// Tell the output to play the item as the plan says, replacing what it plays now. The output reports the
    /// transport of this request with [`Input::TransportChanged`] and the same `play`.
    Play {
        output: ConfigKey,
        play: PlayId,
        item: ItemId,
        plan: Plan,
        /// Where to start, in milliseconds: where the session's owner left the item, or 0 (F-PRG-1, D25).
        start_ms: u64,
    },
    /// Tell the output to stop what it plays. The output reports `Stopped` for the request it was playing.
    Stop { output: ConfigKey },
    /// Tell the output to pause what it plays. The output reports `Paused` for the request.
    Pause { output: ConfigKey },
    /// Tell the output to go on with what it paused. The output reports `Playing` for the request.
    Resume { output: ConfigKey },
    /// Make the surface this bright, in per cent. A surface that has no brightness to set ignores it.
    SetBrightness { surface: SurfaceId, percent: u8 },
    /// Ask the source of a container for its entries, described as the setup's items are, and answer with
    /// [`Input::EntriesListed`] or [`Input::EntriesNotListed`]. A press on `surface` entered it.
    ListEntries { surface: SurfaceId, item: ItemId },
    /// Set the output's volume, in per cent. The output reports the volume it took with [`Input::VolumeChanged`].
    SetVolume { output: ConfigKey, percent: u8 },
    /// Apply these writes to the node's store, all of them or none (ADR 0006). The writes of one step are one batch,
    /// which keeps, say, a journal entry and the record it changes in step when the power is cut (NF-REL-2). A store
    /// that does not take them is answered with [`Input::StoreFailed`].
    Store { batch: Vec<storage::Write> },
    /// Check whether `pin` is the PIN of the profile, kept as the host keeps it (D26), and answer with
    /// [`Input::PinChecked`]. A profile without a PIN kept is answered [`PinOutcome::NotSet`], which does not count
    /// towards the lockout.
    /// `check` numbers it, so that the answer to a check whose digits were left is not taken for a later one.
    CheckPin {
        profile: ConfigKey,
        pin: String,
        check: u32,
    },
}

/// The application core of one node.
#[derive(Debug, Clone)]
pub struct Core {
    navigation: Navigation,
    /// The screens as the configuration has them; the navigation has them as the active profile sees them.
    screens: BTreeMap<ConfigKey, Screen>,
    behaviours: Behaviours,
    playback: Playback,
    lights: Lights,
    volumes: Volumes,
    profiles: Profiles,
    /// The key of the station's active profile, always one of `profiles`.
    active: ConfigKey,
    /// Milliseconds since the last input on a surface of the station, or since the active profile changed: how long
    /// the station has been left alone, for the return to its default profile.
    idle: u64,
    /// The key of play and pause whose press asked the station's output to pause or go on, and the state asked
    /// for, until the output reports that state, the one it had, or that it stopped.
    toggled: Option<Toggled>,
    /// What the core asked to keep in this step, given to the host as one [`Effect::Store`] at its end.
    pending: Vec<storage::Write>,
    /// How far each profile got in each item (ADR 0012).
    progresses: progress::Progresses,
    /// The entries of the containers whose lists a surface shows or may come back to, and where each was entered
    /// from, so that a list is made again when the behaviours change.
    lists: BTreeMap<ItemId, List>,
    /// The presses that entered a container whose entries were asked for, by surface.
    entering: BTreeMap<SurfaceId, Entering>,
    household_slots: Vec<Slot>,
    /// The PIN being entered on the station, if one is: one at a time, whichever surface shows its digits.
    pin: Option<PinEntry>,
    /// Wrong PINs in a row since the last right one or the last lock.
    failures: u32,
    /// The number of the last PIN check asked for.
    checks: u32,
    /// How long wrong PINs still lock the switching to profiles with a PIN, in milliseconds.
    locked: Option<u64>,
    /// The state of the generator that draws the order of a shuffled queue. The core has no clock and no source of
    /// chance: the order differs from one press to the next, not from one start of the node to the next.
    draws: u64,
}

#[derive(Debug, Clone)]
struct List {
    entries: Vec<Item>,
    from: Option<Origin>,
}

#[derive(Debug, Clone)]
struct Entering {
    item: ItemId,
    key: usize,
    /// The screen and page the surface showed: the list opens, or the key is marked, only while it is the same.
    at: Option<(ScreenId, usize)>,
    from: Option<Origin>,
}

#[derive(Debug, Clone)]
struct Toggled {
    surface: SurfaceId,
    key: usize,
    /// The screen and page the surface showed, so that a late answer marks the key only while it is the same one.
    at: Option<(ScreenId, usize)>,
    /// The request the press was about: reports about another do not answer it.
    play: Option<PlayId>,
    wanted: Transport,
    /// Milliseconds since the press.
    waited: u64,
}

/// How long an output may take to say what came of a press on play and pause before the press is taken for
/// refused, so that a key is never held by an output that does not answer.
pub const TOGGLE_ANSWER: core::time::Duration = core::time::Duration::from_secs(5);

impl Core {
    pub fn new(setup: Setup) -> Self {
        let profile = setup.profiles.default_profile().clone();
        let shown = shown(&setup.screens, &setup.behaviours, &profile.key);
        Self {
            navigation: Navigation::new(shown, profile.home),
            screens: setup.screens,
            behaviours: setup.behaviours,
            playback: Playback::new(setup.items, setup.default_output, setup.transformers),
            lights: Lights::new(setup.light),
            volumes: Volumes::new(profile.volume_ceiling),
            profiles: setup.profiles,
            active: profile.key,
            idle: 0,
            toggled: None,
            pending: Vec::new(),
            progresses: progress::Progresses::new(setup.finished_rule),
            lists: BTreeMap::new(),
            entering: BTreeMap::new(),
            household_slots: setup.household_slots,
            pin: None,
            failures: 0,
            checks: 0,
            locked: None,
            draws: 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// The name of a screen a surface can be on, as people read it: a library screen's from the configuration, and a
    /// list's its container's, as the active profile sees it.
    pub fn screen_name(&self, screen: &ScreenId) -> Option<&str> {
        self.navigation.screen(screen).map(Screen::name)
    }

    /// Whether the core knows an item: one of the configuration's, or an entry of a list that a surface shows or may
    /// come back to, or that an output plays or may play again.
    pub fn knows(&self, item: ItemId) -> bool {
        self.playback.item(item).is_some()
    }

    /// How far `profile` got in `item` (F-PRG-1), if it began it.
    pub fn progress(&self, profile: &ConfigKey, item: ItemId) -> Option<progress::Progress> {
        self.progresses.get(profile, item).copied()
    }

    /// The station's profiles: those that can be chosen on it, and its default.
    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// The station's active profile.
    pub fn active_profile(&self) -> &Profile {
        (self.profiles.get(&self.active)).unwrap_or(self.profiles.default_profile())
    }

    /// Makes `profile` the active one, if it is selectable and not active already.
    fn switch_profile(&mut self, profile: ConfigKey, why: Switch) -> Vec<Output> {
        if profile == self.active {
            return Vec::new();
        }
        let Some(chosen) = self.profiles.get(&profile) else {
            return vec![Output::Event(Event::ProfileSwitchRefused {
                profile,
                why: SwitchRefusal::Unselectable,
                surface: None,
            })];
        };
        let (home, ceiling) = (chosen.home.clone(), chosen.volume_ceiling);
        let from = core::mem::replace(&mut self.active, profile.clone());
        self.idle = 0;
        self.volumes.set_ceiling(ceiling);
        // The keys may mean something else for the new listener, so a press on play and pause no longer waits for
        // its answer, as after a change of the configuration that changes the keys.
        self.toggled = None;
        let shown = shown(&self.screens, &self.behaviours, &profile);
        let mut outputs = vec![Output::Event(Event::ProfileSwitched { profile, from, why })];
        outputs.extend(self.navigation.restart(home.clone()));
        // The new listener sees the screens without what is hidden for them, and with what is hidden only for the
        // one before. Every surface is home already, which the screens all have.
        outputs.extend(self.navigation.set(shown, home, false));
        // Every surface is home, so no list is shown any more; their entries are forgotten, and a container entered
        // for the listener before opens for nobody.
        self.remake_lists();
        self.entering.clear();
        // A PIN being entered was for the profile before.
        self.pin = None;
        outputs
    }

    /// How long the station may be left alone before it goes back to its default profile, in milliseconds: nothing
    /// while the default is active, or when the active profile does not return.
    fn returns_after(&self) -> Option<u64> {
        let default = self.profiles.default_profile();
        if self.active == default.key {
            return None;
        }
        let active = self.profiles.get(&self.active)?;
        active.return_after.map(|seconds| u64::from(seconds) * 1000)
    }

    /// Whether the active profile stays while its own session plays, and it starts or plays on the station's output.
    fn held(&self) -> bool {
        let stays =
            (self.profiles.get(&self.active)).is_some_and(|profile| profile.stays_while_playing);
        let output = self.playback.default_output();
        stays
            && self.playback.session(output).is_some_and(|session| {
                session.owner == self.active && session.state() != SessionState::Paused
            })
    }

    /// The session of an output: its owner, what it plays and its state (ADR 0014, F-SES-1); nothing when the output
    /// plays nothing of Jukelet's.
    pub fn session(&self, output: &ConfigKey) -> Option<SessionInfo> {
        let session = self.playback.session(output)?;
        Some(SessionInfo {
            owner: session.owner.clone(),
            item: session.item(),
            state: session.state(),
            surface: session.surface,
        })
    }

    /// Whether anything the core does depends on time going by: a profile that returns to the default, a surface that
    /// may dim, a start that may time out, a mark of a start that did not play that goes after a while, or an answer an
    /// output owes. A host need not tell a core that waits for nothing how much time went by.
    pub fn waits(&self) -> bool {
        self.returns_after().is_some()
            || self.lights.wait()
            || self.playback.waits()
            || self.volumes.waits()
            || self.toggled.is_some()
            || self.locked.is_some()
    }

    /// What a press on a key of an awake surface leads to. Every such press takes away the mark of a start that
    /// timed out, and leaves a container that a press on the surface entered before unopened.
    fn press(&mut self, surface: SurfaceId, key: usize) -> Vec<Output> {
        self.playback.forget_failure();
        self.entering.remove(&surface);
        match self.navigation.press(surface, key) {
            Pressed::Handled(outputs) => {
                // "Back" or another screen may have left a list that no surface comes back to.
                self.forget_lists();
                outputs
            }
            Pressed::Volume { by } => {
                let output = self.playback.default_output().clone();
                let outputs = self.volumes.step(surface, &output, by);
                if matches!(outputs[..], [Output::Event(Event::VolumeRefused { .. })]) {
                    self.navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::PlayPause { replay } => {
                // While the output has not said what came of a press, another would ask the same again: it is
                // refused, as a press that changes nothing.
                let outputs = match self.toggled {
                    Some(_) => vec![Output::Event(Event::PlayPauseRefused {
                        surface,
                        output: self.playback.default_output().clone(),
                    })],
                    None => {
                        let (progresses, active) = (&self.progresses, &self.active);
                        let start_of = |item| progresses.start(active, item);
                        self.playback.play_pause(surface, replay, active, start_of)
                    }
                };
                let wanted = outputs.iter().find_map(|output| match output {
                    Output::Effect(Effect::Pause { .. }) => Some(Transport::Paused),
                    Output::Effect(Effect::Resume { .. }) => Some(Transport::Playing),
                    _ => None,
                });
                match wanted {
                    Some(wanted) => {
                        self.toggled = Some(Toggled {
                            surface,
                            key,
                            at: self.navigation.at(surface),
                            play: self.playback.current_play(),
                            wanted,
                            waited: 0,
                        });
                    }
                    None if outputs.iter().any(|output| {
                        matches!(
                            output,
                            Output::Event(
                                Event::PlayPauseRefused { .. } | Event::PlayRefused { .. }
                            )
                        )
                    }) =>
                    {
                        self.navigation.refuse(surface, key)
                    }
                    // The item last asked for plays again.
                    None => {}
                }
                outputs
            }
            Pressed::Profile { profile } => {
                // A device switches to a profile with a PIN only once the PIN is entered (F-PRF-4), and not at all
                // while wrong PINs lock it (F-PRF-10).
                let asks = (self.profiles.get(&profile))
                    .filter(|chosen| chosen.pin && profile != self.active);
                let outputs = match asks {
                    Some(_) if self.locked.is_some() => {
                        vec![Output::Event(Event::ProfileSwitchRefused {
                            profile,
                            why: SwitchRefusal::Locked,
                            surface: Some(surface),
                        })]
                    }
                    Some(chosen) => {
                        let screen =
                            pin_screen(chosen, PinShown::Entered(0), &self.household_slots);
                        // The digits of another profile, on another surface, are left: one PIN at a time.
                        let other = (self.pin.as_ref())
                            .filter(|entry| entry.profile != profile)
                            .map(|entry| ScreenId::Pin(entry.profile.clone()));
                        let left = match other {
                            Some(other) => self.navigation.close(&other),
                            None => Vec::new(),
                        };
                        self.pin = Some(PinEntry {
                            profile: profile.clone(),
                            surface,
                            digits: String::new(),
                            checking: None,
                            wrong: false,
                        });
                        let mut outputs = vec![Output::Event(Event::PinAsked {
                            surface,
                            profile: profile.clone(),
                        })];
                        outputs.extend(left);
                        outputs.extend((self.navigation).open(
                            surface,
                            ScreenId::Pin(profile),
                            screen,
                        ));
                        outputs
                    }
                    None => self.switch_profile(profile, Switch::Asked),
                };
                let mut outputs = outputs;
                if let [Output::Event(Event::ProfileSwitchRefused { surface: on, .. })] =
                    &mut outputs[..]
                {
                    *on = Some(surface);
                    self.navigation.refuse(surface, key);
                }
                outputs
            }
            // The switcher, from a slot of the template on the switcher itself, is where the surface is.
            Pressed::Switcher
                if matches!(self.navigation.at(surface), Some((ScreenId::Profiles, _))) =>
            {
                Vec::new()
            }
            Pressed::Switcher => {
                let screen = switcher_screen(&self.profiles, &self.household_slots);
                self.navigation.open(surface, ScreenId::Profiles, screen)
            }
            Pressed::Digit { digit } => self.digit(surface, digit),
            Pressed::Item { item, origin } => {
                let entered = (self.playback.item(item)).filter(|known| {
                    known.has_children && !self.plays_whole(known, origin.as_ref())
                });
                if entered.is_some() {
                    let at = self.navigation.at(surface);
                    let from = origin;
                    self.entering.insert(
                        surface,
                        Entering {
                            item,
                            key,
                            at,
                            from,
                        },
                    );
                    return vec![Output::Effect(Effect::ListEntries { surface, item })];
                }
                // The item that plays now, pressed again by its owner, goes on from where it is.
                let start_ms = (self.playback.here(item, &self.active))
                    .unwrap_or_else(|| self.progresses.start(&self.active, item));
                let queue = self.queue(item, origin.as_ref());
                let active = self.active.clone();
                let outputs = (self.playback).play(surface, item, origin, &active, start_ms, queue);
                if matches!(outputs[..], [Output::Event(Event::PlayRefused { .. })]) {
                    self.navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::Next => self.skip(surface, key, 1),
            Pressed::Previous => self.skip(surface, key, -1),
        }
    }

    /// Whether a press on a container plays it as a whole rather than listing its entries: `core.on-enter` says
    /// `play` for it where it was pressed, and its source offers it in a form that the station's output plays
    /// (F-BEH-2). Otherwise its entries are listed, so that the press leads somewhere.
    fn plays_whole(&self, container: &Item, from: Option<&Origin>) -> bool {
        let context = self.context(container, from);
        let play = matches!(self.behaviours.value(ON_ENTER, &context), Some(Value::Text(word)) if word == PLAY);
        play && self.playback.playable(container)
    }

    /// The context of the behaviours of an item for the active profile, where it was pressed: a placement of a library
    /// screen gives the screen's and the placement's rungs; an entry of a list gives none.
    fn context<'a>(&'a self, item: &Item, from: Option<&'a Origin>) -> Context<'a> {
        let screen = from.and_then(|from| from.screen.library());
        Context {
            profile: Some(&self.active),
            item_type: item.item_type,
            screen,
            placement: from
                .filter(|_| screen.is_some())
                .map(|from| &from.placement),
            item: Some(item.id),
        }
    }

    /// The list of a container's entries as the active profile sees it: the entries the source listed in the order
    /// `core.sort` says for the container where it was entered, without those `core.hidden` hides, each a key that
    /// plays or enters it, under the container's name; with the household's template, or else with "back" first.
    /// A press on next (`by` 1) or previous (-1): the item next to the station's session in its queue, for the
    /// session's owner, from where the owner left it. Previous plays the item that plays again from its start once it
    /// has played [`PREVIOUS_RESTARTS`] since it started, or when it is the first.
    fn skip(&mut self, surface: SurfaceId, key: usize, by: isize) -> Vec<Output> {
        let restart =
            |played: Option<u64>, first: bool| played.unwrap_or(0) >= PREVIOUS_RESTARTS || first;
        let step = match self.playback.step_queue(0) {
            Some((here, played)) if by < 0 && restart(played, here.queue.at == 0) => Some(here),
            Some(_) => self.playback.step_queue(by).map(|(following, _)| following),
            None => None,
        };
        let Some(following) = step else {
            self.navigation.refuse(surface, key);
            return vec![Output::Event(Event::SkipRefused {
                surface,
                output: self.playback.default_output().clone(),
            })];
        };
        let item = following.queue.item();
        // The next goes on where its owner left it; previous starts its item from the beginning, as players do.
        let start_ms = match by < 0 {
            true => 0,
            false => self.progresses.start(&following.owner, item),
        };
        let outputs = (self.playback).play(
            surface,
            item,
            None,
            &following.owner,
            start_ms,
            Some(following.queue),
        );
        if matches!(outputs[..], [Output::Event(Event::PlayRefused { .. })]) {
            self.navigation.refuse(surface, key);
        }
        outputs
    }

    /// What plays after `item` pressed at `from`: the playable entries of the list it is an entry of, in the order
    /// the list shows them, or as `core.next` draws them (D24, D32). None for a press elsewhere.
    fn queue(&mut self, item: ItemId, from: Option<&Origin>) -> Option<Queue> {
        let ScreenId::Children(container) = from?.screen else {
            return None;
        };
        let list = self.lists.get(&container)?;
        let known = self.playback.item(container)?;
        let next = self
            .behaviours
            .value(NEXT, &self.context(known, list.from.as_ref()));
        let next = match next {
            Some(Value::Text(word)) => word.as_str(),
            _ => "",
        };
        let mut items: Vec<ItemId> = (self.list_order(container)?.into_iter())
            .map(|(_, entry)| entry)
            .filter(|entry| !entry.has_children && self.playback.playable(entry))
            .map(|entry| entry.id)
            .collect();
        let mut at = items.iter().position(|entry| *entry == item)?;
        if next == SHUFFLE {
            // The pressed item first, the others after it in an order drawn now.
            items.swap(0, at);
            at = 0;
            for last in (2..items.len()).rev() {
                self.draws ^= self.draws << 13;
                self.draws ^= self.draws >> 7;
                self.draws ^= self.draws << 17;
                let other = 1 + (self.draws % last as u64) as usize;
                items.swap(last, other);
            }
        }
        Some(Queue {
            items,
            at,
            goes_on: next != NONE,
        })
    }

    /// The entries of a container's list that the active profile sees, in the order the list shows them.
    fn list_order(&self, container: ItemId) -> Option<Vec<(usize, &Item)>> {
        let list = self.lists.get(&container)?;
        let known = self.playback.item(container)?;
        let of = |entry: &Item| Context {
            profile: Some(&self.active),
            item_type: entry.item_type,
            item: Some(entry.id),
            ..Context::default()
        };
        let name = |item: &Item, context: &Context| match self.behaviours.value(LABEL, context) {
            Some(Value::Text(label)) if !label.is_empty() => label.clone(),
            _ => item.title.clone(),
        };
        let mut entries: Vec<(usize, &Item, String)> = (list.entries.iter().enumerate())
            .filter(|(_, entry)| {
                self.behaviours.value(HIDDEN, &of(entry)) != Some(&Value::Boolean(true))
            })
            .map(|(index, entry)| (index, entry, name(entry, &of(entry)).to_lowercase()))
            .collect();
        let sort = self
            .behaviours
            .value(SORT, &self.context(known, list.from.as_ref()));
        if matches!(sort, Some(Value::Text(word)) if word == BY_TITLE) {
            entries.sort_by(|a, b| (&a.2, a.0).cmp(&(&b.2, b.0)));
        }
        Some(
            entries
                .into_iter()
                .map(|(index, entry, _)| (index, entry))
                .collect(),
        )
    }

    fn list_screen(&self, container: ItemId) -> Option<Screen> {
        let list = self.lists.get(&container)?;
        let known = self.playback.item(container)?;
        let entries = self.list_order(container)?;
        let back = (self.household_slots.iter())
            .any(|slot| slot.content == SlotContent::Action(Action::Back));
        let placement = |key: String, order: usize, target: Target| Placement {
            key: key.parse().expect("an entry's key is a slug"),
            order: order as i32,
            label: String::new(),
            icon: None,
            target: Some(target),
        };
        let back = (!back).then(|| placement("back".into(), 0, Target::Action(Action::Back)));
        let placements = back
            .into_iter()
            .chain(
                (entries.into_iter().enumerate()).map(|(order, (index, entry))| {
                    placement(format!("entry-{index}"), order + 1, Target::Item(entry.id))
                }),
            );
        let title = match self
            .behaviours
            .value(LABEL, &self.context(known, list.from.as_ref()))
        {
            Some(Value::Text(label)) if !label.is_empty() => label.clone(),
            _ => known.title.clone(),
        };
        let key = "entries".parse().expect("a valid key");
        let screen = Screen::new(key, title, placements).ok()?;
        Some(screen.with_slots(self.household_slots.iter().cloned()))
    }

    /// Makes the lists that surfaces show or may come back to again, as the behaviours or the profile now say, and
    /// forgets the entries of the others.
    fn remake_lists(&mut self) {
        self.forget_lists();
        let made: Vec<ScreenId> = self.navigation.made().cloned().collect();
        for id in made {
            let ScreenId::Children(item) = id else {
                continue;
            };
            let screen = self.list_screen(item);
            self.navigation.remake(&id, screen);
        }
    }

    /// Forgets the lists that no surface shows or may come back to, and the entries in them that nothing else uses.
    fn forget_lists(&mut self) {
        let navigation = &self.navigation;
        (self.lists).retain(|item, _| navigation.made().any(|id| *id == ScreenId::Children(*item)));
        let lists = &self.lists;
        self.playback.forget_listed(|item| {
            (lists.values()).any(|list| list.entries.iter().any(|entry| entry.id == item))
        });
    }

    /// A digit pressed on the screen of a PIN. The last one asks the host to check the PIN; the screen shows how many
    /// are entered, and takes no more while the check runs.
    fn digit(&mut self, surface: SurfaceId, digit: u8) -> Vec<Output> {
        let Some((ScreenId::Pin(profile), _)) = self.navigation.at(surface) else {
            return Vec::new();
        };
        let Some(chosen) = self.profiles.get(&profile).cloned() else {
            return Vec::new();
        };
        // Another surface may have started a PIN for another profile since: its digits are left, and this one starts
        // again (found by the review of A3).
        let mut outputs = Vec::new();
        if let Some(other) = (self.pin.as_ref()).filter(|entry| entry.profile != profile) {
            let other = ScreenId::Pin(other.profile.clone());
            outputs.extend(self.navigation.close(&other));
        }
        let entry = self.pin.get_or_insert_with(|| PinEntry {
            profile: profile.clone(),
            surface,
            digits: String::new(),
            checking: None,
            wrong: false,
        });
        if entry.profile != profile {
            *entry = PinEntry {
                profile: profile.clone(),
                surface,
                digits: String::new(),
                checking: None,
                wrong: false,
            };
        }
        if entry.checking.is_some() || digit > 9 {
            return outputs;
        }
        entry.surface = surface;
        entry.digits.push(char::from(b'0' + digit));
        entry.wrong = false;
        let entered = entry.digits.len();
        let id = ScreenId::Pin(profile.clone());
        let screen = pin_screen(&chosen, PinShown::Entered(entered), &self.household_slots);
        self.navigation.remake(&id, Some(screen));
        if entered < profile::PIN_DIGITS {
            return outputs;
        }
        self.checks = self.checks.wrapping_add(1);
        entry.checking = Some(self.checks);
        let pin = core::mem::take(&mut entry.digits);
        outputs.push(Output::Effect(Effect::CheckPin {
            profile,
            pin,
            check: self.checks,
        }));
        outputs
    }

    /// The host checked a PIN. The right one switches the station to its profile; a wrong one is said, and the
    /// digits start again, until so many wrong ones in a row lock the switching for a while and every screen of a
    /// PIN is left. A profile without a PIN kept leaves its digits, and is not counted.
    fn pin_checked(&mut self, profile: ConfigKey, outcome: PinOutcome, check: u32) -> Vec<Output> {
        let checked = (self.pin.as_ref())
            .is_some_and(|entry| entry.profile == profile && entry.checking == Some(check));
        if !checked {
            return Vec::new();
        }
        let Some(PinEntry { surface, .. }) = self.pin.take() else {
            return Vec::new();
        };
        let id = ScreenId::Pin(profile.clone());
        // Digits that every surface left while they were checked were taken back: their answer switches nothing and
        // counts for nothing (found by the review of A3).
        if !self.navigation.shows(&id) {
            return Vec::new();
        }
        match outcome {
            PinOutcome::Right => {
                let counted = self.failures > 0;
                self.failures = 0;
                if counted {
                    self.keep_lockout();
                }
                let mut outputs = self.switch_profile(profile, Switch::Asked);
                // A profile that can no longer be chosen leaves its digits too.
                outputs.extend(self.navigation.close(&id));
                return outputs;
            }
            PinOutcome::NotSet => {
                let mut outputs = vec![Output::Event(Event::PinNotSet { profile })];
                outputs.extend(self.navigation.close(&id));
                return outputs;
            }
            PinOutcome::Wrong => {}
        }
        self.failures = self.failures.saturating_add(1);
        let mut outputs = vec![Output::Event(Event::PinRefused {
            surface,
            profile: profile.clone(),
            failures: self.failures,
        })];
        let lockout = self.profiles.lockout();
        if self.failures >= lockout.failures {
            self.failures = 0;
            self.locked = Some(u64::from(lockout.seconds) * 1000);
            outputs.push(Output::Event(Event::SwitchingLocked {
                seconds: lockout.seconds,
            }));
            self.keep_lockout();
            let open: Vec<ScreenId> = (self.navigation.made())
                .filter(|id| matches!(id, ScreenId::Pin(_)))
                .cloned()
                .collect();
            for id in open {
                outputs.extend(self.navigation.close(&id));
            }
            return outputs;
        }
        self.keep_lockout();
        if let Some(chosen) = self.profiles.get(&profile) {
            let screen = pin_screen(chosen, PinShown::Wrong, &self.household_slots);
            self.navigation.remake(&id, Some(screen));
            self.pin = Some(PinEntry {
                profile,
                surface,
                digits: String::new(),
                checking: None,
                wrong: true,
            });
        }
        outputs
    }

    /// Keeps the count of wrong PINs and the lock they set, so that a restart, as pulling the plug, does not lift
    /// them (F-PRF-10). The lock is kept with the time it had when it was set: time the node is off does not count.
    fn keep_lockout(&mut self) {
        let locked = self
            .locked
            .map(|left| format!("{left}"))
            .unwrap_or_default();
        self.keep(storage::Write::Put {
            collection: PIN.into(),
            key: LOCKOUT.into(),
            value: format!("{}:{locked}", self.failures).into_bytes(),
        });
    }

    /// After a change of the configuration: with no profile that has a PIN, wrong PINs count no more and lock
    /// nothing; a lock is at most as long as the lockout is now (found by the review of A3).
    fn settle_lockout(&mut self) -> Vec<Output> {
        let before = (self.failures, self.locked);
        let mut outputs = Vec::new();
        if !self.profiles.selectable().iter().any(|profile| profile.pin) {
            self.failures = 0;
            if self.locked.take().is_some() {
                outputs.push(Output::Event(Event::SwitchingUnlocked));
            }
        } else {
            let longest = u64::from(self.profiles.lockout().seconds) * 1000;
            self.locked = self.locked.map(|left| left.min(longest));
        }
        if (self.failures, self.locked) != before {
            self.keep_lockout();
        }
        outputs
    }

    /// Takes back the count of wrong PINs and the lock as they were kept, the lock at most as long as the lockout
    /// is now. A record that is not understood is passed over.
    fn restore_lockout(&mut self, records: &[storage::Record]) -> Vec<Output> {
        let Some(record) = records.iter().find(|record| record.key == LOCKOUT) else {
            return Vec::new();
        };
        let Some((failures, locked)) = core::str::from_utf8(&record.value)
            .ok()
            .and_then(|text| text.split_once(':'))
        else {
            return Vec::new();
        };
        let Ok(failures) = failures.parse::<u32>() else {
            return Vec::new();
        };
        // With no profile that has a PIN, what was kept counts for nothing, and is kept so.
        if !self.profiles.selectable().iter().any(|profile| profile.pin) {
            if failures > 0 || !locked.is_empty() {
                self.keep_lockout();
            }
            return Vec::new();
        }
        self.failures = failures;
        let longest = u64::from(self.profiles.lockout().seconds) * 1000;
        self.locked = locked
            .parse::<u64>()
            .ok()
            .filter(|left| *left > 0)
            .map(|left| left.min(longest));
        match self.locked {
            Some(left) => vec![Output::Event(Event::SwitchingLocked {
                seconds: left.div_ceil(1000) as u32,
            })],
            None => Vec::new(),
        }
    }

    /// Makes the switcher and the screens of PINs that surfaces show or may come back to again, for the profiles as
    /// they are now: a PIN whose profile no longer has one, or can no longer be chosen, is gone, and so is its entry.
    fn remake_profile_screens(&mut self, profiles: &Profiles) {
        let made: Vec<ScreenId> = self.navigation.made().cloned().collect();
        for id in made {
            match &id {
                ScreenId::Profiles => {
                    let screen = switcher_screen(profiles, &self.household_slots);
                    self.navigation.remake(&id, Some(screen));
                }
                ScreenId::Pin(profile) => {
                    let chosen = profiles.get(profile).filter(|chosen| chosen.pin);
                    let shown = match (self.pin.as_ref()).filter(|entry| entry.profile == *profile)
                    {
                        Some(entry) if entry.wrong => PinShown::Wrong,
                        // The digits are taken for the check that runs.
                        Some(entry) if entry.checking.is_some() => {
                            PinShown::Entered(profile::PIN_DIGITS)
                        }
                        Some(entry) => PinShown::Entered(entry.digits.len()),
                        None => PinShown::Entered(0),
                    };
                    let screen =
                        chosen.map(|chosen| pin_screen(chosen, shown, &self.household_slots));
                    if screen.is_none()
                        && self
                            .pin
                            .as_ref()
                            .is_some_and(|entry| entry.profile == *profile)
                    {
                        self.pin = None;
                    }
                    self.navigation.remake(&id, screen);
                }
                ScreenId::Library(_) | ScreenId::Children(_) => {}
            }
        }
    }

    /// The source listed the entries of a container a press entered.
    fn listed(&mut self, surface: SurfaceId, item: ItemId, entries: Vec<Item>) -> Vec<Output> {
        let Some(entering) = self
            .entering
            .remove(&surface)
            .filter(|entering| entering.item == item)
        else {
            return Vec::new();
        };
        if self.navigation.at(surface) != entering.at {
            return Vec::new();
        }
        self.playback.learn(&entries);
        let from = entering.from;
        self.lists.insert(item, List { entries, from });
        let outputs = match self.list_screen(item) {
            Some(screen) => (self.navigation).open(surface, ScreenId::Children(item), screen),
            // The container left the configuration while its source answered: the press led nowhere, as if the
            // source had not listed it.
            None => {
                if self.navigation.at(surface) == entering.at {
                    self.navigation.refuse(surface, entering.key);
                }
                vec![Output::Event(Event::EntriesNotListed { surface, item })]
            }
        };
        self.forget_lists();
        outputs
    }

    /// Whether a press on `surface` entered the container `item` and waits for its entries.
    pub fn awaits_entries(&self, surface: SurfaceId, item: ItemId) -> bool {
        (self.entering.get(&surface)).is_some_and(|entering| entering.item == item)
    }

    /// The source did not list the entries of a container a press entered.
    fn not_listed(&mut self, surface: SurfaceId, item: ItemId) -> Vec<Output> {
        let Some(entering) = self
            .entering
            .remove(&surface)
            .filter(|entering| entering.item == item)
        else {
            return Vec::new();
        };
        if self.navigation.at(surface) == entering.at {
            self.navigation.refuse(surface, entering.key);
        }
        vec![Output::Event(Event::EntriesNotListed { surface, item })]
    }

    /// The output did not pause or go on as a press asked: the key is marked as refused, if the surface still shows
    /// it where it was.
    fn not_toggled(&mut self, output: ConfigKey) -> Vec<Output> {
        match self.toggled.take() {
            Some(Toggled {
                surface, key, at, ..
            }) => {
                if self.navigation.at(surface) == at {
                    self.navigation.refuse(surface, key);
                }
                vec![Output::Event(Event::PlayPauseRefused { surface, output })]
            }
            None => Vec::new(),
        }
    }

    /// Takes one input and returns what follows from it: first the events, then the tiles that changed, then
    /// the other effects. Tiles come before the rest because they are the feedback for a press.
    pub fn step(&mut self, input: Input) -> Vec<Output> {
        let outputs = match input {
            Input::SurfaceAttached {
                surface,
                grid,
                name,
            } => {
                let mut outputs = self.navigation.attach(surface, grid, name);
                outputs.extend(self.lights.attach(surface));
                outputs
            }
            Input::SurfaceDetached { surface } => {
                self.entering.remove(&surface);
                if self
                    .toggled
                    .as_ref()
                    .is_some_and(|toggled| toggled.surface == surface)
                {
                    self.toggled = None;
                }
                self.lights.detach(surface);
                let outputs = self.navigation.detach(surface);
                self.forget_lists();
                outputs
            }
            Input::KeyPressed { surface, key } => {
                // Any input on a surface is someone at the station, also a press that only wakes it.
                self.idle = 0;
                match self.lights.press(surface) {
                    // The press woke the surface; whoever pressed could not see what the key was.
                    Some(woke) => woke,
                    None => self.press(surface, key),
                }
            }
            Input::KeyChosen { surface, key } => {
                self.idle = 0;
                // Whoever chose saw the screen: the surface wakes and the key does what it says.
                let mut outputs = self.lights.press(surface).unwrap_or_default();
                outputs.extend(self.press(surface, key));
                outputs
            }
            Input::BrightnessNotSet { surface } => self.lights.cannot_dim(surface),
            Input::SwitchProfile { profile } => self.switch_profile(profile, Switch::Asked),
            Input::Restored {
                collection,
                records,
            } => match collection.as_str() {
                PIN => self.restore_lockout(&records),
                progress::COLLECTION => {
                    let unread = self.progresses.restore(records);
                    (unread.into_iter())
                        .map(|key| {
                            Output::Event(Event::StateNotRead {
                                collection: collection.clone(),
                                key,
                            })
                        })
                        .collect()
                }
                _ => Vec::new(),
            },
            Input::PositionChanged {
                output,
                play,
                elapsed_ms,
                duration_ms,
            } => {
                (self.playback).position_changed(&output, play, elapsed_ms, duration_ms);
                Vec::new()
            }
            Input::ShuttingDown => {
                self.playback.shut_down();
                Vec::new()
            }
            Input::StoreFailed { reason } => vec![Output::Event(Event::StateNotKept { reason })],
            Input::PinChecked {
                profile,
                outcome,
                check,
            } => self.pin_checked(profile, outcome, check),
            Input::EntriesListed {
                surface,
                item,
                entries,
            } => self.listed(surface, item, entries),
            Input::EntriesNotListed { surface, item } => self.not_listed(surface, item),
            Input::TimePassed { millis } => {
                // A profile that stays while its own session plays does not count that time (F-PRF-12).
                match self.held() {
                    true => self.idle = 0,
                    false => self.idle = self.idle.saturating_add(u64::from(millis)),
                }
                let mut outputs = match self.returns_after() {
                    Some(after) if self.idle >= after => {
                        let default = self.profiles.default_profile().key.clone();
                        self.switch_profile(default, Switch::Returned)
                    }
                    _ => Vec::new(),
                };
                if let Some(left) = self.locked {
                    match left.checked_sub(u64::from(millis)).filter(|left| *left > 0) {
                        Some(left) => self.locked = Some(left),
                        None => {
                            self.locked = None;
                            outputs.push(Output::Event(Event::SwitchingUnlocked));
                            // Or a lock that is over would come back with a restart (found by the review of A3).
                            self.keep_lockout();
                        }
                    }
                }
                outputs.extend(self.lights.pass(millis));
                outputs.extend(self.playback.pass(millis));
                outputs.extend(self.volumes.pass(millis));
                if let Some(toggled) = self.toggled.as_mut() {
                    toggled.waited = toggled.waited.saturating_add(u64::from(millis));
                    if toggled.waited >= TOGGLE_ANSWER.as_millis() as u64 {
                        let output = self.playback.default_output().clone();
                        outputs.push(Output::Event(Event::PlayPauseUnanswered {
                            output: output.clone(),
                        }));
                        outputs.extend(self.not_toggled(output));
                    }
                }
                outputs
            }
            Input::SetupChanged { setup } => {
                let setup = *setup;
                let returned_after = self.returns_after();
                // The active profile stays while it can still be chosen; otherwise the station goes back to its
                // default, as a switch would.
                let profile = match setup.profiles.get(&self.active) {
                    Some(profile) => profile.clone(),
                    None => setup.profiles.default_profile().clone(),
                };
                let switched = profile.key != self.active;
                let shown = shown(&setup.screens, &setup.behaviours, &profile.key);
                let keys = switched || self.navigation.differs(&shown, &profile.home);
                let output = setup.default_output != *self.playback.default_output();
                // A press on play and pause waits for its answer while the keys and the output are as they were:
                // items that only their sources changed, as the node finds every minute (D20), leave it.
                if keys || output {
                    self.toggled = None;
                }
                // The mark of a refused press goes when what a key means or plays may be something else now.
                let marks = !keys && !output && self.playback.has_items(&setup.items);
                let mut outputs = Vec::new();
                if switched {
                    let from = core::mem::replace(&mut self.active, profile.key.clone());
                    self.idle = 0;
                    outputs.push(Output::Event(Event::ProfileSwitched {
                        profile: profile.key.clone(),
                        from,
                        why: Switch::Unselectable,
                    }));
                }
                // Every surface goes home first, so that the new screens find it there: settling it then moves it
                // nowhere, and it is told once where it is.
                if switched {
                    outputs.extend(self.navigation.restart(profile.home.clone()));
                }
                // The lists are made again with the new items, behaviours and template before the surfaces are settled
                // on them, so that a list that is shorter now leaves a surface on a page it has, and one whose
                // container is gone is left as a screen that is gone.
                self.behaviours = setup.behaviours;
                self.household_slots = setup.household_slots;
                self.progresses.rule = setup.finished_rule;
                self.playback
                    .set(setup.items, setup.default_output, setup.transformers);
                self.remake_lists();
                self.remake_profile_screens(&setup.profiles);
                outputs.extend(self.navigation.set(shown, profile.home.clone(), marks));
                self.forget_lists();
                self.screens = setup.screens;
                outputs.extend(self.lights.set(setup.light));
                self.volumes.set_ceiling(profile.volume_ceiling);
                self.profiles = setup.profiles;
                outputs.extend(self.settle_lockout());
                // A return that the change brought, or changed, counts from the change: time that went by while
                // the station could not return does not send it back at once (found by the review of A2).
                if self.returns_after() != returned_after {
                    self.idle = 0;
                }
                outputs
            }
            Input::OutputAttached { output, accepts } => {
                self.volumes.attach(output.clone());
                self.playback.attach(output, accepts)
            }
            Input::OutputDetached { output } => {
                self.volumes.detach(&output);
                self.playback.detach(&output)
            }
            Input::VolumeChanged { output, percent } => self.volumes.reported(&output, percent),
            Input::VolumeNotSet { output } => self.volumes.not_set(&output),
            Input::PlayPauseNotDone { output } => self.not_toggled(output),
            Input::OutputDeclared { output, accepts } => self.playback.declare(&output, accepts),
            Input::StopRequested { output } => self.playback.stop(output),
            Input::TransportChanged {
                output,
                play,
                state,
            } => {
                // What came of a press on play and pause: the state asked for, the one it had, which is a refusal
                // the output could only say this way, or the end of what played.
                let mut outputs = Vec::new();
                if let Some(toggled) = self.toggled.clone()
                    && output == *self.playback.default_output()
                    && toggled.play == Some(play)
                {
                    match state {
                        // Going on may take a while, as a station that is opened again does: it is under way.
                        Transport::Transitioning if toggled.wanted == Transport::Playing => {
                            self.toggled = None
                        }
                        Transport::Transitioning => {}
                        state if state == toggled.wanted => self.toggled = None,
                        Transport::Stopped => self.toggled = None,
                        _ => outputs = self.not_toggled(output.clone()),
                    }
                }
                outputs.extend(self.playback.transport_changed(output, play, state));
                outputs
            }
        };
        let (events, effects): (Vec<Output>, Vec<Output>) = outputs
            .into_iter()
            .partition(|output| matches!(output, Output::Event(_)));
        // Where sessions are in their items goes to their owners' progress, and is kept with the step.
        for note in self.playback.take_notes() {
            let written = self.progresses.record(
                &note.owner,
                note.item,
                note.position_ms,
                note.duration_ms,
                note.left,
                note.ended,
                note.from_ms,
            );
            if let Some(write) = written {
                self.keep(write);
            }
        }
        // An item that came to its end is followed by the next of its queue, from where its owner left that one.
        let (mut events, mut effects) = (events, effects);
        if let Some(following) = self.playback.take_following() {
            let item = following.queue.item();
            let start_ms = self.progresses.start(&following.owner, item);
            let played = (self.playback).play(
                following.surface,
                item,
                None,
                &following.owner,
                start_ms,
                Some(following.queue),
            );
            for output in played {
                match output {
                    Output::Event(_) => events.push(output),
                    _ => effects.push(output),
                }
            }
        }
        let profile = (self.profiles.get(&self.active)).unwrap_or(self.profiles.default_profile());
        let tiles = self.navigation.refresh(
            &self.playback,
            &self.profiles,
            profile,
            &self.behaviours,
            &self.progresses,
        );
        // What the step asked to keep goes last, as one batch, after what anyone sees or hears.
        let kept = (!self.pending.is_empty()).then(|| {
            Output::Effect(Effect::Store {
                batch: core::mem::take(&mut self.pending),
            })
        });
        events
            .into_iter()
            .chain(tiles)
            .chain(effects)
            .chain(kept)
            .collect()
    }

    /// Asks the store to keep this write with the others of the step.
    fn keep(&mut self, write: storage::Write) {
        self.pending.push(write);
    }
}

/// A PIN being entered.
#[derive(Debug, Clone)]
struct PinEntry {
    profile: ConfigKey,
    /// The surface the last digit was entered on.
    surface: SurfaceId,
    digits: String,
    /// The number of the check the host runs on it now, if one runs.
    checking: Option<u32>,
    /// Whether the last PIN entered for it was wrong, which its screen says until the next digit.
    wrong: bool,
}

/// What the screen of a PIN shows above its digits.
#[derive(Debug, Clone, Copy)]
enum PinShown {
    /// How many digits are entered.
    Entered(usize),
    /// The last PIN was wrong, and none is entered.
    Wrong,
}

/// "Back" first, for the switcher and the digits of a PIN, whatever the household's template has: its slot of "back"
/// may not be on a small grid, and these screens must not hold a surface that cannot leave them without a PIN (found
/// by the review of A3).
fn back() -> Placement {
    Placement {
        key: "back".parse().expect("a valid key"),
        order: 0,
        label: String::new(),
        icon: None,
        target: Some(Target::Action(Action::Back)),
    }
}

/// The screen of the station's selectable profiles, each a key named and drawn as its profile that switches to it,
/// with the household's template (F-PRF-2).
fn switcher_screen(profiles: &Profiles, slots: &[Slot]) -> Screen {
    let keys = (profiles.selectable().iter().enumerate()).map(|(order, profile)| Placement {
        key: format!("profile-{order}").parse().expect("a valid key"),
        order: order as i32 + 1,
        label: profile.name.clone(),
        icon: profile.icon.clone(),
        target: Some(Target::Profile(profile.key.clone())),
    });
    let placements = [back()].into_iter().chain(keys);
    Screen::new(
        "profiles".parse().expect("a valid key"),
        "Profiles",
        placements,
    )
    .expect("the keys of the switcher are distinct")
    .with_slots(slots.iter().cloned())
}

/// The screen that asks for the PIN of `profile`: under the profile's name, what is entered so far and then the
/// digits from 1 to 9 and 0, laid out by the household's template for the surface's grid and paged where the grid
/// is small (F-PRF-10).
fn pin_screen(profile: &Profile, shown: PinShown, slots: &[Slot]) -> Screen {
    let entered = match shown {
        PinShown::Entered(entered) => {
            let entered = entered.min(profile::PIN_DIGITS);
            let mut dots = "●".repeat(entered);
            dots.push_str(&"○".repeat(profile::PIN_DIGITS - entered));
            dots
        }
        PinShown::Wrong => String::from("✕"),
    };
    let progress = Placement {
        key: "entered".parse().expect("a valid key"),
        order: 1,
        label: entered,
        icon: profile.icon.clone(),
        target: None,
    };
    let digits = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 0]
        .into_iter()
        .enumerate()
        .map(|(order, digit)| Placement {
            key: format!("digit-{digit}").parse().expect("a valid key"),
            order: order as i32 + 2,
            label: format!("{digit}"),
            icon: None,
            target: Some(Target::Action(Action::Digit { digit })),
        });
    let placements = [back()].into_iter().chain([progress]).chain(digits);
    Screen::new(
        "pin".parse().expect("a valid key"),
        profile.name.clone(),
        placements,
    )
    .expect("the keys of a PIN's screen are distinct")
    .with_slots(slots.iter().cloned())
}

/// The collections the core keeps across a restart: the host reads each one whole when the core is created and gives
/// it with [`Input::Restored`]. Journals are not read at the start; history is read where it is shown.
pub const RESTORED: &[&str] = &[PIN, progress::COLLECTION];

/// The collection of what wrong PINs did: the record [`LOCKOUT`], the count of wrong PINs in a row and the time the
/// lock they set still has, in milliseconds, as `2:` or `0:300000`.
const PIN: &str = "pin";
const LOCKOUT: &str = "lockout";

/// The screens as `profile` sees them: without the placements of items hidden for it (`core.hidden`, F-SRC-6).
fn shown(
    screens: &BTreeMap<ConfigKey, Screen>,
    behaviours: &Behaviours,
    profile: &ConfigKey,
) -> BTreeMap<ConfigKey, Screen> {
    let hidden = |screen: &ConfigKey, placement: &Placement| {
        placement.item().is_some_and(|item| {
            let context = Context {
                profile: Some(profile),
                item_type: None,
                screen: Some(screen),
                placement: Some(&placement.key),
                item: Some(item),
            };
            behaviours.value(HIDDEN, &context) == Some(&Value::Boolean(true))
        })
    };
    (screens.iter())
        .map(|(key, screen)| {
            let any = (screen.placements().iter()).any(|placement| hidden(key, placement));
            let shown = match any {
                true => screen.without(|placement| hidden(key, placement)),
                false => screen.clone(),
            };
            (key.clone(), shown)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use profile::{Profile, Profiles};

    fn core() -> Core {
        let home: ConfigKey = "home".parse().unwrap();
        Core::new(Setup {
            screens: BTreeMap::from([(
                home.clone(),
                Screen::new(home.clone(), "Home", []).unwrap(),
            )]),
            profiles: Profiles::one(Profile::new("family".parse().unwrap(), "Family", home)),
            items: Vec::new(),
            default_output: "speaker".parse().unwrap(),
            transformers: Vec::new(),
            light: None,
            behaviours: Default::default(),
            household_slots: Vec::new(),
            finished_rule: Default::default(),
        })
    }

    fn put(key: &str) -> storage::Write {
        storage::Write::Put {
            collection: "test".into(),
            key: key.into(),
            value: vec![1],
        }
    }

    #[test]
    fn what_a_step_keeps_is_one_batch_at_its_end() {
        let mut core = core();
        core.keep(put("a"));
        core.keep(put("b"));

        let outputs = core.step(Input::TimePassed { millis: 0 });

        assert_eq!(
            outputs.last(),
            Some(&Output::Effect(Effect::Store {
                batch: vec![put("a"), put("b")],
            }))
        );
        // Kept once: the next step asks for nothing.
        assert_eq!(core.step(Input::TimePassed { millis: 0 }), []);
    }

    #[test]
    fn a_store_that_failed_is_said_and_restored_records_of_no_kept_collection_are_passed_over() {
        let mut core = core();
        assert_eq!(
            core.step(Input::StoreFailed {
                reason: "disk full".into()
            }),
            [Output::Event(Event::StateNotKept {
                reason: "disk full".into()
            })]
        );
        let records = vec![storage::Record {
            key: "a".into(),
            value: vec![1],
        }];
        assert_eq!(
            core.step(Input::Restored {
                collection: "unknown".into(),
                records,
            }),
            []
        );
    }
}
