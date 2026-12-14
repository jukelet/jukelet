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

pub mod announce;
pub mod behaviour;
pub mod collection;
pub mod config;
pub mod counter;
pub mod favourite;
pub mod gesture;
pub mod history;
pub mod identifiers;
pub mod letters;
pub mod light;
pub mod message;
pub mod mode;
mod navigation;
pub mod notice;
mod playback;
pub mod profile;
pub mod progress;
pub mod request;
pub mod rule_log;
pub mod rules;
pub mod schedule;
pub mod series;
pub mod speech;
pub mod storage;
pub mod time;
pub(crate) mod timer;
pub mod tree;
mod volume;

pub use gesture::{Gesture, Timings};
pub use navigation::{HISTORY, REMEMBERED};
pub use notice::Notice;
pub use playback::{FAILED_SHOWN, STARTING_TIMEOUT, STOPS_AFTER_END, SessionState};
pub use volume::{LOUDEST, VOLUME_ANSWER, VolumeRefusal};

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use behaviour::{
    ARTIST, BY_TITLE, Behaviours, CONTAINER, Context, FAVOURITE_TO_ACCOUNT, GROUP, GROUPED, HIDDEN,
    LABEL, LETTER_GROUPS, LONG_PRESS, NARROW, NEXT, NEXTS, NONE, ON_ENTER, PLAY, PLAY_AND_LIST,
    Place, RESUME, RESUMES, SERIES, SERIES_MODE, SHUFFLE, SORT, SPEAK_NAME, Value,
};
use gesture::{Formed, Keys};
use jukelet_domain::id::{ConfigKey, ItemId, NodeId, RecordId, RecordKind, Slug};
use jukelet_domain::item::{Item, ItemType};
use jukelet_domain::layout::{Cell, Grid};
use jukelet_domain::playback::{Accepts, Form, NotPlayable, Plan, Transformer};
use jukelet_domain::screen::{
    Action, Command, Left, Placement, Replay, Screen, ScreenId, Search, Slot, SlotContent, Target,
};
use jukelet_domain::tile::{Icon, Tile};
use jukelet_domain::tree::{Node, NodeAt};
use light::{Light, Lights};
use navigation::{Navigation, Pressed};
use playback::{Awaited, Following, Origin, PREVIOUS_RESTARTS, Playback, Queue, Toggle, Whose};
use profile::{Profile, Profiles};
use volume::Volumes;

/// What a node is set up with. The configuration is read into this by the host. A core is created from one,
/// and is given another when the configuration changes ([`Input::SetupChanged`]).
///
/// The default is a household with nothing set up: no station, profile, screen, item, transformer, series, collection,
/// tree, mode, rule or account of an output, no behaviour known, the household's profile that the core makes, and the
/// times of the keys and the rule of when an item is finished that a household has when it sets none. A core made from
/// it starts and refuses every surface, as it has no station. A configuration always has a station, so none is read
/// into the default as it is; a setup made in code names the fields it needs and takes the rest from the default, so
/// that a field added here changes only the setups that set it. The host names every field, so that a new one is read
/// from the configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    /// The library screens, by key. Every screen that a placement opens is among them, and so is `home`; the
    /// configuration's validation sees to it. A reference to a screen that is not there leads nowhere.
    pub screens: BTreeMap<ConfigKey, Screen>,
    /// The stations of the node (ADR 0013), each with a key and an output of its own, so that one station's profile,
    /// volume ceiling and presses act on its output alone; a surface is attached to one of them
    /// ([`Input::SurfaceAttached`]). A configuration has at least one; its validation sees to it.
    pub stations: Vec<StationSetup>,
    /// Every profile of the household, offered on a station or not, by key (F-SES-1, F-SES-9): whom a session may
    /// belong to. A configuration's stations offer only profiles among them; a profile that a station offers and that
    /// is not here is taken as one of the household's too, so that a setup made in code need not name it twice.
    pub profiles: BTreeMap<ConfigKey, Profile>,
    /// The household's profile, which owns what plays when nobody names a profile for it (F-SES-9, ADR 0014): the one
    /// of `profiles` that the household names; with none, the profile keyed [`profile::HOUSEHOLD`] if there is one,
    /// of `profiles` or offered on a station, and otherwise the one the core makes ([`Profile::household`]). A key
    /// that is no profile of the household's counts as none.
    pub household_profile: Option<ConfigKey>,
    /// The items that placements may refer to.
    pub items: Vec<Item>,
    /// The transformers this node runs, in its order of preference (ADR 0015).
    pub transformers: Vec<Transformer>,
    /// The behaviours and the values the configuration sets (ADR 0010). The active profile sees the items with the
    /// names and icons they give, and does not see the items hidden for it: their placements are left out of their
    /// screens (F-SRC-6).
    pub behaviours: Behaviours,
    /// The slots of the household's layout template, which the screens the core makes have: the list of a container's
    /// entries. Without them, such a list has "back" as its first key.
    pub household_slots: Vec<Slot>,
    /// When an item counts as finished (F-PRG-4).
    pub finished_rule: progress::FinishedRule,
    /// How long a key is held for a long press, and how soon a second press makes a double one (D27, D59).
    pub gestures: Timings,
    /// The series, made by their recipes from what the host lists ([`Effect::ListSeries`]).
    pub series: Vec<series::SeriesSetup>,
    /// The collections (F-COL-1), each an item with entries that placements may refer to.
    pub collections: Vec<collection::CollectionSetup>,
    /// The household's rules (ADR 0009): the restrictions every command is checked against.
    pub rules: rules::Rules,
    /// The trees of the configuration (F-EXP-3), which placements explore as they explore a source's tree (D115).
    pub trees: Vec<tree::TreeSetup>,
    /// The modes (F-PRF-13, D157), which rules and the API start on a station.
    pub modes: Vec<mode::Mode>,
    /// The scenes by their keys (F-ACT-5): the actions of each one's steps, which the API runs on a station
    /// ([`Input::RunScene`]).
    pub scenes: BTreeMap<ConfigKey, Vec<rules::Action>>,
    /// For each output instance that names any, the account at a source's service that its devices play the source's
    /// items with where they play the service with an account of their own (F-OUT-6, contract 0.15): by the instance,
    /// then by the source. Without one, the account the configuration gives the source for nobody in particular.
    pub output_accounts: BTreeMap<ConfigKey, BTreeMap<ConfigKey, Slug>>,
}

/// What a station is set up with: a place in the home with its surfaces, its output and the profiles that listen there
/// (ADR 0013, F-CS-9). Each station has its own active profile, navigation, light, volume ceiling and PIN lockout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationSetup {
    pub key: ConfigKey,
    /// The profiles of the station. The active one names the screen every surface of the station starts on and goes
    /// to with "home", and the ceiling of its volume keys. Every screen a profile names as its home is among the
    /// setup's `screens`; the configuration's validation sees to it.
    pub profiles: Profiles,
    /// The output that the station's presses play on and whose volume its keys set. No two stations share one (D84).
    pub output: ConfigKey,
    /// How bright the station's surfaces are and whether they dim (F-CS-6). Nothing leaves them as they are.
    pub light: Option<Light>,
}

impl StationSetup {
    /// The station `key` with these profiles, playing on `output`, and with the default of everything else: its
    /// surfaces left as bright as they are.
    ///
    /// A station has no default of its own, as no key, profile or output stands for none: the household names them.
    /// A setup that sets nothing else of a station builds it with this, or takes the rest from it by a struct update,
    /// so that a field added to a station changes only the setups that set it.
    pub fn new(key: ConfigKey, profiles: Profiles, output: ConfigKey) -> Self {
        Self {
            key,
            profiles,
            output,
            light: None,
        }
    }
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
    /// The surface whose press asked for what it plays now, as "next" does, which a queue that goes on by itself keeps;
    /// none when a rule's action asked for it (D101). Who or what started the session is its `origin`.
    pub surface: Option<SurfaceId>,
    /// Who or what started the session (ADR 0014). It stays while the session goes on through its queue, "next",
    /// "previous", "oops" and going on with what was paused.
    pub origin: SessionOrigin,
    /// The account of each source, by the source, that the session streams the source's items with: the one its owner
    /// heard the first of them with when the session played it, which every later request of the session for the
    /// source's items names, whatever a mode or the profile's values say by then (ADR 0014, F-SRC-10). A source without
    /// accounts is not here.
    pub accounts: BTreeMap<ConfigKey, Slug>,
}

/// Who or what started a session (ADR 0014, F-SES-9): the origin of its first request, which the restrictions of that
/// request were checked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionOrigin {
    /// A press on a surface of the station.
    Station {
        station: ConfigKey,
        surface: SurfaceId,
    },
    /// A user of the remote, by the name the node knows the user by; none for whoever uses the API on the machine the
    /// node runs on.
    User { user: Option<String> },
    /// A scene that a user of the remote, named as in `User`, ran on the station (`scene.run`). The station acts, as at
    /// a press of one of its keys (ADR 0013): its active profile owns what the scene plays, and that profile's rules
    /// hold the session.
    Scene {
        station: ConfigKey,
        scene: ConfigKey,
        user: Option<String>,
    },
    /// A call of the API on the station's output by a user of the remote, named as in `User` (`playback.play`, and
    /// `playback.resume` where it plays again what the output let go of). The station acts, as at a press of one of its
    /// keys (ADR 0013): its active profile owns what plays, and that profile's rules hold the session.
    Call {
        station: ConfigKey,
        user: Option<String>,
    },
    /// The action of a rule.
    Rule { rule: ConfigKey },
}

/// Several stations play on an output, and none of them started what plays there: a call of the API on the output
/// would not say for which station's active profile it acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeveralStations;

/// A user of the remote, who acts in a command of playback (ADR 0013): only the rules of the output and of the household
/// bind it (F-SES-2), and what it plays belongs to its acting profile, or without one to the household's profile
/// (F-SES-9, ADR 0014). The host decides who a caller acts as, and checks that it may control playback, before it asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct User {
    /// The name the node knows the user by; none for whoever uses the API on the machine the node runs on.
    pub name: Option<String>,
    /// The profile the user acts as; none for the household's profile. A profile the household does not have, as one
    /// that the configuration has just lost, is taken for none.
    pub profile: Option<ConfigKey>,
}

/// Whose restrictions bind a command on a station or on its output, and whose counts their conditions compare
/// (F-SES-2): see [`rules::Acting`].
#[derive(Debug, Clone, Copy)]
enum Bound<'a> {
    /// The profile active on the station, as a press or a rule's action acts for it, or the owner of a queue that
    /// goes on by itself.
    Profile(&'a ConfigKey),
    /// A user of the remote, the owner of whose play is this profile.
    User(&'a ConfigKey),
}

impl<'a> From<&'a ConfigKey> for Bound<'a> {
    fn from(profile: &'a ConfigKey) -> Self {
        Bound::Profile(profile)
    }
}

/// A gesture on a key, as the core took it: what the host's log says of a press (NF-OBS-2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyAct {
    pub surface: SurfaceId,
    /// The key, counted from 0 along the rows.
    pub key: usize,
    /// The gesture as the key's movements formed it.
    pub gesture: Gesture,
    /// What the key did for it.
    pub taken: Taken,
    /// The label the key showed when it was pressed, if it showed one.
    pub label: Option<String>,
    /// The item the key stood for, if it stood for one.
    pub item: Option<ItemId>,
    /// Whether the key was one of a PIN's screen (F-PRF-10). Its label and its place tell the digit, so the log
    /// says neither; `label` and `item` are then none.
    pub pin: bool,
}

/// What a key did for a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// What it binds for this gesture, or, where it binds nothing for it, what a press does (D57, D60).
    As(Gesture),
    /// A long press that opened the menu of the key's item (D170).
    Menu,
    /// A long press that said the key's name (F-ACT-9).
    Name,
    /// A long press that did nothing, as `core.gesture.long-press` says.
    Nothing,
    /// Nothing: the surface showed something else by the time the gesture was formed or chosen, so what the key stood
    /// for when it went down is not there to act on. Its label and item are none, as what the key shows now is not
    /// what was pressed.
    Dropped,
    /// A gesture on a notice, which leaves it on the surface and does nothing else.
    Notice,
}

/// What the core is told: a command to carry out or an event that happened outside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A surface with this key grid is ready to show tiles. `name` is what the host calls the surface, such as
    /// its plugin instance and its serial number, and stays the same when it is unplugged and plugged in again,
    /// whereas the handle need not. A surface that attaches under the name of one that left comes back to the
    /// screen, page and history that one left with (S-26); the last [`REMEMBERED`] surfaces that left are
    /// remembered. Another starts on the first page of the home screen. The surface belongs to `station`, one of the
    /// setup's; a surface of a station the setup does not have is refused ([`Event::SurfaceRefused`]).
    SurfaceAttached {
        surface: SurfaceId,
        grid: Grid,
        name: String,
        station: ConfigKey,
    },
    /// The surface is gone, for example unplugged. Where it was is remembered under its name.
    SurfaceDetached { surface: SurfaceId },
    /// A key went down on the device. Keys are counted along the rows from the top left, as in [`Grid::position`].
    /// On a dimmed surface the press only wakes it, and its release does nothing. What the press is, a press, a long
    /// press or a double press, is known when the key comes up or when time passes ([`gesture`]).
    KeyDown { surface: SurfaceId, key: usize },
    /// A key came up on the device. A release whose press the core did not see is a press.
    KeyUp { surface: SurfaceId, key: usize },
    /// A key went down and came up again at once: [`Input::KeyDown`] and [`Input::KeyUp`] in one.
    KeyPressed { surface: SurfaceId, key: usize },
    /// A key was chosen with this gesture by someone who sees the surface's screen somewhere else, as a client of the
    /// API does. It does what the key does for the gesture, at once, also on a dimmed surface, which it wakes. A
    /// double press on a key without one does what a press does, once (D60). Being nobody at the station's devices, it
    /// does to a fade and a sleep timer what [`Input::SetVolume`] does first, not what a press does.
    KeyChosen {
        surface: SurfaceId,
        key: usize,
        gesture: Gesture,
    },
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
    /// The output, attached, makes announcements heard in these ways (contract 0.7); one that has not said has none.
    OutputAnnounces {
        output: ConfigKey,
        strategies: announce::Strategies,
    },
    /// Make an announcement heard on an output (ADR 0021): see [`announce`].
    Announce { request: announce::Request },
    /// A user of the remote asked for `item` to play on `output` (ADR 0013). It takes over what plays there, as a press
    /// does, and is refused as a press is by a rule that denies it, now only the output's and the household's (F-SES-2).
    /// What it plays belongs to the user's acting profile, or to the household's profile (F-SES-9): it starts where
    /// that profile left it as `core.resume` says, streams with that profile's account (F-SRC-10), counts for it
    /// and goes into its history. While it plays, a limit's overrun holds it only where a rule of the output or the
    /// household denies it. An output that no station plays on refuses it as one that is not attached.
    PlayRequested {
        output: ConfigKey,
        item: ItemId,
        user: User,
    },
    /// A user of the remote asked for the output to stop what it plays. Stopping always works (invariant 4), whoever
    /// asks.
    StopRequested { output: ConfigKey, user: User },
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
    /// The output says what it plays within a request, as the song a radio station names in its stream (F-ACT-8):
    /// "what's this song?" says it. Each is none when it says none.
    MetadataChanged {
        output: ConfigKey,
        play: PlayId,
        title: Option<String>,
        artist: Option<String>,
    },
    /// The output says what it plays that Jukelet did not start, or none when that is over (contract 0.12, F-SES-8).
    ForeignChanged {
        output: ConfigKey,
        playing: Option<Foreign>,
    },
    /// The node is about to stop: where every session is in its item is kept, as a pause would keep it (ADR 0012).
    ShuttingDown,
    /// Sets a profile's count of a counter to 0 for today, as a user who allows one more does (D108). The host checks
    /// that the counter exists; one that does not changes nothing.
    ResetCounter { profile: ConfigKey, counter: Slug },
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
    /// What sources said of some items of the setup now, or that they do not have them (`gone`): the setup's items as
    /// they were, with these in place of what was known of them, and without those gone. Only what sources say
    /// changes: the screens, the stations, their lists and the marks of refused presses are as they were. The host
    /// hands what it learns of the items in sight this way, so that what a description costs does not grow with the
    /// number of items the household placed.
    ItemsDescribed { items: Vec<Item>, gone: Vec<ItemId> },
    /// What the host learnt of `item`, which a press on `surface` asked for with [`Effect::DescribeItem`], has been
    /// handed with [`Input::ItemsDescribed`] or could not be had: the press goes on as if it had come now, if the
    /// surface still shows what it showed at the press. If the item is still not known it is refused, for the reason
    /// `refused` gives when its source could not be asked or could not answer (its service away or asking to wait,
    /// [`Refusal::Offline`]; an account to sign in, [`Refusal::AuthorisationNeeded`]), as a press on an item the node
    /// knows would be, and as one on an item the node does not know when its source said it does not have it.
    ItemDescribed {
        surface: SurfaceId,
        item: ItemId,
        refused: Option<Refusal>,
    },
    /// What the host learnt of `item`, the entry a queue on `output` goes on to, which the core asked for with
    /// [`Effect::DescribeNext`], has been handed with [`Input::ItemsDescribed`] or could not be had. The queue goes on:
    /// with the entry if it plays there, past it if it is a container, does not play on the output or is still not
    /// known while `refused` is none (its source said it does not have it), and it ends there with the reason
    /// `refused` gives when its source could not be asked or could not answer. Nothing if the output plays something
    /// else by now.
    NextDescribed {
        output: ConfigKey,
        item: ItemId,
        refused: Option<Refusal>,
    },
    /// Start a mode on a station, in place of the one active there, as a rule's `mode.start` does (D158). A station or
    /// a mode the setup does not have changes nothing.
    StartMode {
        station: ConfigKey,
        mode: ConfigKey,
        end: rules::ModeEnd,
    },
    /// End the mode active on a station, as a rule's `mode.stop` does; nothing if none is.
    StopMode { station: ConfigKey },
    /// A user of the remote asked for the volume of `output` (`playback.set-volume`): it is set as a `volume.set` key
    /// of the station that plays on the output sets it, within that station's ceiling. First a fade that yields to a
    /// press ends, and a sleep timer whose stop it was counts again from now; a sleep timer that counts goes on as it
    /// was, as it counts the time since someone was at the station's devices (F-RULE-2). An output on which no station
    /// plays changes nothing ([`Event::VolumeRefused`]).
    SetVolume { output: ConfigKey, percent: u8 },
    /// A user of the remote asked for a scene to run on `station` (`scene.run`): its steps run as a key of the station
    /// that runs the scene runs them, refused as a whole if one would be ([`Event::SceneRefused`]), after what
    /// [`Input::SetVolume`] does first to a fade and a sleep timer. What it plays belongs to the station's active
    /// profile, whose rules hold it as they hold what a key plays, in a session that names the scene and the user
    /// ([`SessionOrigin::Scene`]): by the name the node knows the user by, none for whoever asks without one.
    RunScene {
        station: ConfigKey,
        scene: ConfigKey,
        user: Option<String>,
    },
    /// A user of the remote asked for `item` to play on `output` as a key of the station that plays there plays it
    /// (`playback.play`): for the station's active profile, which owns what plays and whose rules hold it, refused as
    /// that key's press is. Only an item a key of the station's screens stands for plays, as the profile sees them
    /// ([`Core::offers`]); it plays alone, without the queue of a list. What a call does first is done first, after
    /// what [`Input::SetVolume`] does to a fade and a sleep timer, and only if the play is not refused. An output on
    /// which no station plays refuses it as one that is not attached.
    Play {
        output: ConfigKey,
        item: ItemId,
        user: Option<String>,
    },
    /// A user of the remote asked for what plays on `output` to pause (`playback.pause`), or for what is paused there
    /// to go on (`playback.resume`), as the key of play and pause of the station that plays there would: a pause
    /// always works, and what goes on passes the gate of the station's active profile. Asking for what is so already
    /// changes nothing; a pause where nothing plays, a play and pause whose answer the output still owes, and a going
    /// on where nothing is paused, are refused ([`Event::PlayPauseRefused`]). A call that goes on never plays again
    /// what ended, whatever the key's `replay` says, only what the output let go of while it was paused.
    Pause { output: ConfigKey },
    Resume {
        output: ConfigKey,
        user: Option<String>,
    },
    /// A user of the remote asked for the next item (`forward`) or the previous of what plays on `output`
    /// (`playback.next`, `playback.previous`), as the station's key of next or previous does. Refused where the key
    /// would be ([`Event::SkipRefused`]).
    Skip { output: ConfigKey, forward: bool },
    /// Someone asked for this profile to be the active profile of `station` (F-PRF-2). If it is one of the station's
    /// selectable profiles and not the active one, it becomes active and every surface of the station goes to its home
    /// ([`Event::ProfileSwitched`]); if it is not selectable, or the setup has no such station, nothing changes
    /// ([`Event::ProfileSwitchRefused`]). Asking for the active profile changes nothing and says nothing.
    SwitchProfile {
        station: ConfigKey,
        profile: ConfigKey,
    },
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
    /// The store did not take the writes of an [`Effect::Store`], given back as `writes`: none of them was kept
    /// ([`Event::StateNotKept`]). A write of the host's own that the store did not take, as to a journal the host keeps,
    /// is told with no writes, since the core's state was kept.
    StoreFailed {
        reason: String,
        writes: Vec<storage::Write>,
    },
    /// The host erased history of `profile` from its journal ([`history::journal`]): of the plays that started on the
    /// household dates from `from` to `to`, both in it and either open, or all of it without either (F-STAT-5). The
    /// sessions of the profile that play now and that the erasure holds are recorded no further, not even their ends,
    /// so that nothing erased is written again. `gone` says that the record naming the profile in
    /// [`history::PROFILES`] went in the same batch.
    HistoryErased {
        profile: ConfigKey,
        from: Option<time::Date>,
        to: Option<time::Date>,
        gone: bool,
    },
    /// The incoming webhook `hook` was called with its token (F-ACT-4, D45): the rules it triggers fire, on each
    /// station they bind.
    WebhookCalled { hook: Slug },
    /// Say `message` on the output of `station`, in the language and the voice of its active profile (F-ACT-11): the
    /// core answers with [`Effect::Speak`], also for a profile without a voice, whose text may have a recording. `kind`,
    /// `priority` and `within_ms` are those of the announcement it becomes ([`announce::Request`]); `surface` is the
    /// one whose press asked for it.
    Say {
        station: ConfigKey,
        message: message::Message,
        kind: String,
        priority: u8,
        within_ms: u64,
        surface: Option<SurfaceId>,
    },
    /// The host did not announce what an [`Effect::Speak`] asked for, and why: its sound could not be made
    /// ([`announce::Unspoken::NotMade`]), took longer to make than the announcement may wait, or a newer one of its
    /// kind was asked for meanwhile.
    NotSaid {
        output: ConfigKey,
        surface: Option<SurfaceId>,
        reason: announce::Unspoken,
    },
    /// What came of an [`Effect::SendRequest`], of a rule or of a press (`rule` none): the status the server answered,
    /// or why there was no answer (F-ACT-4).
    RequestDone {
        rule: Option<ConfigKey>,
        station: ConfigKey,
        request: ConfigKey,
        outcome: RequestOutcome,
    },
    /// What came of the [`Effect::Pin`] of `item` to `screen` that a press on the key `key` of `surface` asked for:
    /// whether the configuration has the placement now.
    Pinned {
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        screen: ConfigKey,
        placed: bool,
    },
    /// What came of the [`Effect::CheckPin`] with the number `check`.
    PinChecked {
        profile: ConfigKey,
        outcome: PinOutcome,
        check: u32,
    },
    /// The source listed the entries of a container that a press on `surface` entered, as [`Effect::ListEntries`]
    /// asked: they are shown on a list of their own (`core.on-enter`, F-BEH-2), in the order `core.sort` says and
    /// without those hidden for the active profile (`core.hidden`), or, where `core.on-enter` says `play`, the first
    /// of them plays with the others after it (D74). A surface that went elsewhere since the press is left where it is,
    /// and so is one that pressed something else since.
    EntriesListed {
        surface: SurfaceId,
        item: ItemId,
        entries: Vec<Item>,
        /// When the source released each entry it dates, in seconds since 1970 in UTC: a collection of the latest
        /// entries of a container is made from them (F-COL-1).
        released: BTreeMap<ItemId, i64>,
    },
    /// The source did not list the entries: the key that was pressed is marked as refused, if the surface still shows
    /// it.
    EntriesNotListed { surface: SurfaceId, item: ItemId },
    /// A list a press on `surface` asked for, with [`Effect::ListEntries`] or [`Effect::ListNode`], did not come at
    /// once: its sources are waited for. The key that was pressed is drawn busy until the list comes or the press is
    /// refused, if the surface still shows what it showed at the press (ADR 0038). A list that comes at once opens
    /// without it.
    ListAwaited { surface: SurfaceId },
    /// The source listed the tracks of the albums of the artist of `item`, as [`Effect::ListArtist`] asked, in the
    /// order of the albums: what plays on `output` after `item`, if it still plays from a queue that waits for them.
    ArtistListed {
        output: ConfigKey,
        item: ItemId,
        entries: Vec<Item>,
    },
    /// The tree of a source listed what is below a node that a press on `surface` opened, as [`Effect::ListNode`]
    /// asked: its child nodes and its entries, each in the provider's order, the entries described as the setup's
    /// items are. They are shown on a screen of their own ([`ScreenId::Tree`]): the child nodes first, each a key that
    /// opens it, then the entries that the active profile sees (`core.hidden`), each a key that plays or enters it as
    /// its type says (F-BEH-3). A surface that went elsewhere since the press is left where it is, and so is one that
    /// pressed something else since.
    ///
    /// For a node of a tree of the configuration, the entries are those of the nodes it lists `from`, one after the
    /// other, and its own child nodes and items are taken in place of `nodes` (F-EXP-3, D116); `released` dates the
    /// entries their sources date, in seconds since 1970 in UTC, for a node that lists the newest first.
    ///
    /// An answer for a node that no press waits for, but whose screen the surface's station shows or may come back to,
    /// makes that screen again with it: the host shows a node as its cache kept it and then as its source answers
    /// (F-EXP-9, D117).
    NodeListed {
        surface: SurfaceId,
        node: NodeAt,
        nodes: Vec<Node>,
        entries: Vec<Item>,
        released: BTreeMap<ItemId, i64>,
    },
    /// The tree did not list what is below the node: the key that was pressed is marked as refused, if the surface
    /// still shows it.
    NodeNotListed { surface: SurfaceId, node: NodeAt },
    /// What the trees answered for a search of `node`, as [`Effect::SearchNode`] asked with `prefixes`: child nodes and
    /// entries, and whether they are all there are (`whole`), so that a screen of letters shows only the letters that
    /// find something (D120).
    NodeSearched {
        surface: SurfaceId,
        node: NodeAt,
        prefixes: Vec<String>,
        nodes: Vec<Node>,
        entries: Vec<Item>,
        released: BTreeMap<ItemId, i64>,
        whole: bool,
    },
    /// No tree answered a search of the node for `prefixes`, as [`Effect::SearchNode`] asked: the key that was
    /// pressed is marked as refused, if the surface still shows it.
    NodeNotSearched {
        surface: SurfaceId,
        node: NodeAt,
        prefixes: Vec<String>,
    },
    /// What the source of a series' recipe listed at `at` (seconds since 1970 in UTC, as the host's clock has it), as
    /// [`Effect::ListSeries`] asked: the list kept is refreshed and kept again ([`Event::SeriesRefreshed`]).
    SeriesListed {
        series: ConfigKey,
        at: i64,
        seasons: Vec<series::ListedSeason>,
    },
    /// The source of a series' recipe did not list it: the series plays from the list it kept, and is asked again
    /// after [`series::REFRESH_EVERY`].
    SeriesNotListed { series: ConfigKey },
    /// Someone asked for a series to be listed now (D63): the host is asked, unless it was and has not answered.
    RefreshSeries { series: ConfigKey },
    /// A user marked an item finished for a profile (`progress.finish`, F-PRG-5, D65). Its position stays.
    FinishProgress { profile: ConfigKey, item: ItemId },
    /// A user stepped a profile back in a series (`series.step-back`, D65): the last entry of the series' list, in
    /// its order, that the profile finished is unfinished and starts from its beginning. "Continue series" plays it
    /// next when the entries before it are finished and, in mode `resume`, no other entry was left part-way, which it
    /// resumes first. The list is the household's: an entry a station's output cannot play or that is hidden for the
    /// profile is stepped back as any other. Nothing changes when the profile finished none.
    StepBackSeries {
        series: ConfigKey,
        profile: ConfigKey,
    },
    /// A user started a series again for a profile (`series.restart`, D65): every record the profile has of an entry
    /// of the series starts from its beginning, unfinished, with its reset generation raised (ADR 0012).
    RestartSeries {
        series: ConfigKey,
        profile: ConfigKey,
    },
    /// Someone asked for `item` to be a favourite of `profile`, or not to be one (D68): the mark is kept or taken away
    /// ([`Event::FavouriteChanged`]). Asking for what is so already changes nothing and says nothing.
    SetFavourite {
        profile: ConfigKey,
        item: ItemId,
        favourite: bool,
    },
    /// What the host's clock says now (ADR 0018): the core's only clock. The host reads it when the node starts, after
    /// the core's collections are restored, and again every few seconds while it runs; the time service of
    /// [`time`] makes of it the time it reports, with its confidence, and the household date.
    ClockRead { reading: time::Reading },
    /// The node's identifier (F-NODE-3), which the host keeps with the node's state. The host gives it when the core is
    /// created, before anything asks for a record identifier ([`Core::record_id`]); until then those carry node 0.
    NodeIdentified { node: NodeId },
    /// What the host knows of its connections now (ADR 0018), in place of what it said before: whether the node has a
    /// network, whether the internet can be reached, and the items whose sources could not be reached when they were
    /// last asked for. A tile of an item that needs what is away shows the offline badge, and a press on it is refused
    /// at once (NF-OFF-2); when it is back, the tiles are made again. Until the host says otherwise, both count as
    /// there.
    Connectivity {
        network: bool,
        internet: bool,
        unreached: Vec<ItemId>,
    },
    /// What the host knows of the sign-ins of its sources now (F-SRC-9), in place of what it said before: every source
    /// whose service asks for a sign-in, signed in or not. A tile of an item of such a source shows the badge
    /// "authorisation needed" for a profile that hears the source with an account that is not signed in
    /// (`core.account.<source>`, F-SRC-10), and nothing plays it, whatever asks: a press, a key of play and pause, a
    /// queue that goes on, a rule. Everything else is as before, and when the account is signed in again the tiles are
    /// made again. Until the host says otherwise, no account waits for a sign-in.
    Authorisation { sources: Vec<SourceSignIns> },
    /// Shows a notice ([`notice`]) for `millis` milliseconds on every surface attached now, in place of what each shows,
    /// and wakes those that were dimmed; they stay lit while they show it. A press on any key of the notice leaves it
    /// on that surface and does nothing else; when the time is over, every surface that still shows it shows again what
    /// it showed before. A notice shown already is replaced, shown again where it was left and given the time anew. A
    /// surface that attaches later does not show it.
    ShowNotice { notice: Notice, millis: u64 },
    /// The notice shown says something else now, as a code made anew: the surfaces that show it show what it says, for
    /// the time it has left. Nothing when no notice is shown.
    ChangeNotice { notice: Notice },
    /// The notice is over before its time: every surface that shows it shows again what it showed before.
    EndNotice,
}

/// A source whose service asks for a sign-in, as [`Input::Authorisation`] describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSignIns {
    pub source: ConfigKey,
    /// Its accounts that are not signed in, by their keys in the configuration; none while all are signed in.
    pub unsigned: Vec<Slug>,
    /// Whether the source answers that it needs a sign-in while none of `unsigned` says which: it has no accounts in
    /// the configuration, or it reports signed in an account that its service refuses. Then every item of it waits for
    /// a sign-in, whoever listens.
    pub refuses: bool,
    /// The items that the source refused to describe for want of a sign-in, each for itself: they wait for one,
    /// whoever listens, while the source's other items do not.
    pub refused: Vec<ItemId>,
    /// The items of the source that the host knows: those the screens name, described or not, and the entries the
    /// source listed while the node ran. The core adds what its own state keeps of the source: the entries of a
    /// series whose recipe names it, and the favourites marked while the host named them.
    pub items: Vec<ItemId>,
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

/// What an output plays that Jukelet did not start: a session that someone else started on it, as from a service's
/// app on a phone (ADR 0014, F-SES-8). It has no owner: it is shown without a badge, a station pauses it, goes on with
/// it and turns it up or down within the acting profile's limits, and nothing of it is recorded, as it is no item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    /// `Transitioning`, `Playing` or `Paused`; one that is over is none.
    pub state: Transport,
    /// What the output says it plays, each none when it says none.
    pub title: Option<String>,
    pub artist: Option<String>,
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
    /// A press asked for the item and the output was told to play it; without a surface, a rule's action asked (D101).
    PlayRequested {
        surface: Option<SurfaceId>,
        output: ConfigKey,
        item: ItemId,
    },
    /// A command of F-PRG-5 changed how far the profile got in the item.
    ProgressCorrected {
        profile: ConfigKey,
        item: ItemId,
    },
    /// A press of "continue series" played nothing: the active profile finished every entry of the series that plays
    /// on the station for it, or there is none yet (D65): the series has no entries yet, or none that the station's
    /// output plays and the profile sees. The key is marked refused, and its count, which counts those entries, is
    /// full. A key of the series' entries (D156) is refused so while its screen would show none.
    SeriesRefused {
        surface: SurfaceId,
        series: ConfigKey,
    },
    /// A press asked for the item and it was not played; without a surface, a rule's action asked (D101).
    PlayRefused {
        surface: Option<SurfaceId>,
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
    /// An announcement plays on the output in this way (ADR 0021); a session it plays over is interrupted.
    Announcing {
        output: ConfigKey,
        strategy: announce::Strategy,
    },
    /// An announcement was heard and is over.
    Announced {
        output: ConfigKey,
    },
    /// An announcement was not spoken, and why: "cannot speak now" (F-RULE-5) on the surface whose press asked for it,
    /// if one did.
    NotSpoken {
        output: ConfigKey,
        surface: Option<SurfaceId>,
        reason: announce::Unspoken,
    },
    /// The output plays again what an announcement interrupted, from where it was.
    SessionRestored {
        output: ConfigKey,
        item: ItemId,
    },
    /// A queue that went on by itself ended, because its next entry was refused: nobody pressed, so the refusal that
    /// comes with this is on no key.
    QueueEnded {
        output: ConfigKey,
        item: ItemId,
        reason: Refusal,
    },
    /// The output did not play again what an announcement interrupted, after [`announce::RESTORE_TRIES`] tries: the
    /// session is left paused where it was, and going on plays it again from there.
    RestoreFailed {
        output: ConfigKey,
        item: ItemId,
    },
    /// A stop was asked for while the output had not made the item audible yet. The start is over, without a mark:
    /// the output is told to stop, and a report about the request is not recorded as playing any more (see
    /// [`Event::PlaysAfterEnd`]).
    StartCancelled {
        output: ConfigKey,
        item: ItemId,
    },
    /// The active profile of `station` is now `profile`, in place of `from`, for the reason `why`. Every surface of
    /// the station shows the first page of the new profile's home.
    ProfileSwitched {
        station: ConfigKey,
        profile: ConfigKey,
        from: ConfigKey,
        why: Switch,
    },
    /// Someone asked for a profile that cannot be chosen on the station, or one with a PIN while wrong PINs lock the
    /// switching to it, and the active profile stayed: on `surface`, or through the API when there is none.
    ProfileSwitchRefused {
        station: ConfigKey,
        profile: ConfigKey,
        why: SwitchRefusal,
        surface: Option<SurfaceId>,
    },
    /// A press on `surface` asked to switch the station away from its active profile, a private one that keeps devices
    /// from doing so (F-PRF-3), and the profile stayed. The event names no profile, as the device names none.
    SwitchHeld {
        station: ConfigKey,
        surface: SurfaceId,
    },
    /// A press on a key of a profile with a PIN opened the screen of its digits on the surface (F-PRF-10).
    PinAsked {
        surface: SurfaceId,
        profile: ConfigKey,
    },
    /// The digits entered on `surface` were not the profile's PIN; this many wrong ones came in a row.
    PinRefused {
        station: ConfigKey,
        surface: SurfaceId,
        profile: ConfigKey,
        failures: u32,
    },
    /// The node keeps no PIN for the profile, so the digits were left; a PIN must be set for it first.
    PinNotSet {
        profile: ConfigKey,
    },
    /// Wrong PINs locked the switching of `station` to profiles with a PIN for this many seconds.
    SwitchingLocked {
        station: ConfigKey,
        seconds: u32,
    },
    /// The lock that wrong PINs set on `station` is over.
    SwitchingUnlocked {
        station: ConfigKey,
    },
    /// The host attached a surface to a station the setup does not have: it shows nothing and its presses do nothing
    /// until it is attached to one that it has.
    SurfaceRefused {
        surface: SurfaceId,
        station: ConfigKey,
    },
    /// The output was asked for this volume, for one press on a volume key or for several summed.
    VolumeAsked {
        output: ConfigKey,
        percent: u8,
    },
    /// A press on play and pause asked the output to pause what it plays: a session of Jukelet's, or what someone else
    /// plays on it (D197).
    PauseAsked {
        output: ConfigKey,
    },
    /// A press on play and pause asked the output to go on with what it paused, Jukelet's or someone else's.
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
    /// The key is marked as refused. A call of the API to pause or to go on (`surface` none) is refused where nothing
    /// plays or is paused that it could pause or go on with.
    PlayPauseRefused {
        surface: Option<SurfaceId>,
        output: ConfigKey,
    },
    /// A press on next or previous changed nothing: the station's output plays nothing of Jukelet's that a press
    /// started from a container, or it is at that end of the container. The key is marked as refused. `surface` is
    /// none for a call of the API (`playback.next`, `playback.previous`).
    SkipRefused {
        surface: Option<SurfaceId>,
        output: ConfigKey,
    },
    /// `item` became a favourite of `profile`, or stopped being one (F-ACT-14): by a press on the key of favourites of
    /// a station where the profile is active, or through the API.
    FavouriteChanged {
        profile: ConfigKey,
        item: ItemId,
        favourite: bool,
    },
    /// A press on the key of favourites changed nothing: the station's output plays and holds paused nothing of
    /// Jukelet's. The key is marked as refused.
    FavouriteRefused {
        surface: SurfaceId,
        output: ConfigKey,
    },
    /// An item was pinned from exploration: the library screen has a placement of it now (F-EXP-6).
    ItemPinned {
        surface: SurfaceId,
        item: ItemId,
        screen: ConfigKey,
    },
    /// A press that would pin an item did not, and why; for a change of the configuration that was not made the
    /// host's log says more. The key is marked as refused. `screen` is the screen it would have been pinned to, none
    /// where the press came before one was chosen.
    ItemNotPinned {
        surface: SurfaceId,
        item: ItemId,
        screen: Option<ConfigKey>,
        why: NotPinned,
    },
    /// A press that says something had nothing to say (F-ACT-8, F-ACT-9): "what's this song?" while the station's
    /// output plays and holds paused nothing of Jukelet's, or "what's this?" on a key drawn without words. The key is
    /// marked as refused.
    SayRefused {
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
    /// A series' list was made or refreshed from its source: it has `entries` before the corrections, lost ones
    /// included, `added` of them new and `lost` no longer listed by the source.
    SeriesRefreshed {
        series: ConfigKey,
        entries: usize,
        added: usize,
        lost: usize,
    },
    /// A press entered a container whose source did not list its entries: the container, or the collection made of
    /// them.
    EntriesNotListed {
        surface: SurfaceId,
        item: ItemId,
    },
    /// A press opened a node of a tree whose source did not list what is below it.
    NodeNotListed {
        surface: SurfaceId,
        node: NodeAt,
    },
    /// A press would have opened a node of a tree that a rule does not let the active profile explore (F-EXP-7, D123):
    /// the key is marked as refused, and the rule and its feedback are named.
    ExploreRefused {
        surface: SurfaceId,
        node: NodeAt,
        rule: ConfigKey,
        feedback: rules::Feedback,
    },
    /// A press of play and pause would have gone on with what someone else plays on the output, and a rule denies the
    /// active profile everything that plays now (F-SES-2, F-SES-3, ADR 0014): the key is marked as refused, and the
    /// rule and its feedback are named. A pause of it is never refused. `surface` is none for a call of the API
    /// (`playback.resume`).
    ResumeRefused {
        surface: Option<SurfaceId>,
        output: ConfigKey,
        rule: ConfigKey,
        feedback: rules::Feedback,
    },
    /// A press would have opened a screen of the library whose items a rule with the badge `limit` all denies to the
    /// active profile (D145): the key is marked as refused, and the rule and its feedback are named.
    ScreenRefused {
        surface: SurfaceId,
        screen: ConfigKey,
        rule: ConfigKey,
        feedback: rules::Feedback,
    },
    /// A press searched a node of a tree, or typed a letter of the search, and nothing was found: its trees did not
    /// answer, or nothing has a word that starts with the letters typed.
    NodeNotSearched {
        surface: SurfaceId,
        node: NodeAt,
    },
    /// A press entered a collection that has nothing in it now: none of its items is known, its profile has no
    /// favourites, or its container no entries that play. The key is marked as refused.
    CollectionEmpty {
        surface: SurfaceId,
        collection: ConfigKey,
    },
    /// A press on a volume key changed nothing, for this reason; the key is marked as refused. Without a surface, a
    /// rule's action changed nothing (D101).
    VolumeRefused {
        surface: Option<SurfaceId>,
        output: ConfigKey,
        reason: VolumeRefusal,
        /// At the ceiling, the rule whose `volume.max` it is (ADR 0009); none for the active profile's ceiling and for
        /// the other reasons.
        rule: Option<ConfigKey>,
    },
    /// "Oops" undid what the last press that started something on the station changed (D72).
    Undone {
        surface: SurfaceId,
    },
    /// "Oops" undid nothing: no press was kept, the household's time passed (D73), or what played before cannot play
    /// again, and then the press stays kept. The key is marked.
    OopsRefused {
        surface: SurfaceId,
    },
    /// A press that runs a list of steps was refused as a whole, since its step at `step`, counted from 0, would be
    /// refused: no step ran (ADR 0009). The step's own refusal comes with it.
    StepsRefused {
        surface: SurfaceId,
        step: usize,
    },
    /// A scene that the API asked to run on a station was refused as a whole, since its step at `step`, counted from 0
    /// with the steps of the scenes it runs in their places, would be refused: no step ran. The step's own refusal
    /// comes before it; a step that no key runs ([`Core::not_for_a_key`]) comes with none.
    SceneRefused {
        station: ConfigKey,
        scene: ConfigKey,
        step: usize,
    },
    /// A call of the API on the playback of `output` (`playback.play`, `playback.pause`, `playback.resume`,
    /// `playback.next`, `playback.previous`) was refused, and changed nothing: its own refusal comes before it, the
    /// first of the step's, so that a caller tells it from the refusals of what a call that went through set off.
    CallRefused {
        output: ConfigKey,
    },
    /// A call of the API's next or previous on `output` waits for the node to describe the entry it goes on to: it is
    /// answered that it waits, and what refuses it later is told with [`Event::CallRefused`].
    CallWaits {
        output: ConfigKey,
    },
    /// `volume.set` asked for more than the station's ceiling, and the volume is set to the ceiling (ADR 0009): the
    /// key is marked as refused, as a volume key at the ceiling is, and a list of steps goes on. Without a surface, a
    /// rule's action asked (D101).
    VolumeCapped {
        surface: Option<SurfaceId>,
        output: ConfigKey,
        asked: u8,
        ceiling: u8,
        /// The rule whose `volume.max` the ceiling is (ADR 0009); none for the active profile's.
        rule: Option<ConfigKey>,
    },
    /// The time is trusted or uncertain from now on (ADR 0018); said with the first reading of the clock too.
    ClockConfidenceChanged {
        confidence: time::Confidence,
    },
    /// A trusted time replaced an uncertain one that was ahead of it, and the time went back by this many milliseconds
    /// (ADR 0033): the clock was set ahead when the node started. Said before the household date it brings, if any.
    TimeWentBack {
        by_ms: u64,
        /// Whether the household date was counted from a trusted time: the time went back no further than that time
        /// moved on by running time, and the date stayed. Otherwise the node never had a trusted time, and the date
        /// goes back with the time.
        since_trusted: bool,
    },
    /// The household date is this day from now on: the first one the node knows, or the next. It moves forward only
    /// (ADR 0018), but for once when a trusted time replaces an uncertain one that was never trusted and was ahead
    /// of it (ADR 0033): the date of the trusted time, after [`Event::TimeWentBack`]; or the date of a trusted time
    /// that the store kept, when a host restores it after readings that were never trusted.
    HouseholdDateChanged {
        date: time::Date,
    },
    /// An item played in a session of `profile` counted for `counter`, which is now at `count` today (F-RULE-1, D107).
    Counted {
        counter: Slug,
        profile: ConfigKey,
        count: u32,
    },
    /// A profile's count of a counter was set to 0 ([`Input::ResetCounter`]).
    CounterReset {
        counter: Slug,
        profile: ConfigKey,
    },
    /// A rule's trigger fired and its condition held on the station: its actions follow on it, in order, for the
    /// station's active profile (D100, D101). What an action did, or why it did nothing, is said as a press's would
    /// be, without a surface.
    RuleFired {
        rule: ConfigKey,
        station: ConfigKey,
    },
    /// A rule's schedule did not fire at the moment `at_ms`, in milliseconds since 1970 in UTC (D103).
    ScheduleSkipped {
        rule: ConfigKey,
        at_ms: u64,
        why: schedule::Skipped,
    },
    /// A rule was set off by more than [`RULE_ROUNDS`] rules in a row after the first: it and what it would set off are
    /// not done, so that rules that set one another off do not run forever.
    RuleChainCut {
        rule: ConfigKey,
        station: ConfigKey,
    },
    /// A rule started the station's timer, or started it again; it runs out at `deadline_ms`, in the time service's
    /// time (D102).
    TimerStarted {
        station: ConfigKey,
        timer: ConfigKey,
        deadline_ms: u64,
    },
    /// A rule could not start the station's timer: the node has not read a clock yet, and a timer runs in the time
    /// service's time (D102).
    TimerNotStarted {
        station: ConfigKey,
        timer: ConfigKey,
    },
    /// The station's timer ran out.
    TimerRanOut {
        station: ConfigKey,
        timer: ConfigKey,
    },
    /// A mode became the station's active one, in place of `from` if another was active, or was started again; it
    /// ends by itself at `until_ms`, in the time service's time, if it has an end (D157, D158).
    ModeStarted {
        station: ConfigKey,
        mode: ConfigKey,
        from: Option<ConfigKey>,
        until_ms: Option<u64>,
    },
    /// A mode with an end could not start on the station: the node has not read a clock yet, and the end is in the
    /// time service's time (D158).
    ModeNotStarted {
        station: ConfigKey,
        mode: ConfigKey,
    },
    /// The station's active mode ended, and why (D158).
    ModeEnded {
        station: ConfigKey,
        mode: ConfigKey,
        why: ModeEnding,
    },
    /// A rule cancelled the station's timer before it ran out.
    TimerCancelled {
        station: ConfigKey,
        timer: ConfigKey,
    },
    /// The output's volume begins to fade out over `fade_ms`; it then stops and gets its volume back (D133).
    FadeStarted {
        output: ConfigKey,
        fade_ms: u32,
    },
    /// A press, or the end of what played, ended the output's fade before its time, and it gets its volume back.
    FadeCancelled {
        output: ConfigKey,
    },
    /// What plays on the station, which the rule's `play: deny` started to deny, goes on until `deadline_ms`, in the
    /// time service's time, and then fades out and stops (D132).
    OverrunStarted {
        station: ConfigKey,
        rule: ConfigKey,
        deadline_ms: u64,
    },
    /// The rule's overrun on the station is over: what it denies that plays there fades out and stops.
    OverrunOver {
        station: ConfigKey,
        rule: ConfigKey,
    },
    /// The incoming webhook `hook` was called (F-ACT-4); the rules it set off say so as they fire.
    WebhookCalled {
        hook: Slug,
    },
    /// What came of an HTTP request that the rule `rule` sent when it fired on `station`, or a press there (`rule`
    /// none) (F-ACT-4, D126).
    HttpRequestDone {
        rule: Option<ConfigKey>,
        station: ConfigKey,
        request: ConfigKey,
        outcome: RequestOutcome,
    },
}

/// How many rules in a row the actions of rules may set off after the first, which a press, the time or the output set
/// off (D100): the first and four more fire, and a sixth is cut. A chain through what plays counts across the steps
/// the output's reports take.
pub const RULE_ROUNDS: u8 = 4;

/// Something that happened in a step and may set off rules' triggers (D100).
#[derive(Debug, Clone)]
enum Occurrence {
    /// A rule's schedule fired, by the rule's index.
    Scheduled(usize),
    /// Nobody pressed a key of the station `s` for as long as the rule at the index says, while its output played.
    Inactive { s: usize, rule: usize },
    /// A key of the station `s` was pressed with this placement of a screen of the configuration.
    Pressed {
        s: usize,
        screen: ConfigKey,
        placement: Slug,
    },
    /// The station `s` switched to the profile.
    Switched { s: usize, profile: ConfigKey },
    /// An item started, ended or stopped on an output.
    Lived(playback::Lived),
    /// The station's timer ran out.
    TimedOut { s: usize, timer: ConfigKey },
    /// The incoming webhook of this name was called.
    Called(Slug),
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
/// Why a station's mode ended (D158).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeEnding {
    /// A rule's `mode.stop` or the API stopped it.
    Stopped,
    /// Its end came.
    RanOut,
    /// The configuration no longer has it.
    Removed,
    /// Another mode started on the station in its place.
    Replaced,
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
    /// Someone asked for it: a key of the profile, or a client of the API, which alone makes a private profile active.
    Asked,
    /// A rule's action switched it (D101); the rule is said before, in [`Event::RuleFired`].
    Rule,
    /// Nobody touched a surface of the station for as long as the profile allows, and the station went back to its
    /// default profile (F-PRF-8, F-PRF-12).
    Returned,
    /// A change of the configuration left the active profile no longer selectable, nor a private profile of the
    /// household's, and the station went back to its default profile.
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
    /// The item needs a connection that is away: the internet, or the service of its source (ADR 0018, NF-OFF-2).
    Offline,
    /// The account the session's owner hears the item with at its source is not signed in (F-SRC-9): the source,
    /// and the account; no account when the source's service refuses whichever is asked for.
    AuthorisationNeeded {
        source: ConfigKey,
        account: Option<Slug>,
    },
    /// A rule denies the item to whoever acts (ADR 0009, D95): the rule, and the feedback it names.
    Restricted {
        rule: ConfigKey,
        feedback: rules::Feedback,
    },
    /// The rule's trigger is of the clock, and the item's source says that nothing plays it by itself at a set time
    /// (the policy `no-alarm`, ADR 0015): the rule.
    NoAlarm { rule: ConfigKey },
    /// The output would stream the item from its source's service with an account that a session of Jukelet's
    /// streams with on another output, and one account of a service streams in one place at a time (F-OUT-6):
    /// the source, the account and the output that plays. Which profile owns that session is not said (F-SES-6).
    AccountBusy {
        source: ConfigKey,
        account: Slug,
        output: ConfigKey,
    },
    /// A rule plays for a private profile only on a station where that profile is active (F-PRF-3), and another is
    /// active there now: an action of the rule before it switched the station to another profile. The profile is not
    /// named.
    OwnerNotActive,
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
        /// The account at the item's source that the session's owner hears the item with, under the mode of the
        /// station whose output it is (`core.account.<source>`), for an output that plays with an account of its
        /// own (contract 0.14, D210); none for a source without accounts.
        account: Option<Slug>,
    },
    /// Tell the output to play an announcement's clip as a request, replacing what it plays now: `pause-resume` and
    /// `when-silent`. The output reports its transport with [`Input::TransportChanged`] and the same `play`, as for
    /// [`Effect::Play`].
    PlayClip {
        output: ConfigKey,
        play: PlayId,
        plan: Plan,
        title: String,
    },
    /// Tell the output to play an announcement's clip over what it plays, by itself: `native-overlay` or `duck`. The
    /// output reports the clip's transport under `play`; what it played goes on under its own number.
    Overlay {
        output: ConfigKey,
        play: PlayId,
        plan: Plan,
        title: String,
        strategy: announce::Strategy,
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
    /// Ask the source of an item of the setup that the node does not know yet what it is, its description and the
    /// forms it plays in, before anything else it asks, as a press on `surface` waits for it; hand what it says with
    /// [`Input::ItemsDescribed`], then answer with [`Input::ItemDescribed`], also when it could not be had.
    DescribeItem { surface: SurfaceId, item: ItemId },
    /// Ask the source of the entry `item` of a queue on `output` what it is, as for [`Effect::DescribeItem`]: the
    /// queue goes on to it, by itself or by the key of next or previous, and it was queued before it was described.
    /// Hand what it says with [`Input::ItemsDescribed`], then answer with [`Input::NextDescribed`], also when it could
    /// not be had.
    DescribeNext { output: ConfigKey, item: ItemId },
    /// Ask the trees of the sources of the nodes `from` for what is below each, and answer for `node` with
    /// [`Input::NodeListed`], with what those that answered listed, or with [`Input::NodeNotListed`] when none did. A
    /// press on `surface` opened `node`: a node of a source's tree, or the roots of one, is its own `from`; a node of a
    /// tree of the configuration lists the nodes it names (D116).
    ListNode {
        surface: SurfaceId,
        node: NodeAt,
        from: Vec<NodeAt>,
    },
    /// Ask the trees of the sources of the nodes `from` for what a search of `node` by letters narrows (F-EXP-4), and
    /// answer with [`Input::NodeSearched`] or [`Input::NodeNotSearched`]. Without `prefixes`, each node's child nodes
    /// and entries, all of them where the request budget lets; with them, the entries whose name has a word that
    /// starts with one of them, of which a tree that does not search answers none, and not whole: the core then narrows
    /// what was listed. The core narrows whatever it is given itself (C-17), and adds to what a letter finds what was
    /// listed that it finds. A press on `surface` began the search, or typed its first letter.
    SearchNode {
        surface: SurfaceId,
        node: NodeAt,
        from: Vec<NodeAt>,
        prefixes: Vec<String>,
    },
    /// Set the output's volume, in per cent. The output reports the volume it took with [`Input::VolumeChanged`].
    SetVolume { output: ConfigKey, percent: u8 },
    /// List the container of the series' recipe and, for each of its entries that is a container, that entry's
    /// entries, each a season (D64); a container without such entries is one season. Answer with
    /// [`Input::SeriesListed`] or [`Input::SeriesNotListed`].
    ListSeries { series: ConfigKey },
    /// List the albums of the artist of `item`, which plays on `output` for `profile` from a queue that waits for them
    /// (`core.next: artist`), and the entries of each, with the account the profile hears the item with, and answer
    /// with [`Input::ArtistListed`]: the artist is `of` where a press entered an artist to play, and else the first of
    /// the item's ancestors that its source describes as one. What could not be listed is said in the host's log and
    /// not answered: the queue then stays as it is. `mode` is the station's mode at the press, under which the account
    /// is chosen.
    ListArtist {
        output: ConfigKey,
        profile: ConfigKey,
        mode: Option<ConfigKey>,
        item: ItemId,
        of: Option<ItemId>,
    },
    /// Mark `item` as a favourite at the account `profile` hears it with, or take the mark away (row C2 of plan 0.4):
    /// the profile changed the favourite, and `core.favourite.to-account` says that it changes at the account too.
    /// The host does so only where the item's source has the permission `favourites`; what comes of it is said in
    /// its log, and the favourite stays the node's whatever the service answers.
    /// `modes` are those under which the account is chosen, each once: the mode of the station where it changed, or
    /// through the API those of every station where the profile is active (none for one without a mode), and
    /// nothing but `None` where the profile is active on no station. The behaviour says `true` under each of them;
    /// the host writes nothing where they name different accounts.
    MarkFavourite {
        profile: ConfigKey,
        modes: Vec<Option<ConfigKey>>,
        item: ItemId,
        favourite: bool,
    },
    /// Apply these writes to the node's store, all of them or none (ADR 0006). The writes of one step are one batch,
    /// which keeps, say, a journal entry and the record it changes in step when the power is cut (NF-REL-2). A store
    /// that does not take them is answered with [`Input::StoreFailed`].
    Store { batch: Vec<storage::Write> },
    /// Apply these writes to the node's store within a few seconds, in one batch with others given so meanwhile, and
    /// before anything that reads or deletes what they write; all of them or none. They are records that may wait, as
    /// a press's interaction records (ADR 0017, ADR 0006's buffer), so that a press does not cost a write to the medium
    /// of its own. A store that does not take them loses them, as a power cut within those seconds does, and the core
    /// is not told.
    StoreSoon { writes: Vec<storage::Write> },
    /// Place `item` on the library screen `screen` as the placement `placement` with this `order`, as a change of the
    /// configuration that is kept where the program keeps its own (ADR 0005), and answer with [`Input::Pinned`]
    /// (F-EXP-6). The host knows where the item is at its source. Until it answers, the core asks for no other pin
    /// on the station.
    Pin {
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        screen: ConfigKey,
        placement: Slug,
        order: i32,
    },
    /// Check whether `pin` is the PIN of the profile, kept as the host keeps it (D26), and answer with
    /// [`Input::PinChecked`]. A profile without a PIN kept is answered [`PinOutcome::NotSet`], which does not count
    /// towards the lockout.
    /// `check` numbers it, so that the answer to a check whose digits were left is not taken for a later one.
    CheckPin {
        profile: ConfigKey,
        pin: String,
        check: u32,
    },
    /// Send the configuration's HTTP request `request` for the rule `rule` that fired on `station`, or for a press there
    /// (`rule` none; D126), with the secrets it names, and answer with [`Input::RequestDone`] (F-ACT-4). The core waits
    /// for nothing: the other actions and steps have run (ADR 0035).
    SendRequest {
        rule: Option<ConfigKey>,
        station: ConfigKey,
        request: ConfigKey,
    },
    /// Make the sound of `message` in `language`, from the configuration's recording of its text or with the
    /// configuration's voice `voice`, and announce it on `output` with [`Input::Announce`]; or say with
    /// [`Input::NotSaid`] why it cannot be made, [`announce::Unspoken::NoVoice`] where its text has no recording and
    /// there is no voice (F-ACT-11, ADR 0021). Only a host formats a message, so only a host knows its text.
    Speak {
        output: ConfigKey,
        message: message::Message,
        language: message::Language,
        voice: Option<ConfigKey>,
        kind: String,
        priority: u8,
        within_ms: u64,
        surface: Option<SurfaceId>,
    },
}

/// What came of an HTTP request a rule sent (F-ACT-4), as the rule log keeps it too.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum RequestOutcome {
    /// The server answered with this status, whichever it is.
    Answered { status: u16 },
    /// There was no answer, or the request could not be sent, for this reason, without the secrets it names.
    Failed { reason: String },
}

/// The application core of one node.
#[derive(Debug, Clone)]
pub struct Core {
    /// The node's stations, in the order of the setup.
    stations: Vec<Station>,
    /// Every profile of the household, by key, the household's own among them ([`Core::profile`]).
    profiles: BTreeMap<ConfigKey, Profile>,
    /// The key of the household's profile ([`Core::household_profile`]).
    household: ConfigKey,
    /// The station each attached surface belongs to.
    surfaces: BTreeMap<SurfaceId, ConfigKey>,
    /// The screens as the configuration has them; each station's navigation has them as its active profile sees them.
    screens: BTreeMap<ConfigKey, Screen>,
    behaviours: Behaviours,
    playback: Playback,
    /// The volumes of the outputs, each within the ceiling of the station that plays on it.
    volumes: Volumes,
    /// The wrong PINs and the lock of each station as they were last kept, by station: what a station that comes
    /// with a change of the configuration starts with, as after a restart.
    lockouts: BTreeMap<ConfigKey, Vec<u8>>,
    /// What the core asked to keep in this step, given to the host as one [`Effect::Store`] at its end.
    pending: Vec<storage::Write>,
    /// How far each profile got in each item (ADR 0012).
    progresses: progress::Progresses,
    /// The favourites of each profile (F-ACT-14).
    favourites: favourite::Favourites,
    /// The collections, by their identifiers as items (F-COL-1).
    collections: BTreeMap<ItemId, collection::CollectionSetup>,
    /// The trees of the configuration, by their keys (F-EXP-3).
    trees: BTreeMap<ConfigKey, tree::TreeSetup>,
    /// The series and the lists their recipes made (ADR 0012).
    series: series::AllSeries,
    /// The presses that entered a container whose entries were asked for, by surface.
    entering: BTreeMap<SurfaceId, Entering>,
    /// The presses on items the node does not know yet, by the surface pressed: each waits for the host to say what
    /// the item's source said of it ([`Effect::DescribeItem`]).
    describing: BTreeMap<SurfaceId, Describing>,
    /// The queues that go on to an entry the node does not know yet, by output: each waits for the host to say what
    /// the entry's source said of it ([`Effect::DescribeNext`]).
    awaiting_next: BTreeMap<ConfigKey, AwaitedNext>,
    /// What the host answered for such an entry that is still not known: whether its source could not be asked, and
    /// why, by output, until the queue goes on.
    next_answers: BTreeMap<ConfigKey, (ItemId, Option<Refusal>)>,
    /// The presses that opened a node of a tree whose child nodes and entries were asked for, by surface.
    exploring: BTreeMap<SurfaceId, Exploring>,
    /// The presses that search a node of a tree, by surface, while its trees answer (F-EXP-4).
    searching: BTreeMap<SurfaceId, Searching>,
    household_slots: Vec<Slot>,
    /// The keys that are down or wait for a second press, by surface.
    keys: BTreeMap<SurfaceId, Keys>,
    timings: Timings,
    /// The number of the last PIN check asked for, on any station.
    checks: u32,
    /// The time service (ADR 0018).
    clock: time::Clock,
    /// The clock of the record identifiers this node makes (ADR 0020).
    identifiers: identifiers::Identifiers,
    /// The recorder of the history of what each profile listened to (ADR 0017).
    history: history::Recorder,
    /// The state of the generator that draws the order of a shuffled queue. The core has no clock and no source of
    /// chance: the order differs from one press to the next, not from one start of the node to the next.
    draws: u64,
    /// The number of the last press, on any station: what tells the state before a press, kept for "oops", from that
    /// of an older press that waited for a container's entries.
    presses: u64,
    /// What the keys did in the last step, for the host's log; emptied at the start of every step.
    acts: Vec<KeyAct>,
    /// The keys that went down on a PIN's screen and have not come up yet: what they form is of the PIN, also when the
    /// screen changed meanwhile.
    pin_keys: BTreeSet<(SurfaceId, usize)>,
    /// The notice that surfaces show, and for how long yet.
    notice: Option<notice::Shown>,
    /// The household's rules (ADR 0009).
    rules: rules::Rules,
    /// The counters of the rules, with their counts (F-RULE-1).
    counters: counter::Counters,
    /// How far the rules' schedules were handled (D103).
    schedules: schedule::Schedules,
    /// The timers the rules' actions started, by station (D102).
    timers: timer::Timers,
    /// The modes of the configuration, by their keys (D157).
    mode_setups: BTreeMap<ConfigKey, mode::Mode>,
    /// The scenes of the configuration, by their keys (F-ACT-5).
    scenes: BTreeMap<ConfigKey, Vec<rules::Action>>,
    /// The mode active on each station that has one, and its end (D158).
    modes: mode::Modes,
    /// What happened in the step that may set off rules' triggers, for its end (D100), with how many rules in a row
    /// led to each.
    occurred: Vec<(Occurrence, playback::Cause)>,
    /// While the actions of a rule run, what led to them, for what they set off: how many rules in a row, and whether
    /// the clock set off the first; nothing otherwise.
    chain: playback::Cause,
    /// The requests of rules asked for while the rules one occurrence set off fire, each by its rule and how many
    /// times the firing asked for it before: a request is sent as often as its rule asks for it each time the rule
    /// fires, its scenes' steps included, not as often on each station it fires on.
    requested: BTreeSet<(ConfigKey, ConfigKey, u8)>,
    /// How many times the rule firing now on one station asked for each request.
    asked: BTreeMap<ConfigKey, u8>,
    /// What the rules did in the step, for the rule log (D104), stamped and kept at the step's end.
    logged: Vec<rule_log::What>,
    /// What the step's presses did, by the profile active at the station, for its interaction records (ADR 0017): kept
    /// at the step's end, through the host's buffer, for a profile whose statistics are kept.
    interacted: Vec<(ConfigKey, history::Did)>,
    /// The accounts the output instances play sources' items with where their devices play a service with an account
    /// of their own (F-OUT-6), as the setup names them.
    output_accounts: BTreeMap<ConfigKey, BTreeMap<ConfigKey, Slug>>,
}

/// A station as the core runs it: what is the station's own rather than the household's (ADR 0013).
#[derive(Debug, Clone)]
struct Station {
    key: ConfigKey,
    /// The output its presses play on.
    output: ConfigKey,
    navigation: Navigation,
    lights: Lights,
    profiles: Profiles,
    /// The key of the station's active profile: one of `profiles`, or the private profile `private` holds.
    active: ConfigKey,
    /// The private profile active on the station, if one is (F-PRF-3): no station offers it, so only a client of the
    /// API makes it active, and it goes when the station switches to another profile.
    private: Option<Profile>,
    /// Milliseconds since the last input on a surface of the station, or since the active profile changed: how long
    /// the station has been left alone, for the return to its default profile.
    idle: u64,
    /// The key of play and pause whose press asked the station's output to pause or go on, and the state asked
    /// for, until the output reports that state, the one it had, or that it stopped.
    toggled: Option<Toggled>,
    /// The entries of the containers whose lists a surface of the station shows or may come back to, and where each
    /// was entered from, so that a list is made again when the behaviours change.
    lists: BTreeMap<ItemId, List>,
    /// What is below the nodes of trees whose screens a surface of the station shows or may come back to.
    trees: BTreeMap<NodeAt, Branch>,
    /// What searches of nodes whose screens of letters or of what was found a surface of the station shows or may come
    /// back to have to narrow (F-EXP-4).
    searched: BTreeMap<NodeAt, Searched>,
    /// What the rules let the station's active profile explore now (F-EXP-7, D123), settled at the end of every step.
    exploration: rules::Exploration,
    /// The PIN being entered on the station, if one is: one at a time, whichever surface shows its digits.
    pin: Option<PinEntry>,
    /// The item the host was asked to pin and has not answered for: until it does, a further press that would pin
    /// is left, since the first may close the menu it was made on.
    pinning: Option<ItemId>,
    /// Wrong PINs in a row since the last right one or the last lock.
    failures: u32,
    /// How long wrong PINs still lock the switching to profiles with a PIN, in milliseconds.
    locked: Option<u64>,
    /// What the last press that started something on the station changed, for "oops" (D70).
    before: Option<Before>,
    /// The number of the latest press whose state was kept for "oops", or of the last oops that ran: the state of an
    /// older press that waited for a container's entries is not kept once they start.
    kept_press: u64,
    /// Milliseconds the station's output played since the last press on a surface of the station, for the triggers of
    /// inactivity, and the rules of those that fired since then (D100).
    quiet: u64,
    quiet_fired: BTreeSet<ConfigKey>,
    /// As `quiet`, since the last press or the start of the station's mode, whichever came later: the inactivity of a
    /// mode's rule counts from when the mode started (D158).
    mode_quiet: u64,
    /// The rules of inactivity whose stop was fading out when a call of the API ended the fade, each with the
    /// milliseconds the output played since: such a rule counts from the call in place of `quiet` or `mode_quiet`,
    /// until the next press, so that it can stop what plays again after its time without the call putting off any
    /// other rule's count (F-RULE-2).
    quiet_since_call: BTreeMap<ConfigKey, u64>,
}

/// The sleep timer whose stop a fade is, which a call of the API that ends the fade lets count again (F-RULE-2).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sleep {
    /// A rule of inactivity of the station with `playback.stop`, as the template `sleep-timer` writes it.
    Inactive { station: ConfigKey, rule: ConfigKey },
    /// A timer of `playback.stop` with `after` that every press starts again (`from: last-press`), which ran out.
    Timer {
        station: ConfigKey,
        timer: ConfigKey,
        stop: timer::Stopping,
    },
}

/// What a station's output played and at what volume before a press that started something there, and the record
/// its owner had of the item the press started (D70, D72).
#[derive(Debug, Clone)]
struct Before {
    /// The number of the press, among those on every station.
    press: u64,
    /// Milliseconds since the press.
    age: u64,
    /// The request the output played or had paused at the press, which an oops finds still there if the press left
    /// it.
    play: Option<PlayId>,
    /// What played of Jukelet's, or was starting; nothing if nothing did or something was paused.
    played: Option<playback::Left>,
    volume: Option<u8>,
    /// What the press started, if it started an item.
    started: Option<Started>,
}

/// The item a press started, for its owner, with the entries of its queue that follow it, each with the record the
/// owner had of it before the press: an oops puts back those that played since (D72).
#[derive(Debug, Clone)]
struct Started {
    owner: ConfigKey,
    /// The item first, then the entries after it.
    records: Vec<(ItemId, Option<progress::Progress>)>,
}

impl Started {
    fn item(&self) -> ItemId {
        self.records[0].0
    }
}

impl Station {
    fn new(
        setup: StationSetup,
        screens: &BTreeMap<ConfigKey, Screen>,
        behaviours: &Behaviours,
    ) -> Self {
        let profile = setup.profiles.default_profile().clone();
        let shown = shown(screens, behaviours, &profile, None);
        Self {
            key: setup.key,
            output: setup.output,
            navigation: Navigation::new(shown, profile.home),
            lights: Lights::new(setup.light),
            profiles: setup.profiles,
            active: profile.key,
            private: None,
            idle: 0,
            toggled: None,
            lists: BTreeMap::new(),
            trees: BTreeMap::new(),
            searched: BTreeMap::new(),
            exploration: rules::Exploration::default(),
            pin: None,
            pinning: None,
            failures: 0,
            locked: None,
            before: None,
            kept_press: 0,
            quiet: 0,
            quiet_fired: BTreeSet::new(),
            mode_quiet: 0,
            quiet_since_call: BTreeMap::new(),
        }
    }

    /// Someone pressed a key of the station: the time of the triggers of inactivity starts again (D100).
    fn touched(&mut self) {
        self.quiet = 0;
        self.quiet_fired.clear();
        self.mode_quiet = 0;
        self.quiet_since_call.clear();
    }

    /// The station's active profile.
    fn active_profile(&self) -> &Profile {
        match &self.private {
            Some(private) => private,
            None => (self.profiles.get(&self.active)).unwrap_or(self.profiles.default_profile()),
        }
    }

    /// A profile of the station: one it offers, or the private profile active on it.
    fn profile(&self, key: &ConfigKey) -> Option<&Profile> {
        match &self.private {
            Some(private) if private.key == *key => Some(private),
            _ => self.profiles.get(key),
        }
    }

    /// Whether the station's active profile keeps a device from switching the station away from it: a private profile
    /// that does not allow it (F-PRF-3).
    fn holds_devices(&self) -> bool {
        !self.active_profile().lets_devices_switch()
    }

    /// How long the station may be left alone before it goes back to its default profile, in milliseconds: nothing
    /// while the default is active, or when the active profile does not return.
    fn returns_after(&self) -> Option<u64> {
        let default = self.profiles.default_profile();
        if self.active == default.key {
            return None;
        }
        (self.active_profile().returns_after()).map(|seconds| u64::from(seconds) * 1000)
    }

    /// Whether the station waits for time to go by: a return, a surface that may dim, a press on play and pause
    /// waiting for an answer, or a lock.
    fn waits(&self) -> bool {
        self.returns_after().is_some()
            || self.lights.wait()
            || self.toggled.is_some()
            || self.locked.is_some()
            || self.before.is_some()
    }
}

#[derive(Debug, Clone)]
struct List {
    entries: Vec<Item>,
    from: Option<Origin>,
}

/// What a tree listed below one of its nodes.
#[derive(Debug, Clone)]
struct Branch {
    /// The node's name, which its screen is named by.
    name: String,
    nodes: Vec<Node>,
    entries: Vec<Item>,
    /// The grid of the surface that opened the node: where its screen takes more than one page of it, the screen has
    /// a key that searches it by letters (D122).
    grid: Option<Grid>,
    /// For each surface that reached it, by the surface's name, which it keeps when it leaves and comes back, the nodes
    /// it was reached through, the nearest first, as the rules of exploration read them (D123): a node may be reached
    /// by different ways on different surfaces.
    routes: BTreeMap<String, Vec<NodeAt>>,
}

/// What a search of a node by letters narrows (F-EXP-4).
#[derive(Debug, Clone)]
struct Searched {
    /// The grid of the surface that began the search: a screen of letters takes one page of it where it can (D120).
    grid: Option<Grid>,
    /// What the node lists, as its trees answered the search.
    listing: Candidates,
    /// What its trees found for a first key typed, by the key's label, where the listing is not whole.
    first: BTreeMap<String, Candidates>,
}

/// Child nodes and entries that a search narrows, and whether they are all its trees have (D120).
#[derive(Debug, Clone, Default)]
struct Candidates {
    nodes: Vec<Node>,
    entries: Vec<Item>,
    whole: bool,
}

/// A press that began a search, or typed its first letter, while the trees answer.
#[derive(Debug, Clone)]
struct Searching {
    /// The search with the letter typed, if one was.
    search: Search,
    prefixes: Vec<String>,
    key: usize,
    /// The screen and page the surface showed: what is found opens, or the key is marked, only while it is the same.
    at: Option<(ScreenId, usize)>,
}

/// A press that opened a node of a tree, while the tree lists what is below it.
#[derive(Debug, Clone)]
struct Exploring {
    node: NodeAt,
    name: String,
    key: usize,
    /// The nodes it is reached through, the nearest first.
    route: Vec<NodeAt>,
    /// The screen and page the surface showed: the node's screen opens, or the key is marked, only while it is the same.
    at: Option<(ScreenId, usize)>,
}

#[derive(Debug, Clone)]
struct Entering {
    item: ItemId,
    key: usize,
    /// The screen and page the surface showed: the list opens, or the key is marked, only while it is the same.
    at: Option<(ScreenId, usize)>,
    from: Option<Origin>,
    /// What comes of the entries: a list, or the first of them playing ([`Enter::List`], [`Enter::Entries`]).
    then: Enter,
    /// Whether the entries are shown on a list as well once the first of them plays (`core.on-enter:
    /// play-and-list`).
    and_list: bool,
    /// The collection whose rule takes the entries of the container listed (F-COL-1); none for a container entered
    /// itself.
    collection: Option<ItemId>,
    /// The state of the station before the press, for "oops" (D70), while the entries an entry of which the press
    /// plays are listed. It does not age meanwhile: a source answers within seconds, and the household's time is
    /// minutes.
    before: Option<Before>,
}

/// How a queue goes on: by itself, after an item came to its end, or by a press on next or previous at `at` (the
/// surface and the key), or a call of the API for them without one.
#[derive(Debug, Clone, Copy)]
enum GoingOn {
    ByItself,
    Skip {
        at: Option<(SurfaceId, usize)>,
        by: isize,
    },
}

/// A queue that goes on to an entry the node does not know yet, which waits for its source to say what it is: where it
/// goes on, how, and what its output played as it began to wait, so that it does not go on over a play started since.
#[derive(Debug, Clone)]
struct AwaitedNext {
    following: Following,
    going: GoingOn,
    playing: Option<PlayId>,
    /// The station a call of the API acted on, which goes on once the entry is known if it still plays on the output;
    /// none for a press, whose surface says, and for the queue that goes on by itself.
    called: Option<ConfigKey>,
}

/// What a queue goes on to ([`Core::next_to_play`]): an entry to play, an entry to ask for first, an entry that cannot
/// be asked for and why, or its end.
enum Next {
    Play(Following),
    Wait(Vec<Output>),
    Refused(Following, ItemId, Refusal),
    Over,
}

/// A press on an item of the setup that the node does not know yet, which waits for its source to say what it is.
#[derive(Debug, Clone)]
struct Describing {
    item: ItemId,
    key: usize,
    /// The screen and page the surface showed: the press goes on, or the key is marked, only while it is the same.
    at: Option<(ScreenId, usize)>,
    origin: Option<Origin>,
}

/// What a press on a container does (`core.on-enter`, F-BEH-2; D74).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Enter {
    /// Its entries are shown on a list of their own.
    List,
    /// It plays as a whole, in a form its source offers it in.
    Whole,
    /// Its entries play one after another from the first that plays, as `core.next` says.
    Entries,
}

#[derive(Debug, Clone)]
struct Toggled {
    /// The key pressed, on its surface; none for a call of the API, which marks no key.
    key: Option<(SurfaceId, usize)>,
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

/// The kind of the announcement that says the words of a rule's feedback when it refuses a press (F-RULE-5): a newer
/// refusal replaces one that waits.
pub const REFUSAL_KIND: &str = "refusal";

/// The priority of a refusal's words among the announcements that wait for an output (higher goes first).
pub const REFUSAL_PRIORITY: u8 = 2;

/// How long a refusal's words may wait for the output, in milliseconds: later they no longer answer the press.
pub const REFUSAL_WITHIN_MS: u64 = 10_000;

/// The kind of the announcement of "what's this song?" (F-ACT-8): a newer press replaces one that waits.
pub const NOW_PLAYING_KIND: &str = "now-playing";

/// The kind of the announcement of "what's this?" (F-ACT-9): a newer long press replaces one that waits.
pub const TILE_NAME_KIND: &str = "tile-name";

/// The kind of the announcement that says where an item was pinned (F-EXP-6).
pub const PINNED_KIND: &str = "pinned";

/// How a node of a tree opens for a profile when no surface opened it ([`Core::tree_opening`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeOpening {
    /// A rule keeps the profile from it.
    Refused(rules::Denial),
    /// It opens with what the trees of the nodes `from` list, which may be none: the top of a tree the profile may
    /// explore only branches of, or a node of a tree of the configuration that lists nothing of a source's.
    Open { from: Vec<NodeAt> },
}

/// Why a press that would pin an item did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotPinned {
    /// The screen has a placement of the item already, also one that the profile does not see.
    AlreadyThere,
    /// The profile may not pin, as it might when the menu was opened.
    NotAllowed,
    /// The profile has no screen to pin to now, or no longer the one that was chosen.
    NoScreen,
    /// The change of the configuration was not made: the node keeps none, or what results is not valid.
    NotKept,
}

/// The kind of the announcement of "what time is it?" (F-ACT-10): a newer press replaces one that waits.
pub const TIME_KIND: &str = "time";

/// The kind of the announcement of "who is listening?" (F-ACT-10): a newer press replaces one that waits.
pub const LISTENING_KIND: &str = "listening";

/// The kind of the announcement of "how many are left today?" (F-ACT-10): a newer press replaces one that waits.
pub const LEFT_KIND: &str = "left";

/// The priority of an answer to a press that asks, "what's this song?" and "what's this?", among the announcements
/// that wait for an output, and how long it may wait, in milliseconds: later it no longer answers the press.
pub const ANSWER_PRIORITY: u8 = 2;
pub const ANSWER_WITHIN_MS: u64 = 10_000;

impl Core {
    pub fn new(setup: Setup) -> Self {
        let (profiles, household) =
            household_profiles(setup.profiles, setup.household_profile, &setup.stations);
        let stations = (setup.stations.into_iter())
            .map(|station| Station::new(station, &setup.screens, &setup.behaviours))
            .collect();
        let mut core = Self {
            stations,
            profiles,
            household,
            surfaces: BTreeMap::new(),
            screens: setup.screens,
            behaviours: setup.behaviours,
            playback: Playback::new(
                with_collections(setup.items, &setup.collections),
                setup.transformers,
            ),
            volumes: Volumes::new(),
            lockouts: BTreeMap::new(),
            pending: Vec::new(),
            progresses: progress::Progresses::new(setup.finished_rule),
            favourites: favourite::Favourites::default(),
            collections: by_item(setup.collections),
            trees: by_key(setup.trees),
            series: series::AllSeries::new(setup.series),
            entering: BTreeMap::new(),
            describing: BTreeMap::new(),
            awaiting_next: BTreeMap::new(),
            next_answers: BTreeMap::new(),
            exploring: BTreeMap::new(),
            searching: BTreeMap::new(),
            household_slots: setup.household_slots,
            keys: BTreeMap::new(),
            timings: setup.gestures,
            checks: 0,
            clock: time::Clock::default(),
            identifiers: identifiers::Identifiers::default(),
            history: history::Recorder::default(),
            draws: 0x9E37_79B9_7F4A_7C15,
            presses: 0,
            acts: Vec::new(),
            pin_keys: BTreeSet::new(),
            notice: None,
            counters: counter::Counters::new(counters_of(&setup.rules)),
            rules: setup.rules,
            schedules: schedule::Schedules::default(),
            timers: timer::Timers::default(),
            mode_setups: by_mode(setup.modes),
            scenes: setup.scenes,
            modes: mode::Modes::default(),
            occurred: Vec::new(),
            chain: playback::Cause::default(),
            requested: BTreeSet::new(),
            asked: BTreeMap::new(),
            logged: Vec::new(),
            interacted: Vec::new(),
            output_accounts: setup.output_accounts,
        };
        core.settle_ceilings();
        core
    }

    /// Gives each station's output its volume ceiling: the active profile's, or the lowest `volume.max` of the rules
    /// that bind the station now where that is lower (ADR 0009). The ceilings follow the time of day, the active
    /// profile and the configuration: the core settles them again at the end of every step.
    fn settle_ceilings(&mut self) {
        let ceilings = (0..self.stations.len())
            .map(|s| {
                let station = &self.stations[s];
                let own = station.active_profile().volume_ceiling;
                let ceiling = match self.rules.ceiling(&self.facts(s, &station.active)) {
                    Some(ruled) if ruled.percent < own => volume::Ceiling {
                        percent: ruled.percent,
                        rule: Some(ruled.rule),
                    },
                    _ => volume::Ceiling {
                        percent: own,
                        rule: None,
                    },
                };
                (station.output.clone(), ceiling)
            })
            .collect();
        self.volumes.set_ceilings(ceilings);
    }

    /// Settles what each station's active profile may explore now (F-EXP-7, D123): as the ceilings, it follows the time
    /// of day, the active profile and the configuration. Where it changed, the station's screens of trees are made
    /// again. While anything is denied, the screens of nodes the rules do not let be explored, however a surface
    /// reached them, are left for the screen before them, a library screen where the whole branch is denied (D124):
    /// also one that opened in the step, as a node whose tree answered after a window opened. So is the top of a tree
    /// whose allowed branches changed, which showed them in place of what the tree lists.
    fn settle_exploration(&mut self) -> Vec<Output> {
        let mut events = Vec::new();
        for s in 0..self.stations.len() {
            let mut now = self
                .rules
                .exploration(&self.facts(s, &self.stations[s].active));
            if !now.is_open() {
                now = now.with_parents(tree::parents(self.trees.values()));
            }
            let before = core::mem::replace(&mut self.stations[s].exploration, now);
            let changed = before != self.stations[s].exploration;
            if !changed && self.stations[s].exploration.is_open() {
                continue;
            }
            let exploration = &self.stations[s].exploration;
            // A node of a tree of the configuration whose `from` the rules changed showed what it no longer asks for,
            // or lacks what it may ask for now.
            let refrom = |node: &NodeAt| {
                let routes = self.routes(s, node);
                changed
                    && self.listed_from(&before, node, &routes)
                        != self.listed_from(exploration, node, &routes)
            };
            let gone = |node: &NodeAt| {
                self.denied_at(s, node).is_some()
                    || (node.node.is_none()
                        && before.roots(&node.source) != exploration.roots(&node.source))
                    || refrom(node)
            };
            let gone: Vec<ScreenId> = (self.stations[s].navigation.made())
                .filter(|id| match id {
                    ScreenId::Tree(node) => gone(node),
                    ScreenId::Letters(search, _) | ScreenId::Found(search) => gone(&search.node),
                    _ => false,
                })
                .cloned()
                .collect();
            let navigation = &mut self.stations[s].navigation;
            for id in &gone {
                navigation.remake(id, None);
            }
            if !gone.is_empty() {
                events.extend(navigation.settle());
            }
            if changed || !gone.is_empty() {
                self.remake_lists(s);
            }
        }
        events
    }

    /// An announcement that began in the step is heard no louder than the station's ceiling: the volume is asked for
    /// before the clip, so that no part of it is louder. One that is over gives the volume back, before what plays
    /// again after it.
    fn settle_announcement_volumes(&mut self, events: &mut Vec<Output>, effects: &mut Vec<Output>) {
        /// Puts `outputs` where they belong: events with the events, effects before the first effect that `before`
        /// picks, or last.
        fn place(
            outputs: Vec<Output>,
            before: impl Fn(&Effect) -> bool,
            events: &mut Vec<Output>,
            effects: &mut Vec<Output>,
        ) {
            let found = (effects.iter())
                .position(|effect| matches!(effect, Output::Effect(effect) if before(effect)));
            let mut at = found.unwrap_or(effects.len());
            for output in outputs {
                match output {
                    Output::Event(_) => events.push(output),
                    _ => {
                        effects.insert(at, output);
                        at += 1;
                    }
                }
            }
        }
        let speaking: Vec<ConfigKey> = self.playback.speaking().cloned().collect();
        for output in &speaking {
            let lowered = self.volumes.announced(output);
            let clip = |effect: &Effect| match effect {
                Effect::PlayClip { output: on, .. } | Effect::Overlay { output: on, .. } => {
                    on == output
                }
                _ => false,
            };
            place(lowered, clip, events, effects);
        }
        let over: Vec<ConfigKey> = (self.volumes.announcing())
            .filter(|output| !speaking.contains(output))
            .cloned()
            .collect();
        for output in &over {
            let raised = self.volumes.spoken(output);
            let again =
                |effect: &Effect| matches!(effect, Effect::Play { output: on, .. } if on == output);
            place(raised, again, events, effects);
        }
    }

    /// The context of a command on the station `s`, or on its output, by `by`, which rules are checked against. A user's
    /// command on the output sees the station's mode, as the output's rules do: a mode is active on the station that
    /// plays there, and no two stations play on one output.
    fn facts<'a, 'b: 'a>(&'a self, s: usize, by: impl Into<Bound<'b>>) -> rules::Facts<'a> {
        let station = &self.stations[s];
        let acting = match by.into() {
            Bound::Profile(profile) => rules::Acting::Station {
                station: &station.key,
                profile,
            },
            Bound::User(owner) => rules::Acting::User { owner },
        };
        rules::Facts {
            acting,
            output: &station.output,
            minute: (self.clock.now()).map(|now| rules::minute_of_day(now.unix_ms, now.offset_s)),
            counts: self.counters.today(self.clock.now().map(|now| now.date)),
            mode: self.modes.active(&station.key),
        }
    }

    /// The counters of `profile` with what it has played today of each, and the counts its rules compare them with
    /// (D108): the PoC's "today 0 of 1". A counter of a rule that binds another profile only is not the profile's, and
    /// neither is a condition of such a rule. The counts a mode's rules compare with are listed whether the mode is
    /// active or not, since a count is the profile's on every station and a mode is a station's (D157).
    pub fn counts(&self, profile: &ConfigKey) -> Vec<counter::Count> {
        let today = self.counters.today(self.clock.now().map(|now| now.date));
        (self.rules.iter())
            .filter(|rule| rule.may_bind(profile))
            .filter_map(|rule| Some((rule, rule.counter.as_ref()?)))
            .map(|(rule, counter)| counter::Count {
                counter: counter.name.clone(),
                rule: rule.key.clone(),
                count: today.count(profile, &counter.name),
                at_least: self.rules.limits(&counter.name, profile),
                minutes: counter.time,
            })
            .collect()
    }

    /// Whether the household has a counter of this name.
    pub fn has_counter(&self, counter: &Slug) -> bool {
        self.counters.has(counter)
    }

    /// Follows the sessions for the counters after a step, and counts what was heard for long enough (D107).
    fn settle_counters(&mut self) -> Vec<Output> {
        let date = self.clock.now().map(|now| now.date);
        let ancestors: Vec<Vec<ItemId>> = (self.playback.sessions())
            .map(|(_, session)| self.playback.ancestors(session.item()))
            .collect();
        let seen: Vec<counter::Seen<'_>> = (self.playback.sessions().zip(&ancestors))
            .map(|((output, session), ancestors)| {
                let item = session.item();
                counter::Seen {
                    output,
                    session: session.started,
                    owner: &session.whose.owner,
                    played: rules::Played {
                        item,
                        item_type: self.playback.item(item).and_then(|known| known.item_type),
                        ancestors,
                        through: self.playback.through(item),
                    },
                    heard: session.state() == SessionState::Playing,
                    by_itself: session.by_itself,
                }
            })
            .collect();
        let (writes, counted) = self.counters.settle(date, &seen);
        self.pending.extend(writes);
        // The count of each counter whose date ended goes to the interaction records of its profile, in the batch that
        // drops it, so that a power cut neither loses it nor records it twice (ADR 0017, F-STAT-3).
        let now = self.clock.now();
        for ended in self.counters.take_ended() {
            if !self.keeps_statistics(&ended.profile) {
                continue;
            }
            let minutes =
                (self.counters.counter(&ended.counter)).is_some_and(|counter| counter.time);
            let limit = (self.rules.limits(&ended.counter, &ended.profile).first()).copied();
            let did = history::Did::Counted {
                counter: ended.counter,
                count: ended.count,
                minutes,
                limit,
            };
            let named = self.history.name(&ended.profile);
            self.pending.extend(named);
            (self.pending).push(history::interacted(
                &ended.profile,
                now.as_ref(),
                Some(ended.date),
                did,
            ));
        }
        (counted.into_iter())
            .map(|counted| {
                Output::Event(Event::Counted {
                    counter: counted.counter,
                    profile: counted.profile,
                    count: counted.count,
                })
            })
            .collect()
    }

    /// What the rules say now on `station` for `profile` (ADR 0009, D96): the restrictions that apply, the ceiling of the
    /// volume keys and where it comes from, and for `item`, whether a rule denies it, as a press would find it. Nothing
    /// for a station the node does not have, or a profile that cannot be chosen on it and is not active there.
    pub fn explain_rules(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        item: Option<ItemId>,
    ) -> Option<rules::Explanation> {
        let s = self.station(station)?;
        let own = self.stations[s].profile(profile)?.volume_ceiling;
        let facts = self.facts(s, profile);
        let applying = (self.rules.applying(&facts))
            .map(|(rule, restriction)| (rule.key.clone(), restriction.clone()))
            .collect();
        let (ceiling, ceiling_rule) = match self.rules.ceiling(&facts) {
            Some(ruled) if ruled.percent < own => (ruled.percent, Some(ruled.rule)),
            _ => (own.min(LOUDEST), None),
        };
        Some(rules::Explanation {
            minute: facts.minute,
            applying,
            ceiling,
            ceiling_rule,
            denial: item.and_then(|item| self.denial(s, profile, item)),
        })
    }

    /// The rule `explore: deny` that keeps `profile`, as it acts on `station`, from searching the catalogue of
    /// `source`: one that binds it there and selects any node of the source's own tree, since a search finds what
    /// every branch holds ([`rules::Exploration::denial_of_source`]). Nothing when no rule does, and for a station the
    /// core does not run.
    pub fn search_denial(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        source: &ConfigKey,
    ) -> Option<rules::Denial> {
        let s = self.station(station)?;
        if self.rules.is_empty() {
            return None;
        }
        (self.rules.exploration(&self.facts(s, profile))).denial_of_source(source)
    }

    /// The rule that would refuse `profile`, as it acts on `station`, an item a source found for a search, which the
    /// node need not know: a `play: deny` that selects the item, its type, a container its source keeps it in
    /// (`ancestors`, the nearest first, by the identifiers the node gives them) or one the node knows it or such a
    /// container was listed through; or else the `unlock` that keeps it as an entry of a series. The rules a press on
    /// it would meet, so that what a search shows as refused is what a press refuses. Nothing when no rule does, and
    /// for a station the core does not run.
    pub fn found_denial(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        item: ItemId,
        item_type: Option<ItemType>,
        ancestors: &[ItemId],
    ) -> Option<rules::Denial> {
        let s = self.station(station)?;
        if self.rules.is_empty() {
            return None;
        }
        let mut containers: Vec<ItemId> = Vec::new();
        let known = self.playback.ancestors(item);
        for container in ancestors.iter().chain(&known) {
            for container in core::iter::once(container).chain(self.playback.through(*container)) {
                if *container != item && !containers.contains(container) {
                    containers.push(*container);
                }
            }
        }
        let played = rules::Played {
            item,
            item_type: item_type
                .or_else(|| self.playback.item(item).and_then(|known| known.item_type)),
            ancestors: &containers,
            through: self.playback.through(item),
        };
        (self.rules.denial(&self.facts(s, profile), &played))
            .or_else(|| self.locked(s, profile, item))
    }

    /// The account at `source` that `core.account.<source>` names for `profile` under the active mode of `station`,
    /// for no item in particular: the household's and the profile's values, and the mode's, but none set only for an
    /// item or an item type. Whom a search of the source's catalogue asks for. Nothing for a source without accounts
    /// and for a station the core does not run.
    pub fn account_on(
        &self,
        source: &ConfigKey,
        station: &ConfigKey,
        profile: &ConfigKey,
    ) -> Option<Slug> {
        let s = self.station(station)?;
        let context = Context {
            profile: Some(profile),
            mode: self.modes.active(&self.stations[s].key),
            ..Context::default()
        };
        let key = behaviour::account_key(source.name());
        match self.behaviours.value(&key, &context) {
            Some(Value::Text(account)) => account.parse().ok(),
            _ => None,
        }
    }

    /// What the rules of exploration let `profile` explore as it acts on the station `s` now (F-EXP-7), with the
    /// parents of the nodes of the trees of the configuration, as the station's own is settled.
    fn exploration_of(&self, s: usize, profile: &ConfigKey) -> rules::Exploration {
        let exploration = self.rules.exploration(&self.facts(s, profile));
        match exploration.is_open() {
            true => exploration,
            false => exploration.with_parents(tree::parents(self.trees.values())),
        }
    }

    /// Whether `key` is a tree of the configuration, which a node of names as `<tree>/<node key>`.
    pub fn has_tree(&self, key: &ConfigKey) -> bool {
        self.trees.contains_key(key)
    }

    /// Whether `node` is a node of a tree of the configuration whose entries come the newest first: their order is
    /// known only once every node it lists `from` is listed whole.
    pub fn lists_newest_first(&self, node: &NodeAt) -> bool {
        (self.trees.get(&node.source))
            .and_then(|tree| tree.nodes.get(node.node.as_deref()?))
            .is_some_and(|defined| defined.newest)
    }

    /// Whether the node `parent` of a tree of the configuration has a child node with the key `child`, as its tree
    /// lists it; nothing for a node of a source's tree, which only its tree can tell.
    pub fn tree_lists(&self, parent: &NodeAt, child: &str) -> Option<bool> {
        let tree = self.trees.get(&parent.source)?;
        let children = match parent.node.as_deref() {
            None => &tree.roots,
            Some(key) => match tree.nodes.get(key) {
                Some(defined) => &defined.children,
                None => return Some(false),
            },
        };
        Some(children.iter().any(|key| key == child))
    }

    /// How `node` opens for `profile` as it acts on `station`, when no surface opened it: refused by the rule that
    /// keeps the profile from it, or else the nodes of sources' trees to list for it, as a press that opens it asks
    /// them. `routes` are the ways it is known to be reached, each the nodes it is below, the nearest
    /// first; with none, it is taken as opened from the library, the strictest, as a surface with no known way is. A
    /// node is refused only where every way is. Nothing for a station the core does not run.
    pub fn tree_opening(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        node: &NodeAt,
        routes: &[Vec<NodeAt>],
    ) -> Option<TreeOpening> {
        let s = self.station(station)?;
        let exploration = self.exploration_of(s, profile);
        let library = [Vec::new()];
        let routes = match routes.is_empty() {
            true => &library[..],
            false => routes,
        };
        Some(self.opening(&exploration, node, routes))
    }

    /// How `node`, reached by one of `routes` (at least one), opens under `exploration`: refused by the rule that keeps
    /// it where every way does; the branches of the top of a tree that may be explored only by branches, which need
    /// nobody to answer; or else the nodes of sources' trees it lists, itself for a node of a source's tree. A node of
    /// the household's that has nothing of its own and lists only what the rules deny is denied by the first of those
    /// rules.
    fn opening(
        &self,
        exploration: &rules::Exploration,
        node: &NodeAt,
        routes: &[Vec<NodeAt>],
    ) -> TreeOpening {
        let mut refused = None;
        for route in routes {
            match exploration.refusal(node, route) {
                Some(denial) => refused = Some(denial),
                None => {
                    refused = None;
                    break;
                }
            }
        }
        if let Some(denial) = refused {
            return TreeOpening::Refused(denial);
        }
        if node.node.is_none() && exploration.roots(&node.source).is_some() {
            return TreeOpening::Open { from: Vec::new() };
        }
        let from = self.listed_from(exploration, node, routes);
        if from.is_empty()
            && let Some(tree) = self.trees.get(&node.source)
            && !tree.lists_own(node.node.as_deref())
        {
            let denial = (tree.from(node.node.as_deref()).iter()).find_map(|listed| {
                (routes.iter()).find_map(|route| {
                    let mut through = vec![node.clone()];
                    through.extend_from_slice(route);
                    exploration.denial(listed, &through)
                })
            });
            if let Some(denial) = denial {
                return TreeOpening::Refused(denial);
            }
        }
        TreeOpening::Open { from }
    }

    /// What `node` shows `profile` as it acts on `station`, as its screen would, from what the trees of the nodes it
    /// lists `from` listed: for a node of a tree of the configuration its own child nodes and items with those
    /// entries; its child nodes that the rules let the profile explore through it, or for the top of a tree it
    /// may explore only branches of, those branches; and its entries without those `core.hidden` hides for the
    /// profile (F-SRC-6). `routes` are as [`tree_opening`](Self::tree_opening) takes them. Nothing for a node a tree of
    /// the configuration does not have, and for a station the core does not run.
    #[allow(clippy::too_many_arguments)]
    pub fn tree_branch(
        &self,
        station: &ConfigKey,
        profile: &ConfigKey,
        node: &NodeAt,
        routes: &[Vec<NodeAt>],
        nodes: Vec<Node>,
        entries: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
    ) -> Option<(Vec<Node>, Vec<Item>)> {
        let s = self.station(station)?;
        let exploration = self.exploration_of(s, profile);
        if node.node.is_none()
            && let Some(roots) = exploration.roots(&node.source)
        {
            let branches = (roots.into_iter())
                .filter_map(|root| {
                    let name = self.node_name(s, &root, None);
                    Some(Node {
                        key: root.node?,
                        name,
                    })
                })
                .collect();
            return Some((branches, Vec::new()));
        }
        let (nodes, entries) = match self.trees.get(&node.source) {
            Some(tree) => tree.branch(node.node.as_deref(), entries, released, |item| {
                self.playback.item(item).cloned()
            })?,
            None => (nodes, entries),
        };
        let library = [Vec::new()];
        let routes = match routes.is_empty() {
            true => &library[..],
            false => routes,
        };
        let allowed = |child: &Node| {
            let at = NodeAt {
                source: node.source.clone(),
                node: Some(child.key.clone()),
            };
            (routes.iter()).any(|route| {
                let mut through = vec![node.clone()];
                through.extend_from_slice(route);
                exploration.denial(&at, &through).is_none()
            })
        };
        let nodes = nodes.into_iter().filter(allowed).collect();
        let entries = (entries.into_iter())
            .filter(|entry| !self.hidden_from(s, profile, entry))
            .collect();
        Some((nodes, entries))
    }

    /// The rule that refuses to play `item` on the station `s` for `profile`, who acts there: the item as the node
    /// knows it, with the containers its source keeps it in (D99) and those it was listed through (D95); or else the
    /// `unlock` that keeps it, which passes over what a `play: deny` refuses (D155).
    fn denial<'b>(
        &self,
        s: usize,
        by: impl Into<Bound<'b>>,
        item: ItemId,
    ) -> Option<rules::Denial> {
        if self.rules.is_empty() {
            return None;
        }
        let by = by.into();
        (self.play_denial(s, by, item)).or_else(|| self.locked(s, by, item))
    }

    /// The rule `play: deny` that refuses `profile` everything that plays on the station `s` now.
    fn denial_of_anything(&self, s: usize, profile: &ConfigKey) -> Option<rules::Denial> {
        if self.rules.is_empty() {
            return None;
        }
        self.rules.denial_of_anything(&self.facts(s, profile))
    }

    /// The rule `play: deny` that refuses to play `item` on the station `s` for `by`.
    fn play_denial<'b>(
        &self,
        s: usize,
        by: impl Into<Bound<'b>>,
        item: ItemId,
    ) -> Option<rules::Denial> {
        self.play_denial_in(&self.facts(s, by), item)
    }

    /// The rule `play: deny` that refuses to play `item` where `facts` hold.
    fn play_denial_in(&self, facts: &rules::Facts<'_>, item: ItemId) -> Option<rules::Denial> {
        let ancestors = self.playback.ancestors(item);
        let played = rules::Played {
            item,
            item_type: self.playback.item(item).and_then(|known| known.item_type),
            ancestors: &ancestors,
            through: self.playback.through(item),
        };
        self.rules.denial(facts, &played)
    }

    /// The rule `unlock` that keeps `item` from `by` on the station `s` (F-PRG-3, D155): an entry of a series the
    /// rule holds for, after the first entry the profile whose progress it reads has not finished.
    fn locked<'b>(
        &self,
        s: usize,
        by: impl Into<Bound<'b>>,
        item: ItemId,
    ) -> Option<rules::Denial> {
        if !self.series.has(item) {
            return None;
        }
        let by = by.into();
        let facts = self.facts(s, by);
        (self.rules.unlocking(&facts).into_iter()).find_map(|(series, denial)| {
            let unlocked = self.unlocked(s, by, &series)?;
            let at = (unlocked.entries.iter()).position(|entry| *entry == item)?;
            (at > unlocked.open && !unlocked.denied.contains(&item)).then_some(denial)
        })
    }

    /// The entries of series that `unlock` keeps from the active profile of the station `s` now, with the badge of the
    /// rule's feedback, which their keys show, and those a `play: deny` keeps from it, which it passes over (D155).
    fn locked_entries(&self, s: usize) -> navigation::Unlocked {
        let mut unlocked = navigation::Unlocked::default();
        if self.rules.is_empty() {
            return unlocked;
        }
        let active = &self.stations[s].active;
        for (series, denial) in self.rules.unlocking(&self.facts(s, active)) {
            if let Some(of) = self.unlocked(s, active, &series) {
                for entry in of.entries.iter().skip(of.open + 1) {
                    if !of.denied.contains(entry) {
                        (unlocked.locked.entry(*entry)).or_insert(denial.feedback.badge);
                    }
                }
                unlocked.passed.insert(series, of.denied);
            }
        }
        unlocked
    }

    /// The entries of `series` that `by` can play on the station `s`, in the series' order, and the place of the last
    /// that `unlock` lets it play: the first that the profile whose counts its rules compare has not finished, or the
    /// last entry when it finished them all (D155). An entry the station's output cannot play, the profile does not see
    /// or a `play: deny` keeps from `by` is passed over, as "continue series" under `unlock` passes it over, so that it
    /// does not hold back those after it.
    fn unlocked<'b>(
        &self,
        s: usize,
        by: impl Into<Bound<'b>>,
        series: &ConfigKey,
    ) -> Option<Unlock> {
        let on = self.playback.on(&self.stations[s].output);
        let entries = self.series.playable(series)?;
        // The rules are asked once for each entry.
        let facts = self.facts(s, by);
        let profile = facts.acting.counted();
        let denied: BTreeSet<ItemId> = (entries.iter())
            .filter(|entry| self.play_denial_in(&facts, **entry).is_some())
            .copied()
            .collect();
        let mode = self.modes.active(&self.stations[s].key);
        let usable = |entry: ItemId| {
            on.usable(entry, &self.behaviours, profile, mode) && !denied.contains(&entry)
        };
        let finished = |entry: ItemId| {
            (self.progresses.get(profile, entry)).is_some_and(|progress| progress.finished)
        };
        let open = (entries.iter())
            .position(|entry| usable(*entry) && !finished(*entry))
            .unwrap_or(entries.len().saturating_sub(1));
        Some(Unlock {
            entries,
            open,
            denied,
        })
    }

    /// The rule that closes `item` with the badge `limit` to the active profile of the station `s`, as its key shows it
    /// (D145).
    fn closed_item(&self, s: usize, item: ItemId) -> Option<rules::Denial> {
        if self.rules.is_empty() {
            return None;
        }
        let station = &self.stations[s];
        let denials = self.rules.play_denials(&self.facts(s, &station.active));
        navigation::closed_item(
            item,
            &denials,
            &self.collections,
            self.playback.on(&station.output),
        )
    }

    /// The command gate of playback (ADR 0009): `item` plays on the output of the station `s`, as [`Playback::play`]
    /// says, unless a rule denies it to `by`, who acts (F-SES-2), and then the command is refused with the rule and its
    /// feedback. `whose` is the session that plays it: a new one, or for "oops", "next", "previous" and a queue's next
    /// item the session that goes on, with its owner and the accounts it took.
    #[allow(clippy::too_many_arguments)]
    fn play<'a>(
        &mut self,
        s: usize,
        surface: Option<SurfaceId>,
        item: ItemId,
        origin: Option<Origin>,
        by: impl Into<Bound<'a>>,
        whose: Whose,
        start_ms: u64,
        queue: Option<Queue>,
    ) -> Vec<Output> {
        if let Some(denial) = self.denial(s, by, item) {
            return vec![Output::Event(Event::PlayRefused {
                surface,
                item,
                reason: Refusal::Restricted {
                    rule: denial.rule,
                    feedback: denial.feedback,
                },
            })];
        }
        let output = self.stations[s].output.clone();
        if let Some(refused) = self.not_now(&output, surface, item, &whose) {
            return refused;
        }
        (self.playback).play(&output, surface, item, origin, whose, start_ms, queue)
    }

    /// A user's play of `item` on `output` ([`Input::PlayRequested`]): checked for the user, who is bound only by the
    /// rules of the output and of the household, and belonging to the user's acting profile, or to the household's
    /// profile without one or with one the household does not have (F-SES-2, F-SES-9).
    fn user_play(&mut self, output: ConfigKey, item: ItemId, user: User) -> Vec<Output> {
        let Some(s) = self.stations_on(&output).first().copied() else {
            return vec![Output::Event(Event::PlayRefused {
                surface: None,
                item,
                reason: Refusal::OutputUnavailable { output },
            })];
        };
        let owner = (user.profile)
            .filter(|profile| self.profiles.contains_key(profile))
            .unwrap_or_else(|| self.household.clone());
        // An item the output already plays for the owner goes on from where it is, as after a press.
        let start_ms = (self.playback.here(&output, item, &owner))
            .unwrap_or_else(|| self.start_of(s, &owner, item, None, None));
        let whose = Whose::new(owner.clone(), SessionOrigin::User { user: user.name });
        self.play(
            s,
            None,
            item,
            None,
            Bound::User(&owner),
            whose,
            start_ms,
            None,
        )
    }

    /// A new session of `owner` that a press on `surface` of the station `s` starts.
    fn press_session(&self, s: usize, surface: SurfaceId, owner: ConfigKey) -> Whose {
        let station = self.stations[s].key.clone();
        Whose::new(owner, SessionOrigin::Station { station, surface })
    }

    /// The refusal of a play of `item` on `output` in the session `whose`, when the account it would stream the item
    /// with is not signed in (F-SRC-9): the one the session took for the item's source, or, for a source it took none
    /// for, the one its owner hears the item with, whoever pressed, as the mode says that is active on the station of
    /// the surface pressed, or on the output's first station without one ([`Core::account_for`]). An item that is
    /// offline is refused for that instead, as its tile says ([`Playback::play`]). Everything that plays an item passes
    /// here first, through [`Core::not_now`]: [`Core::play`], the key of play and pause, and a queue that goes on on an
    /// output without a station.
    fn unauthorised(
        &self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        item: ItemId,
        whose: &Whose,
    ) -> Option<Vec<Output>> {
        if self.playback.offline(output, item) {
            return None;
        }
        // The mode is that of the station whose surface was pressed, as its tiles are drawn and as the host asks the
        // source ([`Core::account`]); of the first station on the output for what no surface asked.
        let mode = self.mode_for(output, surface);
        let (source, account) = (self.playback)
            .unauthorised_with(item, |source| self.account_for(whose, source, item, mode))?;
        Some(vec![Output::Event(Event::PlayRefused {
            surface,
            item,
            reason: Refusal::AuthorisationNeeded { source, account },
        })])
    }

    /// The mode of the station whose surface was pressed, as its tiles are drawn and as the host asks the source
    /// ([`Core::account`]); of the first station on the output for what no surface asked.
    fn mode_for(&self, output: &ConfigKey, surface: Option<SurfaceId>) -> Option<&ConfigKey> {
        let pressed = surface.and_then(|surface| self.station_of(surface));
        pressed
            .or_else(|| self.stations_on(output).first().copied())
            .and_then(|s| self.modes.active(&self.stations[s].key))
    }

    /// The account of `source` to sign in that a refusal of `item` names, for the session `whose` on `output`, when the
    /// source said it needs one to say what the item is: the one the session streams the source with, as
    /// [`Core::unauthorised`] names it for an item the node knows, also while the host has not said yet that it is not
    /// signed in; none for a source the configuration gives no accounts.
    fn account_to_sign_in(
        &self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        source: &ConfigKey,
        item: ItemId,
        whose: &Whose,
    ) -> Option<Slug> {
        let mode = self.mode_for(output, surface);
        self.account_for(whose, source, item, mode)
    }

    /// Forgets, in every session and in all that may go on as one, the account a session took of a source that the
    /// setup no longer gives it, as the source or the account is gone: the session's next request for an item of the
    /// source takes the account anew, as one it never took, and does not name one that no sign-in mends.
    fn keep_accounts(&mut self) {
        let definitions = self.behaviours.definitions();
        let kept = |source: &ConfigKey, account: &Slug| {
            let key = behaviour::account_key(source.name());
            matches!(
                definitions.get(&key).map(|definition| &definition.kind),
                Some(behaviour::Kind::OneOf(accounts)) if accounts.iter().any(|one| one == account.as_str())
            )
        };
        self.playback.keep_accounts(&kept);
        for awaited in self.awaiting_next.values_mut() {
            awaited.following.whose.keep_accounts(&kept);
        }
        let entering = (self.entering.values_mut()).filter_map(|entering| entering.before.as_mut());
        let before = (self.stations.iter_mut()).filter_map(|station| station.before.as_mut());
        for left in entering
            .chain(before)
            .filter_map(|before| before.played.as_mut())
        {
            left.whose.keep_accounts(&kept);
        }
    }

    /// The account of `source` that the session `whose` streams `item` with: the one it took for the source when it
    /// first played an item of it, or, for a source it took none for, the one its owner hears the item with under the
    /// station's mode `mode` (`core.account.<source>`, F-SRC-10). None for a source without accounts.
    fn account_for(
        &self,
        whose: &Whose,
        source: &ConfigKey,
        item: ItemId,
        mode: Option<&ConfigKey>,
    ) -> Option<Slug> {
        (whose.accounts.get(source).cloned()).or_else(|| {
            (self.playback).listener_account(source, item, &self.behaviours, &whose.owner, mode)
        })
    }

    /// Tells the playback the sources of the items that the node's own state keeps: the entries of the lists of
    /// series, at the source their recipe names, and the favourites whose records name one. After a restart the host
    /// knows the source of neither, and both play (D62, F-COL-1), so the core says which account they wait for.
    fn keep_sources(&mut self) {
        let mut kept: BTreeMap<ItemId, ConfigKey> = (self.favourites.sources())
            .map(|(item, source)| (item, source.clone()))
            .collect();
        kept.extend((self.series.kept_at()).map(|(item, source)| (item, source.clone())));
        self.playback.keep_at(kept);
    }

    /// The index of a station by its key.
    fn station(&self, key: &ConfigKey) -> Option<usize> {
        self.stations.iter().position(|station| station.key == *key)
    }

    /// What the presses that rules refused hear: the words of the rule's feedback in the language of the active profile
    /// of the station pressed, in its voice, once a surface. `events` are those of the input alone. Nothing for a
    /// refusal of a rule's action, which no one pressed, nor where the feedback has no words in the profile's language
    /// (D110).
    fn say_refusals(&self, events: &[Output]) -> Vec<Output> {
        let mut said: Vec<Output> = Vec::new();
        let mut surfaces: Vec<SurfaceId> = Vec::new();
        for output in events {
            let (surface, feedback) = match output {
                Output::Event(
                    Event::PlayRefused {
                        surface: Some(surface),
                        reason: Refusal::Restricted { feedback, .. },
                        ..
                    }
                    | Event::ExploreRefused {
                        surface, feedback, ..
                    }
                    | Event::ResumeRefused {
                        surface: Some(surface),
                        feedback,
                        ..
                    }
                    | Event::ScreenRefused {
                        surface, feedback, ..
                    },
                ) => (*surface, feedback),
                _ => continue,
            };
            let Some(s) = (self.surfaces.get(&surface)).and_then(|station| self.station(station))
            else {
                continue;
            };
            let profile = self.stations[s].active_profile();
            let language = message::Language::of(profile.language.as_deref());
            let Some(words) = feedback.say.get(&language) else {
                continue;
            };
            if surfaces.contains(&surface) {
                continue;
            }
            surfaces.push(surface);
            let message = message::Message::new(message::HOUSEHOLD_WORDS)
                .with("words", message::Value::Text(words.clone()));
            said.push(self.speak(
                s,
                message,
                REFUSAL_KIND,
                REFUSAL_PRIORITY,
                REFUSAL_WITHIN_MS,
                Some(surface),
            ));
        }
        said
    }

    /// `message`, said on the output of the station `s` in the language and the voice of its active profile.
    fn speak(
        &self,
        s: usize,
        message: message::Message,
        kind: &str,
        priority: u8,
        within_ms: u64,
        surface: Option<SurfaceId>,
    ) -> Output {
        let station = &self.stations[s];
        let profile = station.active_profile();
        Output::Effect(Effect::Speak {
            output: station.output.clone(),
            message,
            language: message::Language::of(profile.language.as_deref()),
            voice: profile.voice.clone(),
            kind: kind.into(),
            priority,
            within_ms,
            surface,
        })
    }

    /// "What's this song?" on the station `s` (F-ACT-8): what its output plays or holds paused of Jukelet's. One sound
    /// of the library that is not live, as a track, a file or an episode, is said by its title in the library, as the
    /// household knows it, with the artist the output names if it names one; anything else, as a radio station or an
    /// album played as one request, by the title and the artist the output says it plays, else by the item's title, and
    /// a live stream whose output names no title is a station that does not tell. It is said as an announcement, so
    /// that what plays goes on as it was after it, and it is no press that plays: progress, limits and history do not
    /// hear of it. With nothing there the key is marked as refused.
    fn say_now_playing(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let Some(session) = self.playback.session(&output) else {
            self.stations[s].navigation.refuse(surface, key);
            return vec![Output::Event(Event::SayRefused { surface, output })];
        };
        let text = |text: &str| message::Value::Text(text.into());
        let item = self.playback.item(session.item());
        let known = item.map_or(session.title(), |item| item.title.as_str());
        // One sound of the library, as a track, a file or an episode, keeps the name the household knows it by; what
        // holds entries and plays as one request, as an album of a service, is named by the output, entry by entry.
        let track = !session.live()
            && !item.is_some_and(|item| {
                (item.item_type).is_some_and(|kind| behaviour::CONTAINERS.contains(&kind))
            });
        let told = &session.told;
        let title = match (&told.title, track) {
            (Some(title), false) => Some(title.as_str()),
            _ if track || !session.live() => Some(known),
            _ => None,
        };
        let message = match (title, &told.artist) {
            (Some(title), Some(artist)) => message::Message::new(message::NOW_PLAYING_BY)
                .with("title", text(title))
                .with("artist", text(artist)),
            (Some(title), None) => {
                message::Message::new(message::NOW_PLAYING).with("title", text(title))
            }
            (None, Some(artist)) => {
                message::Message::new(message::NOW_PLAYING_ARTIST).with("artist", text(artist))
            }
            (None, None) => message::Message::new(message::STATION_DOES_NOT_SAY),
        };
        vec![self.speak(
            s,
            message,
            NOW_PLAYING_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// "What time is it?" on the station `s` (F-ACT-10): the household's time, in its time zone, to the minute; said
    /// "about" while the clock is not trusted (ADR 0018), and that the node does not know it before it read a clock.
    fn say_time(&self, s: usize, surface: SurfaceId) -> Vec<Output> {
        let message = match self.clock.now() {
            Some(now) => {
                let minutes = rules::minute_of_day(now.unix_ms, now.offset_s);
                let key = match now.confidence {
                    time::Confidence::Trusted => message::TIME_NOW,
                    time::Confidence::Uncertain => message::TIME_ABOUT,
                };
                message::Message::new(key)
                    .with("hour", message::Value::Number(i64::from(minutes / 60)))
                    .with(
                        "minute",
                        message::Value::Text(format!("{:02}", minutes % 60)),
                    )
            }
            None => message::Message::new(message::TIME_UNKNOWN),
        };
        vec![self.speak(
            s,
            message,
            TIME_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// "Who is listening?" on the station `s` (F-ACT-10): the name of its active profile, whose limits, progress and
    /// language the station goes by; for a private profile, that a private profile listens, and not which (C-04).
    fn say_profile(&self, s: usize, surface: SurfaceId) -> Vec<Output> {
        let profile = self.stations[s].active_profile();
        let message = match profile.private {
            true => message::Message::new(message::LISTENING_PRIVATE),
            false => message::Message::new(message::LISTENING)
                .with("name", message::Value::Text(profile.name.clone())),
        };
        vec![self.speak(
            s,
            message,
            LISTENING_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// "How many are left today?" on the key `key` of a surface of the station `s` (F-ACT-10, D110, D111): how far the
    /// count of the rule's counter for the station's active profile is from the least count its condition compares it
    /// with ([`rules::Rule::threshold`]), none below nothing, in the household's words for the profile's language:
    /// `zero` for nothing left if they give it, else the form of the number's plural category, else `other`, with
    /// `{left}` for the number. A rule that does not bind the profile on this station (its scope, or a mode not active
    /// here), words not given in its language, and a node that has not read a clock, whose count of today is not known
    /// yet, say nothing, and the key is marked as refused.
    fn say_left(&mut self, s: usize, surface: SurfaceId, key: usize, left: &Left) -> Vec<Output> {
        let profile = self.stations[s].active.clone();
        let language = message::Language::of(self.stations[s].active_profile().language.as_deref());
        let date = self.clock.now().map(|now| now.date);
        let facts = self.facts(s, &profile);
        let rule = (self.rules.iter()).find(|rule| rule.key == left.rule && rule.binds(&facts));
        let words = rule.filter(|_| date.is_some()).and_then(|rule| {
            let (counter, least) = rule.threshold()?;
            let n = least.saturating_sub(facts.counts.count(&profile, counter));
            let forms = left.say.get(language.tag())?;
            let zero = forms.zero.as_ref().filter(|_| n == 0);
            let form = match message::plural(language, n) {
                message::Plural::One => forms.one.as_ref(),
                message::Plural::Few => forms.few.as_ref(),
                message::Plural::Many => forms.many.as_ref(),
                message::Plural::Other => None,
            };
            let words = zero.or(form).or(forms.other.as_ref())?;
            Some(words.replace("{left}", &format!("{n}")))
        });
        let Some(words) = words else {
            self.stations[s].navigation.refuse(surface, key);
            let output = self.stations[s].output.clone();
            return vec![Output::Event(Event::SayRefused { surface, output })];
        };
        let message = message::Message::new(message::HOUSEHOLD_WORDS)
            .with("words", message::Value::Text(words));
        vec![self.speak(
            s,
            message,
            LEFT_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// "What's this?" on the key `key` of a surface of the station `s` (F-ACT-9): its name, as it is drawn, and not what
    /// it does. A key drawn without words is marked as refused.
    fn say_tile_name(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let navigation = &self.stations[s].navigation;
        // A key that shows nothing is no key: a long press on it does nothing, as a press does.
        if navigation.blank(surface, key) {
            return Vec::new();
        }
        let name = navigation.tile_name(surface, key).map(String::from);
        let Some(name) = name else {
            self.stations[s].navigation.refuse(surface, key);
            let output = self.stations[s].output.clone();
            return vec![Output::Event(Event::SayRefused { surface, output })];
        };
        let message =
            message::Message::new(message::TILE_NAME).with("name", message::Value::Text(name));
        vec![self.speak(
            s,
            message,
            TILE_NAME_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// The index of the station a surface is attached to.
    fn station_of(&self, surface: SurfaceId) -> Option<usize> {
        self.station(self.surfaces.get(&surface)?)
    }

    /// The indexes of the stations that play on `output`: one, as no two share an output (D84), or none.
    fn stations_on(&self, output: &ConfigKey) -> Vec<usize> {
        (self.stations.iter().enumerate())
            .filter(|(_, station)| station.output == *output)
            .map(|(index, _)| index)
            .collect()
    }

    /// The name of a screen a surface can be on, as people read it: a library screen's from the configuration, and a
    /// list's its container's, as the active profile of the surface's station sees it.
    pub fn screen_name(&self, surface: SurfaceId, screen: &ScreenId) -> Option<&str> {
        let station = &self.stations[self.station_of(surface)?];
        station.navigation.screen(screen).map(Screen::name)
    }

    /// How `output` plays `item`, of what the two declare alone (ADR 0015): the first of the item's forms that the
    /// output takes, directly or through a transformer, or why it takes none. The source × output matrix of F-OUT-5 is
    /// made of these answers. Connections are left out, so the answer changes only when a declaration does: a press
    /// is refused first while what the item needs is away. Nothing for an item the core does not know and for an
    /// output that is not attached, which has declared nothing.
    pub fn plan(&self, output: &ConfigKey, item: ItemId) -> Option<Result<Plan, NotPlayable>> {
        self.playback.plan(output, item)
    }

    /// The forms the source of `item` offers it in, in the source's order; nothing for an item the core does not
    /// know. A container that is entered and not played has none.
    pub fn forms(&self, item: ItemId) -> Option<&[Form]> {
        self.playback.item(item).map(|known| &known.forms[..])
    }

    /// Whether a press on `item` opens it: it has entries. The output that does not play such an item whole plays or
    /// lists its entries instead (D74), so its own forms do not say whether a press on it plays.
    pub fn opens(&self, item: ItemId) -> bool {
        (self.playback.item(item)).is_some_and(|known| known.has_children)
    }

    /// The account at `source` that the behaviour `core.account.<source>` names (F-SRC-10): for the profile that is
    /// active at the station of `surface`, in the station's active mode, when the host asks the source for what that
    /// surface shows; without a surface, for nobody in particular, which is what the configuration says for the
    /// household. Either for `item`, if the question is about one: a value set for the item or its type counts, the
    /// type only once its source has described it. Nothing for a source that the configuration gives no accounts, and
    /// for a surface of no station.
    pub fn account(
        &self,
        source: &ConfigKey,
        surface: Option<SurfaceId>,
        item: Option<ItemId>,
    ) -> Option<Slug> {
        let station = match surface {
            Some(surface) => Some(&self.stations[self.station_of(surface)?]),
            None => None,
        };
        let context = Context {
            profile: station.map(|station| &station.active),
            mode: station.and_then(|station| self.modes.active(&station.key)),
            item_type: item.and_then(|item| self.playback.item(item)?.item_type),
            item,
            ..Context::default()
        };
        let key = behaviour::account_key(source.name());
        match self.behaviours.value(&key, &context) {
            Some(Value::Text(account)) => account.parse().ok(),
            _ => None,
        }
    }

    /// The modes of the stations where `profile` is active now, each once, `None` for a station without one; only
    /// `None` for a profile active on no station, which has the household's and its own values.
    pub fn modes_where_active(&self, profile: &ConfigKey) -> Vec<Option<ConfigKey>> {
        let mut modes: Vec<Option<ConfigKey>> = Vec::new();
        for station in (self.stations.iter()).filter(|station| station.active == *profile) {
            let mode = self.modes.active(&station.key).cloned();
            if !modes.contains(&mode) {
                modes.push(mode);
            }
        }
        if modes.is_empty() {
            modes.push(None);
        }
        modes
    }

    /// Whether a favourite that `profile` changes for `item` under the station's mode `mode` is to change at the account
    /// too, as `core.favourite.to-account` says ([`Effect::MarkFavourite`]); the host reads it again before it sends
    /// a mark that waited.
    pub fn favourite_to_account(
        &self,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
        item: ItemId,
    ) -> bool {
        let context = Context {
            profile: Some(profile),
            mode,
            item_type: self.playback.item(item).and_then(|known| known.item_type),
            item: Some(item),
            ..Context::default()
        };
        matches!(
            self.behaviours.value(FAVOURITE_TO_ACCOUNT, &context),
            Some(Value::Boolean(true))
        )
    }

    /// The account at `source` that `core.account.<source>` names for `profile` under the station's mode `mode`, for
    /// `item`: whom a favourite the profile marked is marked at ([`Effect::MarkFavourite`]), and with whom what
    /// follows an item of an artist is listed ([`Effect::ListArtist`]). Nothing for a source without accounts.
    pub fn account_of_profile(
        &self,
        source: &ConfigKey,
        profile: &ConfigKey,
        mode: Option<&ConfigKey>,
        item: ItemId,
    ) -> Option<Slug> {
        let context = Context {
            profile: Some(profile),
            mode,
            item_type: self.playback.item(item).and_then(|known| known.item_type),
            item: Some(item),
            ..Context::default()
        };
        let key = behaviour::account_key(source.name());
        match self.behaviours.value(&key, &context) {
            Some(Value::Text(account)) => account.parse().ok(),
            _ => None,
        }
    }

    /// The account that the request `play` of `item` on `output` names (contract 0.14, D210): for the request of the
    /// output's session, the one the session took for the item's source, or, for a source it took none for yet, the one
    /// its owner hears the item with under the mode of the first station whose output it is ([`Core::account_for`]);
    /// for a request that a later one in the step replaced, the one the owner of the output's session hears it with.
    /// None for an item of a source without accounts, and for an output that plays nothing of Jukelet's.
    fn account_of_play(&self, output: &ConfigKey, play: PlayId, item: ItemId) -> Option<Slug> {
        let session = self.playback.session(output)?;
        let source = self.playback.source_of(item)?;
        let mode = self.output_mode(output);
        match self.playback.current_play(output) == Some(play) {
            true => self.account_for(&session.whose, source, item, mode),
            false => self.account_of_profile(source, &session.whose.owner, mode, item),
        }
    }

    /// The active mode of the first station whose output `output` is, which the account of a request is chosen in.
    fn output_mode(&self, output: &ConfigKey) -> Option<&ConfigKey> {
        (self.stations.iter())
            .find(|station| station.output == *output)
            .and_then(|station| self.modes.active(&station.key))
    }

    /// The account of `item`'s source that `output` streams the item with when it plays it with the client of
    /// `service` in the session `whose` (F-OUT-6): the one the output's configuration names for the source where the
    /// device plays the service with an account of its own (contract 0.15), else the source's account for nobody in
    /// particular; otherwise the one the request names, which the session took for the source or its owner hears the
    /// item with ([`Core::account_for`]). None for an item of a source without accounts.
    fn held_with(
        &self,
        output: &ConfigKey,
        item: ItemId,
        whose: &Whose,
        service: &Slug,
    ) -> Option<playback::Held> {
        let source = self.playback.source_of(item)?.clone();
        let own = (self.playback.accepts(output))
            .is_some_and(|accepts| accepts.own_accounts.contains(service));
        let account = match own {
            true => {
                // The output's key is its instance's and its device's.
                let named = (output.namespace())
                    .and_then(|instance| {
                        self.output_accounts
                            .get(&ConfigKey::local(instance.clone()))
                    })
                    .and_then(|accounts| accounts.get(&source))
                    .cloned();
                let key = behaviour::account_key(source.name());
                named.or_else(|| match self.behaviours.value(&key, &Context::default()) {
                    Some(Value::Text(account)) => account.parse().ok(),
                    _ => None,
                })?
            }
            false => self.account_for(whose, &source, item, self.output_mode(output))?,
        };
        Some(playback::Held { source, account })
    }

    /// The account a session holds: as its request was made, or for one asked for in this step, as it will be.
    fn held_by(&self, output: &ConfigKey, session: &playback::Session) -> Option<playback::Held> {
        match &session.held {
            playback::Holds::Account(held) => Some(held.clone()),
            playback::Holds::Nothing => None,
            playback::Holds::Unnoted => {
                let service = self.playback.service_of(output, session.item())?;
                self.held_with(output, session.item(), &session.whose, &service)
            }
        }
    }

    /// The refusal of a play of `item` on `output` in the session `whose` while the account it would stream with
    /// streams on another output in a session of Jukelet's that holds it ([`Playback::holding`]): one account of a
    /// service streams in one place at a time, and a second stream would stop the first (F-OUT-6). The account is the
    /// one the session took for the item's source, if it took one, and each other session holds the one it took. The
    /// session on `output` itself is replaced by the play, so it holds nothing against it. What someone else plays, and
    /// a stream of the account outside Jukelet, are not known. Every start that [`Core::unauthorised`] lets through
    /// passes here next, as does going on with a paused session.
    fn busy(
        &self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        item: ItemId,
        whose: &Whose,
    ) -> Option<Vec<Output>> {
        let service = self.playback.service_of(output, item)?;
        let held = self.held_with(output, item, whose, &service)?;
        let (other, _) = (self.playback.holding(output))
            .find(|(other, session)| self.held_by(other, session).as_ref() == Some(&held))?;
        Some(vec![Output::Event(Event::PlayRefused {
            surface,
            item,
            reason: Refusal::AccountBusy {
                source: held.source,
                account: held.account,
                output: other.clone(),
            },
        })])
    }

    /// [`Core::unauthorised`], then [`Core::busy`]: the refusal of a play for an account that is not signed in, or
    /// that streams elsewhere. An item that is offline is neither: the play ([`Playback::play`]) refuses it for that.
    fn not_now(
        &self,
        output: &ConfigKey,
        surface: Option<SurfaceId>,
        item: ItemId,
        whose: &Whose,
    ) -> Option<Vec<Output>> {
        if self.playback.offline(output, item) {
            return None;
        }
        (self.unauthorised(output, surface, item, whose))
            .or_else(|| self.busy(output, surface, item, whose))
    }

    /// The key of `surface` marked as refused and why its play was refused, while the mark stays. Nothing for a
    /// key whose press was refused for something other than a play, as a volume at its ceiling.
    pub fn refusal(&self, surface: SurfaceId) -> Option<(usize, &Refusal)> {
        let s = self.station_of(surface)?;
        self.stations[s].navigation.refusal(surface)
    }

    /// What an attached output declared that it plays.
    pub fn accepts(&self, output: &ConfigKey) -> Option<&Accepts> {
        self.playback.accepts(output)
    }

    /// Whether the core knows an item: one of the configuration's, or an entry of a list that a surface shows or may
    /// come back to, or that an output plays or may play again.
    pub fn knows(&self, item: ItemId) -> bool {
        self.playback.item(item).is_some()
    }

    /// A series as the household sees it: its list, with the corrections applied; nothing for a series the
    /// configuration does not have.
    pub fn series(&self, key: &ConfigKey) -> Option<series::Series> {
        self.series.series(key)
    }

    /// The setup of a series, with its recipe.
    pub fn series_setup(&self, key: &ConfigKey) -> Option<&series::SeriesSetup> {
        self.series.setup(key)
    }

    /// The keys of the configuration's series.
    pub fn series_keys(&self) -> impl Iterator<Item = &ConfigKey> {
        self.series.keys()
    }

    /// The title of an item the core knows, as its source describes it, or as it was when a profile marked it.
    pub fn title(&self, item: ItemId) -> Option<&str> {
        (self.playback.title(item))
            .or_else(|| (self.favourites.described(item)).map(|known| known.title.as_str()))
    }

    /// The rules of `rules` that would play an item at a set time which, as far as the node knows its policy now,
    /// its source does not let play so (`no-alarm`, ADR 0015), each with the item: what a configuration that has them
    /// is refused for when it is applied.
    pub fn alarms(&self, rules: &rules::Rules) -> Vec<(ConfigKey, ItemId)> {
        (rules.iter())
            .filter(|rule| rule.clocked())
            .flat_map(|rule| (rule.plays()).map(move |item| (rule.key.clone(), item)))
            .filter(|(_, item)| self.no_alarm(*item))
            .collect()
    }

    /// Whether the node knows the item and its source does not let it play by itself at a set time.
    fn no_alarm(&self, item: ItemId) -> bool {
        (self.playback.item(item)).is_some_and(|item| item.policy.no_alarm)
    }

    /// The favourites of a profile, the one it marked last first (F-ACT-14).
    pub fn favourites(&self, profile: &ConfigKey) -> Vec<ItemId> {
        self.favourites.of(profile)
    }

    /// How far `profile` got in `item` (F-PRG-1), if it began it.
    pub fn progress(&self, profile: &ConfigKey, item: ItemId) -> Option<progress::Progress> {
        self.progresses.get(profile, item).copied()
    }

    /// The station a surface is attached to; nothing for one that is not attached, or whose station left the setup.
    pub fn station_of_surface(&self, surface: SurfaceId) -> Option<&ConfigKey> {
        self.surfaces.get(&surface)
    }

    /// What a press of `gesture` on the key `key` of `surface` would reach, found before the press does anything, as
    /// the surface shows the key now: the profile its key would switch to, by what it stands for or by a step of its
    /// list, a scene's steps included, or by a digit of a screen of a PIN; and what the rules that a press on its
    /// placement sets off do, whatever their conditions and modes say then. Nothing for a surface the core does not
    /// know.
    pub fn press_reaches(&self, surface: SurfaceId, key: usize, gesture: Gesture) -> rules::Reach {
        let Some(s) = (self.surfaces.get(&surface)).and_then(|station| self.station(station))
        else {
            return rules::Reach::default();
        };
        let navigation = &self.stations[s].navigation;
        let mut reach = rules::Reach {
            profiles: navigation.switches(surface, key, gesture),
            ..rules::Reach::default()
        };
        if let Some((Some(screen), Some(placement), _)) = navigation.place(surface, key) {
            let pressed = rules::Trigger::Press { screen, placement };
            for (_, rule) in self.rules.triggered() {
                if rule.trigger.as_ref() == Some(&pressed) {
                    reach.add(&rule.actions);
                }
            }
        }
        reach
    }

    /// What a press with `gesture` on the key `key` of `surface` would reach now, as one value: where the surface is
    /// and the cell it shows at the key, the key's placement and item, what the key is set up as, and what the press and
    /// the rules it sets off reach ([`press_reaches`](Self::press_reaches)). Two values are equal only where the press
    /// would reach the same at both moments, so that a host that keeps a press to be made later makes it only if it
    /// still reaches what it reached when it was kept. What the key shows is left out: a widget's key shows what plays
    /// or the active profile, which changes while the key does the same. None for a surface no station has.
    pub fn press_target(&self, surface: SurfaceId, key: usize, gesture: Gesture) -> Option<String> {
        let s = (self.surfaces.get(&surface)).and_then(|station| self.station(station))?;
        let navigation = &self.stations[s].navigation;
        Some(format!(
            "{:?} {:?} {:?} {:?}",
            navigation.shown_at(surface, key),
            navigation.place(surface, key),
            navigation.set_up_as(surface, key),
            self.press_reaches(surface, key, gesture),
        ))
    }

    /// The items placed on the pages of library screens that the surfaces show now, in the order of the surfaces and
    /// their keys: those whose tiles are in sight, the only ones of the setup a host asks its sources to describe by
    /// itself (D230). Each is given once. A station without a surface, and a page no surface shows, shows nothing; what
    /// this costs grows with the surfaces and their keys, not with the items the household placed.
    pub fn items_in_sight(&self) -> Vec<ItemId> {
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        for (surface, station) in &self.surfaces {
            let Some(s) = self.station(station) else {
                continue;
            };
            for item in self.stations[s].navigation.items_shown(*surface) {
                if seen.insert(item) {
                    items.push(item);
                }
            }
        }
        items
    }

    /// The items of the setup the node will play without a press on their tiles: those its rules play, and the next
    /// of every queue that plays. A host asks their sources for them as it does for those in sight, so that a rule
    /// that fires with nobody looking, and a queue that goes on, find them described. Each is given once; what this
    /// costs grows with the rules and the outputs, not with the items placed.
    pub fn items_to_play(&self) -> Vec<ItemId> {
        let mut seen = BTreeSet::new();
        let ruled = (self.rules.iter()).flat_map(|rule| rule.plays());
        let queued = self.playback.next_items();
        (ruled.chain(queued))
            .filter(|item| seen.insert(*item))
            .collect()
    }

    /// The keys of the node's stations, in the order of the setup.
    pub fn stations(&self) -> impl Iterator<Item = &ConfigKey> {
        self.stations.iter().map(|station| &station.key)
    }

    /// Whether the household has the profile, whose progress, counts and favourites a user may correct: one a station
    /// offers, a private one, which no station offers (F-PRF-3), or one only the remote or a rule plays for, the
    /// household's own profile among them (F-SES-9). Whether the caller may see a private one is the API's to decide.
    pub fn knows_profile(&self, profile: &ConfigKey) -> bool {
        self.profiles.contains_key(profile)
    }

    /// Whether an item is an entry of some series, lost or not: its progress is kept even when no source lists it
    /// (ADR 0012).
    pub fn in_series(&self, item: ItemId) -> bool {
        self.series.has(item)
    }

    /// A station's profiles: those that can be chosen on it, and its default.
    pub fn profiles(&self, station: &ConfigKey) -> Option<&Profiles> {
        Some(&self.stations[self.station(station)?].profiles)
    }

    /// The slots of the screens the node makes for the station `s`: those of its active profile's layout template, or
    /// the household's (F-SCR-3).
    fn slots_of(&self, s: usize) -> Vec<Slot> {
        let profile = self.stations[s].active_profile();
        (profile.screens.slots.as_ref())
            .unwrap_or(&self.household_slots)
            .clone()
    }

    /// A station's active profile.
    pub fn active_profile(&self, station: &ConfigKey) -> Option<&Profile> {
        Some(self.stations[self.station(station)?].active_profile())
    }

    /// Makes `profile` the active one of the station `s`, if it is selectable there and not active already.
    fn switch_profile(&mut self, s: usize, profile: ConfigKey, why: Switch) -> Vec<Output> {
        let station = &self.stations[s];
        if profile == station.active {
            return Vec::new();
        }
        if station.profiles.get(&profile).is_none() {
            return vec![Output::Event(Event::ProfileSwitchRefused {
                station: station.key.clone(),
                profile,
                why: SwitchRefusal::Unselectable,
                surface: None,
            })];
        }
        self.switched(s, profile, None, why)
    }

    /// Makes `profile` the active one of the station `s` for a client of the API (F-PRF-2): one the station offers, or a
    /// private profile of the household's, which only the API makes active (F-PRF-3). Whether the client may make a
    /// private profile active is for the host to decide, from the client's grants (ADR 0023).
    fn switch_asked(&mut self, s: usize, profile: ConfigKey) -> Vec<Output> {
        let station = &self.stations[s];
        let private = (self.profiles.get(&profile)).filter(|private| {
            private.private && profile != station.active && station.profiles.get(&profile).is_none()
        });
        match private.cloned() {
            Some(private) => self.switched(s, profile, Some(private), Switch::Asked),
            None => self.switch_profile(s, profile, Switch::Asked),
        }
    }

    /// The station `s` listens as `profile` from now on, which `private` is when it is a private profile: its idle time
    /// starts again and every surface goes to the profile's home.
    fn switched(
        &mut self,
        s: usize,
        profile: ConfigKey,
        private: Option<Profile>,
        why: Switch,
    ) -> Vec<Output> {
        let station = &mut self.stations[s];
        let from = core::mem::replace(&mut station.active, profile.clone());
        station.private = private;
        station.idle = 0;
        self.occurred.push((
            Occurrence::Switched {
                s,
                profile: profile.clone(),
            },
            self.chain,
        ));
        let mut outputs = vec![Output::Event(Event::ProfileSwitched {
            station: self.stations[s].key.clone(),
            profile,
            from,
            why,
        })];
        outputs.extend(self.renew_screens(s));
        outputs
    }

    /// Every surface of the station `s` goes home, to the screens its active profile sees under its active mode, as
    /// after a switch of the profile (D157).
    fn renew_screens(&mut self, s: usize) -> Vec<Output> {
        let station = &self.stations[s];
        let profile = station.active_profile();
        let mode = (self.modes.active(&station.key)).and_then(|mode| self.mode_setups.get(mode));
        let (shown, home) = seen(&self.screens, &self.behaviours, profile, mode);
        let station = &mut self.stations[s];
        // The keys may mean something else now, so a press on play and pause no longer waits for its answer, as after
        // a change of the configuration that changes the keys. A call's pause or going on pressed no key: it waits on
        // for the output's answer.
        if (station.toggled.as_ref()).is_some_and(|toggled| toggled.key.is_some()) {
            station.toggled = None;
        }
        let mut outputs = station.navigation.restart(home.clone());
        // The listener sees the screens without what is hidden for them, and with what is hidden only for the one
        // before. Every surface is home already, which the screens all have.
        outputs.extend(station.navigation.set(shown, home, false));
        // A PIN being entered was for what the station showed before.
        station.pin = None;
        // Every surface is home, so no list is shown any more; their entries are forgotten, and a container entered
        // for the listener before opens for nobody.
        self.remake_lists(s);
        let surfaces = &self.surfaces;
        let key = &self.stations[s].key;
        self.entering
            .retain(|surface, _| surfaces.get(surface) != Some(key));
        self.exploring
            .retain(|surface, _| surfaces.get(surface) != Some(key));
        self.settle_ceilings();
        outputs
    }

    /// What the station `s` shows after its mode changed from `before` to what is active now: every surface goes home,
    /// as [`Self::renew_screens`] says, if either mode has screens of its own; otherwise the screens stay the profile's
    /// and every surface stays where it is, its tiles drawn again with the values of the mode now active (D157).
    fn mode_changed(&mut self, s: usize, before: Option<&ConfigKey>) -> Vec<Output> {
        let screens = |mode: Option<&ConfigKey>| {
            (mode.and_then(|mode| self.mode_setups.get(mode)))
                .is_some_and(|mode| !mode.screens.is_empty())
        };
        let now = self.modes.active(&self.stations[s].key);
        if screens(before) || screens(now) {
            return self.renew_screens(s);
        }
        let station = &self.stations[s];
        let profile = station.active_profile();
        let (shown, home) = seen(&self.screens, &self.behaviours, profile, None);
        self.remake_lists(s);
        let outputs = self.stations[s].navigation.set(shown, home, false);
        self.settle_ceilings();
        outputs
    }

    /// The mode becomes the active one of the station `s` until `end`, in place of the one active there (D158). Every
    /// surface of the station goes to the home of the mode's screens, unless the mode was active already: then it
    /// only takes the new end. A mode with an end needs the time, and does not start before the node read a clock.
    fn start_mode(&mut self, s: usize, mode: ConfigKey, end: rules::ModeEnd) -> Vec<Output> {
        const DAY_MS: u64 = 86_400_000;
        let station = self.stations[s].key.clone();
        let (until_ms, offset_s) = match (end, self.clock.now()) {
            (rules::ModeEnd::Never, _) => (None, None),
            // The next time the household's time of day is `minute`: a day after the last time it was, by the offset
            // that holds now, which a change of the clocks before then moves (`mode::Active::until`).
            (rules::ModeEnd::At(minute), Some(now)) => (
                Some(rules::last_at(now.unix_ms, now.offset_s, minute).saturating_add(DAY_MS)),
                Some(now.offset_s),
            ),
            (rules::ModeEnd::After(ms), Some(now)) => (Some(now.unix_ms.saturating_add(ms)), None),
            (_, None) => return vec![Output::Event(Event::ModeNotStarted { station, mode })],
        };
        let (from, write) = self.modes.start(&station, mode.clone(), until_ms, offset_s);
        self.keep(write);
        let again = from.as_ref() == Some(&mode);
        // The inactivity of the mode's rules counts from now, also for a mode that was active before without a press
        // since (D158).
        if !again {
            let of_modes: Vec<ConfigKey> = (self.rules.triggered())
                .filter(|(_, rule)| rule.mode.is_some())
                .map(|(_, rule)| rule.key.clone())
                .collect();
            let started = &mut self.stations[s];
            started.mode_quiet = 0;
            started
                .quiet_fired
                .retain(|fired| !of_modes.contains(fired));
            started
                .quiet_since_call
                .retain(|rule, _| !of_modes.contains(rule));
        }
        let mut outputs = Vec::new();
        // The mode before ends, as it does when it is stopped, so that whoever follows modes sees it end.
        if let Some(before) = from.clone().filter(|_| !again) {
            let why = ModeEnding::Replaced;
            let station = station.clone();
            outputs.push(Output::Event(Event::ModeEnded {
                station,
                mode: before,
                why,
            }));
        }
        outputs.push(Output::Event(Event::ModeStarted {
            station,
            mode,
            from: from.clone(),
            until_ms,
        }));
        if !again {
            outputs.extend(self.mode_changed(s, from.as_ref()));
        }
        outputs
    }

    /// The active mode of the station `s` ends, if it is `only` or for none whichever it is, and every surface of the
    /// station goes to the home of what it shows without it (D158). Nothing if no such mode is active.
    fn stop_mode(&mut self, s: usize, only: Option<&ConfigKey>, why: ModeEnding) -> Vec<Output> {
        let station = self.stations[s].key.clone();
        let active = self.modes.active(&station);
        if active.is_none() || only.is_some_and(|only| active != Some(only)) {
            return Vec::new();
        }
        let Some((mode, write)) = self.modes.stop(&station) else {
            return Vec::new();
        };
        self.keep(write);
        let mut outputs = vec![Output::Event(Event::ModeEnded {
            station,
            mode: mode.clone(),
            why,
        })];
        outputs.extend(self.mode_changed(s, Some(&mode)));
        outputs
    }

    /// Forgets the active modes of stations the setup no longer has, and ends those of modes it no longer has
    /// (D158). Returns also the stations whose modes ended, whose screens are left to whoever calls.
    fn forget_modes(&mut self) -> (Vec<Output>, Vec<usize>) {
        let mut outputs = Vec::new();
        let mut ended = Vec::new();
        for station in self.modes.stations() {
            let known = (self.modes.active(&station))
                .is_some_and(|mode| self.mode_setups.contains_key(mode));
            let present = self.station(&station);
            if known && present.is_some() {
                continue;
            }
            if let Some((mode, write)) = self.modes.stop(&station) {
                self.keep(write);
                if let Some(s) = present {
                    let why = ModeEnding::Removed;
                    outputs.push(Output::Event(Event::ModeEnded { station, mode, why }));
                    ended.push(s);
                }
            }
        }
        (outputs, ended)
    }

    /// The active modes as the store kept them: each station shows its mode's screens again, and a mode of a station
    /// or a mode the configuration no longer has is forgotten.
    fn restore_modes(&mut self, records: Vec<storage::Record>) -> Vec<Output> {
        let unread = self.modes.restore(records);
        let mut outputs: Vec<Output> = (unread.into_iter())
            .map(|key| {
                Output::Event(Event::StateNotRead {
                    collection: mode::COLLECTION.into(),
                    key,
                })
            })
            .collect();
        outputs.extend(self.forget_modes().0);
        for station in self.modes.stations() {
            if let Some(s) = self.station(&station) {
                outputs.extend(self.renew_screens(s));
            }
        }
        outputs
    }

    /// The mode active on a station, if one is, and when it ends by itself, in milliseconds since 1970 in UTC as the
    /// time service reports the time, if it has an end (D158).
    pub fn mode(&self, station: &ConfigKey) -> Option<(&mode::Mode, Option<u64>)> {
        let active = self.modes.of(station)?;
        let until_ms = match self.clock.now() {
            Some(now) => active.until(now.offset_s),
            None => active.until_ms,
        };
        Some((self.mode_setups.get(&active.mode)?, until_ms))
    }

    /// The modes of the configuration, in the order of their keys.
    pub fn modes(&self) -> impl Iterator<Item = &mode::Mode> {
        self.mode_setups.values()
    }

    /// Whether the active profile of the station `s` stays while its own session plays, and it starts or plays on
    /// the station's output.
    fn held(&self, s: usize) -> bool {
        let station = &self.stations[s];
        let stays = station.active_profile().stays_while_own_session_plays();
        stays
            && self
                .playback
                .session(&station.output)
                .is_some_and(|session| {
                    session.whose.owner == station.active && session.state() != SessionState::Paused
                })
    }

    /// The session of an output: its owner, what it plays, its state, its origin and the accounts it streams with
    /// (ADR 0014, F-SES-1); nothing when the output plays nothing of Jukelet's.
    pub fn session(&self, output: &ConfigKey) -> Option<SessionInfo> {
        let session = self.playback.session(output)?;
        Some(SessionInfo {
            owner: session.whose.owner.clone(),
            item: session.item(),
            state: session.state(),
            surface: session.surface,
            origin: session.whose.origin.clone(),
            accounts: session.whose.accounts.clone(),
        })
    }

    /// The household's profile of the key, offered on a station or not, the household's own profile among them
    /// (F-SES-9); nothing for a key that is no profile of the household's.
    pub fn profile(&self, key: &ConfigKey) -> Option<&Profile> {
        self.profiles.get(key)
    }

    /// The placements of the library's screens that a station shows to `profile`, by screen: on the screens it sees,
    /// without those it hides, those that open a screen it does not see and those `core.hidden` hides for it (F-SCR-1,
    /// F-SRC-6), and as they are under each mode, on its screens where it has screens of its own, which a station
    /// shows whichever profile is active while the mode is. These are the placements whose presses go to its
    /// interaction records. Nothing for a key that is no profile.
    pub fn placements_seen(&self, profile: &ConfigKey) -> BTreeMap<ConfigKey, BTreeSet<Slug>> {
        let mut placements: BTreeMap<ConfigKey, BTreeSet<Slug>> = BTreeMap::new();
        let Some(profile) = self.profiles.get(profile) else {
            return placements;
        };
        // Every mode, also one without screens of its own: a station shows the profile's screens under it with the
        // values the mode sets, as after a switch of profile while it is active.
        let modes = self.mode_setups.values().map(Some);
        for mode in [None].into_iter().chain(modes) {
            let (screens, _) = seen(&self.screens, &self.behaviours, profile, mode);
            for (key, screen) in screens {
                (placements.entry(key).or_default()).extend(
                    screen
                        .placements()
                        .iter()
                        .map(|placement| placement.key.clone()),
                );
            }
        }
        placements
    }

    /// The household's profile (F-SES-9, ADR 0014): the owner of what plays when nobody names a profile for it. It is
    /// the one the household names, or the one the core makes ([`Profile::household`]).
    pub fn household_profile(&self) -> &Profile {
        &self.profiles[&self.household]
    }

    /// The owner of the session that the output let go of while it held it paused, which a going on on `output` plays
    /// again for that owner (D234, F-PRG-10): a session too, though the output no longer holds it. None where there is
    /// none, something was asked for there since, or someone else plays there, which a going on acts on instead.
    pub fn left_owner(&self, output: &ConfigKey) -> Option<&ConfigKey> {
        if self.playback.session(output).is_some() || self.playback.foreign(output).is_some() {
            return None;
        }
        self.playback.left_owner(output)
    }

    /// What `output` plays that Jukelet did not start, as the core keeps it (F-SES-8): nothing while a request of
    /// Jukelet's is on it, and nothing of a report the core passed over.
    pub fn foreign(&self, output: &ConfigKey) -> Option<&Foreign> {
        self.playback.foreign(output)
    }

    /// What the time service says now (ADR 0018): the time of the last [`Input::ClockRead`], with its confidence, and the
    /// household date; nothing before the first reading.
    pub fn now(&self) -> Option<time::Now> {
        self.clock.now()
    }

    /// The last trusted time moved on by running time, in milliseconds since 1970 in UTC, if the time service ever had
    /// a trusted time (ADR 0033): while the time is uncertain, the reported time may be ahead of it, as on a board
    /// whose clock is set ahead.
    pub fn trusted_ms(&self) -> Option<u64> {
        self.clock.trusted_ms()
    }

    /// The node's identifier, as [`Input::NodeIdentified`] gave it; node 0 before.
    pub fn node(&self) -> NodeId {
        self.identifiers.node()
    }

    /// A new identifier of a record of `kind` (ADR 0020), after every one this node made before, also before a restart
    /// ([`identifiers`]). The write, when there is one, keeps how far identifiers may have gone: it goes into the batch
    /// that keeps the record, or one before it, or after a restart the node may make the same identifier again.
    pub fn record_id(&mut self, kind: RecordKind) -> (RecordId, Option<storage::Write>) {
        let now = self.clock.now().map(|now| now.unix_ms);
        self.identifiers.make(kind, now)
    }

    /// The time the time service would report for this reading of the host's clock, whatever its offset: the host gives
    /// the offset of the household's zone at this time (ADR 0018).
    pub fn time_for(&self, reading: &time::Reading) -> u64 {
        self.clock.time_for(reading)
    }

    /// Whether anything the core does depends on time going by: a profile that returns to the default, a surface that
    /// may dim, a start that may time out, a mark of a start that did not play that goes after a while, or an answer an
    /// output owes, a series to list again, or an item heard that counts once its grace period is over. A host need not tell a core that waits for nothing how much time went by.
    pub fn waits(&self) -> bool {
        self.playback.waits()
            || self.volumes.waits()
            || self.stations.iter().any(Station::waits)
            || self.keys.values().any(Keys::waits)
            || self.series.waits()
            || self.counters.waits()
            || self.counts_inactivity()
            || self.notice.is_some()
    }

    /// Whether a station's output plays while a rule's trigger of inactivity has yet to fire there: its time is
    /// running time, which [`Input::TimePassed`] brings (D100).
    fn counts_inactivity(&self) -> bool {
        let mut inactive = (self.rules.triggered())
            .filter(|(_, rule)| matches!(rule.trigger, Some(rules::Trigger::Inactivity { .. })))
            .peekable();
        inactive.peek().is_some()
            && self.stations.iter().any(|station| {
                self.playback.sounding(&station.output)
                    && (self.rules.triggered())
                        .filter(|(_, rule)| {
                            matches!(rule.trigger, Some(rules::Trigger::Inactivity { .. }))
                        })
                        .any(|(_, rule)| !station.quiet_fired.contains(&rule.key))
            })
    }

    /// Whether a key that is down or waits for a second press counts the time (F-ACT-7): the times of its gestures
    /// want to be told time in finer steps than anything else waits for.
    pub fn waits_for_keys(&self) -> bool {
        self.keys.values().any(Keys::waits)
    }

    /// Runs `f` as what a person's press does where `pressed` says it is one, and as it is otherwise (ADR 0043). What
    /// `f` plays, stops or switches then carries the mark of the press, also in the steps in which the output reports
    /// it: the rules that it sets off, and the chain they begin, play for the station's active profile where they name
    /// none. What a press waits for, as the entries of a container it entered, carries it when it comes, and so does
    /// what a queue plays next by itself after an item that carried it.
    fn marked_as_pressed<T>(&mut self, pressed: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        if !pressed {
            return f(self);
        }
        let (chain, cause) = (self.chain, self.playback.cause);
        self.chain.pressed = true;
        self.playback.cause.pressed = true;
        let done = f(self);
        (self.chain, self.playback.cause) = (chain, cause);
        done
    }

    /// What a press on a key of an awake surface of the station `s` leads to. Every such press takes away the mark of
    /// a start that timed out on the station's output, and leaves a container that a press on the surface entered
    /// before unopened.
    fn press(&mut self, s: usize, surface: SurfaceId, key: usize, gesture: Gesture) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        self.playback.forget_failure(&output);
        self.entering.remove(&surface);
        self.describing.remove(&surface);
        self.exploring.remove(&surface);
        self.searching.remove(&surface);
        self.presses += 1;
        // Where the key is, for the triggers of a press (D100), before the press moves the surface elsewhere.
        let placed = self.stations[s].navigation.place(surface, key);
        let pressed = self.stations[s].navigation.press(surface, key, gesture);
        // What the press may change is kept for "oops", unless it is an oops (D70).
        let keeps = match &pressed {
            Pressed::Steps { steps, .. } => !steps.contains(&Target::Action(Action::Oops)),
            Pressed::Item { .. }
            | Pressed::Series { .. }
            | Pressed::Next
            | Pressed::Previous
            | Pressed::PlayPause { .. } => true,
            _ => false,
        };
        let steps = matches!(pressed, Pressed::Steps { .. });
        let output = self.stations[s].output.clone();
        let before = keeps.then(|| Before {
            press: self.presses,
            age: 0,
            play: self.playback.current_play(&output),
            played: self
                .playback
                .session(&output)
                .and_then(playback::Session::left),
            volume: self.volumes.heading(&output),
            started: None,
        });
        // A press is a person's at the station: what it plays or stops carries its mark, and the rules it sets off, by
        // the press, by a switch of profile it makes or by what it plays or stops, and the chain they begin, play for
        // the station's active profile where they name none (ADR 0043).
        // The press goes to the interaction records of the profile active when it came (ADR 0017).
        if let Some((Some(screen), Some(placement), _)) = &placed {
            let did = history::Did::Pressed {
                station: self.stations[s].key.clone(),
                screen: screen.clone(),
                placement: placement.clone(),
            };
            self.interacted.push((self.stations[s].active.clone(), did));
        }
        let outputs = self.marked_as_pressed(true, |core| {
            let outputs = core.pressed(s, surface, key, pressed);
            if let Some((Some(screen), Some(placement), _)) = placed {
                let pressed = Occurrence::Pressed {
                    s,
                    screen,
                    placement,
                };
                core.occurred.push((pressed, core.chain));
            }
            outputs
        });
        if let Some(before) = before {
            // A container entered to play its entries starts one once its source lists them (D74): the state before
            // the press waits with the press, and is kept if an entry starts then. A list of steps that entered one is
            // also kept at once if it moved the volume, so that an oops undoes that even if no entry starts.
            let played = (outputs.iter())
                .any(|output| matches!(output, Output::Effect(Effect::Play { .. })));
            let waits = !played
                && (self.entering.get(&surface))
                    .is_some_and(|entering| entering.then == Enter::Entries);
            if steps || !waits {
                self.keep_before(s, before.clone(), &outputs, steps);
            }
            if waits && let Some(entering) = self.entering.get_mut(&surface) {
                entering.before = Some(before);
            }
        }
        outputs
    }

    /// Keeps `before`, the state of the station `s` before a press, for "oops" (D70), if what the press led to,
    /// `outputs`, started an item, or ran a list of steps without a refusal that moved the volume the output heads
    /// for. A list that did neither, such as one that only marks a favourite or pauses, leaves the press kept before
    /// it, so that an oops after it still undoes that one, as a single press that starts nothing does. The state of a
    /// press older than the one kept, or than the last oops, is not kept: a press that waited for a container's
    /// entries does not replace what a later press on another surface of the station kept or undid. With the state
    /// goes the record the item's owner had of the item started, and of the entries of its queue after it (D72).
    fn keep_before(&mut self, s: usize, mut before: Before, outputs: &[Output], steps: bool) {
        let output = self.stations[s].output.clone();
        let volume_moved = self.volumes.heading(&output) != before.volume;
        // The item left playing: the last of those a list started.
        let started = outputs.iter().rev().find_map(|output| match output {
            Output::Effect(Effect::Play { item, .. }) => Some(*item),
            _ => None,
        });
        let refused = outputs.iter().any(refuses);
        let latest = before.press >= self.stations[s].kept_press;
        if latest && (started.is_some() || (steps && !refused && volume_moved)) {
            before.started = started.and_then(|item| {
                let session = self.playback.session(&output)?;
                let owner = session.whose.owner.clone();
                let records = (core::iter::once(item).chain(session.following().iter().copied()))
                    .map(|entry| (entry, self.progresses.get(&owner, entry).copied()))
                    .collect();
                Some(Started { owner, records })
            });
            self.stations[s].kept_press = before.press;
            self.stations[s].before = Some(before);
        }
    }

    /// "Oops" on the station `s` (D70 to D73). What the station's output played before the last press that started
    /// something there plays again from where it was, for its owner, unless it still plays: a list that only set the
    /// volume left it so. If nothing played, the output stops, as long as it still plays what the press started or an
    /// entry of its queue, so that what another client plays since is left alone. The volume goes back to what it was,
    /// within the ceiling now. While the output still plays what the press started, or an entry of its queue after it,
    /// the owner's records of the item and of the entries played since are put back as they were before the press,
    /// and no more of what plays is noted; once all of it has ended, the records are left, as they may have been
    /// changed since on another station. Refused, with the key marked, when no press is
    /// kept, the household's time has passed, or what played cannot play again; in the last case nothing changes and
    /// the press stays kept.
    fn oops(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let Some(before) = self.stations[s].before.take() else {
            self.stations[s].navigation.refuse(surface, key);
            return vec![Output::Event(Event::OopsRefused { surface })];
        };
        let output = self.stations[s].output.clone();
        let session = self.playback.session(&output);
        // Whether what played before plays still, in the same request: the press did not replace it.
        let kept = before.played.is_some()
            && before.play.is_some()
            && self.playback.current_play(&output) == before.play;
        // Whether the output still plays, or has paused, what the press started, or an entry of its queue after it.
        let still = !kept
            && (before.started.as_ref()).is_some_and(|started| {
                session.is_some_and(|session| {
                    session.whose.owner == started.owner
                        && (session.item() == started.item() || session.queued(started.item()))
                })
            });
        // The entries played since the press: up to the one that plays now.
        let played_since = match (&before.started, session) {
            (Some(started), Some(session)) if still => (started.records.iter())
                .position(|(item, _)| *item == session.item())
                .map_or(1, |at| at + 1),
            _ => 0,
        };
        // Taken from its owner's progress before it is replaced, which would note where it was.
        if still {
            self.playback.track(&output, false);
        }
        // What played again is checked against the rules for the profile that acts now (F-SES-2).
        let active = self.stations[s].active.clone();
        let mut outputs = match before.played.clone() {
            Some(_) if kept => Vec::new(),
            Some(left) => self.play(
                s,
                Some(surface),
                left.item,
                left.origin,
                &active,
                left.whose,
                left.position_ms,
                left.queue,
            ),
            None if still => self.playback.stop(output.clone()),
            None => Vec::new(),
        };
        // What plays again goes on counting where it was (D107).
        if (outputs.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. }))) {
            self.counters.again(&output);
        }
        // The volume goes before what plays again, so that it is not heard at the volume of the mistake. It is asked
        // for only once nothing else was refused, and is refused itself only when the output is gone.
        if !outputs.iter().any(refuses)
            && let Some(volume) = before.volume
        {
            let volume = self.volumes.set(Some(surface), &output, volume);
            outputs.splice(0..0, volume);
        }
        if outputs.iter().any(refuses) {
            if still {
                self.playback.track(&output, true);
            }
            self.stations[s].before = Some(before);
            self.stations[s].navigation.refuse(surface, key);
            outputs.push(Output::Event(Event::OopsRefused { surface }));
            return outputs;
        }
        if let Some(started) = &before.started {
            for (item, record) in &started.records[..played_since] {
                if let Some(write) = self.progresses.put_back(&started.owner, *item, *record) {
                    self.pending.push(write);
                }
            }
        }
        self.stations[s].kept_press = self.presses;
        outputs.push(Output::Event(Event::Undone { surface }));
        outputs
    }

    /// Play and pause on the station `s`: a press on its key at `at` (the surface and the key), or a call of the API
    /// that only pauses or only goes on (`toggle`, `at` none), by the user named as in [`SessionOrigin::Call`]. Both
    /// meet the same gate: what goes on or plays again is checked against the rules of the station's active profile,
    /// the sign-in and an account that streams elsewhere; a pause always works (F-SES-2). A press's key is marked where
    /// it is refused, and waits for the output's answer; a call is answered as soon as the output was asked.
    fn play_pause(
        &mut self,
        s: usize,
        at: Option<(SurfaceId, usize)>,
        replay: Replay,
        toggle: Toggle,
        user: Option<String>,
    ) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let surface = at.map(|(surface, _)| surface);
        // While the output has not said what came of a press, another would ask the same again: it is refused, as a
        // press that changes nothing.
        let station = &self.stations[s];
        // The item resumed or played again passes the gate as any press that plays (D19, ADR 0009): a rule may deny it
        // since it was paused, or deny the profile acting now. A call that pauses resumes nothing.
        let would = match toggle {
            Toggle::Pause => None,
            _ => self.playback.would_play(&output, replay),
        };
        let denied = would.and_then(|item| Some((item, self.denial(s, &station.active, item)?)));
        // So do the sign-in (F-SRC-9) and an account that streams elsewhere (F-OUT-6): a session going on is its
        // owner's, as is what the output let go of while it was paused (F-PRG-10), and an item played again is the
        // active profile's, each with their account.
        // Going on with what someone else plays is a command of the profile that presses as well, checked against what
        // its rules deny everything now; a pause always works (F-SES-2, ADR 0014).
        let foreign_denied = (toggle != Toggle::Pause
            && would.is_none()
            && (self.playback.foreign(&output))
                .is_some_and(|foreign| foreign.state == Transport::Paused))
        .then(|| self.denial_of_anything(s, &station.active))
        .flatten();
        let unsigned = would.and_then(|item| {
            let paused = (self.playback.session(&output))
                .filter(|session| session.item() == item)
                .map(|session| &session.whose);
            // Going on with the paused session asks the output to go on, not to play the item again, so that an item
            // that is offline is not refused for it: it would stream with the account again.
            if let Some(whose) = paused
                && self.playback.offline(&output, item)
            {
                return self.busy(&output, surface, item, whose);
            }
            let asked = self.asking_session(s, at, station.active.clone(), user.clone());
            let whose =
                (paused.or_else(|| self.playback.left_whose(&output, item))).unwrap_or(&asked);
            self.not_now(&output, surface, item, whose)
        });
        // A call that asks for what the output was already asked for and has not answered waits for that answer with
        // it; any other press or call is refused until the output answers. What any station that plays on the output
        // asked for counts, as the output answers it alike.
        let asked = match toggle {
            Toggle::Pause => Some(Transport::Paused),
            Toggle::Resume => Some(Transport::Playing),
            Toggle::Either => None,
        };
        let mut owed = (self.stations.iter())
            .filter(|other| other.output == output)
            .filter_map(|other| other.toggled.as_ref().map(|toggled| toggled.wanted))
            .peekable();
        let owed = owed
            .peek()
            .is_some()
            .then(|| owed.all(|wanted| asked == Some(wanted)));
        let outputs = match owed {
            Some(true) => Vec::new(),
            Some(false) => vec![Output::Event(Event::PlayPauseRefused {
                surface,
                output: output.clone(),
            })],
            None if let Some(denial) = foreign_denied => {
                vec![Output::Event(Event::ResumeRefused {
                    surface,
                    output: output.clone(),
                    rule: denial.rule,
                    feedback: denial.feedback,
                })]
            }
            None if denied.is_none() && unsigned.is_some() => unsigned.unwrap_or_default(),
            None if let Some((item, denial)) = denied => {
                vec![Output::Event(Event::PlayRefused {
                    surface,
                    item,
                    reason: Refusal::Restricted {
                        rule: denial.rule,
                        feedback: denial.feedback,
                    },
                })]
            }
            None => {
                // What the key would play again starts where `core.resume` says, unless the output let go of it while
                // it held it paused: that goes on from where it was left (D234).
                let active = station.active.clone();
                let resumes =
                    (self.playback.last_asked(&output)).is_some_and(|(item, origin, queue)| {
                        self.resumes(s, &active, item, origin, queue)
                    });
                let whose = self.asking_session(s, at, active.clone(), user);
                let progresses = &self.progresses;
                let start_of = |item| match resumes {
                    true => progresses.start(&active, item),
                    false => 0,
                };
                (self.playback).play_pause(&output, surface, replay, toggle, whose, start_of)
            }
        };
        let wanted = outputs.iter().find_map(|output| match output {
            Output::Effect(Effect::Pause { .. }) => Some(Transport::Paused),
            Output::Effect(Effect::Resume { .. }) => Some(Transport::Playing),
            _ => None,
        });
        let play = self.playback.current_play(&output);
        let station = &mut self.stations[s];
        // A call's pause or going on waits for the output's answer as a press's does, so that what is asked next
        // meets the state asked for rather than the one the output has not left yet.
        if let Some(wanted) = wanted {
            station.toggled = Some(Toggled {
                key: at,
                at: at.and_then(|(surface, _)| station.navigation.at(surface)),
                play,
                wanted,
                waited: 0,
            });
            return outputs;
        }
        let Some((surface, key)) = at else {
            return outputs;
        };
        // A refused press marks its key; otherwise the item last asked for plays again.
        let refused = outputs.iter().any(|output| {
            matches!(
                output,
                Output::Event(
                    Event::PlayPauseRefused { .. }
                        | Event::PlayRefused { .. }
                        | Event::ResumeRefused { .. }
                )
            )
        });
        if refused {
            station.navigation.refuse(surface, key);
        }
        outputs
    }

    /// A new session of `owner` that a press on the key `at` of the station `s` starts, or, without a key, a call of
    /// the API by the user `user` ([`SessionOrigin::Call`]).
    fn asking_session(
        &self,
        s: usize,
        at: Option<(SurfaceId, usize)>,
        owner: ConfigKey,
        user: Option<String>,
    ) -> Whose {
        match at {
            Some((surface, _)) => self.press_session(s, surface, owner),
            None => Whose::new(
                owner,
                SessionOrigin::Call {
                    station: self.stations[s].key.clone(),
                    user,
                },
            ),
        }
    }

    /// What a press that navigation turned into `pressed` leads to on the station `s`.
    fn pressed(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        pressed: Pressed,
    ) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        match pressed {
            Pressed::Handled(outputs) => {
                // "Back" or another screen may have left a list that no surface comes back to.
                self.forget_lists();
                outputs
            }
            Pressed::Volume { by } => {
                let outputs = self.volumes.step(Some(surface), &output, by);
                if matches!(outputs[..], [Output::Event(Event::VolumeRefused { .. })]) {
                    self.stations[s].navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::VolumeSet { percent } => {
                let outputs = self.volumes.set(Some(surface), &output, percent);
                let refused = outputs.iter().any(|output| {
                    matches!(
                        output,
                        Output::Event(Event::VolumeRefused { .. } | Event::VolumeCapped { .. })
                    )
                });
                if refused {
                    self.stations[s].navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::Steps { steps, origin } => self.steps(s, surface, key, steps, origin),
            Pressed::Oops => self.oops(s, surface, key),
            Pressed::PlayPause { replay } => {
                self.play_pause(s, Some((surface, key)), replay, Toggle::Either, None)
            }
            // A private profile may keep the station's devices from switching away from it (F-PRF-3): the key is
            // refused, before a PIN is asked for.
            Pressed::Profile { .. } | Pressed::Switcher if self.stations[s].holds_devices() => {
                let station = &mut self.stations[s];
                station.navigation.refuse(surface, key);
                vec![Output::Event(Event::SwitchHeld {
                    station: station.key.clone(),
                    surface,
                })]
            }
            Pressed::Profile { profile } => {
                // A device switches to a profile with a PIN only once the PIN is entered (F-PRF-4), and not at all
                // while wrong PINs lock it (F-PRF-10).
                let slots = self.slots_of(s);
                let station = &mut self.stations[s];
                let asks = (station.profiles.get(&profile))
                    .filter(|chosen| chosen.pin && profile != station.active)
                    .cloned();
                let outputs = match asks {
                    Some(_) if station.locked.is_some() => {
                        vec![Output::Event(Event::ProfileSwitchRefused {
                            station: station.key.clone(),
                            profile,
                            why: SwitchRefusal::Locked,
                            surface: Some(surface),
                        })]
                    }
                    Some(chosen) => {
                        let screen = pin_screen(&chosen, PinShown::Entered(0), &slots);
                        // The digits of another profile, on another surface, are left: one PIN at a time.
                        let other = (station.pin.as_ref())
                            .filter(|entry| entry.profile != profile)
                            .map(|entry| ScreenId::Pin(entry.profile.clone()));
                        let left = match other {
                            Some(other) => station.navigation.close(&other),
                            None => Vec::new(),
                        };
                        station.pin = Some(PinEntry {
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
                        outputs.extend((station.navigation).open(
                            surface,
                            ScreenId::Pin(profile),
                            screen,
                        ));
                        outputs
                    }
                    None => self.switch_profile(s, profile, Switch::Asked),
                };
                let mut outputs = outputs;
                if let [Output::Event(Event::ProfileSwitchRefused { surface: on, .. })] =
                    &mut outputs[..]
                {
                    *on = Some(surface);
                    self.stations[s].navigation.refuse(surface, key);
                }
                outputs
            }
            // The switcher, from a slot of the template on the switcher itself, is where the surface is.
            Pressed::Switcher
                if matches!(
                    self.stations[s].navigation.at(surface),
                    Some((ScreenId::Profiles, _))
                ) =>
            {
                Vec::new()
            }
            Pressed::Switcher => {
                let slots = self.slots_of(s);
                let station = &mut self.stations[s];
                let screen = switcher_screen(&station.profiles, &slots);
                station.navigation.open(surface, ScreenId::Profiles, screen)
            }
            Pressed::Digit { digit } => self.digit(s, surface, digit),
            Pressed::Search => self.search(s, surface, key),
            Pressed::Letter { origin } => self.letter(s, surface, key, origin),
            Pressed::Closed { screen, denial } => {
                self.stations[s].navigation.refuse(surface, key);
                vec![Output::Event(Event::ScreenRefused {
                    surface,
                    screen,
                    rule: denial.rule,
                    feedback: denial.feedback,
                })]
            }
            // An item the node does not know yet is asked of its source before the press goes on: the host draws
            // tiles only for what it knows, and asks only for what is in sight. One whose source is out of reach is
            // refused at once, as it is when it is known.
            Pressed::Item { item, origin }
                if self.playback.item(item).is_none()
                    && !self.collections.contains_key(&item)
                    && !self.playback.offline(&self.stations[s].output, item) =>
            {
                // What the account the listener hears the source with is not signed in for is refused at once, as
                // for an item the node knows (F-SRC-9): the source could not say what it is.
                let output = self.stations[s].output.clone();
                let whose = self.press_session(s, surface, self.stations[s].active.clone());
                if let Some(refused) = self.unauthorised(&output, Some(surface), item, &whose) {
                    self.stations[s].navigation.refuse(surface, key);
                    return refused;
                }
                let at = self.stations[s].navigation.at(surface);
                (self.describing).insert(
                    surface,
                    Describing {
                        item,
                        key,
                        at,
                        origin,
                    },
                );
                vec![Output::Effect(Effect::DescribeItem { surface, item })]
            }
            Pressed::Item { item, origin } => {
                let (enter, and_list) = (self.playback.item(item))
                    .filter(|known| known.has_children)
                    .map(|known| self.enter(s, known, origin.as_ref()))
                    .map_or((None, false), |(enter, and_list)| (Some(enter), and_list));
                // A container or a collection that a limit closes is not entered (D145): what it lists is all denied.
                if let Some(Enter::List | Enter::Entries) = enter
                    && let Some(denial) = self.closed_item(s, item)
                {
                    self.stations[s].navigation.refuse(surface, key);
                    return vec![Output::Event(Event::PlayRefused {
                        surface: Some(surface),
                        item,
                        reason: Refusal::Restricted {
                            rule: denial.rule,
                            feedback: denial.feedback,
                        },
                    })];
                }
                if let Some(then @ (Enter::List | Enter::Entries)) = enter {
                    if self.collections.contains_key(&item) {
                        return self
                            .enter_collection(s, surface, key, item, origin, then, and_list);
                    }
                    // A source lists a container for the account the listener hears it with (F-SRC-10): while that
                    // account is not signed in there is nothing to ask for, and the press is refused as one that
                    // plays is (F-SRC-9).
                    let output = self.stations[s].output.clone();
                    let whose = self.press_session(s, surface, self.stations[s].active.clone());
                    if let Some(refused) = self.unauthorised(&output, Some(surface), item, &whose) {
                        self.stations[s].navigation.refuse(surface, key);
                        return refused;
                    }
                    let at = self.stations[s].navigation.at(surface);
                    let from = origin;
                    self.entering.insert(
                        surface,
                        Entering {
                            item,
                            key,
                            at,
                            from,
                            then,
                            and_list,
                            collection: None,
                            before: None,
                        },
                    );
                    return vec![Output::Effect(Effect::ListEntries { surface, item })];
                }
                let queue = self.queue(s, item, origin.as_ref());
                let from = origin.clone();
                let mut outputs = self.start(s, surface, key, item, origin, queue);
                // A container that plays as a whole and shows its entries too has them listed once it was asked to
                // play; one that was refused leads nowhere.
                if and_list && asked_to_play(&outputs, item) {
                    let at = self.stations[s].navigation.at(surface);
                    self.entering.insert(
                        surface,
                        Entering {
                            item,
                            key,
                            at,
                            from,
                            then: Enter::List,
                            and_list: false,
                            collection: None,
                            before: None,
                        },
                    );
                    outputs.push(Output::Effect(Effect::ListEntries { surface, item }));
                }
                outputs
            }
            // A series with no entries yet, as before it is first listed, is refused as "continue series" is.
            Pressed::SeriesEntries { series } => {
                match (self.series_screen(s, &series)).filter(|screen| {
                    (screen.placements().iter())
                        .any(|placement| matches!(placement.target, Some(Target::Item(_))))
                }) {
                    Some(screen) => {
                        let id = ScreenId::Series(series);
                        (self.stations[s].navigation).open(surface, id, screen)
                    }
                    None => {
                        self.stations[s].navigation.refuse(surface, key);
                        vec![Output::Event(Event::SeriesRefused { surface, series })]
                    }
                }
            }
            Pressed::Explore { node, origin } => {
                let at = self.stations[s].navigation.at(surface);
                let route = self.route(s, surface, origin.as_ref());
                // The rules of exploration hold before anything is asked (D123). The top of a tree that a profile may
                // explore only branches of shows those branches instead, which needs nobody to answer (D124).
                let exploration = &self.stations[s].exploration;
                let from = match self.opening(exploration, &node, core::slice::from_ref(&route)) {
                    TreeOpening::Refused(denial) => {
                        // The last press is the one that counts: one that waited for its tree opens nothing now.
                        self.exploring.remove(&surface);
                        self.stations[s].navigation.refuse(surface, key);
                        return vec![Output::Event(Event::ExploreRefused {
                            surface,
                            node,
                            rule: denial.rule,
                            feedback: denial.feedback,
                        })];
                    }
                    TreeOpening::Open { from } => from,
                };
                let name = self.node_name(s, &node, origin.as_ref());
                self.exploring.insert(
                    surface,
                    Exploring {
                        node: node.clone(),
                        name,
                        key,
                        route: route.clone(),
                        at,
                    },
                );
                // A node of a tree of the configuration that lists nothing of a source's needs nobody to answer.
                if from.is_empty() {
                    return self.explored(surface, node, Vec::new(), Vec::new(), &BTreeMap::new());
                }
                vec![Output::Effect(Effect::ListNode {
                    surface,
                    node,
                    from,
                })]
            }
            Pressed::Series { series, origin } => {
                let active = self.stations[s].active.clone();
                let context = Context {
                    profile: Some(&active),
                    item_type: Some(ItemType::Series),
                    screen: origin.as_ref().and_then(|from| from.screen.library()),
                    placement: origin.as_ref().map(|from| &from.placement),
                    item: None,
                    mode: self.modes.active(&self.stations[s].key),
                };
                let word = |key: &str| match self.behaviours.value(key, &context) {
                    Some(Value::Text(word)) => word.clone(),
                    _ => String::new(),
                };
                // Under `unlock` the series goes on from the first entry not finished, as `next` does: an entry left
                // part-way after it is locked (D155).
                let unlocks = (self.rules.unlocking(&self.facts(s, &active)).iter())
                    .any(|(locked, _)| *locked == series);
                let resume = word(SERIES_MODE) == RESUME && !unlocks;
                let goes_on = word(NEXT) != NONE;
                // The entries after it start where `core.resume` says for a series there (D234).
                let resumes = matches!(
                    self.behaviours.value(RESUMES, &context),
                    Some(Value::Boolean(true))
                );
                // An entry the output cannot play, or that the profile does not see, is passed over: by the choice of
                // what plays as by the queue.
                // Under `unlock`, an entry another rule denies is passed over too, as `unlock` passes it over: it would
                // hold the series back for good (D155).
                let usable = |entry: ItemId| {
                    self.usable(s, entry)
                        && !(unlocks && self.play_denial(s, &active, entry).is_some())
                };
                let Some((items, at)) =
                    (self.series).to_play(&series, &self.progresses, &active, resume, usable)
                else {
                    self.stations[s].navigation.refuse(surface, key);
                    return vec![Output::Event(Event::SeriesRefused { surface, series })];
                };
                let item = items[at];
                // The queue is those entries, from the one that plays: those before it are what `playback.previous`
                // goes back to.
                let queue = Some(Queue {
                    items,
                    at,
                    goes_on,
                    artist: false,
                    named: None,
                    resumes,
                });
                // The entry that plays or is paused now, or that the output let go of while it was paused, pressed
                // again by its owner, goes on from where it is, as an item's key does (D234). Otherwise `next` starts
                // it from its beginning, `resume` where the profile left it.
                let start_ms = match (self.playback.here(&output, item, &active))
                    .or_else(|| self.playback.left(&output, item, &active))
                {
                    Some(here) => here,
                    None if resume => self.progresses.start(&active, item),
                    None => 0,
                };
                let whose = self.press_session(s, surface, active.clone());
                let outputs = self.play(
                    s,
                    Some(surface),
                    item,
                    origin,
                    &active,
                    whose,
                    start_ms,
                    queue,
                );
                if matches!(outputs[..], [Output::Event(Event::PlayRefused { .. })]) {
                    self.stations[s].navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::Next => self.skip(s, Some((surface, key)), 1),
            Pressed::Previous => self.skip(s, Some((surface, key)), -1),
            // "How many are left?", which no rule does.
            Pressed::Command(Command::SayLeft(left)) => self.say_left(s, surface, key, &left),
            // What a rule does too, for no rule: a timer that cannot start before the node read a clock marks the key.
            Pressed::Command(command) => {
                let outputs = self.command(s, None, &command);
                if outputs.iter().any(refuses) {
                    self.stations[s].navigation.refuse(surface, key);
                }
                outputs
            }
            Pressed::SayNowPlaying => self.say_now_playing(s, surface, key),
            Pressed::SayTileName => self.say_tile_name(s, surface, key),
            Pressed::SayTime => self.say_time(s, surface),
            Pressed::SayProfile => self.say_profile(s, surface),
            Pressed::ItemName => self.say_item_name(s, surface, key),
            Pressed::ItemPin => self.pin_item(s, surface, key),
            Pressed::PinTo { screen } => match self.menu_shown(s, surface) {
                Some(item) => self.pin_to(s, surface, key, item, screen),
                None => Vec::new(),
            },
            Pressed::Favourite => {
                // What the station's output plays or holds paused, also while it starts: the item of its session,
                // which for a queue is the entry, not its container (D66).
                let Some(item) = self.playback.session(&output).map(|session| session.item())
                else {
                    self.stations[s].navigation.refuse(surface, key);
                    return vec![Output::Event(Event::FavouriteRefused { surface, output })];
                };
                let profile = self.stations[s].active.clone();
                let favourite = !self.favourites.is(&profile, item);
                let mode = self.modes.active(&self.stations[s].key).cloned();
                self.set_favourite(profile, item, favourite, vec![mode])
            }
        }
    }

    /// Marks `item` as a favourite of `profile`, or takes the mark away, and says so if that changed anything; at the
    /// account too, where `core.favourite.to-account` says so under the station's mode `mode`.
    fn set_favourite(
        &mut self,
        profile: ConfigKey,
        item: ItemId,
        favourite: bool,
        modes: Vec<Option<ConfigKey>>,
    ) -> Vec<Output> {
        let described = self.playback.item(item);
        let source = self.playback.source_of(item);
        match self
            .favourites
            .set(&profile, item, favourite, described, source)
        {
            Some(write) => {
                self.keep(write);
                self.keep_sources();
                let to_account = (modes.iter())
                    .all(|mode| self.favourite_to_account(&profile, mode.as_ref(), item));
                let mut outputs = vec![Output::Event(Event::FavouriteChanged {
                    profile: profile.clone(),
                    item,
                    favourite,
                })];
                if to_account {
                    outputs.push(Output::Effect(Effect::MarkFavourite {
                        profile,
                        modes,
                        item,
                        favourite,
                    }));
                }
                outputs
            }
            None => Vec::new(),
        }
    }

    /// A press that runs a list of steps on the station `s` (F-ACT-15, ADR 0009). The steps are first run on a copy of
    /// the core: if one of them is refused, the press is refused as a whole with that step's feedback, and nothing of
    /// any step happens, so that a tile that cannot play does not change the volume either. A ceiling is no refusal:
    /// the volume goes as far as it allows, and the steps go on. Otherwise the copy, with what every step asked for in
    /// the order written, is the core from now on; the host carries out the effects in that order, so that a volume set
    /// before a play is the output's before the first sound.
    fn steps(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        steps: Vec<Target>,
        origin: Option<Origin>,
    ) -> Vec<Output> {
        let mut trial = self.clone();
        let mut outputs = Vec::new();
        let at = self.stations[s].navigation.at(surface);
        for (step, target) in steps.into_iter().enumerate() {
            let pressed = (trial.stations[s].navigation).go(surface, Some(target), origin.clone());
            let done = trial.pressed(s, surface, key, pressed);
            let refusals: Vec<Output> = (done.iter())
                .filter(|output| refuses(output))
                .cloned()
                .collect();
            if !refusals.is_empty() {
                self.stations[s].navigation.refuse(surface, key);
                let mut refusals = refusals;
                refusals.push(Output::Event(Event::StepsRefused { surface, step }));
                return refusals;
            }
            outputs.extend(done);
        }
        // A mark of a ceiling is for the key pressed, which a step that moved the surface took away.
        if trial.stations[s].navigation.at(surface) != at {
            trial.stations[s].navigation.forget_refusal(surface);
        }
        *self = trial;
        outputs
    }

    /// What a press on a container on the station `s` does (F-BEH-2, D74). Where `core.on-enter` says `play` for it,
    /// it plays as a whole if its source offers it in a form that the station's output plays, and its entries play one
    /// after another otherwise, as a folder's files do. Its entries are listed where `core.on-enter` says `list`, and
    /// while the station's output is away, so that the press leads somewhere. With `play-and-list` it plays so and its
    /// entries are listed too: the second value says so.
    fn enter(&self, s: usize, container: &Item, from: Option<&Origin>) -> (Enter, bool) {
        let station = &self.stations[s];
        let context = context(
            self.modes.active(&station.key),
            &station.active,
            container,
            from,
        );
        let (play, and_list) = match self.behaviours.value(ON_ENTER, &context) {
            Some(Value::Text(word)) if word == PLAY => (true, false),
            Some(Value::Text(word)) if word == PLAY_AND_LIST => (true, true),
            _ => (false, false),
        };
        match play {
            true if self.playback.playable(&station.output, container) => (Enter::Whole, and_list),
            true if self.playback.attached(&station.output) => (Enter::Entries, and_list),
            _ => (Enter::List, false),
        }
    }

    /// Plays `item`, pressed with `key` on `surface` of the station `s`, with the queue that follows it, for the
    /// station's active profile. The item that plays or is paused now, or that the output let go of while it was
    /// paused, pressed again by its owner, goes on from where it is; another starts where `core.resume` says (D234). A
    /// press the output cannot take marks its key.
    fn start(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        origin: Option<Origin>,
        queue: Option<Queue>,
    ) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let active = self.stations[s].active.clone();
        let start_ms = (self.playback.here(&output, item, &active))
            .or_else(|| self.playback.left(&output, item, &active))
            .unwrap_or_else(|| self.start_of(s, &active, item, origin.as_ref(), queue.as_ref()));
        let artist = queue.as_ref().is_some_and(|queue| queue.artist);
        let of = (queue.as_ref())
            .and_then(|queue| queue.named)
            .map(|named| named.artist);
        let whose = self.press_session(s, surface, active.clone());
        let mut outputs = self.play(
            s,
            Some(surface),
            item,
            origin,
            &active,
            whose,
            start_ms,
            queue,
        );
        if matches!(outputs[..], [Output::Event(Event::PlayRefused { .. })]) {
            self.stations[s].navigation.refuse(surface, key);
        }
        // The artist's albums are listed only for an item that was asked to play.
        if artist && asked_to_play(&outputs, item) {
            let mode = self.modes.active(&self.stations[s].key).cloned();
            outputs.push(Output::Effect(Effect::ListArtist {
                output,
                profile: active,
                mode,
                item,
                of,
            }));
        }
        outputs
    }

    /// The entry a container entered on the station `s` to play its entries (D74) starts with: the first of its list
    /// that the station's output plays, or one of them drawn now where `core.next` says `shuffle`. None if none plays.
    fn first_entry(&mut self, s: usize, container: ItemId) -> Option<ItemId> {
        let output = &self.stations[s].output;
        let entries: Vec<ItemId> = (self.list_order(s, container)?.into_iter())
            .map(|(_, entry)| entry)
            .filter(|entry| !entry.has_children && self.playback.playable(output, entry))
            .map(|entry| entry.id)
            .collect();
        match self.next_of(s, container) {
            SHUFFLE if !entries.is_empty() => Some(entries[self.draw(entries.len())]),
            _ => entries.first().copied(),
        }
    }

    /// What `core.next` says for a container whose list the station `s` has, for the station's active profile where
    /// the container was entered.
    fn next_of(&self, s: usize, container: ItemId) -> &'static str {
        let station = &self.stations[s];
        let value = (station.lists.get(&container))
            .zip(self.playback.item(container))
            .and_then(|(list, known)| {
                (self.behaviours).value(
                    NEXT,
                    &context(
                        self.modes.active(&station.key),
                        &station.active,
                        known,
                        list.from.as_ref(),
                    ),
                )
            });
        next_word(value)
    }

    /// Where `item` starts for `owner` on the station `s` when nothing of Jukelet's holds it on the output (D234):
    /// where the owner left it where `core.resume` says so, and else from its start.
    fn start_of(
        &self,
        s: usize,
        owner: &ConfigKey,
        item: ItemId,
        origin: Option<&Origin>,
        queue: Option<&Queue>,
    ) -> u64 {
        match self.resumes(s, owner, item, origin, queue) {
            true => self.progresses.start(owner, item),
            false => 0,
        }
    }

    /// Whether `item`, asked for at `origin` with `queue` on the station `s`, goes on where `owner` left it: as the
    /// queue says, which the press that made it decided, and else as the place it was pressed at says (D234).
    fn resumes(
        &self,
        s: usize,
        owner: &ConfigKey,
        item: ItemId,
        origin: Option<&Origin>,
        queue: Option<&Queue>,
    ) -> bool {
        match queue {
            Some(queue) => queue.resumes,
            None => self.resumes_at(s, owner, item, origin),
        }
    }

    /// Whether `core.resume` says that `item`, pressed at `from` on the station `s`, goes on where `owner` left it
    /// (D234). An entry of a list goes as the container listed says ([`Self::resumes_in`]); an entry of a series'
    /// screen as the type `series` says. Elsewhere the item itself, if it is a container, the screen
    /// and the placement it was pressed at decide, and else the household and the profile.
    fn resumes_at(&self, s: usize, owner: &ConfigKey, item: ItemId, from: Option<&Origin>) -> bool {
        let mode = self.modes.active(&self.stations[s].key);
        let yes = |value: &Value| matches!(value, Value::Boolean(true));
        match from.map(|from| &from.screen) {
            Some(ScreenId::Children(container)) => self.resumes_in(s, owner, *container),
            Some(ScreenId::Series(_)) => {
                let context = Context {
                    mode,
                    profile: Some(owner),
                    item_type: Some(ItemType::Series),
                    ..Context::default()
                };
                self.behaviours.value(RESUMES, &context).is_some_and(yes)
            }
            _ => {
                let screen = from.and_then(|from| from.screen.library());
                let placement = from
                    .filter(|_| screen.is_some())
                    .map(|from| &from.placement);
                let context = match self.playback.item(item) {
                    Some(known) if known.has_children => context(mode, owner, known, from),
                    _ => Context {
                        mode,
                        profile: Some(owner),
                        screen,
                        placement,
                        ..Context::default()
                    },
                };
                self.behaviours.value(RESUMES, &context).is_some_and(yes)
            }
        }
    }

    /// Whether `core.resume` says that the entries of `container`, whose list the station `s` has, go on where `owner`
    /// left them (D234): as the container says, from the place it was entered at, and where nothing is set on the
    /// container itself, its placement or its screen, as the nearest of the containers it is kept in that has a value
    /// of its own, so that a folder's value holds for the folders in it.
    fn resumes_in(&self, s: usize, owner: &ConfigKey, container: ItemId) -> bool {
        // The place it was entered at is known while the station has its list; the container itself after that too.
        let from = (self.stations[s].lists.get(&container)).and_then(|list| list.from.as_ref());
        self.resumes_from(s, owner, container, from)
    }

    /// [`Core::resumes_in`] for a container entered at the place `from`, which the station need not have a list of.
    fn resumes_from(
        &self,
        s: usize,
        owner: &ConfigKey,
        container: ItemId,
        from: Option<&Origin>,
    ) -> bool {
        let station = &self.stations[s];
        let mode = self.modes.active(&station.key);
        let yes = |value: &Value| matches!(value, Value::Boolean(true));
        let Some(known) = self.playback.item(container) else {
            let context = Context {
                mode,
                profile: Some(owner),
                ..Context::default()
            };
            return self.behaviours.value(RESUMES, &context).is_some_and(yes);
        };
        let key = RESUMES
            .parse()
            .expect("the core's behaviours have valid keys");
        let context = context(mode, owner, known, from);
        let Some(resolved) = self.behaviours.resolve(&key, &context) else {
            return false;
        };
        let near = matches!(
            resolved.place,
            Place::Mode { .. }
                | Place::Item { .. }
                | Place::Placement { .. }
                | Place::Screen { .. }
        );
        let kept_in = || {
            (known.ancestors.iter()).find_map(|ancestor| {
                let context = Context {
                    mode,
                    profile: Some(owner),
                    item: Some(*ancestor),
                    ..Context::default()
                };
                (self.behaviours.explain(&key, &context)?.into_iter())
                    .find(|resolved| matches!(resolved.place, Place::Item { .. }))
                    .map(|resolved| yes(resolved.value))
            })
        };
        match near {
            true => yes(resolved.value),
            false => kept_in().unwrap_or_else(|| yes(resolved.value)),
        }
    }

    /// A number below `below`, which is not zero, drawn from the core's sequence. The core has no source of chance:
    /// the numbers drawn after each start of the node are the same.
    fn draw(&mut self, below: usize) -> usize {
        self.draws ^= self.draws << 13;
        self.draws ^= self.draws >> 7;
        self.draws ^= self.draws << 17;
        (self.draws % below as u64) as usize
    }

    /// A press on next (`by` 1) or previous (-1) on the station `s`: the item next to the session of the station's
    /// output in its queue, for the session's owner, from where `core.resume` says (D234). Previous plays the item that
    /// plays again from its start once it has played [`PREVIOUS_RESTARTS`] since it started, or when it is the first.
    /// A call of the API for next or previous (`at` none) goes the same way, and marks no key.
    fn skip(&mut self, s: usize, at: Option<(SurfaceId, usize)>, by: isize) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let restart =
            |played: Option<u64>, first: bool| played.unwrap_or(0) >= PREVIOUS_RESTARTS || first;
        // Next and previous are keys of the station: what they play carries the press's mark (ADR 0043).
        let pressed = self.chain.pressed;
        let step = match self.playback.step_queue(&output, 0, pressed) {
            Some((here, played)) if by < 0 && restart(played, here.queue.at == 0) => Some(here),
            Some(_) => {
                (self.playback.step_queue(&output, by, pressed)).map(|(following, _)| following)
            }
            None => None,
        };
        let Some(following) = step else {
            self.refuse_at(s, at);
            let surface = at.map(|(surface, _)| surface);
            return vec![Output::Event(Event::SkipRefused { surface, output })];
        };
        self.skip_to(s, at, by, following)
    }

    /// Marks the key `at` of the station `s` as refused; nothing for a call of the API, which has no key.
    fn refuse_at(&mut self, s: usize, at: Option<(SurfaceId, usize)>) {
        if let Some((surface, key)) = at {
            self.stations[s].navigation.refuse(surface, key);
        }
    }

    /// The press on next or previous goes on to `following`, or past it to the first entry after it, in the direction
    /// of `by`, that the output plays; an entry the node does not know yet is asked for first (D230).
    fn skip_to(
        &mut self,
        s: usize,
        at: Option<(SurfaceId, usize)>,
        by: isize,
        following: Following,
    ) -> Vec<Output> {
        let output = following.output.clone();
        let surface = at.map(|(surface, _)| surface);
        let following = match self.next_to_play(following, GoingOn::Skip { at, by }) {
            Next::Play(following) => following,
            Next::Wait(mut outputs) => {
                match at {
                    Some((surface, key)) => self.stations[s].navigation.await_list(surface, key),
                    // A call is answered that it waits, and goes on on its station once the entry is known.
                    None => {
                        if let Some(awaited) = self.awaiting_next.get_mut(&output) {
                            awaited.called = Some(self.stations[s].key.clone());
                        }
                        outputs.insert(0, Output::Event(Event::CallWaits { output }));
                    }
                }
                return outputs;
            }
            Next::Refused(_, item, reason) => {
                self.refuse_at(s, at);
                return vec![Output::Event(Event::PlayRefused {
                    surface,
                    item,
                    reason,
                })];
            }
            Next::Over => {
                self.refuse_at(s, at);
                return vec![Output::Event(Event::SkipRefused { surface, output })];
            }
        };
        let item = following.queue.item();
        // The next starts where `core.resume` said for the queue; previous starts its item from the beginning, as
        // players do.
        let start_ms = match by < 0 || !following.queue.resumes {
            true => 0,
            false => self.progresses.start(&following.whose.owner, item),
        };
        // Whoever presses acts, and the session goes on for its owner, from its origin and with the accounts it took
        // (F-SES-2, ADR 0014).
        let active = self.stations[s].active.clone();
        let outputs = self.play(
            s,
            surface,
            item,
            None,
            &active,
            following.whose,
            start_ms,
            Some(following.queue),
        );
        if matches!(outputs[..], [Output::Event(Event::PlayRefused { .. })]) {
            self.refuse_at(s, at);
        }
        outputs
    }

    /// What plays after `item` pressed at `from` on the station `s`: the entries of the list it is an entry of that
    /// the station's output plays, in the order the list shows them, or as `core.next` draws them (D24, D32). None for
    /// a press elsewhere. Its entries start where `core.resume` says for the press (D234).
    fn queue(&mut self, s: usize, item: ItemId, from: Option<&Origin>) -> Option<Queue> {
        let active = self.stations[s].active.clone();
        let resumes = self.resumes_at(s, &active, item, from);
        let queue = self.queue_from(s, item, from)?;
        Some(Queue { resumes, ..queue })
    }

    fn queue_from(&mut self, s: usize, item: ItemId, from: Option<&Origin>) -> Option<Queue> {
        match &from?.screen {
            ScreenId::Children(container) => self.queue_in(s, *container, item),
            ScreenId::Tree(node) => {
                let listed = (self.tree_order(s, node)?.into_iter())
                    .map(|entry| entry.id)
                    .collect();
                let context = Context {
                    profile: Some(&self.stations[s].active),
                    mode: self.modes.active(&self.stations[s].key),
                    ..Context::default()
                };
                let next = next_word(self.behaviours.value(NEXT, &context));
                self.queue_among(s, item, next, listed)
            }
            // The screen of a series' entries goes on through the series, from its entries that the station's output
            // plays, whatever it shows: each passes the gate when it starts, which under `unlock` lets the next one
            // play once the one before is finished (D156). Under `unlock` it passes over what a `play: deny` keeps from
            // the profile, as `unlock` does, and goes in the series' order whatever `core.next` draws: a draw would
            // mostly meet entries still locked.
            ScreenId::Series(series) => {
                let active = self.stations[s].active.clone();
                let unlocks = (self.rules.unlocking(&self.facts(s, &active)).iter())
                    .any(|(locked, _)| locked == series);
                let mut listed = self.series.playable(series)?;
                listed.retain(|entry| {
                    *entry == item
                        || (self.usable(s, *entry)
                            && !(unlocks && self.play_denial(s, &active, *entry).is_some()))
                });
                let context = Context {
                    profile: Some(&active),
                    item_type: Some(ItemType::Series),
                    mode: self.modes.active(&self.stations[s].key),
                    ..Context::default()
                };
                // The list is the series itself: `series` follows it as `container` does.
                let next = match next_word(self.behaviours.value(NEXT, &context)) {
                    SHUFFLE if unlocks => CONTAINER,
                    SERIES => CONTAINER,
                    next => next,
                };
                self.queue_among(s, item, next, listed)
            }
            // A placement of a library screen plays alone, but where `core.next` names its group or its artist
            // for the screen or the placement.
            ScreenId::Library(_) => {
                let station = &self.stations[s];
                let listed = (station
                    .navigation
                    .screen(&from?.screen)?
                    .placements()
                    .iter())
                .filter_map(|placement| match placement.target {
                    Some(Target::Item(item)) => Some(item),
                    _ => None,
                })
                .collect();
                let context = Context {
                    profile: Some(&station.active),
                    mode: self.modes.active(&station.key),
                    screen: from?.screen.library(),
                    placement: from.map(|from| &from.placement),
                    ..Context::default()
                };
                // Only the screen's and the placement's own values count here: one for the household, a profile or
                // a mode is meant for lists, and would make every press on the library go on.
                let key = NEXT.parse().expect("the core's behaviours have valid keys");
                let value = (self.behaviours.explain(&key, &context))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|resolved| {
                        matches!(
                            resolved.place,
                            Place::Screen { .. } | Place::Placement { .. }
                        )
                    })
                    .map(|resolved| resolved.value);
                match next_word(value) {
                    next @ (GROUP | ARTIST) => self.queue_among(s, item, next, listed),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What plays after `item` of the list of `container` that the station `s` has: the entries the station's output
    /// plays, in the order the list shows them, or as `core.next` draws them (D24, D32), each starting where
    /// `core.resume` says for the container (D234).
    fn queue_in(&mut self, s: usize, container: ItemId, item: ItemId) -> Option<Queue> {
        self.stations[s].lists.get(&container)?;
        let next = self.next_of(s, container);
        let active = self.stations[s].active.clone();
        let resumes = self.resumes_in(s, &active, container);
        let listed = (self.list_order(s, container)?.into_iter())
            .map(|(_, entry)| entry.id)
            .collect();
        let queue = self.queue_among(s, item, next, listed)?;
        Some(Queue { resumes, ..queue })
    }

    /// What plays after `item` of the entries `listed` on the station `s`, in their order, as `next` says (D24, D32):
    /// those the station's output plays, or the series the entry is in.
    fn queue_among(
        &mut self,
        s: usize,
        item: ItemId,
        next: &str,
        listed: Vec<ItemId>,
    ) -> Option<Queue> {
        let station = &self.stations[s];
        // `series` follows the series the entry is in, in the series' order, and else the list.
        let series = (next == SERIES)
            .then(|| (self.series).containing(item, |entry| self.usable(s, entry)))
            .flatten();
        let mut items: Vec<ItemId> = match series {
            Some(entries) => entries,
            // An entry the node does not know yet, as an item of a library screen out of sight (D230), is kept: the
            // host describes the next of a queue as the one before it plays, and one that turns out to be a container,
            // or not to play on the output, is passed over then (`Playback::describe`).
            None => (listed.into_iter())
                .filter(|entry| {
                    self.playback.item(*entry).is_none_or(|entry| {
                        !entry.has_children && self.playback.playable(&station.output, entry)
                    })
                })
                .collect(),
        };
        let mut at = items.iter().position(|entry| *entry == item)?;
        match next {
            SHUFFLE => {
                // The pressed item first, the others after it in an order drawn now.
                items.swap(0, at);
                at = 0;
                for last in (2..items.len()).rev() {
                    let other = 1 + self.draw(last);
                    items.swap(last, other);
                }
            }
            // The pressed item, those after it, then those before it, going round as far as the most it takes, each
            // once: a screen may place an item twice.
            GROUP => {
                items.rotate_left(at);
                let mut seen = BTreeSet::new();
                items.retain(|entry| seen.insert(*entry));
                items.truncate(1 + GROUPED);
                at = 0;
            }
            // The pressed item alone, until its artist's albums are listed.
            ARTIST => {
                items = vec![item];
                at = 0;
            }
            _ => {}
        }
        // Only an item inside something can be of an artist: one inside nothing, as a station or a file of the
        // configuration, plays alone without its source being asked.
        let inside = (self.playback.item(item)).is_some_and(|known| !known.ancestors.is_empty());
        Some(Queue {
            items,
            at,
            goes_on: next != NONE,
            artist: next == ARTIST && inside,
            named: None,
            resumes: false,
        })
    }

    /// Keeps the progress records a correction changed, and says each (F-PRG-5).
    fn corrected(
        &mut self,
        profile: ConfigKey,
        writes: impl IntoIterator<Item = (ItemId, Option<storage::Write>)>,
    ) -> Vec<Output> {
        let mut outputs = Vec::new();
        for (item, write) in writes {
            if let Some(write) = write {
                self.pending.push(write);
                outputs.push(Output::Event(Event::ProgressCorrected {
                    profile: profile.clone(),
                    item,
                }));
            }
        }
        outputs
    }

    /// Whether an entry of a series plays on the station `s`: the core knows it, it is no container, the station's
    /// output plays it, and the active profile sees it (`core.hidden`, F-SRC-6).
    fn usable(&self, s: usize, entry: ItemId) -> bool {
        let station = &self.stations[s];
        let mode = self.modes.active(&station.key);
        (self.playback.on(&station.output)).usable(entry, &self.behaviours, &station.active, mode)
    }

    /// The entries of a container's list on the station `s` that its active profile sees, in the order the list shows
    /// them.
    fn list_order(&self, s: usize, container: ItemId) -> Option<Vec<(usize, &Item)>> {
        let station = &self.stations[s];
        let list = station.lists.get(&container)?;
        let known = self.playback.item(container)?;
        let of = |entry: &Item| Context {
            profile: Some(&station.active),
            item_type: entry.item_type,
            item: Some(entry.id),
            mode: self.modes.active(&station.key),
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
        let sort = self.behaviours.value(
            SORT,
            &context(
                self.modes.active(&station.key),
                &station.active,
                known,
                list.from.as_ref(),
            ),
        );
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

    /// The list of a container's entries as the active profile of the station `s` sees it: the entries the source
    /// listed in the order `core.sort` says for the container where it was entered, without those `core.hidden`
    /// hides, each a key that plays or enters it, under the container's name; with the household's template, or else
    /// with "back" first.
    fn list_screen(&self, s: usize, container: ItemId) -> Option<Screen> {
        let station = &self.stations[s];
        let list = station.lists.get(&container)?;
        let known = self.playback.item(container)?;
        let entries = self.list_order(s, container)?;
        let slots = self.slots_of(s);
        let back = (slots.iter()).any(|slot| slot.content == SlotContent::Action(Action::Back));
        let placement = |key: String, order: usize, target: Target| Placement {
            key: key.parse().expect("an entry's key is a slug"),
            order: order as i32,
            label: String::new(),
            icon: None,
            target: Some(target),
            gestures: Default::default(),
        };
        let back = (!back).then(|| placement("back".into(), 0, Target::Action(Action::Back)));
        let placements = back
            .into_iter()
            .chain(
                (entries.into_iter().enumerate()).map(|(order, (index, entry))| {
                    placement(format!("entry-{index}"), order + 1, Target::Item(entry.id))
                }),
            );
        let title = match self.behaviours.value(
            LABEL,
            &context(
                self.modes.active(&station.key),
                &station.active,
                known,
                list.from.as_ref(),
            ),
        ) {
            Some(Value::Text(label)) if !label.is_empty() => label.clone(),
            _ => known.title.clone(),
        };
        let key = "entries".parse().expect("a valid key");
        let screen = Screen::new(key, title, placements).ok()?;
        Some(screen.with_slots(slots))
    }

    /// The screen of the entries of `series` on the station `s` (D156): a key that plays each entry its active profile
    /// can play there, in the series' order, and under `unlock` only those up to the first it has not finished
    /// (F-PRG-3, D155). It is named after the series. Nothing for a series the configuration does not have.
    fn series_screen(&self, s: usize, series: &ConfigKey) -> Option<Screen> {
        let station = &self.stations[s];
        let setup = self.series.setup(series)?;
        let unlocked = self.unlocked(s, &station.active, series)?;
        let unlocks = (self.rules.unlocking(&self.facts(s, &station.active)).iter())
            .any(|(locked, _)| locked == series);
        // Under `unlock`, what a `play: deny` keeps from the profile is left out as it is passed over.
        let (last, denied) = match unlocks {
            true => (unlocked.open, unlocked.denied),
            false => (usize::MAX, BTreeSet::new()),
        };
        let on = self.playback.on(&station.output);
        let slots = self.slots_of(s);
        let back = (slots.iter()).any(|slot| slot.content == SlotContent::Action(Action::Back));
        let shown = (unlocked.entries.into_iter().enumerate())
            .take_while(|(at, _)| *at <= last)
            .filter(|(_, entry)| {
                on.usable(
                    *entry,
                    &self.behaviours,
                    &station.active,
                    self.modes.active(&station.key),
                ) && !denied.contains(entry)
            });
        let placements = (!back)
            .then(back_placement)
            .into_iter()
            .chain(shown.enumerate().map(|(order, (at, entry))| {
                Placement {
                    key: format!("entry-{at}")
                        .parse()
                        .expect("an entry's key is a slug"),
                    order: order as i32 + 1,
                    label: String::new(),
                    icon: None,
                    target: Some(Target::Item(entry)),
                    gestures: Default::default(),
                }
            }));
        let key = "series".parse().expect("a valid key");
        let screen = Screen::new(key, setup.name.clone(), placements).ok()?;
        Some(screen.with_slots(slots))
    }

    /// Makes again the screens of series' entries that surfaces show or may come back to, when what they list changed:
    /// an entry finished opens the next under `unlock`, a rule began or ended, the series was listed again (D156). A
    /// screen whose series left the configuration is left as a screen the core made is.
    fn settle_series_screens(&mut self) -> Vec<Output> {
        let mut events = Vec::new();
        for s in 0..self.stations.len() {
            let made: Vec<ConfigKey> = (self.stations[s].navigation.made())
                .filter_map(|id| match id {
                    ScreenId::Series(series) => Some(series.clone()),
                    _ => None,
                })
                .collect();
            let mut gone = false;
            for series in made {
                let id = ScreenId::Series(series.clone());
                let screen = self.series_screen(s, &series);
                if screen.as_ref() == self.stations[s].navigation.made_screen(&id) {
                    continue;
                }
                match screen {
                    Some(screen) => events.extend(self.stations[s].navigation.remade(&id, screen)),
                    None => {
                        gone = true;
                        self.stations[s].navigation.remake(&id, None);
                    }
                }
            }
            if gone {
                events.extend(self.stations[s].navigation.settle());
            }
        }
        events
    }

    /// The entries of a node of a tree on the station `s` that its active profile sees, in the provider's order.
    fn tree_order(&self, s: usize, node: &NodeAt) -> Option<Vec<&Item>> {
        let branch = self.stations[s].trees.get(node)?;
        Some(
            branch
                .entries
                .iter()
                .filter(|entry| !self.hidden_for(s, entry))
                .collect(),
        )
    }

    /// Whether `core.hidden` hides an entry of a tree for the active profile of the station `s` (F-SRC-6).
    fn hidden_for(&self, s: usize, entry: &Item) -> bool {
        self.hidden_from(s, &self.stations[s].active, entry)
    }

    /// Whether `core.hidden` hides an entry of a tree for `profile` as it acts on the station `s` (F-SRC-6).
    fn hidden_from(&self, s: usize, profile: &ConfigKey, entry: &Item) -> bool {
        let context = Context {
            profile: Some(profile),
            item_type: entry.item_type,
            item: Some(entry.id),
            mode: self.modes.active(&self.stations[s].key),
            ..Context::default()
        };
        self.behaviours.value(HIDDEN, &context) == Some(&Value::Boolean(true))
    }

    /// The screen of a node of a tree as the active profile of the station `s` sees it (D49): the node's child nodes,
    /// each a key that opens it, then its entries without those `core.hidden` hides, each a key that plays or enters
    /// it, under the node's name; with the household's template, or else with "back" first. Where that takes more
    /// than one page of the grid of the surface that opened the node, a key that searches it by letters comes first
    /// (F-EXP-4, D122).
    fn tree_screen(&self, s: usize, node: &NodeAt) -> Option<Screen> {
        let screen = self.tree_screen_with(s, node, false)?;
        let grid = self.stations[s].trees.get(node)?.grid;
        match grid.is_some_and(|grid| screen.page(grid, 0).count > 1) {
            true => self.tree_screen_with(s, node, true),
            false => Some(screen),
        }
    }

    /// The screen of a node of a tree, as [`tree_screen`](Self::tree_screen) says, with the key that searches it or
    /// without.
    fn tree_screen_with(&self, s: usize, node: &NodeAt, searched: bool) -> Option<Screen> {
        let branch = self.stations[s].trees.get(node)?;
        let entries = self.tree_order(s, node)?;
        let slots = self.slots_of(s);
        let back = (slots.iter()).any(|slot| slot.content == SlotContent::Action(Action::Back));
        let placement = |key: String, order: usize, label: &str, target: Target| Placement {
            key: key.parse().expect("a key of a tree's screen is a slug"),
            order: order as i32,
            label: label.into(),
            icon: None,
            target: Some(target),
            gestures: Default::default(),
        };
        let back = (!back).then(|| placement("back".into(), 0, "", Target::Action(Action::Back)));
        let search =
            searched.then(|| placement("search".into(), 0, "", Target::Action(Action::Search)));
        let shown = self.shown_nodes(s, node)?;
        let entries = match self.stations[s].exploration.roots(&node.source) {
            Some(_) if node.node.is_none() => Vec::new(),
            _ => entries,
        };
        let nodes = (shown.iter().enumerate()).map(|(index, (child, name))| {
            placement(
                format!("node-{index}"),
                index + 1,
                name,
                Target::Explore(child.clone()),
            )
        });
        let first = shown.len() + 1;
        let entries = (entries.into_iter().enumerate()).map(|(index, entry)| {
            placement(
                format!("entry-{index}"),
                first + index,
                "",
                Target::Item(entry.id),
            )
        });
        let placements = (back.into_iter()).chain(search).chain(nodes).chain(entries);
        let key = "tree".parse().expect("a valid key");
        let screen = Screen::new(key, branch.name.clone(), placements).ok()?;
        Some(screen.with_slots(slots))
    }

    /// The child nodes of a node of a tree that the station `s` shows, with their names: those the rules let its active
    /// profile explore; for the top of a tree that it may explore only branches of, those branches (D124).
    fn shown_nodes(&self, s: usize, node: &NodeAt) -> Option<Vec<(NodeAt, String)>> {
        let station = &self.stations[s];
        let branch = station.trees.get(node)?;
        let exploration = &station.exploration;
        if node.node.is_none()
            && let Some(roots) = exploration.roots(&node.source)
        {
            let named = |root: NodeAt| {
                let name = self.node_name(s, &root, None);
                (root, name)
            };
            return Some(roots.into_iter().map(named).collect());
        }
        let below = (branch.nodes.iter()).map(|child| {
            let at = NodeAt {
                source: node.source.clone(),
                node: Some(child.key.clone()),
            };
            (at, child.name.clone())
        });
        Some(
            below
                .filter(|(at, _)| self.denied_below(s, node, at).is_none())
                .collect(),
        )
    }

    /// The ways the surfaces of the station `s` reached `node`, each the nodes it was reached through, the nearest
    /// first; the library's, none, for a node no surface reached by a way still known.
    fn routes(&self, s: usize, node: &NodeAt) -> Vec<Vec<NodeAt>> {
        let routes: Vec<Vec<NodeAt>> = (self.stations[s].trees.get(node))
            .map(|branch| branch.routes.values().cloned().collect())
            .unwrap_or_default();
        match routes.is_empty() {
            true => vec![Vec::new()],
            false => routes,
        }
    }

    /// The rule that keeps the screen of `node` from the active profile of the station `s` however a surface reached
    /// it: none if one of the ways is allowed, as a screen is one for every surface of the station.
    fn denied_at(&self, s: usize, node: &NodeAt) -> Option<rules::Denial> {
        let exploration = &self.stations[s].exploration;
        let mut denial = None;
        for route in self.routes(s, node) {
            denial = Some(exploration.refusal(node, &route)?);
        }
        denial
    }

    /// The rule that keeps `child`, a node below `node`, from the active profile of the station `s`, as
    /// [`denied_at`](Self::denied_at) does.
    fn denied_below(&self, s: usize, node: &NodeAt, child: &NodeAt) -> Option<rules::Denial> {
        let exploration = &self.stations[s].exploration;
        let mut denial = None;
        for route in self.routes(s, node) {
            let mut through = vec![node.clone()];
            through.extend(route);
            denial = Some(exploration.denial(child, &through)?);
        }
        denial
    }

    /// The nodes of sources' trees that the node `node`, reached through `route`, lists: itself, or for a node of a
    /// tree of the configuration those it names `from` (D116), without those the rules do not let the station's active
    /// profile explore (D124).
    fn listed_from(
        &self,
        exploration: &rules::Exploration,
        node: &NodeAt,
        routes: &[Vec<NodeAt>],
    ) -> Vec<NodeAt> {
        let Some(tree) = self.trees.get(&node.source) else {
            return vec![node.clone()];
        };
        let allowed = |from: &NodeAt| {
            (routes.iter()).any(|route| {
                let mut through = vec![node.clone()];
                through.extend_from_slice(route);
                exploration.denial(from, &through).is_none()
            })
        };
        (tree.from(node.node.as_deref()).into_iter())
            .filter(allowed)
            .collect()
    }

    /// The nodes that a press from `origin` reaches a node through, the nearest first: the node whose screen, or whose
    /// search, the press was on, and those that node was reached through; none from a screen of the library.
    fn route(&self, s: usize, surface: SurfaceId, origin: Option<&Origin>) -> Vec<NodeAt> {
        let from = match origin.map(|origin| &origin.screen) {
            Some(ScreenId::Tree(node)) => node,
            Some(ScreenId::Found(search) | ScreenId::Letters(search, _)) => &search.node,
            _ => return Vec::new(),
        };
        let mut route = vec![from.clone()];
        // The way this surface reached it; a surface with none is taken as come from the library, the strictest.
        let station = &self.stations[s];
        if let Some(name) = station.navigation.name(surface)
            && let Some(before) =
                (station.trees.get(from)).and_then(|branch| branch.routes.get(name))
        {
            route.extend_from_slice(before);
        }
        route
    }

    /// The name a node of a tree is known by on the station `s`: as a screen of the station's lists it among the child
    /// nodes of another of the same source; else as the key pressed to open it is labelled, `origin`, when opening the
    /// node is what the key stands for, since a placement names a node its tree has not listed yet; and else as
    /// [`NodeAt::short_name`] says.
    fn node_name(&self, s: usize, node: &NodeAt, origin: Option<&Origin>) -> String {
        let listed = (self.stations[s].trees.iter())
            .filter(|(at, _)| at.source == node.source)
            .flat_map(|(_, branch)| branch.nodes.iter())
            .find(|child| Some(&child.key) == node.node.as_ref());
        let labelled = || {
            let origin = origin?;
            let screen = self.stations[s].navigation.screen(&origin.screen)?;
            // Not the label of a placement whose gesture explores: it names what the placement itself stands for.
            (screen.placements().iter())
                .find(|placement| placement.key == origin.placement)
                .filter(|placement| placement.target == Some(Target::Explore(node.clone())))
                .map(|placement| placement.label.clone())
                .filter(|label| !label.is_empty())
        };
        match listed {
            Some(child) => child.name.clone(),
            None => labelled().unwrap_or_else(|| node.short_name()),
        }
    }

    /// A tree listed what is below a node that a press on `surface` opened: the node's screen opens.
    fn explored(
        &mut self,
        surface: SurfaceId,
        node: NodeAt,
        nodes: Vec<Node>,
        entries: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
    ) -> Vec<Output> {
        let awaited = (self.exploring.get(&surface)).is_some_and(|pressed| pressed.node == node);
        if !awaited {
            return self.renew(surface, node, nodes, entries, released);
        }
        let Some(exploring) = self.exploring.remove(&surface) else {
            return Vec::new();
        };
        self.no_longer_awaited(surface);
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        if self.stations[s].navigation.at(surface) != exploring.at {
            return Vec::new();
        }
        // The rules may have come to deny the node while the tree answered, as a window that opened.
        if let Some(denial) = (self.stations[s].exploration).refusal(&node, &exploring.route) {
            self.stations[s].navigation.refuse(surface, exploring.key);
            return vec![Output::Event(Event::ExploreRefused {
                surface,
                node,
                rule: denial.rule,
                feedback: denial.feedback,
            })];
        }
        self.playback.learn(&entries);
        let configured = (self.trees.get(&node.source)).map(|tree| {
            tree.branch(node.node.as_deref(), entries.clone(), released, |item| {
                self.playback.item(item).cloned()
            })
        });
        let own = configured.is_some();
        let (nodes, entries) = match configured {
            None => (nodes, entries),
            Some(Some(branch)) => branch,
            // A node the tree no longer has, as after a change of the configuration.
            Some(None) => {
                self.stations[s].navigation.refuse(surface, exploring.key);
                return vec![Output::Event(Event::NodeNotListed { surface, node })];
            }
        };
        let mut routes = (self.stations[s].trees.get(&node))
            .map(|branch| branch.routes.clone())
            .unwrap_or_default();
        if let Some(name) = self.stations[s].navigation.name(surface) {
            routes.insert(name.into(), exploring.route);
        }
        let branch = Branch {
            name: exploring.name,
            nodes,
            entries,
            grid: self.stations[s].navigation.grid(surface),
            routes,
        };
        self.stations[s].trees.insert(node.clone(), branch);
        // A node of the household's that would show nothing, as one whose items the node does not know or whose
        // entries are all hidden for the profile, is refused rather than opened empty.
        // Child nodes the rules hide are none (D124).
        let empty = (self.shown_nodes(s, &node)).is_none_or(|shown| shown.is_empty())
            && self
                .tree_order(s, &node)
                .is_some_and(|entries| entries.is_empty());
        let screen = match own && empty {
            true => {
                self.stations[s].trees.remove(&node);
                None
            }
            false => self.tree_screen(s, &node),
        };
        let navigation = &mut self.stations[s].navigation;
        let outputs = match screen {
            Some(screen) => navigation.open(surface, ScreenId::Tree(node), screen),
            None => {
                navigation.refuse(surface, exploring.key);
                vec![Output::Event(Event::NodeNotListed { surface, node })]
            }
        };
        self.forget_lists();
        outputs
    }

    /// A tree listed again what is below a node that no press waits for: if the station of `surface` keeps the node's
    /// screen, as one a surface shows or may come back to, the screen is made again with what was listed (D117). A
    /// node that would show nothing now keeps what it showed.
    fn renew(
        &mut self,
        surface: SurfaceId,
        node: NodeAt,
        nodes: Vec<Node>,
        entries: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
    ) -> Vec<Output> {
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        let Some((name, grid, routes)) = (self.stations[s].trees.get(&node))
            .map(|branch| (branch.name.clone(), branch.grid, branch.routes.clone()))
        else {
            return Vec::new();
        };
        self.playback.learn(&entries);
        let (nodes, entries) = match self.trees.get(&node.source) {
            None => (nodes, entries),
            Some(tree) => {
                let known = |item| self.playback.item(item).cloned();
                match tree.branch(node.node.as_deref(), entries, released, known) {
                    Some(branch) => branch,
                    None => return Vec::new(),
                }
            }
        };
        let branch = Branch {
            name,
            nodes,
            entries,
            grid,
            routes,
        };
        let before = self.stations[s].trees.insert(node.clone(), branch);
        match self.tree_screen(s, &node) {
            Some(screen)
                if (self.tree_order(s, &node)).is_some_and(|shown| !shown.is_empty())
                    || (self.shown_nodes(s, &node)).is_some_and(|shown| !shown.is_empty()) =>
            {
                self.stations[s]
                    .navigation
                    .remake(&ScreenId::Tree(node), Some(screen));
            }
            _ => {
                if let Some(before) = before {
                    self.stations[s].trees.insert(node, before);
                }
            }
        }
        self.forget_lists();
        Vec::new()
    }

    /// A tree did not list what is below a node that a press on `surface` opened: the key is marked as refused, unless
    /// the node is one of a tree of the configuration with child nodes or items of its own, which it then shows.
    fn not_explored(&mut self, surface: SurfaceId, node: NodeAt) -> Vec<Output> {
        // A node of a tree of the configuration shows its own child nodes and items without what it lists `from`; an
        // answer nobody waits for any more is left, as `explored` leaves it.
        let awaited = self.awaits_node(surface, &node);
        if awaited
            && (self.trees.get(&node.source))
                .is_some_and(|tree| tree.lists_own(node.node.as_deref()))
        {
            return self.explored(surface, node, Vec::new(), Vec::new(), &BTreeMap::new());
        }
        let Some(exploring) =
            (self.exploring.remove(&surface)).filter(|pressed| pressed.node == node)
        else {
            return Vec::new();
        };
        self.no_longer_awaited(surface);
        if let Some(s) = self.station_of(surface) {
            let navigation = &mut self.stations[s].navigation;
            if navigation.at(surface) == exploring.at {
                navigation.refuse(surface, exploring.key);
            }
        }
        vec![Output::Event(Event::NodeNotListed { surface, node })]
    }

    /// Whether a press on `surface` opened the node and waits for what is below it.
    pub fn awaits_node(&self, surface: SurfaceId, node: &NodeAt) -> bool {
        (self.exploring.get(&surface)).is_some_and(|pressed| pressed.node == *node)
    }

    /// Whether the station of `surface` keeps the node's screen, as one a surface shows or may come back to: an answer
    /// for it, [`Input::NodeListed`], makes the screen again (D117).
    pub fn keeps_node(&self, surface: SurfaceId, node: &NodeAt) -> bool {
        (self.station_of(surface)).is_some_and(|s| self.stations[s].trees.contains_key(node))
    }

    /// A press on the key that searches by letters (F-EXP-4, D122). On the screen of a node of a tree, the node's trees
    /// are asked for what it has, and its letters open when they answer; on what a search found, the letters that
    /// narrow it further open at once.
    fn search(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let at = self.stations[s].navigation.at(surface);
        match at.as_ref().map(|(id, _)| id) {
            // The top of a tree that shows the branches the rules let be explored has all it shows (D124).
            Some(ScreenId::Tree(node))
                if node.node.is_none()
                    && self.stations[s].exploration.roots(&node.source).is_some() =>
            {
                let nodes = (self.shown_nodes(s, node).unwrap_or_default().into_iter())
                    .map(|(at, name)| Node {
                        key: at.node.unwrap_or_default(),
                        name,
                    })
                    .collect();
                let node = node.clone();
                let searching = Searching {
                    search: Search::of(node.clone()),
                    prefixes: Vec::new(),
                    key,
                    at: at.clone(),
                };
                self.searching.insert(surface, searching);
                let all = Candidates {
                    nodes,
                    entries: Vec::new(),
                    whole: true,
                };
                self.searched(surface, node, &[], all, &BTreeMap::new())
            }
            Some(ScreenId::Tree(node)) => {
                let search = Search::of(node.clone());
                self.ask_search(surface, key, at.clone(), search, Vec::new())
            }
            Some(ScreenId::Found(search)) => {
                let search = search.clone();
                self.open_search(s, surface, key, ScreenId::Letters(search, None))
            }
            _ => Vec::new(),
        }
    }

    /// Asks the trees of a node what a search of it narrows, as [`Effect::SearchNode`] says, for a press on `surface`.
    fn ask_search(
        &mut self,
        surface: SurfaceId,
        key: usize,
        at: Option<(ScreenId, usize)>,
        search: Search,
        prefixes: Vec<String>,
    ) -> Vec<Output> {
        let node = search.node.clone();
        let from = match self.station_of(surface) {
            Some(s) => {
                let exploration = &self.stations[s].exploration;
                self.listed_from(exploration, &node, &self.routes(s, &node))
            }
            None => Vec::new(),
        };
        let searching = Searching {
            search,
            prefixes: prefixes.clone(),
            key,
            at,
        };
        self.searching.insert(surface, searching);
        // A node of a tree of the configuration that lists nothing of a source's has all it has already.
        if from.is_empty() {
            let whole = Candidates {
                whole: true,
                ..Candidates::default()
            };
            return self.searched(surface, node, &prefixes, whole, &BTreeMap::new());
        }
        vec![Output::Effect(Effect::SearchNode {
            surface,
            node,
            from,
            prefixes,
        })]
    }

    /// A press on a key of letters, from the screen of letters `origin` names (F-EXP-4). A group opens its letters,
    /// unless `core.letters.groups` says that a group narrows at once (D121); a letter, or such a group, narrows the
    /// search, and what it finds opens. The first key typed where the node's listing is not whole asks its trees what
    /// they find for it.
    fn letter(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        origin: Option<Origin>,
    ) -> Vec<Output> {
        let Some(Origin { screen, placement }) = origin else {
            return Vec::new();
        };
        let ScreenId::Letters(search, group) = &screen else {
            return Vec::new();
        };
        let Some(label) = (self.stations[s].navigation.screen(&screen))
            .and_then(|shown| {
                shown
                    .placements()
                    .iter()
                    .find(|shown| shown.key == placement)
            })
            .map(|shown| shown.label.clone())
            .filter(|label| !label.is_empty())
        else {
            return self.refuse_letter(s, surface, key, search.node.clone());
        };
        if group.is_none() && label.chars().count() > 1 && !self.narrows_by_groups(s) {
            let id = ScreenId::Letters(search.clone(), Some(label));
            return self.open_search(s, surface, key, id);
        }
        let typed = search.then(label.clone());
        let Some(searched) = self.stations[s].searched.get(&search.node) else {
            return self.refuse_letter(s, surface, key, search.node.clone());
        };
        if typed.typed.len() == 1 && !searched.listing.whole && !searched.first.contains_key(&label)
        {
            let prefixes = self.prefixes(s, &label);
            let at = self.stations[s].navigation.at(surface);
            return self.ask_search(surface, key, at, typed, prefixes);
        }
        self.open_search(s, surface, key, ScreenId::Found(typed))
    }

    /// Marks a key of letters that has no search to narrow, as one of a screen kept after its search was forgotten.
    fn refuse_letter(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        node: NodeAt,
    ) -> Vec<Output> {
        self.stations[s].navigation.refuse(surface, key);
        vec![Output::Event(Event::NodeNotSearched { surface, node })]
    }

    /// Opens a screen of a search on `surface`; one with nothing on it is refused instead.
    fn open_search(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        id: ScreenId,
    ) -> Vec<Output> {
        let screen = match &id {
            ScreenId::Letters(search, group) => self.letters_screen(s, search, group.as_deref()),
            ScreenId::Found(search) => self.found_screen(s, search),
            _ => None,
        };
        let navigation = &mut self.stations[s].navigation;
        match (screen, &id) {
            (Some(screen), _) => navigation.open(surface, id, screen),
            (None, ScreenId::Letters(search, _) | ScreenId::Found(search)) => {
                navigation.refuse(surface, key);
                let node = search.node.clone();
                vec![Output::Event(Event::NodeNotSearched { surface, node })]
            }
            (None, _) => Vec::new(),
        }
    }

    /// The trees answered a search that a press on `surface` waits for: what they have is kept for the search to
    /// narrow, and the screen of letters, or of what the letter typed found, opens.
    fn searched(
        &mut self,
        surface: SurfaceId,
        node: NodeAt,
        prefixes: &[String],
        found: Candidates,
        released: &BTreeMap<ItemId, i64>,
    ) -> Vec<Output> {
        let awaited = (self.searching.get(&surface))
            .is_some_and(|pressed| pressed.search.node == node && pressed.prefixes == prefixes);
        let Some(searching) = awaited.then(|| self.searching.remove(&surface)).flatten() else {
            return Vec::new();
        };
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        if self.stations[s].navigation.at(surface) != searching.at {
            return Vec::new();
        }
        self.playback.learn(&found.entries);
        let Candidates {
            nodes,
            entries,
            whole,
        } = found;
        // The top that shows the allowed branches searches those, which the search was given, not the tree's roots.
        let branches = node.node.is_none()
            && (self.station_of(surface))
                .is_some_and(|s| self.stations[s].exploration.roots(&node.source).is_some());
        let (nodes, entries) = match self.trees.get(&node.source) {
            Some(tree) if !branches => {
                let known = |item| self.playback.item(item).cloned();
                match tree.branch(node.node.as_deref(), entries, released, known) {
                    Some(branch) => branch,
                    None => return self.refuse_search(surface, node, searching),
                }
            }
            _ => (nodes, entries),
        };
        let mut found = Candidates {
            nodes,
            entries,
            whole,
        };
        // What was listed and has a word that starts with the first letter is found too, first, as the tree orders
        // it: a tree that did not answer in time found only part, and a tree's own matching may differ from the core's.
        // What the tree found beyond it follows, in the order the tree found it.
        if let (Some(first), Some(searched)) = (
            searching.search.typed.first(),
            self.stations[s].searched.get(&node),
        ) {
            let alphabet = self.alphabet(s);
            let typed = [first.clone()];
            let mut listed: Vec<Item> = (searched.listing.entries.iter())
                .filter(|entry| alphabet.matches(&typed, self.searched_name(s, entry)))
                .cloned()
                .collect();
            let beyond: Vec<Item> = (found.entries.into_iter())
                .filter(|entry| !listed.iter().any(|taken| taken.id == entry.id))
                .collect();
            listed.extend(beyond);
            found.entries = listed;
        }
        let grid = self.stations[s].navigation.grid(surface);
        let station = &mut self.stations[s];
        let search = searching.search;
        let id = match search.typed.first() {
            None => {
                // A search begins afresh, as from another surface of the station: its keys are laid out for the
                // surface that began it, and what its letters found before may be no longer what the node has.
                let searched = Searched {
                    grid,
                    listing: found,
                    first: BTreeMap::new(),
                };
                station.searched.insert(node, searched);
                ScreenId::Letters(search, None)
            }
            Some(first) => {
                let Some(searched) = station.searched.get_mut(&node) else {
                    return self.refuse_search(
                        surface,
                        node,
                        Searching {
                            search,
                            ..searching
                        },
                    );
                };
                // What finds nothing and is not whole is not kept, so that the letter asks the tree again.
                if found.whole || !found.entries.is_empty() {
                    searched.first.insert(first.clone(), found);
                }
                ScreenId::Found(search)
            }
        };
        let outputs = self.open_search(s, surface, searching.key, id);
        self.forget_lists();
        outputs
    }

    /// No tree answered a search that a press on `surface` waits for: the key is marked, if the surface still shows it.
    fn not_searched(
        &mut self,
        surface: SurfaceId,
        node: NodeAt,
        prefixes: &[String],
    ) -> Vec<Output> {
        let awaited = (self.searching.get(&surface))
            .is_some_and(|pressed| pressed.search.node == node && pressed.prefixes == prefixes);
        let Some(searching) = awaited.then(|| self.searching.remove(&surface)).flatten() else {
            return Vec::new();
        };
        self.refuse_search(surface, node, searching)
    }

    /// Marks the key of a search that found no node to search, if the surface still shows it.
    fn refuse_search(
        &mut self,
        surface: SurfaceId,
        node: NodeAt,
        searching: Searching,
    ) -> Vec<Output> {
        if let Some(s) = self.station_of(surface) {
            let navigation = &mut self.stations[s].navigation;
            if navigation.at(surface) == searching.at {
                navigation.refuse(surface, searching.key);
            }
        }
        vec![Output::Event(Event::NodeNotSearched { surface, node })]
    }

    /// Whether a press on `surface` searches the node and waits for its trees to answer.
    pub fn awaits_search(&self, surface: SurfaceId, node: &NodeAt) -> bool {
        (self.searching.get(&surface)).is_some_and(|pressed| pressed.search.node == *node)
    }

    /// The alphabet of the active profile of the station `s`: its language's, or the household's, which a profile
    /// without its own has (D119).
    fn alphabet(&self, s: usize) -> letters::Alphabet {
        let language = self.stations[s].active_profile().language.as_deref();
        letters::Alphabet::of(language)
    }

    /// Whether a key of a group of letters narrows the search at once for the active profile of the station `s`, rather
    /// than opening the group's letters (`core.letters.groups`, D121).
    fn narrows_by_groups(&self, s: usize) -> bool {
        let context = Context {
            profile: Some(&self.stations[s].active),
            mode: self.modes.active(&self.stations[s].key),
            ..Context::default()
        };
        matches!(self.behaviours.value(LETTER_GROUPS, &context), Some(Value::Text(word)) if word == NARROW)
    }

    /// What the trees of a node are asked for when `label` is the first key typed: the letters it finds, each a
    /// prefix: every letter of the label, and the variants of each base letter among them (D120).
    fn prefixes(&self, s: usize, label: &str) -> Vec<String> {
        let alphabet = self.alphabet(s);
        let mut prefixes: Vec<String> = Vec::new();
        for letter in label.chars() {
            let variants = (alphabet.letters())
                .filter(|other| *other != letter && alphabet.base(*other) == letter);
            for found in [letter].into_iter().chain(variants) {
                let found = String::from(found);
                if !prefixes.contains(&found) {
                    prefixes.push(found);
                }
            }
        }
        prefixes
    }

    /// The name an entry is searched by on the station `s`: as its key is labelled, `core.label`, or its title.
    fn searched_name<'a>(&'a self, s: usize, entry: &'a Item) -> &'a str {
        let context = Context {
            profile: Some(&self.stations[s].active),
            item_type: entry.item_type,
            item: Some(entry.id),
            mode: self.modes.active(&self.stations[s].key),
            ..Context::default()
        };
        match self.behaviours.value(LABEL, &context) {
            Some(Value::Text(label)) if !label.is_empty() => label,
            _ => &entry.title,
        }
    }

    /// What a search on the station `s` has after the keys typed: the child nodes and the entries the active profile
    /// sees with a word whose start the keys find. The entries are those the trees found for the first key where they
    /// were asked, and the node's listing's otherwise; the child nodes are the listing's, as trees search entries only.
    fn candidates(&self, s: usize, search: &Search) -> Option<(Vec<&Node>, Vec<&Item>, bool)> {
        let searched = self.stations[s].searched.get(&search.node)?;
        let from = (search.typed.first())
            .and_then(|first| searched.first.get(first))
            .unwrap_or(&searched.listing);
        let alphabet = self.alphabet(s);
        // A child node the rules do not let be explored is not found (D124).
        let station = &self.stations[s];
        let roots =
            (station.exploration.roots(&search.node.source)).filter(|_| search.node.node.is_none());
        let open = |node: &Node| {
            let at = NodeAt {
                source: search.node.source.clone(),
                node: Some(node.key.clone()),
            };
            match &roots {
                Some(roots) => roots.contains(&at),
                None => self.denied_below(s, &search.node, &at).is_none(),
            }
        };
        let nodes = (searched.listing.nodes.iter())
            .filter(|node| open(node))
            .filter(|node| alphabet.matches(&search.typed, &node.name))
            .collect();
        let entries = (from.entries.iter())
            .filter(|entry| !self.hidden_for(s, entry))
            .filter(|entry| alphabet.matches(&search.typed, self.searched_name(s, entry)))
            .collect();
        Some((nodes, entries, from.whole))
    }

    /// The name of a screen of a search: the node's, then the keys typed.
    fn search_name(&self, s: usize, search: &Search) -> String {
        let station = &self.stations[s];
        let name = (station.trees.get(&search.node))
            .map(|branch| branch.name.clone())
            .unwrap_or_else(|| search.node.short_name());
        match search.typed.is_empty() {
            true => name,
            false => format!("{name} · {}", search.typed.concat()),
        }
    }

    /// The screen of the letters that narrow a search on the station `s` (D120): every letter where they take one page of
    /// the grid of the surface that began the search, else the base letters, else those in groups (D121); within a
    /// group, its letters, else its base letters. Where what the search has is whole, only the keys that find
    /// something are there; none is no screen.
    fn letters_screen(&self, s: usize, search: &Search, group: Option<&str>) -> Option<Screen> {
        let grid = self.stations[s].searched.get(&search.node)?.grid;
        let (nodes, entries, whole) = self.candidates(s, search)?;
        let alphabet = self.alphabet(s);
        let following = whole.then(|| {
            let mut following = BTreeSet::new();
            let names = (nodes.iter().map(|node| node.name.as_str()))
                .chain(entries.iter().map(|entry| self.searched_name(s, entry)));
            for name in names {
                alphabet.following(&search.typed, name, &mut following);
            }
            following
        });
        let (every, bases) = match group {
            Some(group) => alphabet.within(group, following.as_ref()),
            None => alphabet.keys(following.as_ref()),
        };
        if every.is_empty() {
            return None;
        }
        let slots = self.slots_of(s);
        let back = (slots.iter()).any(|slot| slot.content == SlotContent::Action(Action::Back));
        let name = self.search_name(s, search);
        let screen = |labels: &[String]| {
            let keys = (labels.iter().enumerate()).map(|(index, label)| Placement {
                key: format!("letter-{index}").parse().expect("a valid key"),
                order: index as i32 + 1,
                label: label.clone(),
                icon: None,
                target: Some(Target::Action(Action::Letter)),
                gestures: Default::default(),
            });
            let placements = (!back).then(back_placement).into_iter().chain(keys);
            let screen = Screen::new(
                "letters".parse().expect("a valid key"),
                name.clone(),
                placements,
            );
            screen
                .expect("the keys of letters are distinct")
                .with_slots(slots.clone())
        };
        let fits = |screen: &Screen| grid.is_none_or(|grid| screen.page(grid, 0).count == 1);
        let all = screen(&every);
        if fits(&all) {
            return Some(all);
        }
        let based = screen(&bases);
        if fits(&based) || group.is_some() {
            return Some(based);
        }
        // As many groups as there are keys for letters on a page without paging.
        let room = grid.map_or(1, |grid| {
            (screen(&[]).page(grid, 0).cells.iter())
                .filter(|cell| matches!(cell, Cell::Empty))
                .count()
        });
        Some(screen(&letters::groups(&bases, room)))
    }

    /// The screen of what a search on the station `s` found (D122): first a key that narrows it by a further letter,
    /// then the child nodes and the entries whose name has a word that starts with the keys typed. None found is no
    /// screen.
    fn found_screen(&self, s: usize, search: &Search) -> Option<Screen> {
        let (nodes, entries, _) = self.candidates(s, search)?;
        if nodes.is_empty() && entries.is_empty() {
            return None;
        }
        let slots = self.slots_of(s);
        let back = (slots.iter()).any(|slot| slot.content == SlotContent::Action(Action::Back));
        let placement = |key: String, order: usize, label: &str, target: Target| Placement {
            key: key
                .parse()
                .expect("a key of a screen of a search is a slug"),
            order: order as i32,
            label: label.into(),
            icon: None,
            target: Some(target),
            gestures: Default::default(),
        };
        let narrow = Placement {
            icon: Some(Icon::Emoji("🔤".into())),
            ..placement("narrow".into(), 0, "", Target::Action(Action::Search))
        };
        let below = (nodes.iter().enumerate()).map(|(index, node)| {
            let at = NodeAt {
                source: search.node.source.clone(),
                node: Some(node.key.clone()),
            };
            placement(
                format!("node-{index}"),
                index + 1,
                &node.name,
                Target::Explore(at),
            )
        });
        let first = nodes.len() + 1;
        let found = (entries.iter().enumerate()).map(|(index, entry)| {
            placement(
                format!("entry-{index}"),
                first + index,
                "",
                Target::Item(entry.id),
            )
        });
        let placements = ((!back).then(back_placement).into_iter())
            .chain([narrow])
            .chain(below)
            .chain(found);
        let screen = Screen::new(
            "found".parse().expect("a valid key"),
            self.search_name(s, search),
            placements,
        );
        Some(screen.ok()?.with_slots(slots))
    }

    /// Makes the lists that surfaces of the station `s` show or may come back to again, as the behaviours or the
    /// profile now say, and forgets the entries of the others.
    fn remake_lists(&mut self, s: usize) {
        self.forget_lists();
        let made: Vec<ScreenId> = self.stations[s].navigation.made().cloned().collect();
        for id in made {
            let screen = match &id {
                ScreenId::Children(item) => self.list_screen(s, *item),
                ScreenId::Tree(node) => self.tree_screen(s, node),
                ScreenId::Letters(search, group) => {
                    self.letters_screen(s, search, group.as_deref())
                }
                ScreenId::Found(search) => self.found_screen(s, search),
                ScreenId::Series(series) => self.series_screen(s, series),
                ScreenId::Library(_)
                | ScreenId::Profiles
                | ScreenId::Pin(_)
                | ScreenId::Menu(_)
                | ScreenId::PinTo(_)
                | ScreenId::Notice => continue,
            };
            self.stations[s].navigation.remake(&id, screen);
        }
    }

    /// Forgets the lists that no surface of their station shows or may come back to, and the entries in them that
    /// nothing else uses.
    fn forget_lists(&mut self) {
        for station in &mut self.stations {
            let Station {
                navigation,
                lists,
                trees,
                searched,
                ..
            } = station;
            lists.retain(|item, _| navigation.made().any(|id| *id == ScreenId::Children(*item)));
            trees.retain(|node, _| {
                (navigation.made()).any(|id| matches!(id, ScreenId::Tree(shown) if shown == node))
            });
            // A way to a node is kept while its surface shows the node's screen, or one of its search, or may come back
            // to it.
            for (node, branch) in trees.iter_mut() {
                branch.routes.retain(|surface, _| {
                    navigation.reaches(surface, |id| match id {
                        ScreenId::Tree(shown) => shown == node,
                        ScreenId::Letters(search, _) | ScreenId::Found(search) => {
                            search.node == *node
                        }
                        _ => false,
                    })
                });
            }
            searched.retain(|node, _| {
                (navigation.made()).any(|id| match id {
                    ScreenId::Letters(search, _) | ScreenId::Found(search) => search.node == *node,
                    _ => false,
                })
            });
        }
        let stations = &self.stations;
        let series = &self.series;
        self.playback.forget_listed(|item| {
            series.has(item)
                || (stations.iter().flat_map(|station| station.lists.values()))
                    .any(|list| list.entries.iter().any(|entry| entry.id == item))
                || (stations.iter().flat_map(|station| station.trees.values()))
                    .any(|branch| branch.entries.iter().any(|entry| entry.id == item))
                || (stations
                    .iter()
                    .flat_map(|station| station.searched.values()))
                .flat_map(|searched| {
                    [&searched.listing]
                        .into_iter()
                        .chain(searched.first.values())
                })
                .any(|found| found.entries.iter().any(|entry| entry.id == item))
        });
    }

    /// A digit pressed on the screen of a PIN on the station `s`. The last one asks the host to check the PIN; the
    /// screen shows how many are entered, and takes no more while the check runs.
    fn digit(&mut self, s: usize, surface: SurfaceId, digit: u8) -> Vec<Output> {
        let slots = self.slots_of(s);
        let station = &mut self.stations[s];
        let Some((ScreenId::Pin(profile), _)) = station.navigation.at(surface) else {
            return Vec::new();
        };
        let Some(chosen) = station.profiles.get(&profile).cloned() else {
            return Vec::new();
        };
        // Another surface may have started a PIN for another profile since: its digits are left, and this one starts
        // again (found by the review of A3).
        let mut outputs = Vec::new();
        if let Some(other) = (station.pin.as_ref()).filter(|entry| entry.profile != profile) {
            let other = ScreenId::Pin(other.profile.clone());
            outputs.extend(station.navigation.close(&other));
        }
        let entry = station.pin.get_or_insert_with(|| PinEntry {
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
        if entered < profile::PIN_DIGITS {
            let id = ScreenId::Pin(profile);
            let screen = pin_screen(&chosen, PinShown::Entered(entered), &slots);
            station.navigation.remake(&id, Some(screen));
            return outputs;
        }
        self.checks = self.checks.wrapping_add(1);
        entry.checking = Some(self.checks);
        let pin = core::mem::take(&mut entry.digits);
        let id = ScreenId::Pin(profile.clone());
        let screen = pin_screen(&chosen, PinShown::Entered(entered), &slots);
        station.navigation.remake(&id, Some(screen));
        outputs.push(Output::Effect(Effect::CheckPin {
            profile,
            pin,
            check: self.checks,
        }));
        outputs
    }

    /// The host checked a PIN. The right one switches the station where it was entered to its profile; a wrong one is
    /// said, and the digits start again, until so many wrong ones in a row lock the station's switching for a while and
    /// every screen of a PIN on it is left. A profile without a PIN kept leaves its digits, and is not counted.
    fn pin_checked(&mut self, profile: ConfigKey, outcome: PinOutcome, check: u32) -> Vec<Output> {
        // The number of a check is the node's, so it names the station whose PIN it checked.
        let Some(s) = self.stations.iter().position(|station| {
            (station.pin.as_ref())
                .is_some_and(|entry| entry.profile == profile && entry.checking == Some(check))
        }) else {
            return Vec::new();
        };
        let slots = self.slots_of(s);
        let station = &mut self.stations[s];
        let Some(PinEntry { surface, .. }) = station.pin.take() else {
            return Vec::new();
        };
        let id = ScreenId::Pin(profile.clone());
        // Digits that every surface left while they were checked were taken back: their answer switches nothing and
        // counts for nothing (found by the review of A3).
        if !station.navigation.shows(&id) {
            return Vec::new();
        }
        match outcome {
            PinOutcome::Right => {
                let counted = station.failures > 0;
                station.failures = 0;
                if counted {
                    self.keep_lockout(s);
                }
                // The switch is the presses' that entered the PIN, as the rules it sets off are.
                let mut outputs = self
                    .marked_as_pressed(true, |core| core.switch_profile(s, profile, Switch::Asked));
                // A profile that can no longer be chosen leaves its digits too.
                outputs.extend(self.stations[s].navigation.close(&id));
                return outputs;
            }
            PinOutcome::NotSet => {
                let mut outputs = vec![Output::Event(Event::PinNotSet { profile })];
                outputs.extend(station.navigation.close(&id));
                return outputs;
            }
            PinOutcome::Wrong => {}
        }
        station.failures = station.failures.saturating_add(1);
        let mut outputs = vec![Output::Event(Event::PinRefused {
            station: station.key.clone(),
            surface,
            profile: profile.clone(),
            failures: station.failures,
        })];
        let lockout = station.profiles.lockout();
        if station.failures >= lockout.failures {
            station.failures = 0;
            station.locked = Some(u64::from(lockout.seconds) * 1000);
            outputs.push(Output::Event(Event::SwitchingLocked {
                station: station.key.clone(),
                seconds: lockout.seconds,
            }));
            let open: Vec<ScreenId> = (station.navigation.made())
                .filter(|id| matches!(id, ScreenId::Pin(_)))
                .cloned()
                .collect();
            for id in open {
                outputs.extend(station.navigation.close(&id));
            }
            let did = history::Did::Locked {
                station: station.key.clone(),
            };
            self.interacted.push((station.active.clone(), did));
            self.keep_lockout(s);
            return outputs;
        }
        if let Some(chosen) = station.profiles.get(&profile) {
            let screen = pin_screen(chosen, PinShown::Wrong, &slots);
            station.navigation.remake(&id, Some(screen));
            station.pin = Some(PinEntry {
                profile,
                surface,
                digits: String::new(),
                checking: None,
                wrong: true,
            });
        }
        self.keep_lockout(s);
        outputs
    }

    /// Keeps the count of wrong PINs on the station `s` and the lock they set, so that a restart, as pulling the plug,
    /// does not lift them (F-PRF-10). The lock is kept with the time it had when it was set: time the node is off does
    /// not count.
    fn keep_lockout(&mut self, s: usize) {
        let station = &self.stations[s];
        let locked = (station.locked)
            .map(|left| format!("{left}"))
            .unwrap_or_default();
        let value = format!("{}:{locked}", station.failures).into_bytes();
        self.lockouts.insert(station.key.clone(), value.clone());
        let write = storage::Write::Put {
            collection: PIN.into(),
            key: lockout_key(&station.key),
            value,
        };
        self.keep(write);
    }

    /// After a change of the configuration of the station `s`: with no profile that has a PIN, wrong PINs count no
    /// more and lock nothing; a lock is at most as long as the lockout is now (found by the review of A3).
    fn settle_lockout(&mut self, s: usize) -> Vec<Output> {
        let station = &mut self.stations[s];
        let before = (station.failures, station.locked);
        let mut outputs = Vec::new();
        if !station
            .profiles
            .selectable()
            .iter()
            .any(|profile| profile.pin)
        {
            station.failures = 0;
            if station.locked.take().is_some() {
                outputs.push(Output::Event(Event::SwitchingUnlocked {
                    station: station.key.clone(),
                }));
            }
        } else {
            let longest = u64::from(station.profiles.lockout().seconds) * 1000;
            station.locked = station.locked.map(|left| left.min(longest));
        }
        if (station.failures, station.locked) != before {
            self.keep_lockout(s);
        }
        outputs
    }

    /// Takes back the count of wrong PINs and the lock of each station as they were kept, the lock at most as long as
    /// the station's lockout is now. A record that is not understood is passed over.
    fn restore_lockouts(&mut self, records: &[storage::Record]) -> Vec<Output> {
        let mut moved = false;
        for record in records {
            if record.key == LOCKOUT
                && let Some(first) = self.stations.first()
            {
                self.lockouts
                    .entry(first.key.clone())
                    .or_insert_with(|| record.value.clone());
                moved = true;
                continue;
            }
            let station = (record.key.strip_prefix(LOCKOUT))
                .and_then(|key| key.strip_prefix('/'))
                .and_then(|key| key.parse::<ConfigKey>().ok());
            if let Some(station) = station {
                self.lockouts.insert(station, record.value.clone());
            }
        }
        let outputs = (0..self.stations.len())
            .flat_map(|s| self.restore_lockout(s))
            .collect();
        if moved {
            self.keep(storage::Write::Delete {
                collection: PIN.into(),
                key: LOCKOUT.into(),
            });
            self.keep_lockout(0);
        }
        outputs
    }

    /// Takes back the count of wrong PINs and the lock of the station `s` as they were last kept, if they were.
    fn restore_lockout(&mut self, s: usize) -> Vec<Output> {
        let Some(value) = self.lockouts.get(&self.stations[s].key) else {
            return Vec::new();
        };
        let Some((failures, locked)) = core::str::from_utf8(value)
            .ok()
            .and_then(|text| text.split_once(':'))
        else {
            return Vec::new();
        };
        let Ok(failures) = failures.parse::<u32>() else {
            return Vec::new();
        };
        let locked = locked.parse::<u64>().ok().filter(|left| *left > 0);
        let station = &mut self.stations[s];
        // With no profile that has a PIN, what was kept counts for nothing, and is kept so.
        if !station
            .profiles
            .selectable()
            .iter()
            .any(|profile| profile.pin)
        {
            if failures > 0 || locked.is_some() {
                self.keep_lockout(s);
            }
            return Vec::new();
        }
        station.failures = failures;
        let longest = u64::from(station.profiles.lockout().seconds) * 1000;
        station.locked = locked.map(|left| left.min(longest));
        match station.locked {
            Some(left) => vec![Output::Event(Event::SwitchingLocked {
                station: station.key.clone(),
                seconds: left.div_ceil(1000) as u32,
            })],
            None => Vec::new(),
        }
    }

    /// Makes the switcher and the screens of PINs that surfaces of the station `s` show or may come back to again, for
    /// its profiles as they are now: a PIN whose profile no longer has one, or can no longer be chosen, is gone, and so
    /// is its entry.
    fn remake_profile_screens(&mut self, s: usize) {
        let slots = self.slots_of(s);
        let station = &mut self.stations[s];
        let profiles = &station.profiles.clone();
        let made: Vec<ScreenId> = station.navigation.made().cloned().collect();
        for id in made {
            match &id {
                ScreenId::Profiles => {
                    let screen = switcher_screen(profiles, &slots);
                    station.navigation.remake(&id, Some(screen));
                }
                ScreenId::Pin(profile) => {
                    let chosen = profiles.get(profile).filter(|chosen| chosen.pin);
                    let shown =
                        match (station.pin.as_ref()).filter(|entry| entry.profile == *profile) {
                            Some(entry) if entry.wrong => PinShown::Wrong,
                            // The digits are taken for the check that runs.
                            Some(entry) if entry.checking.is_some() => {
                                PinShown::Entered(profile::PIN_DIGITS)
                            }
                            Some(entry) => PinShown::Entered(entry.digits.len()),
                            None => PinShown::Entered(0),
                        };
                    let screen = chosen.map(|chosen| pin_screen(chosen, shown, &slots));
                    if screen.is_none()
                        && (station.pin.as_ref()).is_some_and(|entry| entry.profile == *profile)
                    {
                        station.pin = None;
                    }
                    station.navigation.remake(&id, screen);
                }
                ScreenId::Library(_)
                | ScreenId::Children(_)
                | ScreenId::Tree(_)
                | ScreenId::Letters(..)
                | ScreenId::Found(_)
                | ScreenId::Series(_)
                | ScreenId::Menu(_)
                | ScreenId::PinTo(_)
                | ScreenId::Notice => {}
            }
        }
    }

    /// The source listed the entries of a container a press entered.
    fn listed(
        &mut self,
        surface: SurfaceId,
        item: ItemId,
        entries: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
    ) -> Vec<Output> {
        let Some(entering) = self
            .entering
            .remove(&surface)
            .filter(|entering| entering.item == item)
        else {
            return Vec::new();
        };
        self.no_longer_awaited(surface);
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        if self.stations[s].navigation.at(surface) != entering.at {
            return Vec::new();
        }
        // What a collection's rule takes of the container's entries are the collection's, listed through the container
        // as well (D95).
        let (container, entries) = match entering.collection {
            Some(collection) => {
                self.playback.learn_in(&entries, item);
                (collection, self.made(collection, entries, released))
            }
            None => (item, entries),
        };
        let Entering {
            key,
            from,
            then,
            and_list,
            before,
            ..
        } = entering;
        // What the entries play is the press's, which waited for them.
        let outputs = self.marked_as_pressed(true, |core| {
            core.entries_in(s, surface, key, container, from, then, and_list, entries)
        });
        if let Some(before) = before {
            self.keep_before(s, before, &outputs, false);
        }
        outputs
    }

    /// The entries of `container`, entered with `key` on `surface` of the station `s`, are listed, or the first of
    /// them plays (D74), or both where `and_list` says so. A collection with nothing in it marks the key.
    #[allow(clippy::too_many_arguments)]
    fn entries_in(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        container: ItemId,
        from: Option<Origin>,
        then: Enter,
        and_list: bool,
        entries: Vec<Item>,
    ) -> Vec<Output> {
        // An artist entered to play was listed by its tracks, not by its albums, which are its list.
        let artist = (self.playback.item(container))
            .is_some_and(|known| known.item_type == Some(ItemType::Artist));
        if then == Enter::Entries && artist {
            return self.play_artist(s, surface, key, container, from, and_list, entries);
        }
        if entries.is_empty()
            && let Some(collection) = self.collections.get(&container)
        {
            let collection = collection.key.clone();
            self.stations[s].navigation.refuse(surface, key);
            return vec![Output::Event(Event::CollectionEmpty {
                surface,
                collection,
            })];
        }
        self.playback.learn_in(&entries, container);
        self.stations[s].lists.insert(
            container,
            List {
                entries,
                from: from.clone(),
            },
        );
        // A container entered to play its entries plays the first; if none plays on the station's output, its list
        // shows what is there, so that the press leads somewhere.
        let mut outputs = Vec::new();
        if then == Enter::Entries
            && let Some(first) = self.first_entry(s, container)
        {
            let queue = self.queue_in(s, container, first);
            outputs = self.start(s, surface, key, first, from, queue);
            // The list is shown as well only behind an entry that was asked to play: a refused press leads nowhere.
            if !(and_list && asked_to_play(&outputs, first)) {
                self.forget_lists();
                return outputs;
            }
        }
        let screen = self.list_screen(s, container);
        let navigation = &mut self.stations[s].navigation;
        let opened = match screen {
            Some(screen) => navigation.open(surface, ScreenId::Children(container), screen),
            // The container left the configuration while its source answered: the press led nowhere, as if the
            // source had not listed it.
            None => {
                navigation.refuse(surface, key);
                vec![Output::Event(Event::EntriesNotListed {
                    surface,
                    item: container,
                })]
            }
        };
        outputs.extend(opened);
        self.forget_lists();
        outputs
    }

    /// The first tracks of the artist `artist`, entered to play with `key` on `surface` of the station `s`, were
    /// listed: the first that the station's output plays starts, or one drawn now where `core.next` says `shuffle` for
    /// the artist, and the others follow as `core.next` says. Where it says `container`, `shuffle` or `artist`, the
    /// tracks of the artist's albums are asked for once it plays, and follow when they come: a press is answered by
    /// its first tracks, not by all of them. The artist's list of albums is not touched; where `and_list` says so it is asked for
    /// once a track was asked to play. An artist none of whose tracks plays marks the key.
    #[allow(clippy::too_many_arguments)]
    fn play_artist(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        artist: ItemId,
        from: Option<Origin>,
        and_list: bool,
        entries: Vec<Item>,
    ) -> Vec<Output> {
        // Listed through the artist, so that a rule that names the artist reaches each of them.
        self.playback.learn_in(&entries, artist);
        let station = &self.stations[s];
        let tracks: Vec<ItemId> = (entries.iter())
            .filter(|entry| !entry.has_children && self.playback.playable(&station.output, entry))
            .map(|entry| entry.id)
            .collect();
        let next = next_word((self.playback.item(artist)).and_then(|known| {
            let mode = self.modes.active(&station.key);
            (self.behaviours).value(NEXT, &context(mode, &station.active, known, from.as_ref()))
        }));
        let first = match next {
            SHUFFLE if !tracks.is_empty() => Some(tracks[self.draw(tracks.len())]),
            _ => tracks.first().copied(),
        };
        let Some(first) = first else {
            self.stations[s].navigation.refuse(surface, key);
            return vec![Output::Event(Event::EntriesNotListed {
                surface,
                item: artist,
            })];
        };
        let active = self.stations[s].active.clone();
        let resumes = self.resumes_from(s, &active, artist, from.as_ref());
        let named = Awaited {
            artist,
            shuffled: next == SHUFFLE,
        };
        // `core.next: artist` on an artist is the artist itself, not that of the track's album.
        let among = if next == ARTIST { CONTAINER } else { next };
        // The words that mean every track of the artist wait for the others; `group` and `series` keep to what the
        // press listed, and `none` to the one track.
        let whole = [CONTAINER, SHUFFLE, ARTIST].contains(&next);
        let queue = (self.queue_among(s, first, among, tracks)).map(|queue| Queue {
            resumes,
            artist: whole,
            named: whole.then_some(named),
            ..queue
        });
        let mut outputs = self.start(s, surface, key, first, from.clone(), queue);
        if and_list && asked_to_play(&outputs, first) {
            let at = self.stations[s].navigation.at(surface);
            self.entering.insert(
                surface,
                Entering {
                    item: artist,
                    key,
                    at,
                    from,
                    then: Enter::List,
                    and_list: false,
                    collection: None,
                    before: None,
                },
            );
            outputs.push(Output::Effect(Effect::ListEntries {
                surface,
                item: artist,
            }));
        }
        outputs
    }

    /// A press with `key` on `surface` of the station `s` entered the collection `item` (F-COL-1). A static
    /// collection and one of favourites have their entries at once; one made of a container's entries asks its source
    /// to list them.
    #[allow(clippy::too_many_arguments)]
    fn enter_collection(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        origin: Option<Origin>,
        then: Enter,
        and_list: bool,
    ) -> Vec<Output> {
        let Some(setup) = self.collections.get(&item) else {
            return Vec::new();
        };
        // Each as the node knows it now; a favourite the node knows of no source as it was marked.
        let entries: Vec<Item> = match &setup.rule {
            collection::Rule::Static(items) => (items.iter())
                .filter_map(|entry| self.playback.item(*entry).cloned())
                .collect(),
            collection::Rule::Favourites(whose) => {
                let profile = match whose {
                    collection::Whose::Active => &self.stations[s].active,
                    collection::Whose::Profile(profile) => profile,
                };
                (self.favourites.of(profile).into_iter())
                    .filter_map(|entry| {
                        (self.playback.item(entry))
                            .or_else(|| self.favourites.described(entry))
                            .cloned()
                    })
                    .collect()
            }
            collection::Rule::Latest { of, .. } | collection::Rule::Random { of, .. } => {
                let of = *of;
                let at = self.stations[s].navigation.at(surface);
                self.entering.insert(
                    surface,
                    Entering {
                        item: of,
                        key,
                        at,
                        from: origin,
                        then,
                        and_list,
                        collection: Some(item),
                        before: None,
                    },
                );
                return vec![Output::Effect(Effect::ListEntries { surface, item: of })];
            }
        };
        self.entries_in(s, surface, key, item, origin, then, and_list, entries)
    }

    /// What the rule of the collection `collection` takes of the entries its container's source listed: the latest,
    /// or some drawn now. Containers are passed over. Nothing for a collection that left the configuration.
    fn made(
        &mut self,
        collection: ItemId,
        entries: Vec<Item>,
        released: &BTreeMap<ItemId, i64>,
    ) -> Vec<Item> {
        match self.collections.get(&collection).map(|setup| &setup.rule) {
            Some(collection::Rule::Latest { limit, .. }) => {
                collection::latest(entries, released, *limit)
            }
            Some(collection::Rule::Random { limit, .. }) => {
                let limit = *limit;
                let mut entries: Vec<Item> = (entries.into_iter())
                    .filter(|entry| !entry.has_children)
                    .collect();
                // The first `limit` places get entries drawn from those not drawn yet.
                for at in 0..limit.min(entries.len()) {
                    let other = at + self.draw(entries.len() - at);
                    entries.swap(at, other);
                }
                entries.truncate(limit);
                entries
            }
            _ => Vec::new(),
        }
    }

    /// Whether a station waits for the answer to the PIN check `check`: one whose digits were left, or entered again
    /// since, does not.
    pub fn awaits_pin(&self, check: u32) -> bool {
        (self.stations.iter()).any(|station| {
            (station.pin.as_ref()).is_some_and(|entry| entry.checking == Some(check))
        })
    }

    /// Whether a press on `surface` entered the container `item` and waits for its entries.
    pub fn awaits_entries(&self, surface: SurfaceId, item: ItemId) -> bool {
        (self.entering.get(&surface)).is_some_and(|entering| entering.item == item)
    }

    /// Whether a press on `surface` waits for the entries of the container to show them on a list, rather than to play
    /// one of them or to let a collection's rule take one: the host asks the source for a list within its budget of
    /// exploration, and for what plays without waiting (D118).
    pub fn awaits_entries_to_show(&self, surface: SurfaceId, item: ItemId) -> bool {
        (self.entering.get(&surface)).is_some_and(|entering| {
            entering.item == item && entering.then == Enter::List && entering.collection.is_none()
        })
    }

    /// Whether a press on `surface` waits for the entries of the artist `item` to play them: the host then lists the
    /// tracks of the artist's first albums, and not the albums, which are the artist's list.
    pub fn awaits_tracks_of_artist(&self, surface: SurfaceId, item: ItemId) -> bool {
        (self.entering.get(&surface)).is_some_and(|entering| {
            entering.item == item
                && entering.then == Enter::Entries
                && entering.collection.is_none()
        }) && (self.playback.item(item))
            .is_some_and(|known| known.item_type == Some(ItemType::Artist))
    }

    /// Marks busy the key whose list a surface waits for, while the surface shows what it showed at the press
    /// (ADR 0038).
    fn list_awaited(&mut self, surface: SurfaceId) -> Vec<Output> {
        let pressed = (self
            .entering
            .get(&surface)
            .map(|entering| (entering.key, entering.at.clone())))
        .or_else(|| {
            (self.exploring.get(&surface)).map(|exploring| (exploring.key, exploring.at.clone()))
        })
        .or_else(|| {
            (self.describing.get(&surface))
                .map(|describing| (describing.key, describing.at.clone()))
        });
        if let (Some((key, at)), Some(s)) = (pressed, self.station_of(surface)) {
            let navigation = &mut self.stations[s].navigation;
            if navigation.at(surface) == at {
                navigation.await_list(surface, key);
            }
        }
        Vec::new()
    }

    /// Whether a queue on `output` waits for what the source of its entry `item` says it is ([`Effect::DescribeNext`]).
    pub fn awaits_next(&self, output: &ConfigKey, item: ItemId) -> bool {
        (self.awaiting_next.get(output))
            .is_some_and(|awaited| awaited.following.queue.item() == item)
    }

    /// Whether a press on `surface` waits for what the source of `item` says it is ([`Effect::DescribeItem`]).
    pub fn awaits_description(&self, surface: SurfaceId, item: ItemId) -> bool {
        (self.describing.get(&surface)).is_some_and(|describing| describing.item == item)
    }

    /// The host has said what it learnt of an item a press waited for: the press goes on where the surface still shows
    /// what it showed then, and is refused if the item is still not known.
    fn item_described(
        &mut self,
        surface: SurfaceId,
        item: ItemId,
        refused: Option<Refusal>,
    ) -> Vec<Output> {
        let Some(describing) =
            (self.describing.remove(&surface)).filter(|describing| describing.item == item)
        else {
            return Vec::new();
        };
        self.no_longer_awaited(surface);
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        if self.stations[s].navigation.at(surface) != describing.at {
            return Vec::new();
        }
        if self.playback.item(item).is_none() {
            self.stations[s].navigation.refuse(surface, describing.key);
            // A sign-in to make names the account of who pressed, as for an item the node knows.
            let reason = match refused {
                Some(Refusal::AuthorisationNeeded { source, .. }) => {
                    let output = self.stations[s].output.clone();
                    let whose = self.press_session(s, surface, self.stations[s].active.clone());
                    let account =
                        self.account_to_sign_in(&output, Some(surface), &source, item, &whose);
                    Refusal::AuthorisationNeeded { source, account }
                }
                refused => refused.unwrap_or(Refusal::UnknownItem),
            };
            return vec![Output::Event(Event::PlayRefused {
                surface: Some(surface),
                item,
                reason,
            })];
        }
        let pressed = Pressed::Item {
            item,
            origin: describing.origin,
        };
        // What it plays is the press's, which waited for the item.
        self.marked_as_pressed(true, |core| {
            core.pressed(s, surface, describing.key, pressed)
        })
    }

    /// The entry of a queue that `following` stands at, or the first after it that the output plays, in the direction
    /// the queue goes: one that is a container or does not play there is passed over, as it would have been had it
    /// been known when the queue was made, and so is one the node does not know whose source said it does not have
    /// it. One the node does not know yet is asked for ([`Effect::DescribeNext`]) and the queue waits; one whose
    /// source could not be asked ends the queue for the reason it gave. One whose source is out of reach is played,
    /// which refuses it offline as one that is known.
    fn next_to_play(&mut self, mut following: Following, going: GoingOn) -> Next {
        let step = match going {
            GoingOn::Skip { by, .. } if by < 0 => -1,
            _ => 1,
        };
        loop {
            let item = following.queue.item();
            let output = following.output.clone();
            let usable = (self.playback.item(item))
                .map(|known| !known.has_children && self.playback.playable(&output, known));
            match usable {
                Some(true) => return Next::Play(following),
                Some(false) => {}
                None if self.playback.offline(&output, item) => return Next::Play(following),
                None => match (self.next_answers.remove(&output)).filter(|(of, _)| *of == item) {
                    Some((_, None)) => {}
                    Some((_, Some(reason))) => return Next::Refused(following, item, reason),
                    None => {
                        let playing = self.playback.current_play(&output);
                        let replaced = self.awaiting_next.insert(
                            output.clone(),
                            AwaitedNext {
                                following,
                                going,
                                playing,
                                called: None,
                            },
                        );
                        // A press of next that waited is overtaken, as when the queue goes on by itself meanwhile:
                        // its key is no longer busy.
                        if let Some(AwaitedNext {
                            going:
                                GoingOn::Skip {
                                    at: Some((surface, _)),
                                    ..
                                },
                            ..
                        }) = replaced
                        {
                            self.no_longer_awaited(surface);
                        }
                        return Next::Wait(vec![Output::Effect(Effect::DescribeNext {
                            output,
                            item,
                        })]);
                    }
                },
            }
            match following.queue.moved(step) {
                Some(queue) => following.queue = queue,
                None => return Next::Over,
            }
        }
    }

    /// Plays the entry of a queue that `following` stands at, as the queue goes on by itself after an item that came
    /// to its end: in the session that goes on, with the accounts it took, for its owner, as what a rule denies to them
    /// now does not start (F-RULE-1).
    fn follow(&mut self, following: &Following) -> Vec<Output> {
        let item = following.queue.item();
        let station = self.stations_on(&following.output).first().copied();
        let owner = &following.whose.owner;
        // It starts where `core.resume` said for the queue (D234).
        let start_ms = match following.queue.resumes {
            true => self.progresses.start(owner, item),
            false => 0,
        };
        // It carries on the mark of a press that the item before it carried (ADR 0043).
        let played = self.marked_as_pressed(following.pressed, |core| match station {
            Some(s) => core.play(
                s,
                following.surface,
                item,
                None,
                owner,
                following.whose.clone(),
                start_ms,
                Some(following.queue.clone()),
            ),
            None => {
                let refused =
                    core.not_now(&following.output, following.surface, item, &following.whose);
                // On an output that no station plays on any more, the sign-in and an account that streams elsewhere
                // are all there is to ask.
                refused.unwrap_or_else(|| {
                    (core.playback).play(
                        &following.output,
                        following.surface,
                        item,
                        None,
                        following.whose.clone(),
                        start_ms,
                        Some(following.queue.clone()),
                    )
                })
            }
        });
        if (played.iter()).any(|output| matches!(output, Output::Effect(Effect::Play { .. }))) {
            self.playback.started_by_itself(&following.output);
        }
        played
    }

    /// The end of a queue that went on by itself, for each entry of `played` that was refused, with its reason; a
    /// queue that a rule ends is in the rule log, as no press (D104).
    fn queue_refused(&mut self, following: &Following, played: &[Output]) -> Vec<Output> {
        let ended: Vec<Output> = (played.iter())
            .filter_map(|output| match output {
                Output::Event(Event::PlayRefused { item, reason, .. }) => {
                    Some(Output::Event(Event::QueueEnded {
                        output: following.output.clone(),
                        item: *item,
                        reason: reason.clone(),
                    }))
                }
                _ => None,
            })
            .collect();
        for output in played {
            if let Output::Event(Event::PlayRefused {
                item,
                reason: Refusal::Restricted { rule, .. },
                ..
            }) = output
                && let Some(&s) = self.stations_on(&following.output).first()
            {
                self.logged.push(rule_log::What::QueueRefused {
                    rule: rule.clone(),
                    station: self.stations[s].key.clone(),
                    item: *item,
                });
            }
        }
        ended
    }

    /// The host has said what it learnt of the entry a queue waited for: the queue goes on as it would have, unless
    /// its output plays something else by now.
    fn next_described(
        &mut self,
        output: ConfigKey,
        item: ItemId,
        refused: Option<Refusal>,
    ) -> Vec<Output> {
        let Some(awaited) = (self.awaiting_next.remove(&output))
            .filter(|awaited| awaited.following.queue.item() == item)
        else {
            return Vec::new();
        };
        if let GoingOn::Skip {
            at: Some((surface, _)),
            ..
        } = awaited.going
        {
            self.no_longer_awaited(surface);
        }
        if self.playback.current_play(&output) != awaited.playing {
            return Vec::new();
        }
        if self.playback.item(item).is_none() {
            // A sign-in to make names the account of the session's owner, for whom the queue plays its entries
            // whoever pressed next, as for an entry the node knows.
            let refused = refused.map(|refused| match (refused, &awaited.going) {
                (Refusal::AuthorisationNeeded { source, .. }, going) => {
                    let surface = match going {
                        GoingOn::Skip { at, .. } => at.map(|(surface, _)| surface),
                        GoingOn::ByItself => awaited.following.surface,
                    };
                    let whose = &awaited.following.whose;
                    let account = self.account_to_sign_in(&output, surface, &source, item, whose);
                    Refusal::AuthorisationNeeded { source, account }
                }
                (refused, _) => refused,
            });
            self.next_answers.insert(output.clone(), (item, refused));
        }
        match awaited.going {
            // The queue goes on at the end of the step, as after an item that came to its end.
            GoingOn::ByItself => {
                self.playback.follow_again(awaited.following);
                Vec::new()
            }
            // What it plays is the press's on next or previous, which waited for the entry, with the mark the press
            // gave it.
            // A call of the API that waited goes on on the station it acted on, if that still plays on the output.
            GoingOn::Skip { at, by } => match at.map_or_else(
                || {
                    let called = awaited.called.as_ref()?;
                    (self.stations.iter())
                        .position(|station| station.key == *called && station.output == output)
                },
                |(surface, _)| self.station_of(surface),
            ) {
                Some(s) => {
                    let pressed = awaited.following.pressed;
                    let mut outputs = self.marked_as_pressed(pressed, |core| {
                        core.skip_to(s, at, by, awaited.following)
                    });
                    // A call's answer was that it waits: what refuses it now is told as a call's refusal, for the log.
                    if at.is_none() && outputs.iter().any(refuses) {
                        outputs.push(Output::Event(Event::CallRefused { output }));
                    }
                    outputs
                }
                // The surface is gone, and with it the press, or the call's station left the output: the answer is not
                // kept for a later queue, which asks again. A call's answer was that it waits: that it went nowhere is
                // told as its refusal, for the log.
                None => {
                    self.next_answers.remove(&output);
                    match at {
                        Some(_) => Vec::new(),
                        None => vec![Output::Event(Event::CallRefused { output })],
                    }
                }
            },
        }
    }

    /// Takes away the busy mark of the key whose list a surface waited for (ADR 0038).
    fn no_longer_awaited(&mut self, surface: SurfaceId) {
        if let Some(s) = self.station_of(surface) {
            self.stations[s].navigation.listed(surface);
        }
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
        self.no_longer_awaited(surface);
        if let Some(s) = self.station_of(surface) {
            let navigation = &mut self.stations[s].navigation;
            if navigation.at(surface) == entering.at {
                navigation.refuse(surface, entering.key);
            }
        }
        // What was pressed: the collection, for one made of the container's entries.
        let item = entering.collection.unwrap_or(item);
        vec![Output::Event(Event::EntriesNotListed { surface, item })]
    }

    /// The output of the station `s` did not pause or go on as a press asked: the key is marked as refused, if the
    /// surface still shows it where it was.
    fn not_toggled(&mut self, s: usize, output: ConfigKey) -> Vec<Output> {
        let station = &mut self.stations[s];
        match station.toggled.take() {
            Some(Toggled { key, at, .. }) => {
                if let Some((surface, key)) = key
                    && station.navigation.at(surface) == at
                {
                    station.navigation.refuse(surface, key);
                }
                vec![Output::Event(Event::PlayPauseRefused {
                    surface: key.map(|(surface, _)| surface),
                    output,
                })]
            }
            None => Vec::new(),
        }
    }

    /// A key went down on a surface (F-ACT-7).
    fn key_down(&mut self, surface: SurfaceId, key: usize) -> Vec<Output> {
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        // Any input on a surface is someone at the station, also a press that only wakes it.
        let station = &mut self.stations[s];
        station.idle = 0;
        station.touched();
        if let Some(woke) = station.lights.press(surface) {
            // The press woke the surface; whoever pressed could not see what the key was.
            self.keys.entry(surface).or_default().woke(key);
            return woke;
        }
        if self.on_a_pin(surface) {
            self.pin_keys.insert((surface, key));
        }
        let view = self.settle_keys(s, surface);
        let binds = self.stations[s].navigation.binds(surface, key);
        let formed = (self.keys.entry(surface).or_default()).down(key, binds, view);
        self.formed(s, surface, formed)
    }

    /// A key came up on a surface. One whose press the core did not see is a press, which may wake the surface.
    fn key_up(&mut self, surface: SurfaceId, key: usize) -> Vec<Output> {
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        let station = &mut self.stations[s];
        station.idle = 0;
        station.touched();
        let seen = (self.keys.get(&surface)).is_some_and(|keys| keys.holds(key));
        if !seen && let Some(woke) = station.lights.press(surface) {
            return woke;
        }
        // A key that was down kept the surface lit (see `TimePassed`); its release is someone at it too.
        station.lights.touch(surface);
        let view = self.settle_keys(s, surface);
        let binds = self.stations[s].navigation.binds(surface, key);
        let timings = self.timings;
        let formed = (self.keys.entry(surface).or_default()).up(key, binds, view, timings);
        let outputs = self.formed(s, surface, formed);
        self.pin_keys.remove(&(surface, key));
        outputs
    }

    /// Lets the keys of a surface know what its keys stand for now, so that a press made on something the surface no
    /// longer shows does nothing; says what they stand for.
    fn settle_keys(&mut self, s: usize, surface: SurfaceId) -> u32 {
        let view = self.stations[s].navigation.view(surface);
        let dropped = (self.keys.get_mut(&surface)).map_or_else(Vec::new, |keys| keys.settle(view));
        for key in dropped {
            self.dropped(surface, key, Gesture::Press);
        }
        view
    }

    /// Does what the keys of a surface formed, each only while the surface's keys stand for what they stood for when
    /// its key went down: a press before it that opened another screen leaves it with nothing to act on.
    fn formed(&mut self, s: usize, surface: SurfaceId, formed: Vec<Formed>) -> Vec<Output> {
        let mut outputs = Vec::new();
        for formed in formed {
            let now = self.stations[s].navigation.view(surface);
            match formed {
                Formed::Act { key, gesture, view } if view == now => {
                    outputs.extend(self.act(s, surface, key, gesture));
                }
                Formed::Waits { key, view } if view == now => {
                    self.stations[s].navigation.wait(surface, key);
                }
                // The key stood for something the surface no longer shows; the keys forget it at the next input.
                Formed::Act { key, gesture, .. } => self.dropped(surface, key, gesture),
                Formed::Waits { .. } => {}
            }
        }
        outputs
    }

    /// What a key does for a gesture: what it binds for it, or else, for a long press, what `core.gesture.long-press`
    /// says where the key is (D57), and for a double press what a press does (D60).
    fn act(&mut self, s: usize, surface: SurfaceId, key: usize, gesture: Gesture) -> Vec<Output> {
        let binds = self.stations[s].navigation.binds(surface, key);
        let navigation = &self.stations[s].navigation;
        let pin = self.keeps_secret(surface, key);
        let mut act = KeyAct {
            surface,
            key,
            gesture,
            taken: Taken::As(gesture),
            label: (navigation.tile_name(surface, key).map(String::from)).filter(|_| !pin),
            item: (navigation.place(surface, key).and_then(|(_, _, item)| item)).filter(|_| !pin),
            pin,
        };
        if (navigation.at(surface)).is_some_and(|(screen, _)| screen == ScreenId::Notice) {
            act.taken = Taken::Notice;
            self.acts.push(act);
            return self.leave_notice(s, surface);
        }
        // In exploration a long press on an item's tile opens the item's menu for a profile that may pin (D170);
        // for every other profile, and everywhere else, it does what `core.gesture.long-press` says.
        if gesture == Gesture::LongPress
            && !binds.long_press
            && let Some(item) = self.menu_of(s, surface, key)
        {
            act.taken = Taken::Menu;
            self.acts.push(act);
            return self.open_menu(s, surface, key, item);
        }
        let taken = match gesture {
            Gesture::LongPress if !binds.long_press => match self.long_press(s, surface, key) {
                LongPress::AsAPress => Taken::As(Gesture::Press),
                LongPress::Nothing => Taken::Nothing,
                LongPress::SpeakName => Taken::Name,
            },
            Gesture::DoublePress if !binds.double_press => Taken::As(Gesture::Press),
            gesture => Taken::As(gesture),
        };
        act.taken = taken;
        self.acts.push(act);
        match taken {
            Taken::As(gesture) => self.press(s, surface, key, gesture),
            // The long press does nothing, so that a listener who holds a key does not start it.
            Taken::Nothing | Taken::Menu | Taken::Dropped | Taken::Notice => Vec::new(),
            Taken::Name => self.say_tile_name(s, surface, key),
        }
    }

    /// Keeps for the log a gesture that did nothing because the surface showed something else by then.
    fn dropped(&mut self, surface: SurfaceId, key: usize, gesture: Gesture) {
        let pin = self.keeps_secret(surface, key);
        self.acts.push(KeyAct {
            surface,
            key,
            gesture,
            taken: Taken::Dropped,
            label: None,
            item: None,
            pin,
        });
    }

    /// The surfaces attached to the station `s`.
    fn surfaces_of(&self, s: usize) -> Vec<SurfaceId> {
        let station = &self.stations[s].key;
        (self.surfaces.iter())
            .filter(|(_, of)| *of == station)
            .map(|(surface, _)| *surface)
            .collect()
    }

    /// Shows a notice on every attached surface, as [`Input::ShowNotice`] says.
    fn show_notice(&mut self, notice: Notice, millis: u64) -> Vec<Output> {
        let mut outputs = Vec::new();
        for s in 0..self.stations.len() {
            let surfaces = self.surfaces_of(s);
            let station = &mut self.stations[s];
            let grids: Vec<Grid> = (surfaces.iter())
                .filter_map(|surface| station.navigation.grid(*surface))
                .collect();
            let screen = notice::screen(&notice, &grids);
            for surface in surfaces {
                // Whoever is at the surface is to read the notice, not to wake the surface first.
                outputs.extend(station.lights.press(surface).unwrap_or_default());
                outputs.extend(
                    station
                        .navigation
                        .open(surface, ScreenId::Notice, screen.clone()),
                );
            }
        }
        self.notice = Some(notice::Shown {
            notice,
            left: millis,
        });
        outputs
    }

    /// The notice says something else, as [`Input::ChangeNotice`] says.
    fn change_notice(&mut self, notice: Notice) -> Vec<Output> {
        let Some(shown) = &mut self.notice else {
            return Vec::new();
        };
        shown.notice = notice;
        let notice = shown.notice.clone();
        let mut outputs = Vec::new();
        for s in 0..self.stations.len() {
            let surfaces = self.surfaces_of(s);
            let navigation = &mut self.stations[s].navigation;
            let grids: Vec<Grid> = (surfaces.iter())
                .filter_map(|surface| navigation.grid(*surface))
                .collect();
            let screen = notice::screen(&notice, &grids);
            outputs.extend(navigation.remade(&ScreenId::Notice, screen));
        }
        outputs
    }

    /// The notice is over: every surface that shows it shows what it showed before.
    fn end_notice(&mut self) -> Vec<Output> {
        self.notice = None;
        (self.stations.iter_mut())
            .flat_map(|station| station.navigation.close(&ScreenId::Notice))
            .collect()
    }

    /// A key of the notice was pressed on the surface: the surface shows what it showed before, and the notice is over
    /// once no surface shows it.
    fn leave_notice(&mut self, s: usize, surface: SurfaceId) -> Vec<Output> {
        let back = Some(Target::Action(Action::Back));
        let outputs = match self.stations[s].navigation.go(surface, back, None) {
            Pressed::Handled(outputs) => outputs,
            _ => Vec::new(),
        };
        if !(self.stations.iter()).any(|station| station.navigation.shows(&ScreenId::Notice)) {
            self.notice = None;
        }
        outputs
    }

    /// Whether the surface shows the screen of a PIN's digits (F-PRF-10).
    fn on_a_pin(&self, surface: SurfaceId) -> bool {
        (self.station_of(surface))
            .and_then(|s| self.stations[s].navigation.at(surface))
            .is_some_and(|(screen, _)| matches!(screen, ScreenId::Pin(_)))
    }

    /// Whether a log must not say which key `key` of `surface` is, nor what it shows: a key of a PIN's screen, or one
    /// that went down on it and has not come up, since the place of a key on the pad tells its digit.
    pub fn keeps_secret(&self, surface: SurfaceId, key: usize) -> bool {
        self.on_a_pin(surface) || self.pin_keys.contains(&(surface, key))
    }

    /// What the keys did in the last step, in their order: each gesture with what it was taken as, and what its key
    /// showed then. For the host's log; the next step starts with none.
    pub fn acts(&self) -> &[KeyAct] {
        &self.acts
    }

    /// The request of Jukelet's that `output` plays or has paused, if any: what its reports are about, and what makes
    /// a report of another request one the core passes over.
    pub fn play_on(&self, output: &ConfigKey) -> Option<PlayId> {
        self.playback.current_play(output)
    }

    /// The item whose menu a long press on the key opens: the key is an item's tile on a screen of exploration (a
    /// node of a tree, what a search found, the entries of a container), and the station's active profile may pin
    /// (F-EXP-6, D170). Nothing for any other key, screen or profile.
    fn menu_of(&self, s: usize, surface: SurfaceId, key: usize) -> Option<ItemId> {
        let station = &self.stations[s];
        if !station.active_profile().pin_items {
            return None;
        }
        let (screen, _) = station.navigation.at(surface)?;
        match screen {
            ScreenId::Tree(_) | ScreenId::Found(_) | ScreenId::Children(_) => {}
            ScreenId::Library(_)
            | ScreenId::Profiles
            | ScreenId::Pin(_)
            | ScreenId::Letters(..)
            | ScreenId::Series(_)
            | ScreenId::Menu(_)
            | ScreenId::PinTo(_)
            | ScreenId::Notice => return None,
        }
        let (_, _, item) = station.navigation.place(surface, key)?;
        item
    }

    /// Opens the menu of `item` on the surface, named as the key that was held is drawn, or as the item is.
    fn open_menu(&mut self, s: usize, surface: SurfaceId, key: usize, item: ItemId) -> Vec<Output> {
        let name = (self.stations[s].navigation.tile_name(surface, key))
            .or_else(|| self.playback.title(item))
            .map(String::from)
            .unwrap_or_default();
        let slots = self.slots_of(s);
        let screen = menu_screen(&name, &slots);
        (self.stations[s].navigation).open(surface, ScreenId::Menu(item), screen)
    }

    /// The item whose menu, or whose choice of a screen, the surface shows.
    fn menu_shown(&self, s: usize, surface: SurfaceId) -> Option<ItemId> {
        match self.stations[s].navigation.at(surface)? {
            (ScreenId::Menu(item) | ScreenId::PinTo(item), _) => Some(item),
            _ => None,
        }
    }

    /// "What's this?" on the menu of an item: the name the menu has, said as a key's name is (F-ACT-9).
    fn say_item_name(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let name = (self.menu_shown(s, surface))
            .and_then(|item| self.stations[s].navigation.screen(&ScreenId::Menu(item)))
            .map(|screen| String::from(screen.name().trim()))
            .filter(|name| !name.is_empty());
        let Some(name) = name else {
            self.stations[s].navigation.refuse(surface, key);
            let output = self.stations[s].output.clone();
            return vec![Output::Event(Event::SayRefused { surface, output })];
        };
        let message =
            message::Message::new(message::TILE_NAME).with("name", message::Value::Text(name));
        vec![self.speak(
            s,
            message,
            TILE_NAME_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        )]
    }

    /// The screens of the library the station's active profile may pin to: its home, and the screens attached to it,
    /// of those the library has.
    fn pin_screens(&self, s: usize) -> Vec<ConfigKey> {
        let station = &self.stations[s];
        let profile = station.active_profile();
        let attached = profile.screens.attached.iter().flatten();
        let mut screens: Vec<ConfigKey> = Vec::new();
        for key in core::iter::once(&profile.home).chain(attached) {
            let there = (station.navigation)
                .screen(&ScreenId::Library(key.clone()))
                .is_some();
            if there && !screens.contains(key) {
                screens.push(key.clone());
            }
        }
        screens
    }

    /// A press that would pin `item` is refused: the key is marked, and the event says why.
    fn not_pinned(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        screen: Option<ConfigKey>,
        why: NotPinned,
    ) -> Vec<Output> {
        self.stations[s].navigation.refuse(surface, key);
        vec![Output::Event(Event::ItemNotPinned {
            surface,
            item,
            screen,
            why,
        })]
    }

    /// "Pin" on the menu of an item: with one screen to pin to, the item is pinned there; with several, the surface
    /// shows them to choose from (F-EXP-6). The profile is asked again whether it may pin, since the menu may have
    /// been opened before the configuration changed.
    fn pin_item(&mut self, s: usize, surface: SurfaceId, key: usize) -> Vec<Output> {
        let Some(item) = self.menu_shown(s, surface) else {
            return Vec::new();
        };
        if !self.stations[s].active_profile().pin_items {
            return self.not_pinned(s, surface, key, item, None, NotPinned::NotAllowed);
        }
        let screens = self.pin_screens(s);
        match &screens[..] {
            [] => self.not_pinned(s, surface, key, item, None, NotPinned::NoScreen),
            [only] => self.pin_to(s, surface, key, item, only.clone()),
            _ => {
                let slots = self.slots_of(s);
                let station = &mut self.stations[s];
                let name = (station.navigation.screen(&ScreenId::Menu(item)))
                    .map(|menu| String::from(menu.name()))
                    .unwrap_or_default();
                let screen = pin_to_screen(&name, &screens, &slots);
                station
                    .navigation
                    .open(surface, ScreenId::PinTo(item), screen)
            }
        }
    }

    /// Pins `item` to the library screen `screen` for a press on `key`: the host is asked to place it after the
    /// screen's last placement (F-SCR-4). The profile must still be allowed to pin and still have the screen. A
    /// screen that has the item is not given it twice, also where the profile does not see that placement: both
    /// that and the last placement are read from the screen as the configuration has it, not as the profile sees it.
    fn pin_to(
        &mut self,
        s: usize,
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        screen: ConfigKey,
    ) -> Vec<Output> {
        // A press while the host places an item is left: its answer may close the menu the press was made on.
        if self.stations[s].pinning.is_some() {
            return Vec::new();
        }
        if !self.stations[s].active_profile().pin_items {
            return self.not_pinned(s, surface, key, item, Some(screen), NotPinned::NotAllowed);
        }
        let library = (self.pin_screens(s).contains(&screen))
            .then(|| self.screens.get(&screen))
            .flatten();
        let Some(library) = library else {
            return self.not_pinned(s, surface, key, item, Some(screen), NotPinned::NoScreen);
        };
        let placements = library.placements();
        if placements
            .iter()
            .any(|placement| placement.item() == Some(item))
        {
            return self.not_pinned(s, surface, key, item, Some(screen), NotPinned::AlreadyThere);
        }
        // Every screen takes a new tile at its end: the one rule of F-SCR-4 that is built.
        let orders = placements.iter().map(|placement| placement.order);
        let order = config::new_order(config::NewPlacement::End, orders);
        // An item's identifier is `itm_` and letters and digits that a key may have.
        let id = format!("{item}");
        let name = id.strip_prefix("itm_").unwrap_or(&id);
        let Ok(placement) = format!("pinned-{name}").parse::<Slug>() else {
            return Vec::new();
        };
        self.stations[s].pinning = Some(item);
        vec![Output::Effect(Effect::Pin {
            surface,
            key,
            item,
            screen,
            placement,
            order,
        })]
    }

    /// The host placed a pinned item, or could not. Placed, the surface that asked leaves the menu for the list it
    /// was opened on, and the station says where the item is now, in the language and the voice of the profile if it
    /// has a voice. Not placed, the key that asked is marked as refused, if the surface still shows the menu or the
    /// choice of a screen it was pressed on.
    fn pinned(
        &mut self,
        surface: SurfaceId,
        key: usize,
        item: ItemId,
        screen: ConfigKey,
        placed: bool,
    ) -> Vec<Output> {
        // The answer ends the wait, also where the surface that asked has left meanwhile.
        for station in &mut self.stations {
            if station.pinning == Some(item) {
                station.pinning = None;
            }
        }
        let Some(s) = self.station_of(surface) else {
            return Vec::new();
        };
        if !placed {
            if self.menu_shown(s, surface) == Some(item) {
                self.stations[s].navigation.refuse(surface, key);
            }
            return vec![Output::Event(Event::ItemNotPinned {
                surface,
                item,
                screen: Some(screen),
                why: NotPinned::NotKept,
            })];
        }
        let station = &mut self.stations[s];
        let name = (station
            .navigation
            .screen(&ScreenId::Library(screen.clone())))
        .map(|library| String::from(library.name()))
        .unwrap_or_else(|| format!("{screen}"));
        let mut outputs = vec![Output::Event(Event::ItemPinned {
            surface,
            item,
            screen,
        })];
        outputs.extend(station.navigation.close(&ScreenId::PinTo(item)));
        outputs.extend(station.navigation.close(&ScreenId::Menu(item)));
        // Nobody asked to hear it: a profile without a voice gets no "cannot speak now" for a pin that was made.
        if station.active_profile().voice.is_none() {
            return outputs;
        }
        let message =
            message::Message::new(message::PINNED).with("screen", message::Value::Text(name));
        outputs.push(self.speak(
            s,
            message,
            PINNED_KIND,
            ANSWER_PRIORITY,
            ANSWER_WITHIN_MS,
            Some(surface),
        ));
        outputs
    }

    /// What a long press on a key without one of its own does (`core.gesture.long-press`), for the station's active
    /// profile, where the key is.
    fn long_press(&self, s: usize, surface: SurfaceId, key: usize) -> LongPress {
        let station = &self.stations[s];
        let place = station.navigation.place(surface, key);
        let (screen, placement, item) = place.unwrap_or((None, None, None));
        let item_type = item
            .and_then(|item| self.playback.item(item))
            .and_then(|item| item.item_type);
        let context = Context {
            profile: Some(&station.active),
            item_type,
            screen: screen.as_ref(),
            placement: placement.as_ref(),
            item,
            mode: self.modes.active(&station.key),
        };
        match self.behaviours.value(LONG_PRESS, &context) {
            Some(Value::Text(word)) if word == NONE => LongPress::Nothing,
            Some(Value::Text(word)) if word == SPEAK_NAME => LongPress::SpeakName,
            _ => LongPress::AsAPress,
        }
    }

    /// A surface leaves its station: what waits for a press on it is dropped, and where it was is remembered under its
    /// name.
    fn detach(&mut self, surface: SurfaceId) -> Vec<Output> {
        self.entering.remove(&surface);
        self.describing.remove(&surface);
        self.exploring.remove(&surface);
        self.searching.remove(&surface);
        self.keys.remove(&surface);
        let Some(s) = self.station_of(surface) else {
            self.surfaces.remove(&surface);
            return Vec::new();
        };
        self.surfaces.remove(&surface);
        let station = &mut self.stations[s];
        if (station.toggled.as_ref())
            .is_some_and(|toggled| toggled.key.is_some_and(|(pressed, _)| pressed == surface))
        {
            station.toggled = None;
        }
        station.lights.detach(surface);
        let outputs = station.navigation.detach(surface);
        self.forget_lists();
        outputs
    }

    /// The setup of the station `s` changed, after the household's screens, behaviours, items and template did.
    fn station_changed(&mut self, s: usize, setup: StationSetup, same_items: bool) -> Vec<Output> {
        let returned_after = self.stations[s].returns_after();
        let station = &self.stations[s];
        // The active profile stays while it can still be chosen, or while it is a private profile the household still
        // has, as the setup has it now; otherwise the station goes back to its default, as a switch would.
        let private = (station.private.as_ref())
            .and_then(|_| self.profiles.get(&station.active))
            .filter(|profile| profile.private && setup.profiles.get(&profile.key).is_none())
            .cloned();
        let profile = match (setup.profiles.get(&station.active), &private) {
            (Some(profile), _) => profile.clone(),
            (None, Some(private)) => private.clone(),
            (None, None) => setup.profiles.default_profile().clone(),
        };
        let switched = profile.key != station.active;
        let mode = (self.modes.active(&station.key)).and_then(|mode| self.mode_setups.get(mode));
        let (shown, home) = seen(&self.screens, &self.behaviours, &profile, mode);
        let keys = switched || station.navigation.differs(&shown, &home);
        let output = setup.output != station.output;
        // The mark of a refused press goes when what a key means or plays may be something else now.
        let marks = !keys && !output && same_items;
        let station = &mut self.stations[s];
        // A press on play and pause waits for its answer while the keys and the output are as they were: items that
        // only their sources changed, as the node finds every minute (D20), leave it. A call's pause or going on pressed
        // no key, and waits on while the output is the same.
        let pressed = (station.toggled.as_ref()).is_some_and(|toggled| toggled.key.is_some());
        if output || (keys && pressed) {
            station.toggled = None;
        }
        // What an oops would restore belongs to the output the station had, and so does the state of a press that
        // waits for a container's entries: only a press after this one is kept.
        if output {
            station.before = None;
            station.kept_press = self.presses + 1;
        }
        let mut outputs = Vec::new();
        // Every surface goes home first, so that the new screens find it there: settling it then moves it nowhere,
        // and it is told once where it is.
        if switched {
            let from = core::mem::replace(&mut station.active, profile.key.clone());
            station.idle = 0;
            outputs.push(Output::Event(Event::ProfileSwitched {
                station: station.key.clone(),
                profile: profile.key.clone(),
                from,
                why: Switch::Unselectable,
            }));
            outputs.extend(station.navigation.restart(home.clone()));
        }
        let before = core::mem::replace(&mut station.output, setup.output);
        if output {
            self.volumes.forget_call(&before);
        }
        // The lists are made again with the new items, behaviours and template before the surfaces are settled on
        // them, so that a list that is shorter now leaves a surface on a page it has, and one whose container is gone
        // is left as a screen that is gone.
        // They are made with the template of the active profile as the setup has it now (found by the review of A4).
        self.stations[s].profiles = setup.profiles;
        self.stations[s].private = private;
        self.remake_lists(s);
        self.remake_profile_screens(s);
        let station = &mut self.stations[s];
        outputs.extend(station.navigation.set(shown, home, marks));
        outputs.extend(station.lights.set(setup.light));
        outputs.extend(self.settle_lockout(s));
        // A return that the change brought, or changed, counts from the change: time that went by while the station
        // could not return does not send it back at once (found by the review of A2).
        let station = &mut self.stations[s];
        if station.returns_after() != returned_after {
            station.idle = 0;
        }
        outputs
    }

    /// Takes one input and returns what follows from it: first the events, then the tiles that changed, then
    /// the other effects. Tiles come before the rest because they are the feedback for a press.
    pub fn step(&mut self, input: Input) -> Vec<Output> {
        self.acts.clear();
        // What the node's state keeps of sources that ask for a sign-in changes with these.
        let kept_changes = matches!(
            input,
            Input::Restored { .. } | Input::SeriesListed { .. } | Input::SetupChanged { .. }
        );
        let outputs = match input {
            Input::SurfaceAttached {
                surface,
                grid,
                name,
                station,
            } => match self.station(&station) {
                Some(s) => {
                    // A surface the host attaches again without detaching it first leaves the station it was on.
                    let mut outputs = match self.surfaces.contains_key(&surface) {
                        true => self.detach(surface),
                        false => Vec::new(),
                    };
                    self.surfaces.insert(surface, station);
                    let station = &mut self.stations[s];
                    outputs.extend(station.navigation.attach(surface, grid, name));
                    outputs.extend(station.lights.attach(surface));
                    outputs
                }
                // A surface that was another station's leaves it: a refused one does nothing.
                None => {
                    let mut outputs = match self.surfaces.contains_key(&surface) {
                        true => self.detach(surface),
                        false => Vec::new(),
                    };
                    outputs.push(Output::Event(Event::SurfaceRefused { surface, station }));
                    outputs
                }
            },
            Input::SurfaceDetached { surface } => self.detach(surface),
            Input::ShowNotice { notice, millis } => self.show_notice(notice, millis),
            Input::ChangeNotice { notice } => self.change_notice(notice),
            Input::EndNotice => self.end_notice(),
            Input::KeyDown { surface, key } => {
                let mut outputs = self.pressing(surface);
                outputs.extend(self.key_down(surface, key));
                outputs
            }
            Input::KeyUp { surface, key } => self.key_up(surface, key),
            Input::KeyPressed { surface, key } => {
                let mut outputs = self.pressing(surface);
                outputs.extend(self.key_down(surface, key));
                outputs.extend(self.key_up(surface, key));
                outputs
            }
            Input::KeyChosen {
                surface,
                key,
                gesture,
            } => match self.station_of(surface) {
                Some(s) => {
                    // Whoever chose saw the screen: the surface wakes and the key does what it says. A client of the
                    // API is nobody at the station's devices: it acts on a sleep timer as any call does.
                    let mut outputs = self.called(s);
                    let station = &mut self.stations[s];
                    station.idle = 0;
                    outputs.extend(station.lights.press(surface).unwrap_or_default());
                    // A key that waited for a second press on the device acts first, as a press on another key would
                    // make it. If that changed what the keys stand for, the key chosen is not the one that was seen,
                    // and it does nothing.
                    let view = self.settle_keys(s, surface);
                    let waited = self.keys.get_mut(&surface).and_then(Keys::finish_waiting);
                    outputs.extend(self.formed(s, surface, waited.into_iter().collect()));
                    if self.stations[s].navigation.view(surface) == view {
                        outputs.extend(self.act(s, surface, key, gesture));
                    } else {
                        self.dropped(surface, key, gesture);
                    }
                    outputs
                }
                None => Vec::new(),
            },
            Input::BrightnessNotSet { surface } => match self.station_of(surface) {
                Some(s) => self.stations[s].lights.cannot_dim(surface),
                None => Vec::new(),
            },
            Input::SwitchProfile { station, profile } => match self.station(&station) {
                Some(s) => self.switch_asked(s, profile),
                None => vec![Output::Event(Event::ProfileSwitchRefused {
                    station,
                    profile,
                    why: SwitchRefusal::Unselectable,
                    surface: None,
                })],
            },
            Input::Restored {
                collection,
                records,
            } => match collection.as_str() {
                PIN => self.restore_lockouts(&records),
                identifiers::COLLECTION => (self.identifiers.restore(records).into_iter())
                    .map(|key| {
                        Output::Event(Event::StateNotRead {
                            collection: collection.clone(),
                            key,
                        })
                    })
                    .collect(),
                mode::COLLECTION => self.restore_modes(records),
                history::PROFILES => (self.history.restore(records).into_iter())
                    .map(|key| {
                        Output::Event(Event::StateNotRead {
                            collection: collection.clone(),
                            key,
                        })
                    })
                    .collect(),
                counter::COLLECTION => (self.counters.restore(records).into_iter())
                    .map(|key| {
                        Output::Event(Event::StateNotRead {
                            collection: collection.clone(),
                            key,
                        })
                    })
                    .collect(),
                schedule::COLLECTION | timer::COLLECTION | timer::OVERRUNS => {
                    let unread = match collection.as_str() {
                        schedule::COLLECTION => self.schedules.restore(records),
                        timer::OVERRUNS => self.timers.restore_overruns(records),
                        _ => {
                            let (unread, writes) = self.timers.restore(records);
                            self.pending.extend(writes);
                            unread
                        }
                    };
                    (unread.into_iter())
                        .map(|key| {
                            Output::Event(Event::StateNotRead {
                                collection: collection.clone(),
                                key,
                            })
                        })
                        .collect()
                }
                favourite::COLLECTION => (self.favourites.restore(records).into_iter())
                    .map(|key| {
                        Output::Event(Event::StateNotRead {
                            collection: collection.clone(),
                            key,
                        })
                    })
                    .collect(),
                progress::COLLECTION | series::COLLECTION | time::COLLECTION => {
                    let date = self.clock.now().map(|now| now.date);
                    let unread = match collection.as_str() {
                        series::COLLECTION => {
                            let (unread, writes) = self.series.restore(records);
                            self.pending.extend(writes);
                            // The entries kept play before their sources list them again, as they were last listed
                            // (D62); what a source listed since is newer and stays.
                            // Each through its season and the series' container, as when they were listed (D95).
                            for (containers, kept) in self.series.kept_items() {
                                let kept: Vec<Item> = (kept.into_iter())
                                    .filter(|entry| self.playback.item(entry.id).is_none())
                                    .collect();
                                self.playback.learn_through(&kept, &containers);
                            }
                            unread
                        }
                        time::COLLECTION => self.clock.restore(records),
                        _ => self.progresses.restore(records),
                    };
                    // A host restores before it reads the clock; one that restores after it may move the date on, or
                    // back to the date of a trusted time kept over readings that were never trusted (ADR 0033).
                    let moved =
                        (self.clock.now().map(|now| now.date)).filter(|now| Some(*now) != date);
                    if moved.is_some() {
                        self.pending.extend(self.clock.keep());
                    }
                    let moved =
                        moved.map(|date| Output::Event(Event::HouseholdDateChanged { date }));
                    (unread.into_iter())
                        .map(|key| {
                            Output::Event(Event::StateNotRead {
                                collection: collection.clone(),
                                key,
                            })
                        })
                        .chain(moved)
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
            Input::MetadataChanged {
                output,
                play,
                title,
                artist,
            } => {
                let told = playback::Told { title, artist };
                (self.playback).metadata_changed(&output, play, told);
                Vec::new()
            }
            Input::ForeignChanged { output, playing } => {
                let Some(playing) = self.playback.foreign_changed(&output, playing) else {
                    return Vec::new();
                };
                // What came of a press on play and pause over it: the output's next report answers it (contract 0.12).
                // The state asked for, or its end, is done; the state it had is a refusal, which the output can only say
                // this way, as for a request of Jukelet's. Going on may take a while, as a station that is opened
                // again does: under way, it is done as well, and while it pauses the press waits.
                let mut outputs = Vec::new();
                for s in self.stations_on(&output) {
                    let station = &mut self.stations[s];
                    let Some(toggled) = station
                        .toggled
                        .clone()
                        .filter(|toggled| toggled.play.is_none())
                    else {
                        continue;
                    };
                    match playing.as_ref().map(|foreign| foreign.state) {
                        None => station.toggled = None,
                        Some(Transport::Transitioning) if toggled.wanted == Transport::Playing => {
                            station.toggled = None
                        }
                        Some(Transport::Transitioning) => {}
                        Some(state) if state == toggled.wanted => station.toggled = None,
                        Some(_) => outputs.extend(self.not_toggled(s, output.clone())),
                    }
                }
                outputs
            }
            // A counter the household does not have changes nothing, not even a count kept under its name.
            Input::ResetCounter { counter, .. } if !self.counters.has(&counter) => Vec::new(),
            Input::WebhookCalled { hook } => {
                self.occurred
                    .push((Occurrence::Called(hook.clone()), playback::Cause::default()));
                vec![Output::Event(Event::WebhookCalled { hook })]
            }
            Input::Say {
                station,
                message,
                kind,
                priority,
                within_ms,
                surface,
            } => match self.station(&station) {
                Some(s) => vec![self.speak(s, message, &kind, priority, within_ms, surface)],
                None => Vec::new(),
            },
            Input::NotSaid {
                output,
                surface,
                reason,
            } => vec![Output::Event(Event::NotSpoken {
                output,
                surface,
                reason,
            })],
            Input::ResetCounter { profile, counter } => {
                match self.counters.reset(&profile, &counter) {
                    Some(write) => {
                        self.keep(write);
                        vec![Output::Event(Event::CounterReset { counter, profile })]
                    }
                    None => vec![Output::Event(Event::CounterReset { counter, profile })],
                }
            }
            Input::ShuttingDown => {
                self.playback.shut_down();
                self.history.shut_down();
                self.pending.extend(self.clock.keep());
                Vec::new()
            }
            Input::NodeIdentified { node } => {
                self.identifiers.identify(node);
                Vec::new()
            }
            Input::ClockRead { reading } => {
                let (changes, write) = self.clock.read(reading);
                self.pending.extend(write);
                let confidence = (changes.confidence.into_iter())
                    .map(|confidence| Event::ClockConfidenceChanged { confidence });
                let back = (changes.back_ms.into_iter()).map(|by_ms| Event::TimeWentBack {
                    by_ms,
                    since_trusted: changes.since_trusted,
                });
                let date =
                    (changes.date.into_iter()).map(|date| Event::HouseholdDateChanged { date });
                (confidence.chain(back).chain(date))
                    .map(Output::Event)
                    .collect()
            }
            Input::StoreFailed { reason, writes } => {
                // The batch may have carried how far record identifiers go, and starts of history. A store takes a
                // batch whole or not at all, so a reservation not among the writes was kept, and so was every start
                // not among them; a failure of a journal of the host's own gives none.
                let reserved = (writes.iter()).any(|write| {
                    matches!(write, storage::Write::Put { collection, .. } if collection == identifiers::COLLECTION)
                });
                if reserved {
                    self.identifiers.not_kept();
                }
                self.history.not_kept(&writes);
                vec![Output::Event(Event::StateNotKept { reason })]
            }
            Input::HistoryErased {
                profile,
                from,
                to,
                gone,
            } => {
                self.history.erased(&profile, from, to, gone);
                // The counts of the dates deleted go to no statistics when their dates end, so that the deletion is
                // not undone by them.
                let withheld = self.counters.erased(&profile, from, to);
                self.pending.extend(withheld);
                Vec::new()
            }
            Input::PinChecked {
                profile,
                outcome,
                check,
            } => self.pin_checked(profile, outcome, check),
            Input::Pinned {
                surface,
                key,
                item,
                screen,
                placed,
            } => self.pinned(surface, key, item, screen, placed),
            Input::RequestDone {
                rule,
                station,
                request,
                outcome,
            } => {
                // A request of a press is no rule's, and not in the rule log.
                if let Some(rule) = &rule {
                    self.logged.push(rule_log::What::RequestDone {
                        rule: rule.clone(),
                        station: station.clone(),
                        request: request.clone(),
                        outcome: outcome.clone(),
                    });
                }
                vec![Output::Event(Event::HttpRequestDone {
                    rule,
                    station,
                    request,
                    outcome,
                })]
            }
            Input::EntriesListed {
                surface,
                item,
                entries,
                released,
            } => self.listed(surface, item, entries, &released),
            Input::EntriesNotListed { surface, item } => self.not_listed(surface, item),
            Input::ListAwaited { surface } => self.list_awaited(surface),
            Input::ItemsDescribed { items, gone } => {
                // The tiles are made again at the end of every step.
                self.playback.describe(items, &gone);
                Vec::new()
            }
            Input::ItemDescribed {
                surface,
                item,
                refused,
            } => self.item_described(surface, item, refused),
            Input::NextDescribed {
                output,
                item,
                refused,
            } => self.next_described(output, item, refused),
            Input::ArtistListed {
                output,
                item,
                entries,
            } => {
                // Those of an artist a press named are listed through it, so that a rule that names the artist reaches
                // each of them, and follow in an order drawn now where the press said so.
                let named = self.playback.awaited(&output, item);
                match named {
                    Some(named) => self.playback.learn_in(&entries, named.artist),
                    None => self.playback.learn(&entries),
                }
                let mut playable: Vec<ItemId> = (entries.iter())
                    .filter(|entry| !entry.has_children && self.playback.playable(&output, entry))
                    .map(|entry| entry.id)
                    .collect();
                if named.is_some_and(|named| named.shuffled) {
                    for last in (1..playable.len()).rev() {
                        let other = self.draw(last + 1);
                        playable.swap(last, other);
                    }
                }
                if !playable.is_empty() {
                    self.playback.follow_with(&output, item, &playable);
                }
                Vec::new()
            }
            Input::NodeListed {
                surface,
                node,
                nodes,
                entries,
                released,
            } => self.explored(surface, node, nodes, entries, &released),
            Input::NodeNotListed { surface, node } => self.not_explored(surface, node),
            Input::NodeSearched {
                surface,
                node,
                prefixes,
                nodes,
                entries,
                released,
                whole,
            } => {
                let found = Candidates {
                    nodes,
                    entries,
                    whole,
                };
                self.searched(surface, node, &prefixes, found, &released)
            }
            Input::NodeNotSearched {
                surface,
                node,
                prefixes,
            } => self.not_searched(surface, node, &prefixes),
            Input::SeriesListed {
                series,
                at,
                seasons,
            } => {
                // The entries are listed through their season and the container of the series' recipe (D95).
                let from = self.series.setup(&series).map(|setup| setup.from.id);
                let listings: Vec<(Vec<ItemId>, Vec<Item>)> = (seasons.iter())
                    .map(|season| {
                        let containers = core::iter::once(season.item).chain(from).collect();
                        let entries = season.entries.iter().map(|entry| entry.item.clone());
                        (containers, entries.collect())
                    })
                    .collect();
                match self.series.listed(&series, at, seasons) {
                    Some((write, refreshed)) => {
                        for (containers, entries) in &listings {
                            self.playback.learn_through(entries, containers);
                        }
                        self.pending.push(write);
                        vec![Output::Event(Event::SeriesRefreshed {
                            series,
                            entries: refreshed.entries,
                            added: refreshed.added,
                            lost: refreshed.lost,
                        })]
                    }
                    None => Vec::new(),
                }
            }
            Input::SeriesNotListed { series } => {
                self.series.not_listed(&series);
                Vec::new()
            }
            Input::SetFavourite {
                profile,
                item,
                favourite,
            } => {
                // Through the API, under the modes of every station where the profile is active: the most
                // restrictive of them holds.
                let modes = self.modes_where_active(&profile);
                self.set_favourite(profile, item, favourite, modes)
            }
            Input::RefreshSeries { series } => match self.series.refresh(&series) {
                Some(true) => vec![Output::Effect(Effect::ListSeries { series })],
                _ => Vec::new(),
            },
            Input::FinishProgress { profile, item } => {
                let write =
                    (self.progresses).correct(&profile, item, |progress| progress.finished = true);
                self.corrected(profile, [(item, write)])
            }
            Input::StepBackSeries { series, profile } => {
                let progresses = &self.progresses;
                let last = (self
                    .series
                    .playable(&series)
                    .unwrap_or_default()
                    .into_iter())
                .rfind(|item| {
                    progresses
                        .get(&profile, *item)
                        .is_some_and(|progress| progress.finished)
                });
                let writes: Vec<(ItemId, Option<storage::Write>)> = (last.into_iter())
                    .map(|item| {
                        let write = (self.progresses).correct(&profile, item, |progress| {
                            progress.finished = false;
                            progress.position_ms = 0;
                        });
                        (item, write)
                    })
                    .collect();
                self.corrected(profile, writes)
            }
            Input::RestartSeries { series, profile } => {
                let entries = (self.series.series(&series))
                    .map(|series| series.entries)
                    .unwrap_or_default();
                let begun: Vec<series::Entry> = (entries.into_iter())
                    .filter(|entry| self.progresses.has(&profile, entry.item))
                    .collect();
                let writes: Vec<(ItemId, Option<storage::Write>)> = (begun.into_iter())
                    .map(|entry| {
                        let write = (self.progresses).correct(&profile, entry.item, |progress| {
                            *progress = progress::Progress {
                                generation: progress.generation + 1,
                                played: progress.played,
                                duration_ms: progress.duration_ms,
                                ..progress::Progress::default()
                            };
                        });
                        (entry.item, write)
                    })
                    .collect();
                self.corrected(profile, writes)
            }
            Input::Authorisation { sources } => {
                // The tiles are made again at the end of every step; nothing else depends on the change.
                self.playback.sign(sources);
                self.keep_sources();
                Vec::new()
            }
            Input::Connectivity {
                network,
                internet,
                unreached,
            } => {
                // The tiles are made again at the end of every step; nothing else depends on the change.
                (self.playback).connect(network, internet, unreached.into_iter().collect());
                Vec::new()
            }
            Input::TimePassed { millis } => {
                self.counters.pass(millis);
                self.history.pass(millis);
                let mut outputs: Vec<Output> = (self.series.pass(millis).into_iter())
                    .map(|series| Output::Effect(Effect::ListSeries { series }))
                    .collect();
                // A fade lowers the volume in steps, and one that is done stops its output and gives it its volume
                // back (D133).
                let (faded, done) = self.volumes.pass_fades(millis);
                outputs.extend(faded);
                for output in done {
                    outputs.extend(self.playback.stop(output));
                }
                // A key that is down or waits for a second press is someone at the station: its surface does not dim
                // under the finger and the station does not go back to its default profile, so that the gesture acts
                // on what was seen when the key went down.
                let pressing: Vec<SurfaceId> = (self.keys.iter())
                    .filter(|(_, keys)| keys.waits())
                    .map(|(surface, _)| *surface)
                    .collect();
                for surface in pressing {
                    if let Some(s) = self.station_of(surface) {
                        self.stations[s].idle = 0;
                        self.stations[s].lights.touch(surface);
                    }
                }
                // A notice is read where it is shown: its surfaces stay lit, and their station does not go back to its
                // default profile, which would take it away, until its time is over.
                if let Some(shown) = &mut self.notice {
                    shown.left = shown.left.saturating_sub(u64::from(millis));
                    if shown.left == 0 {
                        outputs.extend(self.end_notice());
                    }
                }
                if self.notice.is_some() {
                    for s in 0..self.stations.len() {
                        for surface in self.surfaces_of(s) {
                            let station = &mut self.stations[s];
                            if (station.navigation.at(surface))
                                .is_some_and(|(screen, _)| screen == ScreenId::Notice)
                            {
                                station.idle = 0;
                                station.lights.touch(surface);
                            }
                        }
                    }
                }
                // The state of a press that waits for a container's entries ages from the press, as a kept one does
                // (D71).
                let within = u64::from(self.timings.oops_ms);
                for entering in self.entering.values_mut() {
                    if let Some(before) = &mut entering.before {
                        before.age = before.age.saturating_add(u64::from(millis));
                        if before.age > within {
                            entering.before = None;
                        }
                    }
                }
                for s in 0..self.stations.len() {
                    // A profile that stays while its own session plays does not count that time (F-PRF-12).
                    let held = self.held(s);
                    let sounding = self.playback.sounding(&self.stations[s].output);
                    let station = &mut self.stations[s];
                    match held {
                        true => station.idle = 0,
                        false => station.idle = station.idle.saturating_add(u64::from(millis)),
                    }
                    // Inactivity counts while the output plays (D100).
                    if sounding {
                        station.quiet = station.quiet.saturating_add(u64::from(millis));
                        station.mode_quiet = station.mode_quiet.saturating_add(u64::from(millis));
                        for quiet in station.quiet_since_call.values_mut() {
                            *quiet = quiet.saturating_add(u64::from(millis));
                        }
                    }
                    // What a press changed can be undone for the household's time (D71).
                    let within = u64::from(self.timings.oops_ms);
                    if let Some(before) = &mut station.before {
                        before.age = before.age.saturating_add(u64::from(millis));
                        if before.age > within {
                            station.before = None;
                        }
                    }
                    if station
                        .returns_after()
                        .is_some_and(|after| station.idle >= after)
                    {
                        let default = station.profiles.default_profile().key.clone();
                        outputs.extend(self.switch_profile(s, default, Switch::Returned));
                    }
                    let station = &mut self.stations[s];
                    if let Some(left) = station.locked {
                        match left.checked_sub(u64::from(millis)).filter(|left| *left > 0) {
                            Some(left) => station.locked = Some(left),
                            None => {
                                station.locked = None;
                                outputs.push(Output::Event(Event::SwitchingUnlocked {
                                    station: station.key.clone(),
                                }));
                                // Or a lock that is over would come back with a restart (found by the review of A3).
                                self.keep_lockout(s);
                            }
                        }
                    }
                    outputs.extend(self.stations[s].lights.pass(millis));
                }
                outputs.extend(self.playback.pass(millis));
                outputs.extend(self.volumes.pass(millis));
                let pressing: Vec<SurfaceId> = self.keys.keys().copied().collect();
                for surface in pressing {
                    if let Some(s) = self.station_of(surface) {
                        self.settle_keys(s, surface);
                        let timings = self.timings;
                        let formed =
                            (self.keys.entry(surface).or_default()).time_passed(millis, timings);
                        outputs.extend(self.formed(s, surface, formed));
                    }
                }
                for s in 0..self.stations.len() {
                    let station = &mut self.stations[s];
                    if let Some(toggled) = station.toggled.as_mut() {
                        toggled.waited = toggled.waited.saturating_add(u64::from(millis));
                        if toggled.waited >= TOGGLE_ANSWER.as_millis() as u64 {
                            let output = station.output.clone();
                            outputs.push(Output::Event(Event::PlayPauseUnanswered {
                                output: output.clone(),
                            }));
                            outputs.extend(self.not_toggled(s, output));
                        }
                    }
                }
                outputs
            }
            Input::SetupChanged { setup } => {
                let Setup {
                    screens,
                    stations,
                    profiles,
                    household_profile,
                    items,
                    transformers,
                    behaviours,
                    household_slots,
                    finished_rule,
                    gestures,
                    series,
                    collections,
                    rules,
                    trees,
                    modes,
                    scenes,
                    output_accounts,
                } = *setup;
                (self.profiles, self.household) =
                    household_profiles(profiles, household_profile, &stations);
                self.output_accounts = output_accounts;
                self.counters.set(counters_of(&rules));
                self.rules = rules;
                self.mode_setups = by_mode(modes);
                self.scenes = scenes;
                self.trees = by_key(trees);
                let writes = self.series.set(series);
                self.pending.extend(writes);
                let items = with_collections(items, &collections);
                self.collections = by_item(collections);
                let same_items = self.playback.has_items(&items);
                // What the household shares changes first: the stations' lists and screens are made again from it.
                self.screens = screens;
                self.behaviours = behaviours;
                self.keep_accounts();
                self.household_slots = household_slots;
                self.progresses.rule = finished_rule;
                self.timings = gestures;
                let played_on: Vec<ConfigKey> = (stations.iter())
                    .map(|station| station.output.clone())
                    .collect();
                self.playback.set(items, &played_on, transformers);
                // The stations follow the setup's order, and are all in place before any makes its lists again, so that
                // none forgets the entries of another's. One that left the setup goes with its surfaces, which the
                // host attaches to a station of the new setup if they belong to one; one that comes starts as after a
                // restart.
                // The surfaces of a station that leaves are detached from it first, as when they are unplugged.
                let staying: Vec<&ConfigKey> =
                    stations.iter().map(|station| &station.key).collect();
                let leaving: Vec<SurfaceId> = (self.surfaces.iter())
                    .filter(|(_, station)| !staying.contains(station))
                    .map(|(surface, _)| *surface)
                    .collect();
                let mut outputs = Vec::new();
                for surface in leaving {
                    outputs.extend(self.detach(surface));
                }
                let mut before = core::mem::take(&mut self.stations);
                let mut changed = Vec::new();
                let mut came = Vec::new();
                for setup in stations {
                    let s = self.stations.len();
                    match before.iter().position(|station| station.key == setup.key) {
                        Some(at) => {
                            self.stations.push(before.swap_remove(at));
                            changed.push((s, setup));
                        }
                        None => {
                            let station = Station::new(setup, &self.screens, &self.behaviours);
                            self.stations.push(station);
                            came.push(s);
                        }
                    }
                }
                // A mode the setup no longer has ends where it was active, and its station goes home, as at its end.
                let (ended, without) = self.forget_modes();
                outputs.extend(ended);
                for (s, setup) in changed {
                    outputs.extend(self.station_changed(s, setup, same_items));
                }
                for s in without {
                    outputs.extend(self.renew_screens(s));
                }
                for s in came {
                    outputs.extend(self.restore_lockout(s));
                }
                self.settle_ceilings();
                self.forget_lists();
                outputs
            }
            Input::StartMode { station, mode, end } => match self.station(&station) {
                Some(s) if self.mode_setups.contains_key(&mode) => self.start_mode(s, mode, end),
                _ => Vec::new(),
            },
            Input::StopMode { station } => match self.station(&station) {
                Some(s) => self.stop_mode(s, None, ModeEnding::Stopped),
                None => Vec::new(),
            },
            Input::SetVolume { output, percent } => self.set_volume(&output, percent),
            Input::Play { output, item, user } => {
                let refused = Event::PlayRefused {
                    surface: None,
                    item,
                    reason: Refusal::OutputUnavailable {
                        output: output.clone(),
                    },
                };
                self.call_on(output, refused, |core, s| core.call_play(s, item, user))
            }
            Input::Pause { output } => {
                let refused = Event::PlayPauseRefused {
                    surface: None,
                    output: output.clone(),
                };
                self.call_on(output, refused, |core, s| {
                    core.play_pause(s, None, Replay::Never, Toggle::Pause, None)
                })
            }
            Input::Resume { output, user } => {
                let refused = Event::PlayPauseRefused {
                    surface: None,
                    output: output.clone(),
                };
                self.call_on(output, refused, |core, s| {
                    core.play_pause(s, None, Replay::Never, Toggle::Resume, user)
                })
            }
            Input::Skip { output, forward } => {
                let refused = Event::SkipRefused {
                    surface: None,
                    output: output.clone(),
                };
                let by = if forward { 1 } else { -1 };
                self.call_on(output, refused, |core, s| core.skip(s, None, by))
            }
            Input::RunScene {
                station,
                scene,
                user,
            } => self.run_scene(station, scene, user),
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
            Input::PlayPauseNotDone { output } => (self.stations_on(&output).into_iter())
                .flat_map(|s| self.not_toggled(s, output.clone()))
                .collect(),
            Input::OutputDeclared { output, accepts } => self.playback.declare(&output, accepts),
            // Stopping works whoever asks, so who asks does not matter to it.
            Input::StopRequested { output, user: _ } => self.playback.stop(output),
            Input::PlayRequested { output, item, user } => self.user_play(output, item, user),
            Input::OutputAnnounces { output, strategies } => {
                self.playback.announces(&output, strategies);
                Vec::new()
            }
            Input::Announce { request } => self.playback.announce(request),
            Input::TransportChanged {
                output,
                play,
                state,
            } => {
                // What came of a press on play and pause: the state asked for, the one it had, which is a refusal
                // the output could only say this way, or the end of what played.
                let mut outputs = Vec::new();
                for s in self.stations_on(&output) {
                    let station = &mut self.stations[s];
                    if let Some(toggled) = station.toggled.clone()
                        && toggled.play == Some(play)
                    {
                        match state {
                            // Going on may take a while, as a station that is opened again does: it is under way.
                            Transport::Transitioning if toggled.wanted == Transport::Playing => {
                                station.toggled = None
                            }
                            Transport::Transitioning => {}
                            state if state == toggled.wanted => station.toggled = None,
                            Transport::Stopped => station.toggled = None,
                            _ => outputs.extend(self.not_toggled(s, output.clone())),
                        }
                    }
                }
                outputs.extend(self.playback.transport_changed(output, play, state));
                outputs
            }
        };
        if kept_changes {
            self.keep_sources();
        }
        let (events, effects): (Vec<Output>, Vec<Output>) = outputs
            .into_iter()
            .partition(|output| matches!(output, Output::Event(_)));
        // What a press of the step asked for that a rule restricted goes to the rule log first, before what the rules
        // that the step sets off do (D104).
        self.log_restricted(&events);
        // Where sessions are in their items goes to their owners' progress, and is kept with the step.
        self.keep_notes();
        // A press that a rule refused hears the words of the rule's feedback (F-RULE-5), said to the profile that
        // pressed: what the input itself was refused, before a queue goes on by itself and before the step's rules may
        // switch the profile.
        let mut effects = effects;
        effects.extend(self.say_refusals(&events));
        // An item that came to its end is followed by the next of its queue, from where its owner left that one.
        let (mut events, mut effects) = (events, effects);
        if let Some(following) = self.playback.take_following() {
            // An entry queued before it was described is asked for first, and one that does not play is passed over.
            let (following, played) = match self.next_to_play(following, GoingOn::ByItself) {
                Next::Play(following) => (Some(following), Vec::new()),
                Next::Wait(outputs) => (None, outputs),
                Next::Refused(following, item, reason) => {
                    let refused = vec![Output::Event(Event::PlayRefused {
                        surface: following.surface,
                        item,
                        reason,
                    })];
                    (Some(following), refused)
                }
                Next::Over => (None, Vec::new()),
            };
            let (following, played) = match following {
                Some(following) if played.is_empty() => {
                    let played = self.follow(&following);
                    (Some(following), played)
                }
                following => (following, played),
            };
            let ended: Vec<Output> = match &following {
                Some(following) => self.queue_refused(following, &played),
                None => Vec::new(),
            };
            events.extend(ended);
            for output in played {
                match output {
                    Output::Event(_) => events.push(output),
                    _ => effects.push(output),
                }
            }
        }
        // What was heard for long enough counts, before the rules that read the counts are settled.
        events.extend(self.settle_counters());
        // What the step did may set off rules' triggers, and the time it brought their schedules and timers (D100).
        for output in self.run_rules() {
            match output {
                Output::Event(_) => events.push(output),
                _ => effects.push(output),
            }
        }
        // What the rules' actions stopped or replaced is kept with the step too.
        self.keep_notes();
        // What was first heard and what ended goes to its owner's history, with the step (ADR 0017).
        self.record_history();
        // What the step's presses did goes to the interaction records, through the host's buffer.
        effects.extend(self.record_interactions());
        // What the rules did goes to their log (D104).
        let logged = core::mem::take(&mut self.logged);
        self.pending
            .extend(rule_log::append(self.clock.now().as_ref(), logged));
        // The ceilings follow the rules that bind the stations now: the time of day, the active profile and the
        // configuration may have changed with the step.
        self.settle_ceilings();
        self.settle_announcement_volumes(&mut events, &mut effects);
        events.extend(self.settle_exploration());
        events.extend(self.settle_series_screens());
        // What the rules deny each station's active profile to play, which its keys show of a limit (D145).
        let denials: Vec<rules::PlayDenials> = (0..self.stations.len())
            .map(|s| match self.rules.is_empty() {
                true => rules::PlayDenials::default(),
                false => (self.rules).play_denials(&self.facts(s, &self.stations[s].active)),
            })
            .collect();
        // What a limit denies that plays goes on for its overrun, then fades out and stops (D132); a fade whose output
        // no longer plays is over. A user's session is held only to the rules that bind the user (F-SES-2), the others
        // to those that bind the station's active profile, as a rule's action and a scene the API runs are.
        let overrunning: Vec<rules::PlayDenials> = (denials.iter().enumerate())
            .map(|(s, denials)| {
                let session = self.playback.session(&self.stations[s].output);
                match session {
                    Some(session) if matches!(session.whose.origin, SessionOrigin::User { .. }) => {
                        let facts = self.facts(s, Bound::User(&session.whose.owner));
                        self.rules.play_denials(&facts)
                    }
                    _ => denials.clone(),
                }
            })
            .collect();
        let mut settled = self.settle_fades();
        settled.extend(self.settle_overruns(&overrunning));
        for output in settled {
            match output {
                Output::Event(_) => events.push(output),
                _ => effects.push(output),
            }
        }
        let locked: Vec<navigation::Unlocked> = (0..self.stations.len())
            .map(|s| self.locked_entries(s))
            .collect();
        // A key marked as refused says why its play was refused, for the API to say (F-OUT-5).
        for event in &events {
            if let Output::Event(Event::PlayRefused {
                surface: Some(surface),
                reason,
                ..
            }) = event
                && let Some(s) = self.station_of(*surface)
            {
                self.stations[s]
                    .navigation
                    .refused_because(*surface, reason);
            }
        }
        for station in &mut self.stations {
            station.navigation.marked();
        }
        let mut tiles = Vec::new();
        for (s, (station, denials)) in self.stations.iter_mut().zip(&denials).enumerate() {
            let profiles = &station.profiles;
            let profile = match &station.private {
                Some(private) => private,
                None => (profiles.get(&station.active)).unwrap_or(profiles.default_profile()),
            };
            tiles.extend(station.navigation.refresh(
                self.playback.on(&station.output),
                profiles,
                profile,
                (&self.profiles, &self.household),
                self.modes.active(&station.key),
                &self.behaviours,
                &self.progresses,
                &self.favourites,
                &self.series,
                self.volumes.at_ceiling(&station.output),
                &station.exploration,
                denials,
                &self.collections,
                &locked[s],
            ));
        }
        // A request names the account its session streams the item's source with (contract 0.14), whichever part of
        // the core asked for it.
        for effect in &mut effects {
            if let Output::Effect(Effect::Play {
                output,
                play,
                item,
                account,
                ..
            }) = effect
            {
                *account = self.account_of_play(output, *play, *item);
            }
        }
        // The session takes the account of a source at its first request for an item of the source, and keeps it while
        // it goes on, whatever a mode or the profile's values say by then (ADR 0014); it notes the account it streams
        // with, as its request was made (F-OUT-6). Of two plays on one output in a step, only the one its session asked
        // for is noted.
        for effect in &effects {
            if let Output::Effect(Effect::Play {
                output,
                play,
                item,
                plan,
                account,
                ..
            }) = effect
                && self.playback.current_play(output) == Some(*play)
            {
                if let (Some(source), Some(account)) = (self.playback.source_of(*item), account) {
                    let source = source.clone();
                    self.playback.take_account(output, &source, account.clone());
                }
                let held = match (&plan.form, self.playback.session(output)) {
                    (Form::ServiceUri { service, .. }, Some(session)) => {
                        self.held_with(output, *item, &session.whose.clone(), service)
                    }
                    _ => None,
                };
                self.playback.hold(output, held);
            }
        }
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

    /// Runs the rules that the step set off (D100 to D103): its presses, switches of profiles and what started and
    /// ended on the outputs, and the schedules, timers and inactivity that the time it brought reached. A rule fires
    /// on each station it binds where its condition holds, and its actions run there in order; what they set off
    /// runs after, for at most [`RULE_ROUNDS`] rounds.
    fn run_rules(&mut self) -> Vec<Output> {
        let mut outputs = Vec::new();
        // The schedules and timers follow the time also while no rule has a trigger, so that a rule written later
        // does not find the time since then missed, and a timer runs out when its time comes.
        if let Some(now) = self.clock.now() {
            let passed = self.schedules.pass(&self.rules, &now);
            self.pending.extend(passed.write);
            for (rule, at_ms, why) in passed.skipped {
                self.logged.push(rule_log::What::ScheduleSkipped {
                    rule: rule.clone(),
                    moment: at_ms,
                    why,
                });
                outputs.push(Output::Event(Event::ScheduleSkipped { rule, at_ms, why }));
            }
            (self.occurred).extend(
                passed
                    .fire
                    .into_iter()
                    .map(|rule| (Occurrence::Scheduled(rule), playback::Cause::CLOCK)),
            );
            let (due, writes) = self.timers.run_out(now.unix_ms);
            self.pending.extend(writes);
            for (station, timer, stop) in due {
                // A timer of `playback.stop` stops what plays on its station first, whatever it is (D127), fading it
                // out if it says so (D133).
                if let Some(stop) = stop
                    && let Some(s) = self.station(&station)
                {
                    let output = self.stations[s].output.clone();
                    // One that every press starts again is a sleep timer, which a call that ends its fade starts again.
                    let sleep = (stop.again_ms > 0).then(|| Sleep::Timer {
                        station: station.clone(),
                        timer: timer.clone(),
                        stop,
                    });
                    outputs.extend(self.stop_fading(output, stop.fade_ms, true, sleep));
                }
                if let Some(s) = self.station(&station) {
                    let timed_out = Occurrence::TimedOut {
                        s,
                        timer: timer.clone(),
                    };
                    self.occurred.push((timed_out, playback::Cause::CLOCK));
                }
                self.logged.push(rule_log::What::TimerRanOut {
                    station: station.clone(),
                    timer: timer.clone(),
                });
                outputs.push(Output::Event(Event::TimerRanOut { station, timer }));
            }
            // A mode whose end came ends, and its station shows what it shows without it (D158).
            for station in self.modes.ending(now.unix_ms, now.offset_s) {
                if let Some(s) = self.station(&station) {
                    outputs.extend(self.stop_mode(s, None, ModeEnding::RanOut));
                }
            }
        }
        let inactive: Vec<(usize, ConfigKey, u64, bool)> = (self.rules.triggered())
            .filter_map(|(index, rule)| match rule.trigger {
                Some(rules::Trigger::Inactivity { ms }) => {
                    Some((index, rule.key.clone(), u64::from(ms), rule.mode.is_some()))
                }
                _ => None,
            })
            .collect();
        // A rule whose scope or condition does not hold yet is looked at again in later steps, as the time goes on.
        // A mode's rule counts from when its mode started, if that came after the last press; a rule whose fade a call
        // of the API ended counts from the call.
        for s in 0..self.stations.len() {
            for (rule, key, ms, of_mode) in &inactive {
                let station = &self.stations[s];
                let quiet = match (station.quiet_since_call.get(key), of_mode) {
                    (Some(quiet), _) => *quiet,
                    (None, true) => station.mode_quiet,
                    (None, false) => station.quiet,
                };
                if quiet < *ms || station.quiet_fired.contains(key) {
                    continue;
                }
                let inactive = Occurrence::Inactive { s, rule: *rule };
                if !self.set_off(&inactive).is_empty() {
                    self.stations[s].quiet_fired.insert(key.clone());
                    self.occurred.push((inactive, playback::Cause::default()));
                }
            }
        }
        // The actions find the ceilings that apply now, as a press would.
        self.settle_ceilings();
        // What each rule's actions set off is one rule further down the chain; what plays carries that on to the steps
        // in which the output reports it.
        loop {
            let lived = self.playback.take_lived();
            self.forget_quiet(&lived);
            (self.occurred).extend(lived.into_iter().map(|lived| {
                let cause = lived.cause;
                (Occurrence::Lived(lived), cause)
            }));
            let occurred = core::mem::take(&mut self.occurred);
            if occurred.is_empty() {
                break;
            }
            for (occurrence, cause) in occurred {
                self.requested.clear();
                for (rule, s) in self.set_off(&occurrence) {
                    if cause.depth > RULE_ROUNDS {
                        let rule = (self.rules.get(rule)).map(|rule| rule.key.clone());
                        let rule = rule.expect("a rule that was found");
                        let station = self.stations[s].key.clone();
                        self.logged.push(rule_log::What::ChainCut {
                            rule: rule.clone(),
                            station: station.clone(),
                        });
                        outputs.push(Output::Event(Event::RuleChainCut { rule, station }));
                        continue;
                    }
                    self.chain = cause.next();
                    self.playback.cause = self.chain;
                    outputs.extend(self.fire(rule, s));
                    self.chain = playback::Cause::default();
                    self.playback.cause = playback::Cause::default();
                }
            }
        }
        outputs
    }

    /// Records where the sessions noted are in their items in their owners' progress, and keeps it with the step.
    fn keep_notes(&mut self) {
        for note in self.playback.take_notes() {
            if self.progresses.finishes(
                &note.owner,
                note.item,
                note.position_ms,
                note.duration_ms,
                note.left,
                note.ended,
                note.from_ms,
            ) {
                self.history.finished(&note.owner, note.item);
            }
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
    }

    /// Gives the recorder of history the sessions as they are after the step, and keeps what it writes with the step:
    /// for each, its owner, what started it, the station it plays for and whether its owner keeps history; and for an
    /// item first heard, what its totals count to (ADR 0017): the nearest container its source describes as an artist,
    /// and the first series, in the order of the keys, whose list has it.
    fn record_history(&mut self) {
        let now = self.clock.now();
        let seen: Vec<history::Seen<'_>> = (self.playback.sessions())
            .map(|(output, session)| {
                let station = match &session.whose.origin {
                    SessionOrigin::Station { station, .. }
                    | SessionOrigin::Scene { station, .. }
                    | SessionOrigin::Call { station, .. } => Some(station),
                    _ => (self.stations.iter())
                        .find(|known| known.output == *output)
                        .map(|known| &known.key),
                };
                let origin = match &session.whose.origin {
                    _ if session.by_itself => history::Origin::Queue,
                    SessionOrigin::Station { .. } => history::Origin::Device,
                    SessionOrigin::User { .. }
                    | SessionOrigin::Scene { .. }
                    | SessionOrigin::Call { .. } => history::Origin::Remote,
                    SessionOrigin::Rule { rule } => history::Origin::Rule(rule.clone()),
                };
                history::Seen {
                    output,
                    session: session.started,
                    item: session.item(),
                    title: session.title(),
                    owner: &session.whose.owner,
                    station,
                    origin,
                    heard: session.state() == SessionState::Playing,
                    recorded: (self.profiles.get(&session.whose.owner))
                        .is_some_and(|profile| profile.history),
                }
            })
            .collect();
        let (identifiers, clock) = (&mut self.identifiers, &self.clock);
        let (playback, series) = (&self.playback, &self.series);
        let writes = self.history.settle(
            now.as_ref(),
            &seen,
            || identifiers.make(RecordKind::Session, clock.now().map(|now| now.unix_ms)),
            |item| history::Keys {
                artist: (playback.ancestors(item).into_iter()).find(|container| {
                    (playback.item(*container)).and_then(|known| known.item_type)
                        == Some(ItemType::Artist)
                }),
                series: (series.keys())
                    .find(|key| {
                        series
                            .playable(key)
                            .is_some_and(|entries| entries.contains(&item))
                    })
                    .cloned(),
            },
        );
        self.pending.extend(writes);
    }

    /// The interaction records of what the step's presses did, for the profiles whose statistics are kept (ADR 0017,
    /// F-STAT-2): one effect for the host's buffer, and nothing for a profile whose statistics are off. A profile not
    /// named among those with a history is named in the step's batch, so that the host folds its records.
    fn record_interactions(&mut self) -> Option<Output> {
        let interacted = core::mem::take(&mut self.interacted);
        let now = self.clock.now();
        let mut writes = Vec::new();
        for (profile, did) in interacted {
            if !self.keeps_statistics(&profile) {
                continue;
            }
            let named = self.history.name(&profile);
            self.pending.extend(named);
            let date = now.as_ref().map(|now| now.date);
            writes.push(history::interacted(&profile, now.as_ref(), date, did));
        }
        (!writes.is_empty()).then_some(Output::Effect(Effect::StoreSoon { writes }))
    }

    /// Whether the interactions of `profile` are recorded for its statistics: those of a profile of the household, or of
    /// a private one active on a station, whose statistics are kept.
    fn keeps_statistics(&self, profile: &ConfigKey) -> bool {
        let private = (self.stations.iter())
            .filter_map(|station| station.private.as_ref())
            .find(|private| private.key == *profile);
        (self.profiles.get(profile).or(private)).is_some_and(|known| known.statistics)
    }

    /// The inactivity of a station starts again when its output plays nothing any more, so that what played before
    /// does not count towards what plays next (D100).
    fn forget_quiet(&mut self, lived: &[playback::Lived]) {
        for lived in lived {
            if lived.event != rules::PlaybackEvent::Started
                && self.playback.session(&lived.output).is_none()
            {
                for s in self.stations_on(&lived.output) {
                    self.stations[s].touched();
                }
            }
        }
    }

    /// The rules the occurrence sets off, by their indexes, each with a station it fires on: one it binds, whose
    /// active profile it binds, and where its condition holds.
    fn set_off(&self, occurrence: &Occurrence) -> Vec<(usize, usize)> {
        use rules::Trigger;
        let stations: Vec<usize> = match occurrence {
            Occurrence::Scheduled(_) | Occurrence::Called(_) => (0..self.stations.len()).collect(),
            Occurrence::Inactive { s, .. }
            | Occurrence::Pressed { s, .. }
            | Occurrence::Switched { s, .. }
            | Occurrence::TimedOut { s, .. } => vec![*s],
            Occurrence::Lived(lived) => self.stations_on(&lived.output),
        };
        let mut found = Vec::new();
        for (index, rule) in self.rules.triggered() {
            let fires = match (occurrence, &rule.trigger) {
                (Occurrence::Scheduled(at), Some(Trigger::Time { .. })) => *at == index,
                (Occurrence::Inactive { rule, .. }, Some(Trigger::Inactivity { .. })) => {
                    *rule == index
                }
                (
                    Occurrence::Pressed {
                        screen, placement, ..
                    },
                    Some(Trigger::Press {
                        screen: on,
                        placement: at,
                    }),
                ) => screen == on && placement == at,
                (Occurrence::Switched { profile, .. }, Some(Trigger::ProfileSwitched { to })) => {
                    to.as_ref().is_none_or(|to| to == profile)
                }
                (Occurrence::Lived(lived), Some(Trigger::Playback { event, filter })) => {
                    lived.event == *event && self.selected(filter, lived.item)
                }
                (Occurrence::TimedOut { timer, .. }, Some(Trigger::Timer(name))) => timer == name,
                (Occurrence::Called(hook), Some(Trigger::Webhook(name))) => hook == name,
                _ => false,
            };
            if !fires {
                continue;
            }
            for &s in &stations {
                let facts = self.facts(s, &self.stations[s].active);
                if rule.binds(&facts)
                    && (rule.condition.as_ref()).is_none_or(|condition| condition.holds(&facts))
                {
                    found.push((index, s));
                }
            }
        }
        found
    }

    /// Whether the item filter selects `item`, as the node knows it (D95, D99).
    fn selected(&self, filter: &rules::ItemFilter, item: ItemId) -> bool {
        let ancestors = self.playback.ancestors(item);
        filter.selects(&rules::Played {
            item,
            item_type: self.playback.item(item).and_then(|known| known.item_type),
            ancestors: &ancestors,
            through: self.playback.through(item),
        })
    }

    /// The rule at `rule` fires on the station `s`: its actions run there, in order (D101).
    fn fire(&mut self, rule: usize, s: usize) -> Vec<Output> {
        let Some(rule) = self.rules.get(rule) else {
            return Vec::new();
        };
        let actions = rule.actions.clone();
        // What the rule plays belongs to the profile it is written for; else to the station's active profile where a
        // person's press on a key of a station set the chain off, by the press, a switch of profile it made or what it
        // played or stopped; and else to the household's (F-SES-9, ADR 0043).
        let owner = match &rule.scope {
            rules::Scope::Profile(profile) => rules::PlayFor::Profile(profile.clone()),
            _ if self.chain.pressed => rules::PlayFor::Active,
            _ => rules::PlayFor::Household,
        };
        let (rule, station) = (rule.key.clone(), self.stations[s].key.clone());
        let mut outputs = vec![Output::Event(Event::RuleFired {
            rule: rule.clone(),
            station: station.clone(),
        })];
        self.logged.push(rule_log::What::Fired {
            rule: rule.clone(),
            station: station.clone(),
        });
        self.asked.clear();
        for action in &actions {
            let (scene, steps, done) = match action {
                // A scene's steps run one by one, as the rule's actions do, and are one entry of the log (D128, D130).
                rules::Action::Scene { scene, steps } => {
                    let mut done = Vec::new();
                    let steps = (steps.iter())
                        .map(|step| {
                            let acted = self.rule_act(s, &rule, &owner, step);
                            let outcome = action_outcome(step, &acted);
                            done.extend(acted);
                            rule_log::Step {
                                action: step.name().into(),
                                outcome,
                            }
                        })
                        .collect();
                    (Some(scene.clone()), steps, done)
                }
                _ => (None, Vec::new(), self.rule_act(s, &rule, &owner, action)),
            };
            // A scene is refused if every step was, held if a step was, and done otherwise; its steps say which.
            let outcome = match scene {
                Some(_) => scene_outcome(&steps),
                None => action_outcome(action, &done),
            };
            self.logged.push(rule_log::What::Acted {
                rule: rule.clone(),
                station: station.clone(),
                action: action.name().into(),
                outcome,
                scene,
                steps,
            });
            outputs.extend(done);
        }
        outputs
    }

    /// Notes in the rule log what a press on a station asked for that a rule restricted: an item a rule denies, and a
    /// volume key refused or held at a rule's ceiling (D104). What a rule's own action met is noted with the action.
    /// Each also goes to the interaction records of the station's active profile, with a press that asked for a profile
    /// with a PIN while wrong PINs locked the switching to it (ADR 0017).
    fn log_restricted(&mut self, events: &[Output]) {
        for event in events {
            if let Output::Event(Event::ProfileSwitchRefused {
                station,
                why: SwitchRefusal::Locked,
                surface: Some(_),
                ..
            }) = event
                && let Some(s) = self.station(station)
            {
                let did = history::Did::SwitchRefused {
                    station: station.clone(),
                };
                self.interacted.push((self.stations[s].active.clone(), did));
                continue;
            }
            let (surface, rule, command) = match event {
                Output::Event(Event::PlayRefused {
                    surface: Some(surface),
                    item,
                    reason: Refusal::Restricted { rule, .. },
                }) => (surface, rule, rule_log::Command::Play { item: *item }),
                Output::Event(Event::VolumeRefused {
                    surface: Some(surface),
                    reason: VolumeRefusal::Ceiling,
                    rule: Some(rule),
                    ..
                }) => (surface, rule, rule_log::Command::Volume { to: None }),
                Output::Event(Event::VolumeCapped {
                    surface: Some(surface),
                    ceiling,
                    rule: Some(rule),
                    ..
                }) => (
                    surface,
                    rule,
                    rule_log::Command::Volume { to: Some(*ceiling) },
                ),
                Output::Event(Event::ExploreRefused {
                    surface,
                    node,
                    rule,
                    ..
                }) => (
                    surface,
                    rule,
                    rule_log::Command::Explore {
                        node: alloc::string::ToString::to_string(node),
                    },
                ),
                Output::Event(Event::ResumeRefused {
                    surface: Some(surface),
                    output,
                    rule,
                    ..
                }) => (
                    surface,
                    rule,
                    rule_log::Command::Resume {
                        output: alloc::string::ToString::to_string(output),
                    },
                ),
                Output::Event(Event::ScreenRefused {
                    surface,
                    screen,
                    rule,
                    ..
                }) => (
                    surface,
                    rule,
                    rule_log::Command::Open {
                        screen: alloc::string::ToString::to_string(screen),
                    },
                ),
                _ => continue,
            };
            if let Some(s) = self.station_of(*surface) {
                let asked = match &command {
                    rule_log::Command::Play { .. } => history::Asked::Play,
                    rule_log::Command::Volume { .. } => history::Asked::Volume,
                    rule_log::Command::Explore { .. } => history::Asked::Explore,
                    rule_log::Command::Open { .. } => history::Asked::Open,
                    rule_log::Command::Resume { .. } => history::Asked::Resume,
                };
                let did = history::Did::Blocked {
                    station: self.stations[s].key.clone(),
                    rule: rule.clone(),
                    asked,
                };
                self.interacted.push((self.stations[s].active.clone(), did));
                self.logged.push(rule_log::What::Restricted {
                    rule: rule.clone(),
                    station: self.stations[s].key.clone(),
                    command,
                });
            }
        }
    }

    /// A rule's action on the station `s`, for its active profile, through the command gate as a press's (D101): a
    /// ceiling holds the volume, and what a rule denies does not play. What it plays belongs to `owner`, as what set
    /// the rule off and the profile it is written for say, unless the action names another (F-SES-9, ADR 0043).
    fn rule_act(
        &mut self,
        s: usize,
        rule: &ConfigKey,
        owner: &rules::PlayFor,
        action: &rules::Action,
    ) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        match action {
            rules::Action::VolumeSet(percent) => self.volumes.set(None, &output, *percent),
            rules::Action::VolumeStep(by) => self.volumes.step(None, &output, *by),
            // An item whose source does not let it play by itself at a set time is refused to a chain of rules that
            // the clock set off, as far as the node knows the item's policy now (ADR 0015, D204). The chain is known
            // through what its requests start and stop on the outputs, as their sessions carry it.
            rules::Action::Play { item, .. } if self.chain.clock && self.no_alarm(*item) => {
                vec![Output::Event(Event::PlayRefused {
                    surface: None,
                    item: *item,
                    reason: Refusal::NoAlarm { rule: rule.clone() },
                })]
            }
            rules::Action::Play { item, profile } => {
                let active = self.stations[s].active.clone();
                let owner = match profile.as_ref().unwrap_or(owner) {
                    rules::PlayFor::Profile(profile) => profile.clone(),
                    rules::PlayFor::Active => active.clone(),
                    rules::PlayFor::Household => self.household.clone(),
                };
                // A private profile owns what a rule plays only while it is active on the station, whether the rule
                // is written for it or plays for the active profile: an action before this one may have switched the
                // station. The household's profile owns what a rule that names no profile plays where no press set it
                // off, on every station, active there or not, so it is left out even where it is private: what plays
                // for it is masked as any private owner's session is.
                let private = |profile: &ConfigKey| {
                    *profile != self.household
                        && self
                            .profiles
                            .get(profile)
                            .is_some_and(|known| known.private)
                };
                if owner != active && private(&owner) {
                    return vec![Output::Event(Event::PlayRefused {
                        surface: None,
                        item: *item,
                        reason: Refusal::OwnerNotActive,
                    })];
                }
                // An item the output already plays for the owner goes on from where it is, as after a press.
                let output = self.stations[s].output.clone();
                let start_ms = (self.playback.here(&output, *item, &owner))
                    .unwrap_or_else(|| self.start_of(s, &owner, *item, None, None));
                // The session is the rule's and belongs to its owner, while the rules that bind it are those of the
                // profile active on the station: that profile's limits and counts decide whether it starts, and
                // what it plays counts for the owner.
                let origin = SessionOrigin::Rule { rule: rule.clone() };
                let whose = Whose::new(owner, origin);
                self.play(s, None, *item, None, &active, whose, start_ms, None)
            }
            rules::Action::SwitchProfile(profile) => {
                self.switch_profile(s, profile.clone(), Switch::Rule)
            }
            rules::Action::Command(command) => self.command(s, Some(rule), command),
            // A scene is run step by step by the rule that fires (`fire`); one that is a step of none does nothing.
            rules::Action::Scene { steps, .. } => (steps.clone().iter())
                .flat_map(|step| self.rule_act(s, rule, owner, step))
                .collect(),
            rules::Action::StartMode { mode, end } => self.start_mode(s, mode.clone(), *end),
            rules::Action::StopMode(only) => self.stop_mode(s, only.as_ref(), ModeEnding::Stopped),
        }
    }

    /// A one-off action on the station `s` that a press or the rule `rule` asked for (D101, D126).
    fn command(&mut self, s: usize, rule: Option<&ConfigKey>, command: &Command) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let station = self.stations[s].key.clone();
        match command {
            // Only a press says it, which `press` does: it answers the profile at the surface.
            Command::SayLeft(_) => Vec::new(),
            // The stop of a rule of inactivity is a sleep timer, which a call that ends its fade lets count again.
            Command::Stop {
                after: None,
                fade_ms,
                ..
            } => {
                let sleep =
                    (rule.filter(|rule| self.of_inactivity(rule))).map(|rule| Sleep::Inactive {
                        station,
                        rule: rule.clone(),
                    });
                self.stop_fading(output, *fade_ms, true, sleep)
            }
            // Stopping later is a timer that stops what plays when it runs out (D127), which a press may start again
            // (D134).
            Command::Stop {
                after: Some((timer, after_ms)),
                fade_ms,
                from_press,
            } => {
                let stop = timer::Stopping {
                    fade_ms: *fade_ms,
                    again_ms: if *from_press { *after_ms } else { 0 },
                };
                self.start_timer(&station, timer, *after_ms, Some(stop))
            }
            Command::StartTimer { timer, after_ms } => {
                self.start_timer(&station, timer, *after_ms, None)
            }
            // A rule that fires on several stations at once sends its requests once, as on the first of them.
            Command::Request(request) => {
                let first = match rule {
                    Some(rule) => {
                        let asked = self.asked.entry(request.clone()).or_default();
                        *asked = asked.saturating_add(1);
                        let key = (rule.clone(), request.clone(), *asked);
                        self.requested.insert(key)
                    }
                    None => true,
                };
                match first {
                    true => vec![Output::Effect(Effect::SendRequest {
                        rule: rule.cloned(),
                        station,
                        request: request.clone(),
                    })],
                    false => Vec::new(),
                }
            }
            Command::CancelTimer(timer) => match self.timers.cancel(&station, timer) {
                Some(write) => {
                    self.keep(write);
                    vec![Output::Event(Event::TimerCancelled {
                        station,
                        timer: timer.clone(),
                    })]
                }
                None => Vec::new(),
            },
        }
    }

    /// Asks the store to keep this write with the others of the step.
    fn keep(&mut self, write: storage::Write) {
        self.pending.push(write);
    }

    /// Starts the timer `timer` of `station`, or starts it again, to run out `after_ms` from now, and then to stop what
    /// plays on the station if `stop` says so, and how. Without a clock it does not start, and says so.
    fn start_timer(
        &mut self,
        station: &ConfigKey,
        timer: &ConfigKey,
        after_ms: u32,
        stop: Option<timer::Stopping>,
    ) -> Vec<Output> {
        match self.clock.now() {
            Some(now) => {
                let deadline_ms = now.unix_ms.saturating_add(u64::from(after_ms));
                let write = self.timers.start(station, timer, deadline_ms, stop);
                self.keep(write);
                vec![Output::Event(Event::TimerStarted {
                    station: station.clone(),
                    timer: timer.clone(),
                    deadline_ms,
                })]
            }
            None => vec![Output::Event(Event::TimerNotStarted {
                station: station.clone(),
                timer: timer.clone(),
            })],
        }
    }

    /// Whether `rule` is a rule of inactivity.
    fn of_inactivity(&self, rule: &ConfigKey) -> bool {
        (self.rules.triggered()).any(|(_, triggered)| {
            triggered.key == *rule
                && matches!(triggered.trigger, Some(rules::Trigger::Inactivity { .. }))
        })
    }

    /// Stops what plays on `output`, fading it out over `fade_ms` first where that is above 0, something plays and its
    /// volume is known (D133); at once otherwise.
    /// A press ends the fade if it `yields` to one; `sleep` is the sleep timer whose stop it is, if it is one's, which a
    /// fade already going on takes as its own too.
    fn stop_fading(
        &mut self,
        output: ConfigKey,
        fade_ms: u32,
        yields: bool,
        sleep: Option<Sleep>,
    ) -> Vec<Output> {
        if fade_ms > 0
            && self.playback.sounding(&output)
            && let Ok(outputs) = self.volumes.fade(&output, fade_ms, yields, sleep)
        {
            return outputs;
        }
        self.playback.stop(output)
    }

    /// The station `s` is acted on by a call of the API, which is nobody at its devices: a timer that every press starts
    /// again and the count of the triggers of inactivity go on as they were, so that a call does not put off a sleep
    /// timer that counts (F-RULE-2). A fade of its output that yields to a press ends, as whoever called wants what
    /// plays now; if it was the stop of a sleep timer that counts from the last press, a rule of inactivity or a timer
    /// of `playback.stop` with `from: last-press` that ran out, that one counts again from the call, so that what plays
    /// stops again after its time; so does each sleep timer whose stop came while that fade, its own or another's,
    /// went on.
    fn called(&mut self, s: usize) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let (mut outputs, sleeps) = self.volumes.yielded(&output);
        for sleep in sleeps {
            match sleep {
                Sleep::Inactive { station, rule } => {
                    if let Some(s) = self.station(&station) {
                        let station = &mut self.stations[s];
                        station.quiet_fired.remove(&rule);
                        station.quiet_since_call.insert(rule, 0);
                    }
                }
                // A timer that started again meanwhile counts as it was started.
                Sleep::Timer {
                    station,
                    timer,
                    stop,
                } if !self.timers.runs(&station, &timer) => {
                    outputs.extend(self.start_timer(&station, &timer, stop.again_ms, Some(stop)));
                }
                Sleep::Timer { .. } => {}
            }
        }
        outputs
    }

    /// A key of `surface` went down: the fade of its station's output ends, and the timers that a press starts again
    /// start again (D133, D134), whatever the press then does, a refused one too.
    fn pressing(&mut self, surface: SurfaceId) -> Vec<Output> {
        match self.station_of(surface) {
            Some(s) => self.pressing_at(s),
            None => Vec::new(),
        }
    }

    /// The station `s` is acted on as at a press of one of its keys: the fade of its output that yields to a press
    /// ends, and the timers that a press starts again start again.
    fn pressing_at(&mut self, s: usize) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        let station = self.stations[s].key.clone();
        let mut outputs = Vec::new();
        if let Some(now) = self.clock.now() {
            for (timer, deadline_ms, write) in self.timers.pressed(&station, now.unix_ms) {
                self.keep(write);
                outputs.push(Output::Event(Event::TimerStarted {
                    station: station.clone(),
                    timer,
                    deadline_ms,
                }));
            }
        }
        outputs.extend(self.volumes.pressed(&output));
        outputs
    }

    /// A fade whose output no longer plays is over, before its time or after the stop it asked for: the output gets its
    /// volume back (D133).
    fn settle_fades(&mut self) -> Vec<Output> {
        let over: Vec<ConfigKey> = (self.stations.iter())
            .map(|station| station.output.clone())
            .filter(|output| self.volumes.fades(output) && !self.playback.sounding(output))
            .collect();
        (over.iter())
            .flat_map(|output| self.volumes.end_fade(output))
            .collect()
    }

    /// The overruns of the rules' `play: deny` on each station (D132): when one with an overrun starts to deny what
    /// plays, that goes on for the overrun and then fades out and stops, and so does whatever it denies that plays
    /// there later while it holds. An overrun is forgotten once its rule no longer holds on the station. Without a
    /// clock nothing is timed.
    fn settle_overruns(&mut self, denials: &[rules::PlayDenials]) -> Vec<Output> {
        let Some(now) = self.clock.now() else {
            return Vec::new();
        };
        let mut outputs = Vec::new();
        for (s, denials) in denials.iter().enumerate() {
            let station = self.stations[s].key.clone();
            let output = self.stations[s].output.clone();
            let playing = (self.playback.session(&output))
                .filter(|_| self.playback.sounding(&output))
                .map(|session| session.item());
            let ancestors = playing.map(|item| self.playback.ancestors(item));
            let played = playing
                .zip(ancestors.as_deref())
                .map(|(item, ancestors)| rules::Played {
                    item,
                    item_type: self.playback.item(item).and_then(|known| known.item_type),
                    ancestors,
                    through: self.playback.through(item),
                });
            let holding: Vec<(ConfigKey, rules::Overrun, bool)> = (denials
                .overruns(played.as_ref()))
            .map(|(rule, overrun, denies)| (rule.clone(), overrun, denies))
            .collect();
            for rule in self.timers.overrunning(&station) {
                if !holding.iter().any(|(holds, ..)| *holds == rule)
                    && let Some(write) = self.timers.end_overrun(&station, &rule)
                {
                    self.keep(write);
                }
            }
            for (rule, overrun, denies) in holding {
                if !denies {
                    continue;
                }
                let deadline_ms = match self.timers.overrun(&station, &rule) {
                    Some(deadline_ms) => deadline_ms,
                    None => {
                        let deadline_ms = now.unix_ms.saturating_add(u64::from(overrun.after_ms));
                        let write = self.timers.start_overrun(&station, &rule, deadline_ms);
                        self.keep(write);
                        outputs.push(Output::Event(Event::OverrunStarted {
                            station: station.clone(),
                            rule: rule.clone(),
                            deadline_ms,
                        }));
                        deadline_ms
                    }
                };
                if now.unix_ms >= deadline_ms && !self.volumes.fades(&output) {
                    // The rules' log of the step is written already: this goes after it.
                    let what = rule_log::What::OverrunOver {
                        rule: rule.clone(),
                        station: station.clone(),
                    };
                    self.pending
                        .extend(rule_log::append(Some(&now), vec![what]));
                    outputs.push(Output::Event(Event::OverrunOver {
                        station: station.clone(),
                        rule: rule.clone(),
                    }));
                    // A press does not end the fade of a limit: pressing would keep what it denies playing.
                    outputs.extend(self.stop_fading(output.clone(), overrun.fade_ms, false, None));
                    break;
                }
            }
        }
        outputs
    }
}

/// What became of a scene a rule ran, from its steps: refused as the first step if every step was, held as the first
/// held step if one was, done otherwise.
fn scene_outcome(steps: &[rule_log::Step]) -> rule_log::Outcome {
    let refused =
        |step: &&rule_log::Step| matches!(step.outcome, rule_log::Outcome::Refused { .. });
    let held = |step: &&rule_log::Step| matches!(step.outcome, rule_log::Outcome::Held { .. });
    match steps.first() {
        Some(first) if steps.iter().all(|step| refused(&step)) => first.outcome.clone(),
        _ => (steps.iter().find(held)).map_or(rule_log::Outcome::Done, |step| step.outcome.clone()),
    }
}

/// What became of a rule's action, by what it led to (D104): a cancel of a timer that does not run does nothing and says
/// nothing, and is refused.
fn action_outcome(action: &rules::Action, outputs: &[Output]) -> rule_log::Outcome {
    match action {
        rules::Action::Command(Command::CancelTimer(_)) | rules::Action::StopMode(_)
            if outputs.is_empty() =>
        {
            rule_log::Outcome::Refused {
                reason: rule_log::Reason::NotRunning,
                rule: None,
            }
        }
        _ => outcome(outputs),
    }
}

/// What became of an action, by what it led to (D104).
fn outcome(outputs: &[Output]) -> rule_log::Outcome {
    use rule_log::{Outcome, Reason};
    for output in outputs {
        let Output::Event(event) = output else {
            continue;
        };
        match event {
            Event::PlayRefused { reason, .. } => {
                let (reason, rule) = match reason {
                    Refusal::Restricted { rule, .. } => (Reason::Restricted, Some(rule.clone())),
                    Refusal::UnknownItem => (Reason::UnknownItem, None),
                    Refusal::OutputUnavailable { .. } => (Reason::OutputUnavailable, None),
                    Refusal::NotPlayable(_) => (Reason::NotPlayable, None),
                    Refusal::Offline => (Reason::Offline, None),
                    Refusal::AuthorisationNeeded { .. } => (Reason::AuthorisationNeeded, None),
                    // The item's policy refuses it, not a rule: the entry names the rule that fired.
                    Refusal::NoAlarm { .. } => (Reason::NoAlarm, None),
                    Refusal::AccountBusy { .. } => (Reason::AccountBusy, None),
                    Refusal::OwnerNotActive => (Reason::OwnerNotActive, None),
                };
                return Outcome::Refused { reason, rule };
            }
            Event::VolumeRefused { reason, rule, .. } => {
                let reason = match reason {
                    VolumeRefusal::Unknown => Reason::VolumeUnknown,
                    VolumeRefusal::Ceiling => Reason::AtCeiling,
                    VolumeRefusal::Silent => Reason::Silent,
                    VolumeRefusal::OutputUnavailable => Reason::OutputUnavailable,
                };
                let rule = rule.clone();
                return Outcome::Refused { reason, rule };
            }
            Event::VolumeCapped { ceiling, rule, .. } => {
                let (to, rule) = (*ceiling, rule.clone());
                return Outcome::Held { to, rule };
            }
            Event::TimerNotStarted { .. } | Event::ModeNotStarted { .. } => {
                let reason = Reason::NoClock;
                return Outcome::Refused { reason, rule: None };
            }
            Event::ProfileSwitchRefused { why, .. } => {
                let reason = match why {
                    SwitchRefusal::Unselectable => Reason::Unselectable,
                    SwitchRefusal::Locked => Reason::Locked,
                };
                return Outcome::Refused { reason, rule: None };
            }
            _ => {}
        }
    }
    rule_log::Outcome::Done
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

/// What `core.next` says, as one of its words; `container` for a value that is none of them.
/// Whether `outputs` ask an output to play `item`: a press that was refused, or that only went on with what was paused,
/// does not.
fn asked_to_play(outputs: &[Output], item: ItemId) -> bool {
    (outputs.iter()).any(|output| {
        matches!(output, Output::Event(Event::PlayRequested { item: asked, .. }) if *asked == item)
    })
}

fn next_word(value: Option<&Value>) -> &'static str {
    match value {
        Some(Value::Text(word)) => (NEXTS.into_iter())
            .find(|next| next == word)
            .unwrap_or(CONTAINER),
        _ => CONTAINER,
    }
}

/// The context of the behaviours of an item for `profile` under the station's mode `mode`, where it was pressed: a
/// placement of a library screen gives the screen's and the placement's rungs; an entry of a list gives none.
fn context<'a>(
    mode: Option<&'a ConfigKey>,
    profile: &'a ConfigKey,
    item: &Item,
    from: Option<&'a Origin>,
) -> Context<'a> {
    let screen = from.and_then(|from| from.screen.library());
    Context {
        mode,
        profile: Some(profile),
        item_type: item.item_type,
        screen,
        placement: from
            .filter(|_| screen.is_some())
            .map(|from| &from.placement),
        item: Some(item.id),
    }
}

/// The key of the record of a station's wrong PINs and lock in [`PIN`].
fn lockout_key(station: &ConfigKey) -> String {
    format!("{LOCKOUT}/{station}")
}

/// "Back" first, for the switcher and the digits of a PIN, whatever the household's template has: its slot of "back"
/// may not be on a small grid, and these screens must not hold a surface that cannot leave them without a PIN (found
/// by the review of A3).
/// What `unlock` makes of a series for a profile on a station (D155): its entries that can be played, in its order;
/// the place of the last one it lets play; and those a `play: deny` keeps from the profile, which it passes over.
struct Unlock {
    entries: Vec<ItemId>,
    open: usize,
    denied: BTreeSet<ItemId>,
}

fn back_placement() -> Placement {
    Placement {
        key: "back".parse().expect("a valid key"),
        order: 0,
        label: String::new(),
        icon: None,
        target: Some(Target::Action(Action::Back)),
        gestures: Default::default(),
    }
}

/// The menu of an item, under the item's name: "what's this?", which says the name, and "pin" (F-EXP-6, D170), with
/// the template of the profile. The keys are drawn by their signs alone, which need no language.
fn menu_screen(name: &str, slots: &[Slot]) -> Screen {
    let key = |key: &str, order: i32, action: Action| Placement {
        key: key.parse().expect("a valid key"),
        order,
        label: String::new(),
        icon: None,
        target: Some(Target::Action(action)),
        gestures: Default::default(),
    };
    let placements = [
        back_placement(),
        key("name", 1, Action::ItemName),
        key("pin", 2, Action::ItemPin),
    ];
    Screen::new("menu".parse().expect("a valid key"), name, placements)
        .expect("the keys of a menu are distinct")
        .with_slots(slots.iter().cloned())
}

/// The screens of the library an item may be pinned to, each a key named as its screen that pins the item there,
/// under the item's name (F-EXP-6).
fn pin_to_screen(name: &str, screens: &[ConfigKey], slots: &[Slot]) -> Screen {
    let keys = screens.iter().enumerate().map(|(order, screen)| Placement {
        key: format!("screen-{order}").parse().expect("a valid key"),
        order: order as i32 + 1,
        label: String::new(),
        icon: Some(Icon::Emoji("📌".into())),
        target: Some(Target::PinTo(screen.clone())),
        gestures: Default::default(),
    });
    let placements = [back_placement()].into_iter().chain(keys);
    Screen::new("pin-to".parse().expect("a valid key"), name, placements)
        .expect("the keys of the screens to pin to are distinct")
        .with_slots(slots.iter().cloned())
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
        gestures: Default::default(),
    });
    let placements = [back_placement()].into_iter().chain(keys);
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
        gestures: Default::default(),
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
            gestures: Default::default(),
        });
    let placements = [back_placement()]
        .into_iter()
        .chain([progress])
        .chain(digits);
    Screen::new(
        "pin".parse().expect("a valid key"),
        profile.name.clone(),
        placements,
    )
    .expect("the keys of a PIN's screen are distinct")
    .with_slots(slots.iter().cloned())
}

/// The counters the rules keep.
fn counters_of(rules: &rules::Rules) -> Vec<counter::Counter> {
    (rules.iter())
        .filter_map(|rule| rule.counter.clone())
        .collect()
}

/// The collections the core keeps across a restart: the host reads each one whole when the core is created and gives
/// it with [`Input::Restored`]. Journals are not read at the start; history is read where it is shown.
pub const RESTORED: &[&str] = &[
    PIN,
    schedule::COLLECTION,
    timer::COLLECTION,
    timer::OVERRUNS,
    mode::COLLECTION,
    favourite::COLLECTION,
    progress::COLLECTION,
    series::COLLECTION,
    time::COLLECTION,
    counter::COLLECTION,
    identifiers::COLLECTION,
    history::PROFILES,
];

/// The collection of what wrong PINs did: a record `lockout/<station>` for each station, the count of wrong PINs in a
/// row on it and the time the lock they set still has, in milliseconds, as `2:` or `0:300000`. A record `lockout`
/// alone, as a node kept it while it ran one station, is read as the first station's once and taken away.
const PIN: &str = "pin";
const LOCKOUT: &str = "lockout";

/// Every profile of the household, by key, and the key of the household's profile: `profiles`, with the profiles the
/// stations offer that are not among them, and the household's profile. That is the one `named` if it is among them;
/// otherwise the profile keyed [`profile::HOUSEHOLD`], as its key says, whether `profiles` has it or a station offers
/// it, and without one the one the core makes ([`Profile::household`]). A profile of `profiles` keeps its place over
/// one a station offers with the same key.
fn household_profiles(
    mut profiles: BTreeMap<ConfigKey, Profile>,
    named: Option<ConfigKey>,
    stations: &[StationSetup],
) -> (BTreeMap<ConfigKey, Profile>, ConfigKey) {
    for profile in stations
        .iter()
        .flat_map(|station| station.profiles.selectable())
    {
        (profiles.entry(profile.key.clone())).or_insert_with(|| profile.clone());
    }
    let household = match named.filter(|named| profiles.contains_key(named)) {
        Some(named) => named,
        None => {
            // It keeps no history and no statistics, also where the household keeps them (ADR 0014): what plays for
            // nobody in particular is nobody's to look back on.
            let made = Profile::household();
            let key = made.key.clone();
            profiles.entry(key.clone()).or_insert(made);
            key
        }
    };
    (profiles, household)
}

/// The screens as `profile` sees them: those attached to it, with the slots of its template, without the placements
/// it hides and those of items hidden for it (`core.hidden`, F-SRC-6).
fn shown(
    screens: &BTreeMap<ConfigKey, Screen>,
    behaviours: &Behaviours,
    profile: &Profile,
    mode: Option<&ConfigKey>,
) -> BTreeMap<ConfigKey, Screen> {
    let hidden = |screen: &ConfigKey, placement: &Placement| {
        placement.item().is_some_and(|item| {
            let context = Context {
                profile: Some(&profile.key),
                item_type: None,
                screen: Some(screen),
                placement: Some(&placement.key),
                item: Some(item),
                mode,
            };
            behaviours.value(HIDDEN, &context) == Some(&Value::Boolean(true))
        })
    };
    profile.screens.of(screens, hidden)
}

/// The screens a station shows to `profile` under the active mode `mode`, and their home (D157): the profile's own, or
/// the mode's screens, the first of them home, with the profile's slots and without what it hides, as if they were
/// the screens attached to it. A placement that opens a screen of neither is left out, so its key stays dark.
fn seen(
    screens: &BTreeMap<ConfigKey, Screen>,
    behaviours: &Behaviours,
    profile: &Profile,
    mode: Option<&mode::Mode>,
) -> (BTreeMap<ConfigKey, Screen>, ConfigKey) {
    let key = mode.map(|mode| &mode.key);
    match mode.and_then(|mode| Some((mode, mode.screens.first()?))) {
        None => (
            shown(screens, behaviours, profile, key),
            profile.home.clone(),
        ),
        Some((mode, home)) => {
            let mut within = profile.clone();
            within.screens.attached = Some(mode.screens.iter().cloned().collect());
            (shown(screens, behaviours, &within, key), home.clone())
        }
    }
}

/// The modes by their keys.
fn by_mode(modes: Vec<mode::Mode>) -> BTreeMap<ConfigKey, mode::Mode> {
    (modes.into_iter())
        .map(|mode| (mode.key.clone(), mode))
        .collect()
}

/// The items of the setup with the collections, each an item of its own.
fn with_collections(
    mut items: Vec<Item>,
    collections: &[collection::CollectionSetup],
) -> Vec<Item> {
    items.extend(collections.iter().map(collection::CollectionSetup::item));
    items
}

/// The trees of the configuration by their keys.
fn by_key(trees: Vec<tree::TreeSetup>) -> BTreeMap<ConfigKey, tree::TreeSetup> {
    (trees.into_iter())
        .map(|tree| (tree.key.clone(), tree))
        .collect()
}

/// The collections by their identifiers as items.
fn by_item(
    collections: Vec<collection::CollectionSetup>,
) -> BTreeMap<ItemId, collection::CollectionSetup> {
    (collections.into_iter())
        .map(|setup| (collection::id(&setup.key), setup))
        .collect()
}

/// What a long press does on a key that binds none of its own (`core.gesture.long-press`).
enum LongPress {
    AsAPress,
    Nothing,
    SpeakName,
}

/// Why a key of a station would not run a step of a scene, which [`Input::RunScene`] refuses before any step runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotForAKey {
    /// The step starts or stops a mode, which a press does not.
    Mode,
    /// The step switches the profile before the last step, and every step of a press acts for one profile.
    SwitchBeforeLast,
    /// The step switches to a profile that asks for its PIN on a device (F-PRF-4), where nobody enters it.
    Pin,
    /// The step switches the profile, and the station's active profile keeps its devices from switching away from it
    /// (F-PRF-3).
    Held,
    /// The step plays for a profile that its `play` names, and a press plays for the station's active profile
    /// (ADR 0043).
    PlaysFor,
}

/// What the API asks of playback and scenes on its own (F-ACT-5, F-ACT-12): the volume of an output and a scene run on
/// a station, each checked as a key of the station is, for the station's active profile.
impl Core {
    /// The volume of `output` in per cent, as the output last reported it; none while it has reported none.
    pub fn volume(&self, output: &ConfigKey) -> Option<u8> {
        self.volumes.known(output)
    }

    /// The station that plays on `output`; none for an output on which no station plays.
    pub fn station_of_output(&self, output: &ConfigKey) -> Option<&ConfigKey> {
        (self.stations.iter())
            .find(|station| station.output == *output)
            .map(|station| &station.key)
    }

    /// The steps of the scene `scene`, with the scenes it runs in their places; none for a scene the setup does not
    /// have.
    pub fn scene(&self, scene: &ConfigKey) -> Option<&[rules::Action]> {
        self.scenes.get(scene).map(Vec::as_slice)
    }

    /// The step, counted from 0 as the scene's steps are with those of the scenes it runs in their places, at which a
    /// key of `station` would not run a scene of these `steps` now, and why; none if a key would run every step, and
    /// for a station the setup does not have.
    pub fn not_for_a_key(
        &self,
        station: &ConfigKey,
        steps: &[rules::Action],
    ) -> Option<(usize, NotForAKey)> {
        let station = &self.stations[self.station(station)?];
        let steps = flat(steps);
        let last = steps.len().saturating_sub(1);
        steps.iter().enumerate().find_map(|(index, step)| {
            let why = match step {
                rules::Action::StartMode { .. } | rules::Action::StopMode(_) => NotForAKey::Mode,
                rules::Action::Play {
                    profile: Some(_), ..
                } => NotForAKey::PlaysFor,
                rules::Action::SwitchProfile(_) if index < last => NotForAKey::SwitchBeforeLast,
                rules::Action::SwitchProfile(_) if station.holds_devices() => NotForAKey::Held,
                rules::Action::SwitchProfile(profile)
                    if *profile != station.active
                        && station
                            .profiles
                            .get(profile)
                            .is_some_and(|chosen| chosen.pin) =>
                {
                    NotForAKey::Pin
                }
                _ => return None,
            };
            Some((index, why))
        })
    }

    /// The volume of `output` set to `percent` for a user of the remote ([`Input::SetVolume`]): as a `volume.set` key
    /// of the station on the output does, after what a call does first ([`Self::called`]).
    fn set_volume(&mut self, output: &ConfigKey, percent: u8) -> Vec<Output> {
        let Some(s) = (self.stations.iter()).position(|station| station.output == *output) else {
            return vec![Output::Event(Event::VolumeRefused {
                surface: None,
                output: output.clone(),
                reason: VolumeRefusal::OutputUnavailable,
                rule: None,
            })];
        };
        let mut outputs = self.called(s);
        outputs.extend(self.volumes.set(None, output, percent));
        outputs
    }

    /// The scene `scene` run on `station` for a user of the remote ([`Input::RunScene`]). A scene with a step that a key
    /// would not run ([`not_for_a_key`](Self::not_for_a_key)) is refused before any step. Otherwise its steps are first
    /// run on a copy of the core, as a key's list of steps is: if one would be refused, nothing of any step happens,
    /// and the scene is refused with that step's refusal. What a call does first is done first ([`Self::called`]), on
    /// the copy too: a scene that was refused leaves a fade going and the timers as they were. A ceiling is no refusal:
    /// the volume goes as far as it allows.
    fn run_scene(
        &mut self,
        station: ConfigKey,
        scene: ConfigKey,
        user: Option<String>,
    ) -> Vec<Output> {
        let (Some(s), Some(steps)) = (self.station(&station), self.scenes.get(&scene)) else {
            return Vec::new();
        };
        let steps: Vec<rules::Action> = flat(steps).into_iter().cloned().collect();
        let refused = |step| {
            Output::Event(Event::SceneRefused {
                station: station.clone(),
                scene: scene.clone(),
                step,
            })
        };
        if let Some((step, _)) = self.not_for_a_key(&station, &steps) {
            return vec![refused(step)];
        }
        let mut trial = self.clone();
        let mut outputs = trial.called(s);
        for (index, step) in steps.iter().enumerate() {
            let done = trial.scene_step(s, &scene, step, &user);
            if done.iter().any(refuses) {
                let mut refusals: Vec<Output> = done.into_iter().filter(refuses).collect();
                refusals.push(refused(index));
                return refusals;
            }
            outputs.extend(done);
        }
        *self = trial;
        outputs
    }

    /// One step of the scene `scene` that the API runs on the station `s`, as a key of the station does it: for its
    /// active profile, within its ceiling. `run_scene` has the scenes it runs in their places and refuses the steps no
    /// key runs.
    fn scene_step(
        &mut self,
        s: usize,
        scene: &ConfigKey,
        step: &rules::Action,
        user: &Option<String>,
    ) -> Vec<Output> {
        let output = self.stations[s].output.clone();
        match step {
            rules::Action::VolumeSet(percent) => self.volumes.set(None, &output, *percent),
            rules::Action::VolumeStep(by) => self.volumes.step(None, &output, *by),
            rules::Action::Play { item, .. } => {
                let active = self.stations[s].active.clone();
                // What the profile plays or paused here, or let go of while paused, goes on from where it is, as after
                // a press.
                let start_ms = (self.playback.here(&output, *item, &active))
                    .or_else(|| self.playback.left(&output, *item, &active))
                    .unwrap_or_else(|| self.start_of(s, &active, *item, None, None));
                // The station acts, as at a press: the session is held by its active profile's rules, not only by those
                // that bind a user of the remote (ADR 0013).
                let origin = SessionOrigin::Scene {
                    station: self.stations[s].key.clone(),
                    scene: scene.clone(),
                    user: user.clone(),
                };
                let whose = Whose::new(active.clone(), origin);
                self.play(s, None, *item, None, &active, whose, start_ms, None)
            }
            rules::Action::SwitchProfile(profile) => {
                self.switch_profile(s, profile.clone(), Switch::Asked)
            }
            rules::Action::Command(command) => self.command(s, None, command),
            rules::Action::Scene { .. }
            | rules::Action::StartMode { .. }
            | rules::Action::StopMode(_) => Vec::new(),
        }
    }

    /// The station that plays on `output`, by its place; none for an output on which no station plays.
    fn on_output(&self, output: &ConfigKey) -> Result<Option<usize>, SeveralStations> {
        let stations = self.stations_on(output);
        if let [] | [_] = stations[..] {
            return Ok(stations.first().copied());
        }
        let started =
            (self.playback.session(output)).and_then(|session| match &session.whose.origin {
                SessionOrigin::Station { station, .. }
                | SessionOrigin::Scene { station, .. }
                | SessionOrigin::Call { station, .. } => Some(station),
                SessionOrigin::User { .. } | SessionOrigin::Rule { .. } => None,
            });
        (stations.into_iter())
            .find(|s| started == Some(&self.stations[*s].key))
            .map(Some)
            .ok_or(SeveralStations)
    }

    /// The station a call of the API on the playback of `output` acts on: the only one that plays there, or, where
    /// several do, the one whose key, scene or call started what plays there. None where no station plays there, and
    /// [`SeveralStations`] where several do and none of them started what plays, or nothing plays: the call would not
    /// say for whose profile it acts.
    pub fn station_called_on(
        &self,
        output: &ConfigKey,
    ) -> Result<Option<&ConfigKey>, SeveralStations> {
        Ok(self.on_output(output)?.map(|s| &self.stations[s].key))
    }

    /// The stations that play on `output`, in the order the setup has them.
    pub fn stations_of_output<'a>(
        &'a self,
        output: &'a ConfigKey,
    ) -> impl Iterator<Item = &'a ConfigKey> + 'a {
        (self.stations.iter())
            .filter(move |station| station.output == *output)
            .map(|station| &station.key)
    }

    /// Whether a station on `output` waits for the output to say what came of a pause or a going on it asked for,
    /// which refuses any other press of play and pause or call meanwhile.
    pub fn answer_owed(&self, output: &ConfigKey) -> bool {
        (self.stations.iter()).any(|station| station.output == *output && station.toggled.is_some())
    }

    /// Whether a key of the station `station` stands for `item` now, as its active profile sees the screens, under its
    /// mode: a placement of one of the screens the station shows the profile, or of a screen the core made that one of
    /// its surfaces shows or may come back to, as a container's entries; and not hidden from the profile
    /// (`core.hidden`, F-SRC-6). A press reaches no other item, and neither does `playback.play`. False for a station
    /// the setup does not have.
    pub fn offers(&self, station: &ConfigKey, item: ItemId) -> bool {
        let Some(s) = self.station(station) else {
            return false;
        };
        let station = &self.stations[s];
        // An item the node has not described yet has no type, and is hidden as the item itself is.
        let context = Context {
            profile: Some(&station.active),
            item_type: (self.playback.item(item)).and_then(|known| known.item_type),
            item: Some(item),
            mode: self.modes.active(&station.key),
            ..Context::default()
        };
        let hidden = self.behaviours.value(HIDDEN, &context) == Some(&Value::Boolean(true));
        !hidden && station.navigation.offers(item)
    }

    /// A call of the API on the playback of `output`, as [`Self::as_a_call`] makes it on the station that plays there;
    /// on an output where none plays it is refused with `unattached`, as one that is not attached.
    fn call_on(
        &mut self,
        output: ConfigKey,
        unattached: Event,
        act: impl FnOnce(&mut Core, usize) -> Vec<Output>,
    ) -> Vec<Output> {
        match self.on_output(&output) {
            Ok(Some(s)) => self.as_a_call(s, |core| act(core, s)),
            Ok(None) => vec![
                Output::Event(unattached),
                Output::Event(Event::CallRefused { output }),
            ],
            Err(SeveralStations) => vec![Output::Event(Event::CallRefused { output })],
        }
    }

    /// What a call of the API on the station `s` does (`act`), after what every call does first ([`Self::called`]), on
    /// a copy of the core as a scene is run: a call that is refused leaves a fade going and the timers as they were, and
    /// changes nothing else.
    fn as_a_call(&mut self, s: usize, act: impl FnOnce(&mut Core) -> Vec<Output>) -> Vec<Output> {
        let mut trial = self.clone();
        let mut outputs = trial.called(s);
        let done = act(&mut trial);
        if done.iter().any(refuses) {
            let mut refused: Vec<Output> = done.into_iter().filter(refuses).collect();
            refused.push(Output::Event(Event::CallRefused {
                output: self.stations[s].output.clone(),
            }));
            return refused;
        }
        outputs.extend(done);
        *self = trial;
        outputs
    }

    /// `item` played on the station `s` for a user of the remote ([`Input::Play`]): as a key of the station that stands
    /// for it plays it, for its active profile, from where that profile left it or where `core.resume` says, alone.
    fn call_play(&mut self, s: usize, item: ItemId, user: Option<String>) -> Vec<Output> {
        let station = self.stations[s].key.clone();
        // An item that no key of the station stands for, or one the profile does not see, is refused as one the
        // household does not have: the answer does not tell which.
        if !self.offers(&station, item) {
            return vec![Output::Event(Event::PlayRefused {
                surface: None,
                item,
                reason: Refusal::UnknownItem,
            })];
        }
        let output = self.stations[s].output.clone();
        let active = self.stations[s].active.clone();
        // What the profile plays or paused here, or let go of while paused, goes on from where it is, as after a press.
        let start_ms = (self.playback.here(&output, item, &active))
            .or_else(|| self.playback.left(&output, item, &active))
            .unwrap_or_else(|| self.start_of(s, &active, item, None, None));
        let whose = Whose::new(active.clone(), SessionOrigin::Call { station, user });
        self.play(s, None, item, None, &active, whose, start_ms, None)
    }
}

/// The steps of a list, with the steps of the scenes it runs in their places, as a key runs them.
fn flat(steps: &[rules::Action]) -> Vec<&rules::Action> {
    (steps.iter())
        .flat_map(|step| match step {
            rules::Action::Scene { steps, .. } => flat(steps),
            step => vec![step],
        })
        .collect()
}

/// Whether an output of a step says that the step was refused, which refuses its whole list (ADR 0009). A volume key
/// at the ceiling or at silence changes nothing and is no refusal: the volume is as far as the step could take it.
fn refuses(output: &Output) -> bool {
    match output {
        Output::Event(Event::VolumeRefused { reason, .. }) => {
            !matches!(reason, VolumeRefusal::Ceiling | VolumeRefusal::Silent)
        }
        Output::Event(
            Event::PlayRefused { .. }
            | Event::ExploreRefused { .. }
            | Event::ScreenRefused { .. }
            | Event::ResumeRefused { .. }
            | Event::SeriesRefused { .. }
            | Event::PlayPauseRefused { .. }
            | Event::SkipRefused { .. }
            | Event::ProfileSwitchRefused { .. }
            | Event::SwitchHeld { .. }
            | Event::OopsRefused { .. }
            | Event::SayRefused { .. }
            | Event::TimerNotStarted { .. }
            | Event::ModeNotStarted { .. }
            | Event::CollectionEmpty { .. },
        ) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use profile::{Profile, Profiles};

    /// `offers` holds an item hidden from the active profile back by what the item is, also while the node has not
    /// described it and whatever the station's screens still show: the screens filter it on their own, so the core's
    /// behaviours are changed here without drawing the screens again.
    #[test]
    fn an_undescribed_item_hidden_from_the_profile_is_not_offered() {
        const STORY: &str = "itm_00000000000000000000000002";
        let document = |items: serde_json::Value| {
            let document = serde_json::json!({
                "schema": 1,
                "outputs": { "speaker": { "plugin": "simulated-output" } },
                "stations": { "hall": { "output": "speaker/one", "default-profile": "family" } },
                "profiles": { "family": { "name": "Family", "home": "home" } },
                "screens": { "home": { "name": "Home", "placements": {
                    "story": { "order": 1, "item": STORY }
                } } },
                "items": items
            });
            config::validate(&serde_json::from_value(document).unwrap())
                .expect("the document is valid")
        };
        let shown = document(serde_json::json!({}));
        let mut core = Core::new(Setup {
            stations: vec![StationSetup::new(
                "hall".parse().unwrap(),
                shown.stations[0].profiles.clone(),
                shown.stations[0].output.clone(),
            )],
            screens: shown.screens.clone(),
            behaviours: shown.behaviours.clone(),
            ..Default::default()
        });
        let hall: ConfigKey = "hall".parse().unwrap();
        let story: ItemId = STORY.parse().unwrap();
        assert!(
            core.playback.item(story).is_none(),
            "the story is not described"
        );
        assert!(core.offers(&hall, story));
        let hidden = document(serde_json::json!({ STORY: { "core.hidden": true } }));
        core.behaviours = hidden.behaviours.clone();
        assert!(!core.offers(&hall, story));
    }

    fn core() -> Core {
        let home: ConfigKey = "home".parse().unwrap();
        Core::new(Setup {
            stations: vec![StationSetup::new(
                "home".parse().unwrap(),
                Profiles::one(Profile::new(
                    "family".parse().unwrap(),
                    "Family",
                    home.clone(),
                )),
                "speaker".parse().unwrap(),
            )],
            screens: BTreeMap::from([(
                home.clone(),
                Screen::new(home.clone(), "Home", []).unwrap(),
            )]),
            ..Default::default()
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
                reason: "disk full".into(),
                writes: Vec::new(),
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
